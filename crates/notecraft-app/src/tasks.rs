//! A line of a page sent to a board as a task. The line stays and shows where it went.

use crate::app::{NcApp, Target};
use crate::i18n::{tr, Lang};
use notecraft_core::blocks::{Block, BlockKind};
use notecraft_core::database::{PropKind, PropValue, Property, StatusGroup};
use notecraft_core::{inline, DocId, Workspace};

/// Databases a task can go to: those with a status, neither trashed nor locked.
pub fn boards(ws: &Workspace) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = ws
        .dbs
        .iter()
        .filter(|(id, d)| d.schema.trashed.is_none() && !ws.is_locked(&DocId::Database((*id).clone())))
        .filter(|(_, d)| d.schema.properties.iter().any(|p| p.kind == PropKind::Status))
        .map(|(id, d)| (id.clone(), d.schema.title.clone()))
        .collect();
    found.sort_by_key(|(id, title)| (title.to_lowercase(), id.clone()));
    found
}

/// The start of the address a line keeps to the card it became.
pub const CARD_URL: &str = "notecraft://card/";

/// The database and the card a line is tied to.
pub fn card_of(text: &str) -> Option<(&str, &str)> {
    let rest = &text[text.find(CARD_URL)? + CARD_URL.len()..];
    rest[..rest.find(')')?].split_once('/')
}

/// The status of the database, and whether the card is completed.
fn state_of(ws: &Workspace, db: &str, rid: &str) -> Option<(Property, bool)> {
    let d = ws.dbs.get(db).filter(|d| d.schema.trashed.is_none() && !d.schema.locked)?;
    let row = d.rows.get(rid).filter(|r| r.meta.trashed.is_none())?;
    let status = d.schema.properties.iter().find(|p| p.kind == PropKind::Status)?;
    let group = status.option(&row.value(status).display()).and_then(|o| o.group);
    Some((status.clone(), group == Some(StatusGroup::Complete)))
}

/// Boxes ticked or unticked since `before` move their cards to the completed list, or back.
/// A box nobody touched never overrides what happened to its card elsewhere.
pub fn push_checks(ws: &mut Workspace, doc: &DocId, before: &[Block]) -> notecraft_core::Result<()> {
    // the same card may be tied to several lines: each is compared with its own former self
    let ticked = |blocks: &[Block], rid: &str, nth: usize| {
        blocks
            .iter()
            .filter_map(|b| match b.kind {
                BlockKind::Todo { checked } if card_of(&b.text).is_some_and(|c| c.1 == rid) => Some(checked),
                _ => None,
            })
            .nth(nth)
    };
    let Some(blocks) = ws.blocks_mut(doc) else { return Ok(()) };
    let lines: Vec<(String, String, bool)> = blocks
        .iter()
        .filter_map(|b| match b.kind {
            BlockKind::Todo { checked } => card_of(&b.text).map(|(db, rid)| (db.into(), rid.into(), checked)),
            _ => None,
        })
        .collect();
    for (at, (db, rid, checked)) in lines.iter().enumerate() {
        let (db, rid, checked) = (db.clone(), rid.clone(), *checked);
        let nth = lines[..at].iter().filter(|(_, r, _)| *r == rid).count();
        if ticked(before, &rid, nth).is_none_or(|was| was == checked) {
            continue;
        }
        let Some((status, done)) = state_of(ws, &db, &rid) else { continue };
        if done == checked {
            continue;
        }
        let group = if checked { StatusGroup::Complete } else { StatusGroup::ToDo };
        let Some(name) = status.options.iter().find(|o| o.group == Some(group)).map(|o| o.name.clone()) else {
            continue;
        };
        if let Some(row) = ws.dbs.get_mut(&db).and_then(|d| d.rows.get_mut(&rid)) {
            row.set_value(&status, PropValue::Select(name));
            row.touch();
        }
        ws.save_row(&db, &rid)?;
    }
    Ok(())
}

/// Tick or untick the boxes of a text after their cards. True when something changed.
pub fn pull_checks(ws: &mut Workspace, doc: &DocId) -> bool {
    let Some(blocks) = ws.blocks_mut(doc) else { return false };
    let lines: Vec<(usize, bool, String, String)> = blocks
        .iter()
        .enumerate()
        .filter_map(|(i, b)| match b.kind {
            BlockKind::Todo { checked } => card_of(&b.text).map(|(db, rid)| (i, checked, db.into(), rid.into())),
            _ => None,
        })
        .collect();
    let wanted: Vec<(usize, bool)> = lines
        .into_iter()
        .filter_map(|(i, checked, db, rid)| {
            state_of(ws, &db, &rid).filter(|(_, done)| *done != checked).map(|(_, done)| (i, done))
        })
        .collect();
    let Some(blocks) = ws.blocks_mut(doc) else { return false };
    for (i, checked) in &wanted {
        blocks[*i].kind = BlockKind::Todo { checked: *checked };
    }
    !wanted.is_empty()
}

