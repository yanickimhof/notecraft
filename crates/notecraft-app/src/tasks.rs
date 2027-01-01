//! A line of a page sent to a board as a task. The line stays and shows where it went.

use crate::app::{NcApp, Target};
use crate::i18n::tr;
use notecraft_core::blocks::{Block, BlockKind};
use notecraft_core::database::{PropKind, PropValue, Property, StatusGroup};
use notecraft_core::{inline, DocId, Workspace};

/// Databases a task can go to: those with a status, neither trashed nor locked.
pub fn boards(ws: &Workspace) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = ws
        .dbs
        .iter()
        .filter(|(_, d)| d.schema.trashed.is_none() && !d.schema.locked)
        .filter(|(_, d)| d.schema.properties.iter().any(|p| p.kind == PropKind::Status))
        .map(|(id, d)| (id.clone(), d.schema.title.clone()))
        .collect();
    found.sort_by_key(|(id, title)| (title.to_lowercase(), id.clone()));
    found
}

/// A card in the first list of `db`, titled after the line, with a note of where it comes from.
fn add_task(ws: &mut Workspace, db: &str, line: &str, from: &str) -> notecraft_core::Result<()> {
    let status = ws.dbs[db].schema.properties.iter().find(|p| p.kind == PropKind::Status).cloned();
    let rid = ws.add_row(db, None, &inline::strip(line))?;
    if let Some(row) = ws.dbs.get_mut(db).and_then(|d| d.rows.get_mut(&rid)) {
        if let Some((p, first)) = status.as_ref().and_then(|p| p.options.first().map(|o| (p, o))) {
            row.set_value(p, PropValue::Select(first.name.clone()));
        }
        if !from.is_empty() {
            row.blocks = vec![Block::new(BlockKind::Paragraph, from)];
        }
        row.touch();
    }
    ws.save_row(db, &rid)
}

/// The same day one step later; `None` for an unknown rhythm.
fn step(day: jiff::civil::Date, repeat: &str) -> Option<jiff::civil::Date> {
    let span = match repeat {
        "daily" => jiff::Span::new().days(1),
        "weekly" => jiff::Span::new().weeks(1),
        "monthly" => jiff::Span::new().months(1),
        _ => return None,
    };
    day.checked_add(span).ok()
}

/// The first step after `from` that is not already past.
fn next_day(from: jiff::civil::Date, repeat: &str, today: jiff::civil::Date) -> Option<jiff::civil::Date> {
    let mut day = step(from, repeat)?;
    while day < today {
        day = step(day, repeat)?;
    }
    Some(day)
}

/// A reminder moved to its next occurrence, keeping the time of day.
pub fn next_reminder(when: &str, repeat: &str, today: jiff::civil::Date) -> Option<String> {
    let date: jiff::civil::Date = when.get(..10)?.parse().ok()?;
    let mut day = step(date, repeat)?;
    while day <= today {
        day = step(day, repeat)?;
    }
    Some(format!("{day}{}", when.get(10..)?))
}

