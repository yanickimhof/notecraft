//! Several cards of a board picked together (⌘ click, ⇧ click, X) and acted on at once.

use super::board::CardPick;
use super::*;
use eframe::egui::{Key, Modifiers};

impl DbUi {
    pub(super) fn is_selecting(&self, db: &str) -> bool {
        self.selected.0 == db && !self.selected.1.is_empty()
    }

    pub(super) fn is_selected(&self, db: &str, rid: &str) -> bool {
        self.selected.0 == db && self.selected.1.contains(rid)
    }

    fn of_board(&mut self, db: &str) -> &mut std::collections::BTreeSet<String> {
        if self.selected.0 != db {
            self.selected = (db.to_string(), Default::default());
        }
        &mut self.selected.1
    }

    pub(super) fn toggle_selected(&mut self, db: &str, rid: &str) {
        let set = self.of_board(db);
        if !set.remove(rid) {
            set.insert(rid.to_string());
        }
    }

    /// ⇧ click: every card of the column from the nearest picked one to this one.
    pub(super) fn select_through(&mut self, db: &str, column: &[String], rid: &str) {
        let Some(to) = column.iter().position(|r| r == rid) else { return };
        let set = self.of_board(db);
        let from = column.iter().enumerate().filter(|(_, r)| set.contains(*r)).map(|(i, _)| i);
        let from = from.min_by_key(|i| i.abs_diff(to)).unwrap_or(to);
        set.extend(column[from.min(to)..=from.max(to)].iter().cloned());
    }

    /// A card that left the board (filtered, archived, trashed) is no longer picked.
    pub(super) fn keep_selected(&mut self, db: &str, columns: &[database::Group]) {
        // a page may show several boards: each one minds its own cards only
        if self.selected.0 != db {
            return;
        }
        self.selected.1.retain(|rid| columns.iter().any(|g| g.rows.contains(rid)));
    }

    /// The picked cards that may be changed.
    fn open_selected(&self, ws: &Workspace, db: &str) -> Vec<String> {
        if ws.is_locked(&DocId::Database(db.to_string())) {
            return Vec::new();
        }
        let free = |rid: &&String| !ws.is_locked(&DocId::Row(db.to_string(), (*rid).clone()));
        self.selected.1.iter().filter(free).cloned().collect()
    }

    /// The same choice for every picked card, taken back in one step.
    pub(super) fn pick_selected(
        &mut self,
        ws: &mut Workspace,
        db: &str,
        pick: CardPick,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) {
        let mut ids = self.open_selected(ws, db);
        let Some(d) = ws.dbs.get(db) else { return };
        let before: Vec<database::Row> = ids.iter().filter_map(|rid| d.rows.get(rid).cloned()).collect();
        if pick == CardPick::Done {
            // complete what is open; only when all are done does it open them again
            let status = d.schema.properties.iter().find(|p| p.kind == PropKind::Status);
            let done = |rid: &String| status.zip(d.rows.get(rid)).is_some_and(|(p, r)| database::is_complete(p, r));
            if !ids.iter().all(done) {
                ids.retain(|rid| !done(rid));
            }
        }
        for rid in &ids {
            self.card_pick(ws, db, rid, pick, lang, actions);
        }
        if pick != CardPick::Duplicate && !before.is_empty() {
            self.remember_many(db, before, "done_bulk");
        }
        if matches!(pick, CardPick::Archive | CardPick::Trash | CardPick::Duplicate) {
            self.selected.1.clear();
        }
    }

    fn move_selected(
        &mut self,
        ws: &mut Workspace,
        db: &str,
        gprop: &Property,
        key: Option<String>,
        actions: &mut Vec<DbAction>,
    ) {
        let ids = self.open_selected(ws, db);
        let Some(d) = ws.dbs.get(db) else { return };
        let before: Vec<database::Row> = ids.iter().filter_map(|rid| d.rows.get(rid).cloned()).collect();
        for rid in &ids {
            set_row_value(ws, db, rid, gprop, group_value(gprop, key.clone()), actions);
        }
        if !before.is_empty() {
            self.remember_many(db, before, "done_bulk");
        }
    }

    /// The board keys while cards are picked. Returns true when a key was used.
    pub(super) fn selection_keys(
        &mut self,
        ui: &mut Ui,
        ws: &mut Workspace,
        db: &str,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) -> bool {
        let pressed = |ui: &mut Ui, k: Key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        if pressed(ui, Key::Escape) {
            self.selected.1.clear();
            return true;
        }
        let wanted = [
            (Key::Space, CardPick::Done),
            (Key::T, CardPick::Due(0)),
            (Key::M, CardPick::Due(1)),
            (Key::Num1, CardPick::Priority(Some(0))),
            (Key::Num2, CardPick::Priority(Some(1))),
            (Key::Num3, CardPick::Priority(Some(2))),
            (Key::Num0, CardPick::Priority(None)),
        ];
        for (key, pick) in wanted {
            if pressed(ui, key) {
                self.pick_selected(ws, db, pick, lang, actions);
                return true;
            }
        }
        false
    }

    /// What can be done with the picked cards, at the bottom of the board.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn selection_bar(
        &mut self,
        ctx: &egui::Context,
        ws: &mut Workspace,
        db: &str,
        gprop: &Property,
        pal: &Palette,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) {
        if !self.is_selecting(db) || self.card.is_some() || self.covered {
            return;
        }
        let mut pick = None;
        let mut moved = None;
        let mut clear = false;
        egui::Area::new(Id::unique("board-selection"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, -24.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).inner_margin(egui::Margin::symmetric(14, 8)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let word = |key: &str| RichText::new(tr(lang, key)).size(13.0);
                        let count = format!("{} {}", self.selected.1.len(), tr(lang, "sel_count"));
                        ui.add(egui::Label::new(RichText::new(count).size(13.0).color(pal.text_secondary)).extend());
                        ui.add_space(8.0);
                        if ui.button(word("card_complete")).clicked() {
                            pick = Some(CardPick::Done);
                        }
                        if gprop.kind.has_options() {
                            ui.menu_button(word("sel_move"), |ui| {
                                for o in &gprop.options {
                                    if ui.button(&o.name).clicked() {
                                        moved = Some(o.name.clone());
                                        ui.close();
                                    }
                                }
                            });
                        }
                        ui.menu_button(word("card_priority"), |ui| {
                            for level in 0..3u8 {
                                if ui.button(super::quick::level_name(level, lang)).clicked() {
                                    pick = Some(CardPick::Priority(Some(level)));
                                    ui.close();
                                }
                            }
                            if ui.button(tr(lang, "keys_no_priority")).clicked() {
                                pick = Some(CardPick::Priority(None));
                                ui.close();
                            }
                        });
                        for (key, what) in [
                            ("card_today", CardPick::Due(0)),
                            ("card_tomorrow", CardPick::Due(1)),
                            ("card_archive", CardPick::Archive),
                        ] {
                            if ui.button(word(key)).clicked() {
                                pick = Some(what);
                            }
                        }
                        if ui.button(word("card_trash").color(pal.danger)).clicked() {
                            pick = Some(CardPick::Trash);
                        }
                        ui.separator();
                        clear = ui.button(word("sel_clear")).clicked();
                    });
                });
            });
        if let Some(pick) = pick {
            self.pick_selected(ws, db, pick, lang, actions);
        }
        if let Some(key) = moved {
            self.move_selected(ws, db, gprop, Some(key), actions);
        }
        if clear {
            self.selected.1.clear();
        }
    }
}
