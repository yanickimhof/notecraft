//! A line of a page sent to a board as a task. The line stays and shows where it went.

use crate::app::{NcApp, Target};
use crate::i18n::tr;
use notecraft_core::blocks::{Block, BlockKind};
use notecraft_core::database::{PropKind, PropValue};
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