/// Every completed card that repeats gets its next occurrence, back in the first open list.
pub fn renew(ws: &mut Workspace, db: &str) -> notecraft_core::Result<()> {
    let Some(d) = ws.dbs.get(db).filter(|d| d.schema.trashed.is_none() && !d.schema.locked) else { return Ok(()) };
    let Some(status) = d.schema.properties.iter().find(|p| p.kind == PropKind::Status).cloned() else {
        return Ok(());
    };
    let finished: Vec<String> = d
        .live_rows()
        .filter(|r| !r.meta.repeat.is_empty())
        .filter(|r| status.option(&r.value(&status).display()).and_then(|o| o.group) == Some(StatusGroup::Complete))
        .map(|r| r.meta.id.clone())
        .collect();
    if finished.is_empty() {
        return Ok(());
    }
    let due = crate::dbview::due_prop(&d.schema).cloned();
    let open = status
        .options
        .iter()
        .find(|o| o.group == Some(StatusGroup::ToDo))
        .or_else(|| status.options.first())
        .map(|o| o.name.clone());
    let today = jiff::ZonedDateTime::now().date();
    for old in finished {
        let (repeat, reminder) = {
            let m = &ws.dbs[db].rows[&old].meta;
            (m.repeat.clone(), m.reminder.clone())
        };
        let new = ws.duplicate_row(db, &old)?;
        let Some(d) = ws.dbs.get_mut(db) else { break };
        if let Some(row) = d.rows.get_mut(&new) {
            if let Some(name) = &open {
                row.set_value(&status, PropValue::Select(name.clone()));
            }
            if let Some(p) = &due {
                let from = row.value(p).display().get(..10).and_then(|s| s.parse().ok()).unwrap_or(today);
                if let Some(day) = next_day(from, &repeat, today) {
                    row.set_value(p, PropValue::Date(day.to_string()));
                }
            }
            for b in &mut row.blocks {
                if let BlockKind::Todo { checked } = &mut b.kind {
                    *checked = false;
                }
            }
            row.meta.repeat = repeat;
            row.meta.progress = 0;
            row.meta.reminder = reminder;
            row.touch();
        }
        if let Some(row) = d.rows.get_mut(&old) {
            row.meta.repeat.clear();
            row.meta.reminder.clear();
            row.touch();
        }
        ws.save_row(db, &new)?;
        ws.save_row(db, &old)?;
    }
    Ok(())
}

/// Take a card to another board, with its fields of the same name and kind. The original goes to the trash.
pub fn move_card(ws: &mut Workspace, from: &str, row: &str, to: &str) -> notecraft_core::Result<()> {
    let missing = || notecraft_core::Error::NotFound(row.to_string());
    let source = ws.dbs.get(from).ok_or_else(missing)?;
    let card = source.rows.get(row).ok_or_else(missing)?.clone();
    let fields: Vec<(Property, PropValue)> = source
        .schema
        .properties
        .iter()
        .filter(|p| !matches!(p.kind, PropKind::Title | PropKind::Relation | PropKind::UniqueId))
        .map(|p| (p.clone(), card.value(p)))
        .filter(|(_, v)| *v != PropValue::Empty)
        .collect();
    let new = ws.add_row(to, None, &card.meta.title)?;
    let Some(target) = ws.dbs.get_mut(to) else { return Err(missing()) };
    let mut values = Vec::new();
    for (p, value) in fields {
        let Some(q) = target.schema.properties.iter_mut().find(|q| q.name == p.name && q.kind == p.kind) else {
            continue;
        };
        if q.kind.has_options() {
            let chosen = match &value {
                PropValue::Select(s) => vec![s.clone()],
                PropValue::Multi(m) => m.clone(),
                _ => Vec::new(),
            };
            for name in chosen.iter().filter(|n| q.option(n).is_none()).cloned().collect::<Vec<_>>() {
                if let Some(o) = p.option(&name) {
                    q.options.push(o.clone());
                }
            }
        }
        values.push((q.clone(), value));
    }
    if let Some(r) = target.rows.get_mut(&new) {
        for (p, value) in values {
            r.set_value(&p, value);
        }
        r.blocks = card.blocks.clone();
        r.meta.icon = card.meta.icon.clone();
        r.meta.cover = card.meta.cover.clone();
        r.meta.reminder = card.meta.reminder.clone();
        r.meta.progress = card.meta.progress;
        r.meta.repeat = card.meta.repeat.clone();
        r.touch();
    }
    ws.save_schema(to)?;
    ws.save_row(to, &new)?;
    ws.trash_doc(&DocId::Row(from.to_string(), row.to_string()))
}

