//! The two things a board can do by itself, both off unless asked for: a completed card ticks all its
//! steps, and completed cards are archived after some days. A card remembers the day it was
//! completed, which also says that the rules have already seen it.

use crate::blocks::BlockKind;
use crate::database::{self, BoardRules, PropKind, Row};
use crate::kanban::changed_day;
use crate::workspace::{DocId, Workspace};

fn today() -> jiff::civil::Date {
    jiff::ZonedDateTime::now().date()
}

/// A card taken out of the archive starts its days again, or it would go straight back.
pub fn restored(row: &mut Row) {
    if !row.meta.completed.is_empty() {
        row.meta.completed = today().to_string();
    }
}

/// Apply the rules of `db` to the cards `reach` accepts. Locked boards and cards are left alone. The
/// date of the last change stays as it is: two computers write the same file.
pub fn apply(ws: &mut Workspace, db: &str, reach: &dyn Fn(&Workspace, &str) -> bool) -> crate::Result<()> {
    if ws.is_locked(&DocId::Database(db.to_string())) {
        return Ok(());
    }
    let Some(d) = ws.dbs.get(db).filter(|d| d.schema.trashed.is_none() && !d.schema.rules.is_off()) else {
        return Ok(());
    };
    let rules = d.schema.rules;
    let Some(status) = d.schema.properties.iter().find(|p| p.kind == PropKind::Status).cloned() else {
        return Ok(());
    };
    let now = today();
    // the day before which a completed card has waited long enough
    let limit = (rules.archive_after > 0)
        .then(|| jiff::Span::new().try_days(i64::from(rules.archive_after)).ok())
        .flatten()
        .and_then(|span| now.checked_sub(span).ok());
    let old = |day: &str| limit.is_some_and(|l| day.parse::<jiff::civil::Date>().is_ok_and(|d| d <= l));
    let due: Vec<String> = d
        .live_rows()
        .filter(|r| !r.meta.locked)
        .filter(|r| {
            let done = database::is_complete(&status, r);
            done == r.meta.completed.is_empty() || (done && !r.meta.archived && old(&r.meta.completed))
        })
        .map(|r| r.meta.id.clone())
        .collect();
    for rid in due {
        if !reach(ws, &rid) {
            continue;
        }
        let Some(row) = ws.dbs.get_mut(db).and_then(|d| d.rows.get_mut(&rid)) else { continue };
        if !database::is_complete(&status, row) {
            row.meta.completed.clear();
        } else {
            if row.meta.completed.is_empty() {
                row.meta.completed = changed_day(row).to_string();
                // a repeating card gets its boxes back empty; a step tied to another card follows that card
                if rules.tick_steps && row.meta.repeat.is_empty() {
                    for b in &mut row.blocks {
                        if let BlockKind::Todo { checked } = &mut b.kind
                            && crate::cards::card_of(&b.text).is_none()
                        {
                            *checked = true;
                        }
                    }
                }
            }
            if old(&row.meta.completed) {
                row.meta.archived = true;
            }
        }
        ws.save_row(db, &rid)?;
    }
    Ok(())
}

