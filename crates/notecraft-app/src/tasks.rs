//! A line of a page sent to a board as a task. The line stays and shows where it went.

use crate::app::{NcApp, Target};
use crate::i18n::{tr, Lang};
use notecraft_core::blocks::{Block, BlockKind};
use notecraft_core::database::{PropKind, PropValue, StatusGroup};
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

pub use notecraft_core::cards::{card_of, pull_checks, push_checks, state_of, CARD_URL};
pub use notecraft_core::kanban::{move_card, next_reminder, renew};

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
    use notecraft_core::kanban::{anchor, next_day};

    #[test]
    fn a_completed_repeating_card_is_dated_for_the_next_time() {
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
        assert_eq!(rows.len(), 1, "the same card, never a copy");
        let next = rows[0];
        assert_eq!((next.meta.id.as_str(), next.meta.repeat.as_str()), (id.as_str(), "weekly"));
        assert_eq!(next.value(&status).display(), "Not started");
        let day = |s: &str| s.parse::<jiff::civil::Date>().unwrap();
        // a month end stays a month end across February
        assert_eq!(next_day(day("2027-01-31"), "monthly", 31, day("2027-01-01")), Some(day("2027-02-28")));
        assert_eq!(anchor(day("2027-02-28"), 31), 31);
        assert_eq!(next_day(day("2027-02-28"), "monthly", 31, day("2027-01-01")), Some(day("2027-03-31")));
        assert_eq!(anchor(day("2027-03-15"), 31), 15, "moved by hand");
        assert_eq!(
            next_reminder("2027-01-01 09:00", "daily", 0, day("2027-01-03")),
            Some(("2027-01-04 09:00".into(), 0))
        );
        assert_eq!(
            next_reminder("2027-02-28 09:00", "monthly", 30, day("2027-02-28")),
            Some(("2027-03-30 09:00".into(), 30))
        );
    }

    #[test]
    fn two_computers_renewing_the_same_card_write_one_and_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::open(dir.path().join("w")).unwrap();
        let db = ws.create_database(None, "T").unwrap();
        let id = ws.add_row(&db, None, "Water the plants").unwrap();
        let status = ws.dbs[&db].schema.properties.iter().find(|p| p.kind == PropKind::Status).unwrap().clone();
        let row = ws.dbs.get_mut(&db).unwrap().rows.get_mut(&id).unwrap();
        row.meta.repeat = "weekly".into();
        row.set_value(&status, PropValue::Select("Done".into()));
        ws.save_row(&db, &id).unwrap();
        let copy = dir.path().join("other");
        copy_tree(&dir.path().join("w"), &copy);
        let mut other = Workspace::open(&copy).unwrap();
        let mut files = Vec::new();
        for w in [&mut ws, &mut other] {
            renew(w, &db).unwrap();
            let r = &w.dbs[&db].rows[&id];
            files.push(std::fs::read_to_string(r.path.clone().unwrap()).unwrap());
        }
        assert_eq!(files[0], files[1]);
    }

    fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let target = to.join(e.file_name());
            if e.path().is_dir() {
                copy_tree(&e.path(), &target);
            } else {
                std::fs::copy(e.path(), target).unwrap();
            }
        }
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