impl NcApp {
    pub(crate) fn line_to_task(&mut self, block: u64, db: &str) {
        let lang = self.prefs.lang;
        let Some(target) = self.current.clone() else { return };
        let Some(ws) = self.ws.as_mut() else { return };
        if !ws.dbs.contains_key(db) || matches!(&target, Target::Doc(DocId::Page(id)) if ws.is_encrypted(id)) {
            return;
        }
        let from = match &target {
            Target::Doc(DocId::Page(id)) => ws.pages.get(id).filter(|p| !p.meta.title.is_empty()),
            _ => None,
        }
        .map_or(String::new(), |p| format!("{} [[{}]]", tr(lang, "task_from"), p.meta.title));
        let board = ws.dbs[db].schema.title.clone();
        let Some(blocks) = NcApp::blocks_mut(ws, &target) else { return };
        let Some(text) = blocks.iter().find(|b| b.id == block).map(|b| b.text.clone()) else { return };
        if let Err(e) = add_task(ws, db, &text, &from) {
            return self.notify(e.to_string());
        }
        if let Some(b) = NcApp::blocks_mut(ws, &target).and_then(|bs| bs.iter_mut().find(|b| b.id == block)) {
            if !board.is_empty() {
                b.text = format!("{} → [[{board}]]", b.text);
            }
        }
        self.mark_dirty();
        self.notify(format!("{} {board}", tr(lang, "task_added")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_completed_repeating_card_comes_back_for_the_next_time() {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::open(dir.path().join("w")).unwrap();
        let db = ws.create_database(None, "T").unwrap();
        let id = ws.add_row(&db, None, "Water the plants").unwrap();
        let status = ws.dbs[&db].schema.properties.iter().find(|p| p.kind == PropKind::Status).unwrap().clone();
        let row = ws.dbs.get_mut(&db).unwrap().rows.get_mut(&id).unwrap();
        row.meta.repeat = "weekly".into();
        row.set_value(&status, PropValue::Select("Done".into()));
        renew(&mut ws, &db).unwrap();
        renew(&mut ws, &db).unwrap();
        let rows: Vec<_> = ws.dbs[&db].live_rows().collect();
        assert_eq!(rows.len(), 2, "one next occurrence, once");
        let next = rows.iter().find(|r| r.meta.id != id).unwrap();
        assert_eq!((next.meta.repeat.as_str(), next.value(&status).display()), ("weekly", "Not started".into()));
        let day = |s: &str| s.parse::<jiff::civil::Date>().unwrap();
        assert_eq!(next_day(day("2027-01-31"), "monthly", day("2027-01-01")), Some(day("2027-02-28")));
        assert_eq!(next_reminder("2027-01-01 09:00", "daily", day("2027-01-03")), Some("2027-01-04 09:00".into()));
    }

    #[test]
    fn a_card_moves_to_another_board_with_its_fields() {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::open(dir.path().join("w")).unwrap();
        let a = ws.create_database(None, "A").unwrap();
        let b = ws.create_database(None, "B").unwrap();
        let id = ws.add_row(&a, None, "Call").unwrap();
        let status = ws.dbs[&a].schema.properties.iter().find(|p| p.kind == PropKind::Status).unwrap().clone();
        ws.dbs.get_mut(&a).unwrap().rows.get_mut(&id).unwrap().set_value(&status, PropValue::Select("Done".into()));
        move_card(&mut ws, &a, &id, &b).unwrap();
        assert_eq!(ws.dbs[&a].live_rows().count(), 0);
        let row = ws.dbs[&b].live_rows().next().unwrap();
        let there = ws.dbs[&b].schema.properties.iter().find(|p| p.kind == PropKind::Status).unwrap();
        assert_eq!((row.meta.title.as_str(), row.value(there).display()), ("Call", "Done".into()));
    }

    #[test]
    fn a_line_becomes_a_task_in_the_first_list() {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::open(dir.path().join("w")).unwrap();
        let db = ws.create_database(None, "T").unwrap();
        assert_eq!(boards(&ws), vec![(db.clone(), "T".to_string())]);
        add_task(&mut ws, &db, "Call **the** office", "From [[Notes]]").unwrap();
        let row = ws.dbs[&db].live_rows().next().unwrap();
        assert_eq!(row.meta.title, "Call the office");
        let status = ws.dbs[&db].schema.properties.iter().find(|p| p.kind == PropKind::Status).unwrap();
        assert_eq!(row.value(status).display(), "Not started");
        assert_eq!(row.blocks[0].text, "From [[Notes]]");
    }
}