/// Change the rules of a board. Cards completed before the first rule was turned on are only noted:
/// their steps stay as they are, and their days are counted from their last change.
pub fn set(ws: &mut Workspace, db: &str, rules: BoardRules) -> crate::Result<()> {
    ws.ensure_unlocked(&DocId::Database(db.to_string()))?;
    let Some(d) = ws.dbs.get_mut(db) else { return Err(crate::Error::NotFound(db.to_string())) };
    let first = d.schema.rules.is_off() && !rules.is_off();
    d.schema.rules = rules;
    let status = d.schema.properties.iter().find(|p| p.kind == PropKind::Status).cloned();
    let mut noted = Vec::new();
    if first && let Some(status) = status {
        for (id, row) in d.rows.iter_mut().filter(|(_, r)| !r.meta.locked && r.meta.trashed.is_none()) {
            let day = if database::is_complete(&status, row) { changed_day(row).to_string() } else { String::new() };
            if row.meta.completed != day {
                row.meta.completed = day;
                noted.push(id.clone());
            }
        }
    }
    for id in noted {
        ws.save_row(db, &id)?;
    }
    ws.save_schema(db)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Block;
    use crate::database::PropValue;

    fn board() -> (tempfile::TempDir, Workspace, String, database::Property) {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::open(dir.path().join("w")).unwrap();
        let db = ws.create_database(None, "T").unwrap();
        let status = ws.dbs[&db].schema.properties.iter().find(|p| p.kind == PropKind::Status).unwrap().clone();
        (dir, ws, db, status)
    }

    fn card(ws: &mut Workspace, db: &str, title: &str) -> String {
        let id = ws.add_row(db, None, title).unwrap();
        ws.dbs.get_mut(db).unwrap().rows.get_mut(&id).unwrap().blocks =
            vec![Block::new(BlockKind::Todo { checked: false }, "step")];
        id
    }

    fn put(ws: &mut Workspace, db: &str, id: &str, status: &database::Property, list: &str) {
        let row = ws.dbs.get_mut(db).unwrap().rows.get_mut(id).unwrap();
        row.set_value(status, PropValue::Select(list.into()));
        row.touch();
    }

    fn ticked(ws: &Workspace, db: &str, id: &str) -> bool {
        matches!(ws.dbs[db].rows[id].blocks[0].kind, BlockKind::Todo { checked: true })
    }

    fn all(_: &Workspace, _: &str) -> bool {
        true
    }

    #[test]
    fn nothing_happens_while_the_rules_are_off() {
        let (_dir, mut ws, db, status) = board();
        let id = card(&mut ws, &db, "Pack");
        put(&mut ws, &db, &id, &status, "Done");
        apply(&mut ws, &db, &all).unwrap();
        assert!(!ticked(&ws, &db, &id) && ws.dbs[&db].rows[&id].meta.completed.is_empty());
        assert!(!ws.dbs[&db].rows[&id].meta.archived);
    }

    #[test]
    fn completing_ticks_the_steps_once_and_only_from_then_on() {
        let (_dir, mut ws, db, status) = board();
        let before = card(&mut ws, &db, "Before");
        put(&mut ws, &db, &before, &status, "Done");
        let id = card(&mut ws, &db, "Pack");
        set(&mut ws, &db, BoardRules { tick_steps: true, archive_after: 0 }).unwrap();
        apply(&mut ws, &db, &all).unwrap();
        assert!(!ticked(&ws, &db, &before), "completed before the rule");
        assert!(!ticked(&ws, &db, &id));
        put(&mut ws, &db, &id, &status, "Done");
        apply(&mut ws, &db, &all).unwrap();
        assert!(ticked(&ws, &db, &id));
        // a step unticked afterwards stays so
        ws.dbs.get_mut(&db).unwrap().rows.get_mut(&id).unwrap().blocks[0].kind = BlockKind::Todo { checked: false };
        apply(&mut ws, &db, &all).unwrap();
        assert!(!ticked(&ws, &db, &id));
        // the rule is saved with the board
        let again = Workspace::open(ws.root.clone()).unwrap();
        assert!(again.dbs[&db].schema.rules.tick_steps);
    }

    #[test]
    fn completed_cards_are_archived_after_the_days_asked_for() {
        let (_dir, mut ws, db, status) = board();
        let (old, new, locked) = (card(&mut ws, &db, "Old"), card(&mut ws, &db, "New"), card(&mut ws, &db, "Kept"));
        for id in [&old, &new, &locked] {
            put(&mut ws, &db, id, &status, "Done");
        }
        for id in [&old, &locked] {
            ws.dbs.get_mut(&db).unwrap().rows.get_mut(id).unwrap().meta.updated = "2020-01-01T12:00:00Z".into();
        }
        ws.dbs.get_mut(&db).unwrap().rows.get_mut(&locked).unwrap().meta.locked = true;
        set(&mut ws, &db, BoardRules { tick_steps: false, archive_after: 7 }).unwrap();
        apply(&mut ws, &db, &all).unwrap();
        let archived = |ws: &Workspace, id: &str| ws.dbs[&db].rows[id].meta.archived;
        assert!(archived(&ws, &old) && !archived(&ws, &new) && !archived(&ws, &locked));
        // brought back by hand, it stays for another while
        let row = ws.dbs.get_mut(&db).unwrap().rows.get_mut(&old).unwrap();
        row.meta.archived = false;
        restored(row);
        apply(&mut ws, &db, &all).unwrap();
        assert!(!archived(&ws, &old));
    }
}