/// A card in the first list of `db`, titled after the line, with a note of where it comes from.
fn add_task(ws: &mut Workspace, db: &str, line: &str, from: &str) -> notecraft_core::Result<String> {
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
    ws.save_row(db, &rid)?;
    Ok(rid)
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

/// A reminder moved by the days that separate `was` from `day`.
fn shifted(when: &str, was: jiff::civil::Date, day: jiff::civil::Date) -> Option<String> {
    let date: jiff::civil::Date = when.get(..10)?.parse().ok()?;
    let gap = was.until(day).ok()?.get_days();
    let moved = date.checked_add(jiff::Span::new().days(gap)).ok()?;
    Some(format!("{moved}{}", when.get(10..)?))
}

/// Every completed card that repeats gets its next occurrence, back in the first open list.
pub fn renew(ws: &mut Workspace, db: &str) -> notecraft_core::Result<()> {
    if ws.is_locked(&DocId::Database(db.to_string())) {
        return Ok(());
    }
    let Some(d) = ws.dbs.get(db).filter(|d| d.schema.trashed.is_none()) else { return Ok(()) };
    let Some(status) = d.schema.properties.iter().find(|p| p.kind == PropKind::Status).cloned() else {
        return Ok(());
    };
    let finished: Vec<String> = d
        .live_rows()
        .filter(|r| !r.meta.repeat.is_empty() && !r.meta.locked)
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
        let (repeat, reminder, cover) = {
            let m = &ws.dbs[db].rows[&old].meta;
            (m.repeat.clone(), m.reminder.clone(), m.cover.clone())
        };
        let new = ws.duplicate_row(db, &old)?;
        let Some(d) = ws.dbs.get_mut(db) else { break };
        if let Some(row) = d.rows.get_mut(&new) {
            if let Some(name) = &open {
                row.set_value(&status, PropValue::Select(name.clone()));
            }
            // the reminder follows the day of the card: by as many days as the card moves
            let mut moved_by = None;
            if let Some(p) = &due {
                let was: Option<jiff::civil::Date> = row.value(p).display().get(..10).and_then(|s| s.parse().ok());
                let from = row.value(p).display().get(..10).and_then(|s| s.parse().ok()).unwrap_or(today);
                if let Some(day) = next_day(from, &repeat, today) {
                    let time = row.value(p).display().get(10..).unwrap_or_default().to_string();
                    row.set_value(p, PropValue::Date(format!("{day}{time}")));
                    moved_by = was.map(|was| (was, day));
                }
            }
            for b in &mut row.blocks {
                if let BlockKind::Todo { checked } = &mut b.kind {
                    *checked = false;
                }
            }
            row.meta.repeat = repeat;
            row.meta.progress = 0;
            row.meta.reminder = match moved_by {
                Some((was, day)) => shifted(&reminder, was, day).unwrap_or(reminder),
                None => reminder,
            };
            row.meta.cover = cover;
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
    let roles = crate::dbview::roles(&source.schema, &card);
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
    crate::dbview::set_roles(ws, to, &new, roles)?;
    ws.save_schema(to)?;
    ws.save_row(to, &new)?;
    retie(ws, &format!("{CARD_URL}{from}/{row})"), &format!("{CARD_URL}{to}/{new})"))?;
    ws.trash_doc(&DocId::Row(from.to_string(), row.to_string()))
}

/// Lines tied to a card that changed boards follow it to its new address.
fn retie(ws: &mut Workspace, old: &str, new: &str) -> notecraft_core::Result<()> {
    let holds = |blocks: &[Block]| blocks.iter().any(|b| b.text.contains(old));
    let mut docs: Vec<DocId> =
        ws.pages.iter().filter(|(_, p)| holds(&p.blocks)).map(|(id, _)| DocId::Page(id.clone())).collect();
    for (db, d) in &ws.dbs {
        docs.extend(d.rows.iter().filter(|(_, r)| holds(&r.blocks)).map(|(id, _)| DocId::Row(db.clone(), id.clone())));
    }
    for doc in docs {
        if ws.is_locked(&doc) {
            continue;
        }
        if let Some(blocks) = ws.blocks_mut(&doc) {
            for b in blocks.iter_mut().filter(|b| b.text.contains(old)) {
                b.text = b.text.replace(old, new);
            }
        }
        ws.save(&doc)?;
    }
    Ok(())
}

impl NcApp {
    pub(crate) fn line_to_task(&mut self, block: u64, db: &str) {
        let lang = self.prefs.lang;
        let Some(target) = self.current.clone() else { return };
        let Some(ws) = self.ws.as_mut() else { return };
        match tie_line(ws, &target, block, db, lang) {
            Ok(board) => {
                self.mark_dirty();
                self.notify(format!("{} {board}", tr(lang, "task_added")));
            }
            Err(why) if why.is_empty() => {}
            Err(why) => self.notify(why),
        }
    }
}

/// Make a card in `db` from a line of `target` and tie the two; gives the name of the board.
fn tie_line(ws: &mut Workspace, target: &Target, block: u64, db: &str, lang: Lang) -> Result<String, String> {
    if !ws.dbs.contains_key(db) {
        return Err(String::new());
    }
    // the words of a protected page never leave it: the card only gets a neutral title and a way back
    let sealed = matches!(target, Target::Doc(DocId::Page(id)) if ws.is_encrypted(id));
    let from = match target {
        Target::Doc(DocId::Page(id)) => ws.pages.get(id).filter(|p| !p.meta.title.is_empty()),
        _ => None,
    }
    .map_or(String::new(), |p| format!("{} [[{}]]", tr(lang, "task_from"), p.meta.title));
    let board = ws.dbs[db].schema.title.clone();
    let board = if board.is_empty() { tr(lang, "untitled").to_string() } else { board };
    // a table, a picture or a file would be lost in the change: only lines of text are offered
    let (found, ticked) = NcApp::blocks_mut(ws, target)
        .and_then(|bs| {
            bs.iter()
                .find(|b| b.id == block && b.kind.has_rich_text())
                .map(|b| (b.text.clone(), matches!(b.kind, BlockKind::Todo { checked: true })))
        })
        .ok_or_else(String::new)?;
    if card_of(&found).is_some() {
        return Err(tr(lang, "task_already").to_string());
    }
    let title = if sealed { tr(lang, "task_protected").to_string() } else { found };
    let rid = add_task(ws, db, &title, &from).map_err(|e| e.to_string())?;
    // a line already ticked gives a completed card
    if ticked {
        if let Some((status, false)) = state_of(ws, db, &rid) {
            let done = status.options.iter().find(|o| o.group == Some(StatusGroup::Complete));
            if let (Some(o), Some(row)) = (done, ws.dbs.get_mut(db).and_then(|d| d.rows.get_mut(&rid))) {
                row.set_value(&status, PropValue::Select(o.name.clone()));
                ws.save_row(db, &rid).map_err(|e| e.to_string())?;
            }
        }
    }
    if let Some(b) = NcApp::blocks_mut(ws, target).and_then(|bs| bs.iter_mut().find(|b| b.id == block)) {
        // the line becomes a box that follows its card
        if !matches!(b.kind, BlockKind::Todo { .. }) {
            b.kind = BlockKind::Todo { checked: false };
        }
        b.text = format!("{} [→ {board}]({CARD_URL}{db}/{rid})", b.text);
    }
    Ok(board)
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
    fn a_box_and_its_card_are_ticked_together() {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::open(dir.path().join("w")).unwrap();
        let db = ws.create_database(None, "T").unwrap();
        let rid = add_task(&mut ws, &db, "Call", "").unwrap();
        let page = ws.create_page(None, "Notes").unwrap();
        let line = format!("Call [→ T]({CARD_URL}{db}/{rid})");
        assert_eq!(card_of(&line), Some((db.as_str(), rid.as_str())));
        let doc = DocId::Page(page);
        let open = vec![Block::new(BlockKind::Todo { checked: false }, &line)];
        *ws.blocks_mut(&doc).unwrap() = vec![Block::new(BlockKind::Todo { checked: true }, &line)];
        push_checks(&mut ws, &doc, &[]).unwrap();
        assert_eq!(state_of(&ws, &db, &rid).map(|s| s.1), Some(false), "a box nobody ticked");
        push_checks(&mut ws, &doc, &open).unwrap();
        assert_eq!(state_of(&ws, &db, &rid).map(|s| s.1), Some(true));
        ws.blocks_mut(&doc).unwrap()[0].kind = BlockKind::Todo { checked: false };
        assert!(pull_checks(&mut ws, &doc), "the card says done");
        assert!(matches!(ws.blocks_mut(&doc).unwrap()[0].kind, BlockKind::Todo { checked: true }));
        assert!(!pull_checks(&mut ws, &doc));
    }

    #[test]
    fn a_protected_line_never_reaches_its_card() {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::open(dir.path().join("w")).unwrap();
        let db = ws.create_database(None, "T").unwrap();
        let page = ws.create_page(None, "Sealed").unwrap();
        let doc = DocId::Page(page.clone());
        let line = Block::new(BlockKind::Paragraph, "the words to keep inside");
        let id = line.id;
        *ws.blocks_mut(&doc).unwrap() = vec![line];
        ws.save(&doc).unwrap();
        ws.encrypt_page(&page, "only-for-this-test").unwrap();
        let target = Target::Doc(doc.clone());
        assert_eq!(tie_line(&mut ws, &target, id, &db, Lang::En), Ok("T".to_string()));
        let row = ws.dbs[&db].live_rows().next().unwrap();
        assert_eq!(row.meta.title, "Protected task");
        assert!(row.blocks.iter().all(|b| !b.text.contains("keep inside")));
        let kept = &ws.blocks_mut(&doc).unwrap()[0];
        assert!(matches!(kept.kind, BlockKind::Todo { checked: false }));
        assert!(kept.text.starts_with("the words to keep inside [→ T](notecraft://card/"));
        assert!(tie_line(&mut ws, &target, id, &db, Lang::En).is_err(), "only one card for a line");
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
