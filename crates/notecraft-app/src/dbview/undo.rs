//! The last thing done to a card can be taken back, from the note at the bottom or with ⌘Z.

use super::*;
use eframe::egui::{Key, Modifiers};
use std::collections::HashSet;
use std::time::{Duration, Instant};

const KEPT: Duration = Duration::from_secs(8);

pub(super) struct Undo {
    db: String,
    before: database::Row,
    /// The rows of the board at that moment: a repeating card adds its next one once completed.
    known: HashSet<String>,
    /// What was done, as a translation key.
    said: &'static str,
    at: Instant,
}

impl DbUi {
    /// Keep a card as it stands, just before it changes.
    pub(super) fn remember(&mut self, ws: &Workspace, db: &str, rid: &str, said: &'static str) {
        if ws.is_locked(&DocId::Row(db.to_string(), rid.to_string())) {
            return;
        }
        let Some(d) = ws.dbs.get(db) else { return };
        let Some(before) = d.rows.get(rid).cloned() else { return };
        let known = d.rows.keys().cloned().collect();
        // ticking a card that is done opens it again
        let status = d.schema.properties.iter().find(|p| p.kind == PropKind::Status);
        let reopened = status.is_some_and(|p| {
            let value = before.value(p).display();
            p.option(&value).is_some_and(|o| o.group == Some(StatusGroup::Complete))
        });
        let said = match said {
            "done_completed" if reopened => "done_reopened",
            other => other,
        };
        self.undo = Some(Undo { db: db.to_string(), before, known, said, at: Instant::now() });
    }

    /// The note saying what was just done, with the way back.
    pub(super) fn undo_ui(
        &mut self,
        ctx: &egui::Context,
        ws: &mut Workspace,
        pal: &Palette,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) {
        let Some(undo) = &self.undo else { return };
        let age = undo.at.elapsed();
        if age > KEPT {
            self.undo = None;
            return;
        }
        ctx.request_repaint_after(KEPT.saturating_sub(age));
        let said = undo.said;
        // while something is being typed, ⌘Z belongs to the field
        let mut back = self.card.is_none()
            && !self.covered
            && ctx.memory(|m| m.focused()).is_none()
            && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z));
        egui::Area::new(Id::unique("task-undo"))
            .order(egui::Order::Tooltip)
            .anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, -24.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).inner_margin(egui::Margin::symmetric(14, 8)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::Label::new(RichText::new(tr(lang, said)).size(13.0).color(pal.text)).extend());
                        ui.add_space(12.0);
                        let text = RichText::new(tr(lang, "undo")).size(13.0).color(pal.accent);
                        back |= ui.add(egui::Button::new(text).frame(false)).clicked();
                    });
                });
            });
        if back {
            if let Some(undo) = self.undo.take() {
                take_back(ws, undo, actions);
            }
        }
    }
}

/// Give the card back its list, dates, fields and place; its title and page are left as they are now.
fn take_back(ws: &mut Workspace, undo: Undo, actions: &mut Vec<DbAction>) {
    let Undo { db, before, known, .. } = undo;
    let rid = before.meta.id.clone();
    let doc = DocId::Row(db.clone(), rid.clone());
    // the next occurrence made by completing a repeating card goes away with the completion
    if !before.meta.repeat.is_empty() {
        let extra: Vec<String> = ws.dbs.get(&db).map_or_else(Vec::new, |d| {
            d.live_rows()
                .filter(|r| !known.contains(&r.meta.id) && r.meta.title == before.meta.title)
                .map(|r| r.meta.id.clone())
                .collect()
        });
        for id in extra {
            if let Err(e) = ws.trash_doc(&DocId::Row(db.clone(), id)) {
                actions.push(DbAction::Error(e.to_string()));
            }
        }
    }
    if ws.dbs.get(&db).and_then(|d| d.rows.get(&rid)).is_some_and(|r| r.meta.trashed.is_some()) {
        if let Err(e) = ws.restore(&doc) {
            actions.push(DbAction::Error(e.to_string()));
        }
    }
    let Some(row) = ws.dbs.get_mut(&db).and_then(|d| d.rows.get_mut(&rid)) else { return };
    row.meta.properties = before.meta.properties;
    row.meta.archived = before.meta.archived;
    row.meta.progress = before.meta.progress;
    row.meta.repeat = before.meta.repeat;
    row.meta.reminder = before.meta.reminder;
    row.touch();
    if let Err(e) = ws.save_row(&db, &rid) {
        actions.push(DbAction::Error(e.to_string()));
    }
}
