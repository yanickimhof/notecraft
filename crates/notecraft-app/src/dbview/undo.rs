//! The last thing done to a card can be taken back, from the note at the bottom or with ⌘Z.

use super::*;
use eframe::egui::{Key, Modifiers};
use notecraft_core::{Block, BlockKind};
use std::time::{Duration, Instant};

const KEPT: Duration = Duration::from_secs(8);
/// A removed list, view, field or template is rarely noticed at once.
const KEPT_BOARD: Duration = Duration::from_secs(20);

thread_local! {
    static REMOVED: std::cell::RefCell<Option<Undo>> = const { std::cell::RefCell::new(None) };
}

/// Keep a board as it stands, just before something is removed from it. Callable from the menus,
/// which have no hand on the view.
pub(super) fn keep_board(ws: &Workspace, db: &str, said: &'static str) {
    if ws.is_locked(&DocId::Database(db.to_string())) {
        return;
    }
    let Some(d) = ws.dbs.get(db) else { return };
    let what = Kept::Board(Box::new(d.clone()));
    REMOVED.with(|r| *r.borrow_mut() = Some(Undo { db: db.to_string(), what, said, at: Instant::now() }));
}

enum Kept {
    Card(Box<database::Row>),
    /// Several cards changed at once.
    Cards(Vec<database::Row>),
    Board(Box<database::Database>),
}

pub(super) struct Undo {
    db: String,
    what: Kept,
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
        // ticking a card that is done opens it again
        let status = d.schema.properties.iter().find(|p| p.kind == PropKind::Status);
        let reopened = status.is_some_and(|p| database::is_complete(p, &before));
        let said = match said {
            "done_completed" if reopened => "done_reopened",
            other => other,
        };
        self.undo = Some(Undo { db: db.to_string(), what: Kept::Card(Box::new(before)), said, at: Instant::now() });
    }

    /// Keep several cards as they stood before one action on all of them.
    pub(super) fn remember_many(&mut self, db: &str, before: Vec<database::Row>, said: &'static str) {
        self.undo = Some(Undo { db: db.to_string(), what: Kept::Cards(before), said, at: Instant::now() });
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
        if let Some(removed) = REMOVED.with(|r| r.borrow_mut().take()) {
            self.undo = Some(removed);
        }
        let Some(undo) = &self.undo else { return };
        let age = undo.at.elapsed();
        let kept = match undo.what {
            Kept::Card(_) => KEPT,
            Kept::Cards(_) => KEPT_BOARD,
            Kept::Board(_) => KEPT_BOARD,
        };
        if age > kept {
            self.undo = None;
            return;
        }
        ctx.request_repaint_after(kept.saturating_sub(age));
        // a repeating card is dated for the next time as soon as it is completed, and says so
        if matches!(&undo.what, Kept::Card(before) if !before.meta.repeat.is_empty())
            && let Err(e) = crate::tasks::renew(ws, &undo.db)
        {
            actions.push(DbAction::Error(e.to_string()));
        }
        if matches!(&undo.what, Kept::Cards(all) if all.iter().any(|r| !r.meta.repeat.is_empty()))
            && let Err(e) = crate::tasks::renew(ws, &undo.db)
        {
            actions.push(DbAction::Error(e.to_string()));
        }
        let mut said = tr(lang, undo.said).to_string();
        if let Kept::Cards(all) = &undo.what {
            said = format!("{said} · {}", all.len());
        }
        if let Some(day) = next_time(ws, undo) {
            let today = jiff::ZonedDateTime::now().date();
            said = format!("{said} · {} {}", tr(lang, "done_next"), super::card::day_text(day, today, lang));
        }
        // while something is being typed, ⌘Z belongs to the field
        let mut back = self.card.is_none()
            && !self.covered
            && ctx.memory(|m| m.focused()).is_none()
            && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z));
        egui::Area::new(Id::unique("task-undo"))
            .order(egui::Order::Tooltip)
            .anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, if self.selected.1.is_empty() { -24.0 } else { -76.0 }))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).inner_margin(egui::Margin::symmetric(14, 8)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::Label::new(RichText::new(said).size(13.0).color(pal.text)).extend());
                        ui.add_space(12.0);
                        let text = RichText::new(tr(lang, "undo")).size(13.0).color(pal.accent);
                        back |= ui.add(egui::Button::new(text).frame(false)).clicked();
                    });
                });
            });
        if back && let Some(undo) = self.undo.take() {
            take_back(ws, undo, actions);
        }
    }
}

/// The day a repeating card was dated for when it was just completed.
fn next_time(ws: &Workspace, undo: &Undo) -> Option<jiff::civil::Date> {
    let Kept::Card(before) = &undo.what else { return None };
    if undo.said != "done_completed" || before.meta.repeat.is_empty() {
        return None;
    }
    let d = ws.dbs.get(&undo.db)?;
    let p = notecraft_core::kanban::due_prop(&d.schema)?;
    let day = |r: &database::Row| r.value(p).display().get(..10).and_then(|s| s.parse::<jiff::civil::Date>().ok());
    let now = day(d.rows.get(&before.meta.id)?)?;
    (day(before) != Some(now)).then_some(now)
}

/// Give the card back its list, dates, fields and place; its title and page are left as they are now.
fn take_back(ws: &mut Workspace, undo: Undo, actions: &mut Vec<DbAction>) {
    let Undo { db, what, .. } = undo;
    match what {
        Kept::Card(before) => restore_card(ws, &db, *before, actions),
        Kept::Cards(all) => all.into_iter().for_each(|before| restore_card(ws, &db, before, actions)),
        Kept::Board(before) => restore_board(ws, &db, *before, actions),
    }
}

fn restore_card(ws: &mut Workspace, db: &str, before: database::Row, actions: &mut Vec<DbAction>) {
    let db = db.to_string();
    let rid = before.meta.id.clone();
    let doc = DocId::Row(db.clone(), rid.clone());
    if ws.dbs.get(&db).and_then(|d| d.rows.get(&rid)).is_some_and(|r| r.meta.trashed.is_some())
        && let Err(e) = ws.restore(&doc)
    {
        actions.push(DbAction::Error(e.to_string()));
    }
    let ticks = ws.dbs.get(&db).is_some_and(|d| d.schema.rules.tick_steps);
    let Some(row) = ws.dbs.get_mut(&db).and_then(|d| d.rows.get_mut(&rid)) else { return };
    row.meta.properties = before.meta.properties;
    row.meta.archived = before.meta.archived;
    row.meta.progress = before.meta.progress;
    row.meta.completed = before.meta.completed;
    // completing a repeating card empties its boxes, and a rule may tick them: they come back as they were
    if !before.meta.repeat.is_empty() || ticks {
        let ticked = |b: &Block| match b.kind {
            BlockKind::Todo { checked } => Some(checked),
            _ => None,
        };
        let was: Vec<bool> = before.blocks.iter().filter_map(ticked).collect();
        let boxes = row.blocks.iter_mut().filter(|b| ticked(b).is_some());
        for (b, checked) in boxes.zip(was) {
            b.kind = BlockKind::Todo { checked };
        }
    }
    row.meta.repeat = before.meta.repeat;
    row.meta.repeat_day = before.meta.repeat_day;
    row.meta.remind_day = before.meta.remind_day;
    row.meta.reminder = before.meta.reminder;
    row.touch();
    if let Err(e) = ws.save_row(&db, &rid) {
        actions.push(DbAction::Error(e.to_string()));
    }
}

/// Put back the lists, views, fields and templates of a board, and what its cards held in them.
fn restore_board(ws: &mut Workspace, db: &str, before: database::Database, actions: &mut Vec<DbAction>) {
    let Some(d) = ws.dbs.get_mut(db) else { return };
    d.schema = before.schema;
    let mut cards = Vec::new();
    for (id, was) in before.rows {
        if let Some(row) = d.rows.get_mut(&id)
            && row.meta.properties != was.meta.properties
        {
            row.meta.properties = was.meta.properties;
            row.touch();
            cards.push(id);
        }
    }
    let mut templates = Vec::new();
    for (id, mut was) in before.templates {
        if !d.templates.contains_key(&id) {
            was.path = None;
            d.templates.insert(id.clone(), was);
            templates.push(id);
        }
    }
    let saved = ws.save_schema(db);
    let saved = templates.iter().fold(saved, |r, t| r.and(ws.save_template(db, t)));
    let saved = cards.iter().fold(saved, |r, c| r.and(ws.save_row(db, c)));
    if let Err(e) = saved {
        actions.push(DbAction::Error(e.to_string()));
    }
}
