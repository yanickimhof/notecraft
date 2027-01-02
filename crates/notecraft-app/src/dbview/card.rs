//! The card opened over its board: title, list, fields, description and checklist.

use super::links::{blocks_of, depends_on, depends_prop, set_dependency, waits_for};
use super::*;
use crate::icons::Icon;
use eframe::egui::StrokeKind;
use notecraft_core::blocks::{Block, BlockKind};
use notecraft_core::card_time::{DAY_MINUTES, HALF_DAY_MINUTES, Repeat, Unit, format_duration, parse_duration};

/// The card currently open, with the texts being typed.
pub(super) struct OpenCard {
    pub(super) db: String,
    row: String,
    title: String,
    /// `None` when the page holds more than plain text, which only the page editor can change.
    description: Option<String>,
    /// The title and the description as the card had them when read: only what was typed is written.
    read: (String, Option<String>),
    new_item: String,
    /// The month shown by the date menu, as the first day of it.
    month: Option<jiff::civil::Date>,
}

/// The plain paragraphs of a card, if editing them here cannot lose or move anything.
fn description_of(blocks: &[Block]) -> Option<String> {
    let first_task = blocks.iter().position(|b| matches!(b.kind, BlockKind::Todo { .. })).unwrap_or(blocks.len());
    let (text, rest) = blocks.split_at(first_task);
    let plain = |b: &Block| b.kind == BlockKind::Paragraph && b.depth == 0 && b.color.is_empty();
    let tasks_only = rest.iter().all(|b| matches!(b.kind, BlockKind::Todo { .. }));
    (tasks_only && text.iter().all(plain)).then(|| text.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n"))
}

/// Replace the leading paragraphs with `text`, keeping the checklist.
fn set_description(blocks: &mut Vec<Block>, text: &str) {
    blocks.retain(|b| matches!(b.kind, BlockKind::Todo { .. }));
    if !text.trim().is_empty() {
        let lines = text.trim_end().split('\n').map(|l| Block::new(BlockKind::Paragraph, l));
        blocks.splice(0..0, lines);
    }
}

fn save(ws: &mut Workspace, db: &str, rid: &str, actions: &mut Vec<DbAction>, f: impl FnOnce(&mut database::Row)) {
    if let Some(row) = ws.dbs.get_mut(db).and_then(|d| d.rows.get_mut(rid)) {
        f(row);
        row.touch();
    }
    if let Err(e) = ws.save_row(db, rid) {
        actions.push(DbAction::Error(e.to_string()));
    }
}

impl DbUi {
    pub(super) fn open_card(&mut self, ws: &Workspace, db: &str, rid: &str) {
        let Some(row) = ws.dbs.get(db).and_then(|d| d.rows.get(rid)) else { return };
        self.card = Some(OpenCard {
            db: db.to_string(),
            row: rid.to_string(),
            title: row.meta.title.clone(),
            description: description_of(&row.blocks),
            read: (row.meta.title.clone(), description_of(&row.blocks)),
            new_item: String::new(),
            month: None,
        });
    }

    /// Something is being typed or chosen over a board: the keys of the page below stay out of it.
    pub fn editing(&self) -> bool {
        self.card.is_some() || self.composer.is_some() || self.week_composer.is_some()
    }

    /// Keep what was typed in the open card, which stays open.
    pub fn keep_open_card(&mut self, ws: &mut Workspace) {
        if let Some(card) = &mut self.card {
            Self::keep_card_texts(ws, card, &mut Vec::new());
        }
    }

    /// The page is left: keep the open card, and close it with whatever was being typed on a board.
    pub fn leave(&mut self, ws: &mut Workspace) {
        self.keep_open_card(ws);
        self.card = None;
        self.composer = None;
        self.week_composer = None;
        self.renaming = None;
        self.new_list = None;
        self.keys_shown = false;
        self.cursor = None;
    }

    /// Write what was typed in the title and the description, when it differs from the card.
    fn keep_card_texts(ws: &mut Workspace, card: &mut OpenCard, actions: &mut Vec<DbAction>) {
        if ws.is_locked(&DocId::Row(card.db.clone(), card.row.clone())) {
            return;
        }
        let Some(row) = ws.dbs.get(&card.db).and_then(|d| d.rows.get(&card.row)) else { return };
        let title = card.title.trim();
        let new_title = !title.is_empty() && card.title != card.read.0 && title != row.meta.title;
        let new_text = card
            .description
            .as_ref()
            .filter(|_| card.description != card.read.1)
            .filter(|d| description_of(&row.blocks).is_some_and(|old| old.trim_end() != d.trim_end()));
        if !new_title && new_text.is_none() {
            return;
        }
        let (title, text) = (title.to_string(), new_text.cloned());
        card.read = (card.title.clone(), card.description.clone());
        save(ws, &card.db, &card.row, actions, |row| {
            if new_title {
                row.meta.title = title;
            }
            if let Some(text) = text {
                set_description(&mut row.blocks, &text);
            }
        });
    }

    pub(super) fn card_dialog(
        &mut self,
        ctx: &egui::Context,
        ws: &mut Workspace,
        db: &str,
        gprop: &Property,
        pal: &Palette,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) {
        if self.card.as_ref().is_none_or(|c| c.db != db) {
            return;
        }
        let Some(mut card) = self.card.take() else { return };
        let Some(row) = ws.dbs.get(db).and_then(|d| d.rows.get(&card.row)) else { return };
        // changed elsewhere while nothing was typed here: show it
        if card.title == card.read.0 && card.description == card.read.1 {
            let now = (row.meta.title.clone(), description_of(&row.blocks));
            if now.0 != card.read.0 || now.1.as_deref().map(str::trim_end) != card.read.1.as_deref().map(str::trim_end)
            {
                card.title = now.0.clone();
                card.description = now.1.clone();
                card.read = now;
            }
        }
        let rid = card.row.clone();
        let locked = ws.is_locked(&DocId::Row(db.to_string(), rid.clone()));
        let screen = ctx.content_rect();
        let width = (screen.width() - 64.0).clamp(420.0, 640.0);
        let mut close = false;
        let mut go_to = None;
        // Escape closes the menu of a chip first, the card only after
        let menu_open = ["card-labels", "card_due", "card_start", "card-bell", "card-repeat", "card-duration"]
            .iter()
            .any(|key| ctx.data(|d| d.get_temp::<bool>(Id::unique((*key, rid.as_str())))).unwrap_or(false));
        let modal = egui::Modal::new(Id::unique("card-dialog")).show(ctx, |ui| {
            ui.set_width(width);
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!locked, |ui| {
                    if complete_circle(ui, ws, db, &rid, gprop, pal, lang) {
                        self.remember(ws, db, &rid, "done_completed");
                        super::keys::toggle_done(ws, db, &rid, actions);
                    }
                });
                let title = egui::TextEdit::singleline(&mut card.title)
                    .font(FontId::proportional(20.0))
                    .frame(egui::Frame::NONE)
                    .hint_text(RichText::new(tr(lang, "untitled")).color(pal.text_faint))
                    .desired_width(ui.available_width() - 36.0);
                if ui.add_enabled(!locked, title).lost_focus() {
                    Self::keep_card_texts(ws, &mut card, actions);
                }
                if crate::widgets::icon_button(ui, "×", tr(lang, "close")).clicked() {
                    close = true;
                }
            });
            ui.add_space(8.0);
            ui.add_enabled_ui(!locked, |ui| self.chips_ui(ui, ws, &mut card, gprop, pal, lang, actions));
            ui.add_space(12.0);
            ui.add_enabled_ui(!locked, |ui| progress_ui(ui, ws, db, &rid, gprop, pal, lang, actions));
            ui.add_space(12.0);
            let max = (screen.height() - 300.0).max(200.0);
            egui::ScrollArea::vertical().max_height(max).show(ui, |ui| {
                ui.add_enabled_ui(!locked, |ui| {
                    self.description_ui(ui, ws, &mut card, pal, lang, actions);
                    ui.add_space(10.0);
                    self.checklist_ui(ui, ws, &mut card, pal, lang, actions);
                    self.files_ui(ui, ws, db, &rid, width - 16.0, pal, lang, actions);
                    if let Some(other) = links_ui(ui, ws, db, &rid, pal, lang, actions) {
                        go_to = Some(other);
                    }
                    self.other_fields_ui(ui, ws, db, &rid, gprop, pal, lang, actions);
                });
            });
            ui.add_space(8.0);
            ui.separator();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let word = |ui: &mut Ui, key: &str| {
                    let text = RichText::new(tr(lang, key)).size(13.0).color(pal.text_secondary);
                    ui.add(egui::Button::new(text).frame_when_inactive(false))
                };
                if word(ui, "card_open_page").clicked() {
                    actions.push(DbAction::Open(DocId::Row(db.to_string(), rid.clone())));
                    close = true;
                }
                if ui.add_enabled_ui(!locked, |ui| word(ui, "add_files")).inner.clicked() {
                    attach(ws, db, &rid, lang, actions);
                }
                let more = ui.add_enabled_ui(!locked, |ui| word(ui, "card_more")).inner;
                egui::Popup::menu(&more).show(|ui| {
                    if ui.button(tr(lang, "card_duplicate")).clicked() {
                        Self::keep_card_texts(ws, &mut card, actions);
                        if let Err(e) = ws.duplicate_row(db, &rid) {
                            actions.push(DbAction::Error(e.to_string()));
                        }
                        close = true;
                    }
                    if ui.button(tr(lang, "card_save_template")).clicked() {
                        Self::keep_card_texts(ws, &mut card, actions);
                        match save_as_template(ws, db, &rid) {
                            Ok(name) => {
                                actions.push(DbAction::Note(format!("{} {name}", tr(lang, "template_saved"))));
                            }
                            Err(e) => actions.push(DbAction::Error(e.to_string())),
                        }
                        ui.close();
                    }
                    let archived = ws.dbs[db].rows[&rid].meta.archived;
                    if ui.button(tr(lang, if archived { "card_restore" } else { "card_archive" })).clicked() {
                        self.remember(ws, db, &rid, if archived { "done_restored" } else { "done_archived" });
                        set_archived(ws, db, &rid, !archived, actions);
                        close = true;
                    }
                    let others: Vec<(String, String)> =
                        crate::tasks::boards(ws).into_iter().filter(|(id, _)| id != db).collect();
                    if !others.is_empty() {
                        ui.separator();
                        ui.label(small(tr(lang, "card_move"), pal));
                        for (id, title) in &others {
                            if ui.button(title).clicked() {
                                Self::keep_card_texts(ws, &mut card, actions);
                                if let Err(e) = crate::tasks::move_card(ws, db, &rid, id) {
                                    actions.push(DbAction::Error(e.to_string()));
                                }
                                close = true;
                            }
                        }
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled_ui(!locked, |ui| {
                            icon_tool(ui, pal, Icon::Trash, tr(lang, "card_trash"), pal.danger)
                        })
                        .inner
                        .clicked()
                    {
                        self.remember(ws, db, &rid, "done_trashed");
                        if let Err(e) = ws.trash_doc(&DocId::Row(db.to_string(), rid.clone())) {
                            actions.push(DbAction::Error(e.to_string()));
                        }
                        close = true;
                    }
                });
            });
        });
        if close || (modal.should_close() && !menu_open) {
            if ws.dbs[db].rows.get(&rid).is_some_and(|r| r.meta.trashed.is_none()) {
                Self::keep_card_texts(ws, &mut card, actions);
            }
        } else if let Some(other) = go_to {
            Self::keep_card_texts(ws, &mut card, actions);
            self.open_card(ws, db, &other);
        } else {
            self.card = Some(card);
        }
    }

    fn description_ui(
        &mut self,
        ui: &mut Ui,
        ws: &mut Workspace,
        card: &mut OpenCard,
        pal: &Palette,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) {
        match &mut card.description {
            Some(text) => {
                let r = ui.add(
                    egui::TextEdit::multiline(text)
                        .hint_text(RichText::new(tr(lang, "card_add_description")).color(pal.text_faint))
                        .frame(egui::Frame::NONE)
                        .desired_rows(1)
                        .desired_width(f32::INFINITY),
                );
                if r.lost_focus() {
                    Self::keep_card_texts(ws, card, actions);
                }
            }
            None => {
                ui.label(small(tr(lang, "card_rich_page"), pal));
            }
        }
    }

    fn files_ui(
        &mut self,
        ui: &mut Ui,
        ws: &mut Workspace,
        db: &str,
        rid: &str,
        width: f32,
        pal: &Palette,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) {
        let Some(p) = ws.dbs[db].schema.properties.iter().find(|p| p.kind == PropKind::Files).cloned() else {
            return;
        };
        let has = ws.dbs[db].rows.get(rid).is_some_and(|r| matches!(r.value(&p), PropValue::Multi(v) if !v.is_empty()));
        if has {
            ui.add_space(10.0);
            cell_editor(ui, ws, db, rid, &p, width, pal, lang, actions, &mut self.new_option);
        }
    }

    /// Everything about a card as one line of chips: each shows its value and opens its choices.
    fn chips_ui(
        &mut self,
        ui: &mut Ui,
        ws: &mut Workspace,
        card: &mut OpenCard,
        gprop: &Property,
        pal: &Palette,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) {
        let (db, rid) = (card.db.clone(), card.row.clone());
        let (db, rid) = (db.as_str(), rid.as_str());
        let schema = ws.dbs[db].schema.clone();
        let labels = labels_prop(&schema, &gprop.id);
        let start = schema.properties.iter().find(|p| p.kind == PropKind::Date && is_start(p));
        let due = due_prop(&schema);
        let today = jiff::ZonedDateTime::now().date();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);

            let list = values_of(ws, db, rid, gprop).first().cloned().unwrap_or_default();
            let shown = if list.is_empty() { tr(lang, "card_list") } else { &list };
            let r = chip(ui, pal, Icon::Columns, shown, None, pal.text, tr(lang, "card_list"));
            egui::Popup::menu(&r).show(|ui| option_pills(ui, ws, db, rid, gprop, pal, lang, actions));

            let chosen = labels.map(|p| values_of(ws, db, rid, p)).unwrap_or_default();
            let dot =
                labels.and_then(|p| chosen.first().and_then(|n| p.option(n))).map(|o| pal.option_tokens(&o.color).2);
            let r = chip(ui, pal, Icon::Tag, &chosen.join(", "), dot, pal.text, tr(lang, "card_labels"));
            crate::widgets::sticky_popup(&r, Id::unique(("card-labels", rid)), 260.0, |ui| {
                self.labels_menu(ui, ws, db, rid, labels, pal, lang, actions);
            });

            let level = super::quick::level_of(&schema, &ws.dbs[db].rows[rid]);
            let (shown, color) = level
                .map_or(("", pal.text), |l| (super::quick::level_name(l, lang), super::quick::level_color(l, pal)));
            let r = chip(ui, pal, Icon::Flag, shown, None, color, tr(lang, "card_priority"));
            egui::Popup::menu(&r).show(|ui| {
                for choice in [Some(0), Some(1), Some(2), None] {
                    let name = choice.map_or(tr(lang, "priority_none"), |l| super::quick::level_name(l, lang));
                    if ui.selectable_label(level == choice, name).clicked() {
                        super::quick::set_priority(ws, db, rid, choice, lang, actions);
                        ui.close();
                    }
                }
            });

            for (key, prop, names, icon) in
                [("card_due", due, DUE, Icon::Calendar), ("card_start", start, START, Icon::Clock)]
            {
                let day = date_of(ws, db, rid, prop);
                // the start date is rare: it lives in the due menu until it is set
                if key == "card_start" && day.is_none() {
                    continue;
                }
                let (mut text, color) = day.map_or((String::new(), pal.text), |d| day_label(d, today, pal, lang));
                if let Some(t) = raw_date(ws, db, rid, prop).as_deref().and_then(time_in) {
                    text = format!("{text} {t}");
                }
                let r = chip(ui, pal, icon, &text, None, color, tr(lang, key));
                crate::widgets::sticky_popup(&r, Id::unique((key, rid)), 230.0, |ui| {
                    date_menu(ui, ws, db, rid, prop, names, &mut card.month, pal, lang, actions);
                    if let Some(p) = prop.filter(|_| key == "card_due") {
                        time_ui(ui, ws, db, rid, p, pal, lang, actions);
                    }
                    if key == "card_due" && date_of(ws, db, rid, start).is_none() {
                        ui.separator();
                        ui.label(small(tr(lang, "card_start"), pal));
                        date_ui(ui, ws, db, rid, start, START, pal, lang, actions);
                    }
                });
            }

            let reminder = ws.dbs[db].rows[rid].meta.reminder.clone();
            let r = chip(ui, pal, Icon::Bell, &reminder, None, pal.text, tr(lang, "card_reminder"));
            crate::widgets::sticky_popup(&r, Id::unique(("card-bell", rid)), 220.0, |ui| {
                self.reminder_ui(ui, ws, db, rid, due, pal, lang, actions);
            });

            let repeat = ws.dbs[db].rows[rid].meta.repeat.clone();
            let shown = repeat_label(lang, &repeat);
            let r = chip(ui, pal, Icon::Repeat, &shown, None, pal.text, tr(lang, "card_repeat"));
            crate::widgets::sticky_popup(&r, Id::unique(("card-repeat", rid)), 220.0, |ui| {
                repeat_ui(ui, ws, db, rid, pal, lang, actions);
            });

            let minutes = ws.dbs[db].rows[rid].meta.duration;
            let shown = if minutes == 0 { String::new() } else { format_duration(minutes) };
            let r = chip(ui, pal, Icon::Clock, &shown, None, pal.text, tr(lang, "card_duration"));
            crate::widgets::sticky_popup(&r, Id::unique(("card-duration", rid)), 180.0, |ui| {
                duration_ui(ui, ws, db, rid, pal, lang, actions);
            });

            let r = chip(ui, pal, Icon::Link, "", None, pal.text, tr(lang, "card_link"));
            egui::Popup::menu(&r).show(|ui| link_menu(ui, ws, db, rid, lang, actions));
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn labels_menu(
        &mut self,
        ui: &mut Ui,
        ws: &mut Workspace,
        db: &str,
        rid: &str,
        labels: Option<&Property>,
        pal: &Palette,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) {
        ui.set_max_width(280.0);
        if let Some(p) = labels {
            option_pills(ui, ws, db, rid, p, pal, lang, actions);
        }
        let r = ui.add(
            egui::TextEdit::singleline(&mut self.new_option)
                .hint_text(RichText::new(tr(lang, "card_new_label")).color(pal.text_faint))
                .desired_width(f32::INFINITY),
        );
        let name = self.new_option.trim().to_string();
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !name.is_empty() {
            let prop = labels.cloned().or_else(|| new_field(ws, db, PropKind::MultiSelect, LABELS, lang, actions));
            if let Some(p) = prop {
                add_label(ws, db, rid, &p.id, &name, actions);
            }
            self.new_option.clear();
            r.request_focus();
        }
        if let Some(p) = labels {
            let toggle = tr(lang, if self.edit_labels { "labels_done" } else { "labels_manage" });
            if ui.link(RichText::new(toggle).size(13.0)).clicked() {
                self.edit_labels = !self.edit_labels;
            }
            if self.edit_labels {
                manage_labels(ui, ws, db, p, pal, lang, actions);
            }
        }
    }

    /// Fields the board added on top of the usual ones, as quiet rows under the card.
    #[allow(clippy::too_many_arguments)]
    fn other_fields_ui(
        &mut self,
        ui: &mut Ui,
        ws: &mut Workspace,
        db: &str,
        rid: &str,
        gprop: &Property,
        pal: &Palette,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) {
        let schema = ws.dbs[db].schema.clone();
        let labels = labels_prop(&schema, &gprop.id);
        let start = schema.properties.iter().find(|p| p.kind == PropKind::Date && is_start(p));
        let shown = [labels, due_prop(&schema), start, super::quick::priority_prop(&schema)];
        let depends = depends_prop(&schema, db).map(|p| p.id.clone());
        for p in schema.properties.iter().filter(|p| {
            !matches!(p.kind, PropKind::Title | PropKind::Files)
                && p.id != gprop.id
                && depends.as_ref() != Some(&p.id)
                && !shown.iter().any(|s| s.is_some_and(|s| s.id == p.id))
        }) {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(110.0, 20.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_width(110.0);
                        ui.add(egui::Label::new(small(&p.name, pal)).truncate());
                    },
                );
                cell_editor(ui, ws, db, rid, p, 300.0, pal, lang, actions, &mut self.new_option);
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn reminder_ui(
        &mut self,
        ui: &mut Ui,
        ws: &mut Workspace,
        db: &str,
        rid: &str,
        due: Option<&Property>,
        pal: &Palette,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) {
        use notecraft_core::reminder::{Preset, preset};
        let Some(row) = ws.dbs.get(db).and_then(|d| d.rows.get(rid)) else { return };
        let current = row.meta.reminder.clone();
        let due_day = due.and_then(|p| row.value(p).display().get(..10).map(str::to_string)).filter(|d| !d.is_empty());
        let now = jiff::ZonedDateTime::now();
        let mut picked = None;
        if !current.is_empty() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&current).color(pal.text));
                if ui.link(tr(lang, "reminder_clear")).clicked() {
                    picked = Some(String::new());
                }
            });
        }
        // one line until asked for more
        let id = Id::unique(("reminder-text", rid));
        let open_id = Id::unique(("reminder-exact", rid));
        let mut exact: bool = ui.data_mut(|d| d.get_temp(open_id)).unwrap_or(false);
        for (key, p) in [
            ("in_one_hour", Preset::InOneHour),
            ("tomorrow_9", Preset::Tomorrow),
            ("next_monday_9", Preset::NextMonday),
        ] {
            if ui.button(tr(lang, key)).clicked() {
                picked = Some(preset(p, &now));
            }
        }
        if let Some(day) = &due_day
            && ui.button(tr(lang, "reminder_on_due")).clicked()
        {
            picked = Some(format!("{day} 09:00"));
        }
        if ui.button(tr(lang, "reminder_exact")).clicked() {
            exact = true;
        }
        if exact {
            let mut text: String = ui.data_mut(|d| d.get_temp(id)).unwrap_or_default();
            let r = ui.add(
                egui::TextEdit::singleline(&mut text)
                    .hint_text(RichText::new(tr(lang, "reminder_format")).color(pal.text_faint))
                    .desired_width(f32::INFINITY),
            );
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !text.trim().is_empty() {
                picked = Some(text.trim().to_string());
                text.clear();
                exact = false;
            }
            ui.data_mut(|d| d.insert_temp(id, text));
        }
        ui.data_mut(|d| d.insert_temp(open_id, exact));
        if let Some(when) = picked
            && let Err(e) = ws.set_row_reminder(db, rid, &when)
        {
            actions.push(DbAction::Error(e.to_string()));
        }
    }

    fn checklist_ui(
        &mut self,
        ui: &mut Ui,
        ws: &mut Workspace,
        card: &mut OpenCard,
        pal: &Palette,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) {
        let items: Vec<(usize, bool, String)> = ws.dbs[&card.db].rows[&card.row]
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(i, b)| match b.kind {
                BlockKind::Todo { checked } => Some((i, checked, b.text.clone())),
                _ => None,
            })
            .collect();
        let (mut toggle, mut remove) = (None, None);
        for (i, checked, text) in &items {
            ui.horizontal(|ui| {
                let (rect, mark) = ui.allocate_exact_size(egui::Vec2::splat(20.0), Sense::click());
                paint_round_mark(ui, rect.center(), 8.0, *checked, mark.hovered(), pal);
                let on = *checked;
                mark.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, text));
                let color = if *checked { pal.text_faint } else { pal.text };
                let mut shown = RichText::new(text).color(color);
                if *checked {
                    shown = shown.strikethrough();
                }
                let label = ui.add(egui::Label::new(shown).selectable(false).sense(Sense::click()));
                if mark.clicked() || label.clicked() {
                    toggle = Some((*i, !*checked));
                }
                let row = mark.rect.union(label.rect);
                let row = egui::Rect::from_min_max(row.min, egui::pos2(ui.max_rect().right(), row.max.y));
                // the cross only shows on the step under the pointer
                if ui.rect_contains_pointer(row) && crate::widgets::icon_button(ui, "×", tr(lang, "remove")).clicked()
                {
                    remove = Some(*i);
                }
            });
        }
        let r = ui
            .horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(20.0), Sense::hover());
                crate::icons::paint(ui.painter(), rect.shrink(3.0), Icon::Plus, pal.text_faint, pal.bg);
                ui.add(
                    egui::TextEdit::singleline(&mut card.new_item)
                        .hint_text(RichText::new(tr(lang, "card_add_item")).color(pal.text_faint))
                        .frame(egui::Frame::NONE)
                        .desired_width(f32::INFINITY),
                )
            })
            .inner;
        let add = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !card.new_item.trim().is_empty();
        if let Some((i, on)) = toggle {
            save(ws, &card.db, &card.row, actions, |row| row.blocks[i].kind = BlockKind::Todo { checked: on });
        }
        if let Some(i) = remove {
            save(ws, &card.db, &card.row, actions, |row| {
                row.blocks.remove(i);
            });
        }
        if add {
            let text = std::mem::take(&mut card.new_item).trim().to_string();
            save(ws, &card.db, &card.row, actions, |row| {
                row.blocks.push(Block::new(BlockKind::Todo { checked: false }, text));
            });
            r.request_focus();
        }
    }
}

const FILES: [&str; 2] = ["Pièces jointes", "Attachments"];

pub(crate) use notecraft_core::kanban::due_prop;
pub(super) use notecraft_core::kanban::{DUE, LABELS, START, is_start, labels_prop};

/// The time of day written after a date, if any: `2027-01-05T14:00`.
pub(crate) fn time_in(date: &str) -> Option<&str> {
    date.get(11..16).filter(|t| t.parse::<jiff::civil::Time>().is_ok())
}

/// A date with the time of day it had, or was just given.
pub(super) fn with_time(day: jiff::civil::Date, time: Option<&str>) -> String {
    time.map_or_else(|| day.to_string(), |t| format!("{day}T{t}"))
}

/// What the card holds in `prop`, as written.
fn raw_date(ws: &Workspace, db: &str, rid: &str, prop: Option<&Property>) -> Option<String> {
    match ws.dbs[db].rows.get(rid)?.value(prop?) {
        PropValue::Date(s) => Some(s),
        _ => None,
    }
}

/// "9", "9h30", "09:30" or "1430" as `HH:MM`.
fn read_time(text: &str) -> Option<String> {
    let digits = text.trim().replace(['h', 'H', '.'], ":");
    let (h, m) = match digits.split_once(':') {
        Some((h, m)) => (h.to_string(), if m.is_empty() { "0".into() } else { m.to_string() }),
        None if digits.len() > 2 => (digits.get(..digits.len() - 2)?.into(), digits.get(digits.len() - 2..)?.into()),
        None => (digits.clone(), "0".into()),
    };
    let (h, m): (u8, u8) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then(|| format!("{h:02}:{m:02}"))
}

/// The hour of a dated card: a few usual ones, or typed.
#[allow(clippy::too_many_arguments)]
fn time_ui(
    ui: &mut Ui,
    ws: &mut Workspace,
    db: &str,
    rid: &str,
    p: &Property,
    pal: &Palette,
    lang: Lang,
    actions: &mut Vec<DbAction>,
) {
    let Some(raw) = raw_date(ws, db, rid, Some(p)) else { return };
    let Some(day) = raw.get(..10).and_then(|d| d.parse::<jiff::civil::Date>().ok()) else { return };
    let current = time_in(&raw);
    let mut picked: Option<Option<String>> = None;
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        for t in ["09:00", "12:00", "14:00", "17:00"] {
            let text = RichText::new(t).size(13.0).color(pal.text_secondary);
            if ui.add(egui::Button::selectable(current == Some(t), text)).clicked() {
                picked = Some((current != Some(t)).then(|| t.to_string()));
            }
        }
    });
    let id = Id::unique(("card-time", db, rid));
    let mut typed: String = ui.data_mut(|d| d.get_temp(id)).unwrap_or_default();
    let field = egui::TextEdit::singleline(&mut typed)
        .hint_text(RichText::new(current.unwrap_or(tr(lang, "card_time"))).color(pal.text_faint))
        .desired_width(f32::INFINITY);
    let r = ui.add(field);
    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        if let Some(t) = read_time(&typed) {
            picked = Some(Some(t));
        }
        typed.clear();
    }
    ui.data_mut(|d| d.insert_temp(id, typed));
    if let Some(time) = picked {
        set_row_value(ws, db, rid, p, PropValue::Date(with_time(day, time.as_deref())), actions);
    }
}

/// A start date is not a deadline.
/// Add a standard field to the board, the first time it is used.
pub(super) fn new_field(
    ws: &mut Workspace,
    db: &str,
    kind: PropKind,
    names: impl AsRef<[&'static str]>,
    lang: Lang,
    actions: &mut Vec<DbAction>,
) -> Option<Property> {
    let names = names.as_ref();
    let name = if lang == Lang::Fr { names[0] } else { names[1] };
    match ws.add_property(db, name, kind) {
        Ok(pid) => ws.dbs[db].schema.prop(&pid).cloned(),
        Err(e) => {
            actions.push(DbAction::Error(e.to_string()));
            None
        }
    }
}

pub(super) fn values_of(ws: &Workspace, db: &str, rid: &str, p: &Property) -> Vec<String> {
    match ws.dbs[db].rows.get(rid).map(|r| r.value(p)) {
        Some(PropValue::Select(s)) if !s.is_empty() => vec![s],
        Some(PropValue::Multi(v)) => v,
        _ => Vec::new(),
    }
}

/// Every choice of a field as a pill: one click sets or unsets it.
fn option_pills(
    ui: &mut Ui,
    ws: &mut Workspace,
    db: &str,
    rid: &str,
    p: &Property,
    pal: &Palette,
    lang: Lang,
    actions: &mut Vec<DbAction>,
) {
    let selected = values_of(ws, db, rid, p);
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        for o in &p.options {
            let on = selected.contains(&o.name);
            let color = if on { o.color.as_str() } else { "default" };
            let r = crate::widgets::pill(ui, pal, &o.name, color, false).interact(Sense::click());
            // the chosen ones are ringed
            if on {
                let ring = r.rect.expand(1.5);
                ui.painter().rect_stroke(
                    ring,
                    CornerRadius::same(6),
                    Stroke::new(1.5, pal.accent),
                    StrokeKind::Outside,
                );
            }
            crate::widgets::a11y(&r, &format!("{}: {}", p.name, o.name));
            // right click: rename, colour, delete
            r.context_menu(|ui| super::cells::option_menu(ui, ws, db, p, &o.name, pal, lang, actions));
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                picked = Some(o.name.clone());
            }
        }
    });
    if let Some(name) = picked {
        // a card always stays in a list
        if !(p.kind == PropKind::Status && selected.contains(&name)) {
            let value = super::cells::toggle_option(p, &selected, &name);
            set_row_value(ws, db, rid, p, value, actions);
        }
    }
}

/// The bar of the card: it follows the checklist, else it is set by clicking or dragging on it.
#[allow(clippy::too_many_arguments)]
fn progress_ui(
    ui: &mut Ui,
    ws: &mut Workspace,
    db: &str,
    rid: &str,
    gprop: &Property,
    pal: &Palette,
    lang: Lang,
    actions: &mut Vec<DbAction>,
) {
    let Some(row) = ws.dbs.get(db).and_then(|d| d.rows.get(rid)) else { return };
    let status = (gprop.kind == PropKind::Status).then_some(gprop);
    let percent = database::card_progress(row, status);
    let by_hand = database::checklist(&row.blocks).is_none();
    let current = row.meta.progress;
    let mut picked = None;
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 44.0).max(60.0);
        let sense = if by_hand { Sense::click_and_drag() } else { Sense::hover() };
        let (rect, r) = ui.allocate_exact_size(egui::vec2(width, 14.0), sense);
        let bar = egui::Rect::from_center_size(rect.center(), egui::vec2(width, 5.0));
        ui.painter().rect_filled(bar, CornerRadius::same(3), pal.active);
        let mut fill = bar;
        fill.set_width(width * percent.min(100) as f32 / 100.0);
        ui.painter().rect_filled(fill, CornerRadius::same(3), pal.accent);
        ui.label(RichText::new(format!("{percent}%")).size(13.0).color(pal.text_secondary));
        if by_hand {
            crate::widgets::a11y(&r, tr(lang, "card_progress"));
            if r.hovered() || r.dragged() {
                ui.painter().circle_filled(egui::pos2(fill.right(), bar.center().y), 6.0, pal.accent);
            }
            let r = r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr(lang, "card_progress"));
            if let Some(at) = r.interact_pointer_pos() {
                // steps of five percent; written once the button is released
                let value = (((at.x - rect.left()) / width).clamp(0.0, 1.0) * 20.0).round() as u8 * 5;
                if r.clicked() || r.drag_stopped() {
                    picked = Some(value);
                } else if let Some(row) = ws.dbs.get_mut(db).and_then(|d| d.rows.get_mut(rid)) {
                    row.meta.progress = value;
                }
            }
            if r.drag_stopped() && picked.is_none() {
                picked = Some(current);
            }
        }
    });
    if let Some(value) = picked {
        save(ws, db, rid, actions, |row| row.meta.progress = value);
    }
}

/// A repeat said in words; empty when the card does not repeat.
pub(super) fn repeat_label(lang: Lang, stored: &str) -> String {
    let Some(rule) = Repeat::parse(stored) else { return String::new() };
    let every = |one: &str, many: &str| {
        if rule.every == 1 { tr(lang, one).to_string() } else { tr(lang, many).replace("{n}", &rule.every.to_string()) }
    };
    let text = match rule.unit {
        Unit::Day => every("repeat_daily", "repeat_every_days"),
        Unit::Weekday => tr(lang, "repeat_weekdays").to_string(),
        Unit::Week => every("repeat_weekly", "repeat_every_weeks"),
        Unit::Month => every("repeat_monthly", "repeat_every_months"),
    };
    if rule.after { format!("{text} · {}", tr(lang, "repeat_after").to_lowercase()) } else { text }
}

/// How often the card comes back once completed.
#[allow(clippy::too_many_arguments)]
fn repeat_ui(
    ui: &mut Ui,
    ws: &mut Workspace,
    db: &str,
    rid: &str,
    pal: &Palette,
    lang: Lang,
    actions: &mut Vec<DbAction>,
) {
    let Some(current) = ws.dbs.get(db).and_then(|d| d.rows.get(rid)).map(|r| r.meta.repeat.clone()) else { return };
    let rule = Repeat::parse(&current);
    let after = rule.is_some_and(|r| r.after);
    let mut picked: Option<String> = None;
    let mut done = false;
    if ui.selectable_label(current.is_empty(), tr(lang, "repeat_never")).clicked() {
        picked = Some(String::new());
        done = true;
    }
    for (unit, key) in [
        (Unit::Day, "repeat_daily"),
        (Unit::Weekday, "repeat_weekdays"),
        (Unit::Week, "repeat_weekly"),
        (Unit::Month, "repeat_monthly"),
    ] {
        let on = rule.is_some_and(|r| r.unit == unit && r.every == 1);
        if ui.selectable_label(on, tr(lang, key)).clicked() {
            picked = Some(Repeat { every: 1, unit, after }.stored());
            done = true;
        }
    }
    ui.separator();
    let memory = Id::unique(("repeat-every", rid));
    let own = rule.filter(|r| r.every > 1).map(|r| r.every);
    let mut every = own.or_else(|| ui.data(|d| d.get_temp::<u16>(memory))).unwrap_or(2);
    ui.horizontal(|ui| {
        let label = ui.label(small(tr(lang, "repeat_every"), pal)).id;
        let number = egui::DragValue::new(&mut every).range(2..=999).speed(0.1);
        let changed = ui.add(number).labelled_by(label).changed();
        ui.data_mut(|d| d.insert_temp(memory, every));
        if changed && let Some(r) = rule.filter(|r| r.every > 1) {
            picked = Some(Repeat { every, ..r }.stored());
        }
    });
    ui.horizontal(|ui| {
        for (unit, key) in [(Unit::Day, "repeat_days"), (Unit::Week, "repeat_weeks"), (Unit::Month, "repeat_months")] {
            let on = rule.is_some_and(|r| r.unit == unit && r.every > 1);
            if ui.selectable_label(on, tr(lang, key)).clicked() {
                picked = Some(Repeat { every, unit, after }.stored());
                done = true;
            }
        }
    });
    if let Some(rule) = rule {
        ui.separator();
        let mut counted = rule.after;
        if ui.checkbox(&mut counted, tr(lang, "repeat_after")).changed() {
            picked = Some(Repeat { after: counted, ..rule }.stored());
        }
    }
    if let Some(value) = picked {
        save(ws, db, rid, actions, |row| {
            row.meta.repeat = value;
            row.meta.repeat_day = 0;
        });
    }
    if done {
        ui.close();
    }
}

/// How long the card is expected to take: the usual lengths, or one typed.
#[allow(clippy::too_many_arguments)]
fn duration_ui(
    ui: &mut Ui,
    ws: &mut Workspace,
    db: &str,
    rid: &str,
    pal: &Palette,
    lang: Lang,
    actions: &mut Vec<DbAction>,
) {
    let Some(current) = ws.dbs.get(db).and_then(|d| d.rows.get(rid)).map(|r| r.meta.duration) else { return };
    let mut picked: Option<u32> = None;
    if ui.selectable_label(current == 0, tr(lang, "duration_none")).clicked() {
        picked = Some(0);
    }
    for minutes in [15, 30, 60, 120, HALF_DAY_MINUTES, DAY_MINUTES] {
        let text = match minutes {
            HALF_DAY_MINUTES => tr(lang, "duration_half_day").to_string(),
            DAY_MINUTES => tr(lang, "duration_day").to_string(),
            m => format_duration(m),
        };
        if ui.selectable_label(current == minutes, text).clicked() {
            picked = Some(minutes);
        }
    }
    let memory = Id::unique(("duration-typed", rid));
    let mut text = ui.data(|d| d.get_temp::<String>(memory)).unwrap_or_default();
    let hint = RichText::new(tr(lang, "duration_other")).color(pal.text_faint);
    let field = ui.add(egui::TextEdit::singleline(&mut text).hint_text(hint).desired_width(140.0));
    if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        // a bare number is minutes here, where nothing else could be meant
        let typed = text.trim();
        let read = parse_duration(typed).or_else(|| parse_duration(&format!("{typed}m")));
        if read.is_some() {
            picked = read;
            text.clear();
        }
    }
    ui.data_mut(|d| d.insert_temp(memory, text));
    if let Some(minutes) = picked {
        save(ws, db, rid, actions, |row| row.meta.duration = minutes);
        ui.close();
    }
}

/// Put a card away, or bring it back.
pub(super) fn set_archived(ws: &mut Workspace, db: &str, rid: &str, archived: bool, actions: &mut Vec<DbAction>) {
    if let Some(row) = ws.dbs.get_mut(db).and_then(|d| d.rows.get_mut(rid)) {
        row.meta.archived = archived;
        if !archived {
            notecraft_core::board_rules::restored(row);
        }
        row.touch();
    }
    if let Err(e) = ws.save_row(db, rid) {
        actions.push(DbAction::Error(e.to_string()));
    }
}

/// Rename, recolour and remove the labels of the board, all in sight.
fn manage_labels(
    ui: &mut Ui,
    ws: &mut Workspace,
    db: &str,
    p: &Property,
    pal: &Palette,
    lang: Lang,
    actions: &mut Vec<DbAction>,
) {
    for o in &p.options {
        let id = Id::unique(("label-name", &p.id, &o.name));
        let mut text: String = ui.data_mut(|d| d.get_temp(id)).unwrap_or_else(|| o.name.clone());
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let r = ui.add(
                egui::TextEdit::singleline(&mut text)
                    .hint_text(o.name.as_str())
                    .desired_width(ui.available_width() - 30.0),
            );
            ui.data_mut(|d| d.insert_temp(id, text.clone()));
            if r.lost_focus() {
                super::cells::rename_option(ws, db, p, &o.name, text.trim(), actions);
                ui.data_mut(|d| d.remove_temp::<String>(id));
            }
            if crate::widgets::icon_button(ui, "×", tr(lang, "remove")).clicked() {
                super::cells::remove_option(ws, db, p, &o.name, actions);
            }
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for c in COLORS {
                let (rect, r) = ui.allocate_exact_size(egui::Vec2::splat(20.0), Sense::click());
                crate::widgets::a11y(&r, &format!("{}: {c}", o.name));
                ui.painter().circle_filled(rect.center(), 7.5, pal.option_tokens(c).2);
                if o.color == c {
                    ui.painter().circle_stroke(rect.center(), 9.5, Stroke::new(1.5, pal.accent));
                }
                if r.clicked() {
                    super::cells::color_option(ws, db, p, &o.name, c, actions);
                }
            }
        });
    }
    ui.add_space(8.0);
}

/// Keep a card as a starting point: its title, text, unticked steps, labels and priority, but neither
/// its dates nor its list. A template of the same name is replaced.
fn save_as_template(ws: &mut Workspace, db: &str, rid: &str) -> notecraft_core::Result<String> {
    let missing = || notecraft_core::Error::NotFound(rid.to_string());
    let d = ws.dbs.get(db).ok_or_else(missing)?;
    let row = d.rows.get(rid).ok_or_else(missing)?.clone();
    let passing: Vec<String> = d
        .schema
        .properties
        .iter()
        .filter(|p| matches!(p.kind, PropKind::Date | PropKind::Status | PropKind::UniqueId))
        .map(|p| p.name.clone())
        .collect();
    let older: Vec<String> = d
        .templates
        .iter()
        .filter(|(_, t)| !row.meta.title.is_empty() && t.meta.title == row.meta.title)
        .map(|(id, _)| id.clone())
        .collect();
    let id = ws.add_template(db, &row.meta.title)?;
    if let Some(t) = ws.dbs.get_mut(db).and_then(|d| d.templates.get_mut(&id)) {
        t.meta.properties = row.meta.properties.clone();
        t.meta.properties.retain(|name, _| !passing.contains(name));
        t.meta.icon = row.meta.icon.clone();
        t.meta.duration = row.meta.duration;
        t.blocks = row.blocks.clone();
        for b in &mut t.blocks {
            if let BlockKind::Todo { checked } = &mut b.kind {
                *checked = false;
            }
        }
    }
    ws.save_template(db, &id)?;
    for id in older {
        ws.delete_template(db, &id)?;
    }
    Ok(row.meta.title)
}

/// The lists in the order the board shows them.
pub(super) fn in_board_order(p: &Property, view: Option<&View>) -> Property {
    let mut p = p.clone();
    if p.kind == PropKind::Status {
        p.options.sort_by_key(|o| o.group.unwrap_or(StatusGroup::ToDo));
    }
    if let Some(view) = view.filter(|v| !v.columns.is_empty()) {
        p.options.sort_by_key(|o| view.columns.iter().position(|c| *c == o.name).unwrap_or(usize::MAX));
    }
    p
}

/// Put a label on the card, creating it when the board does not have it yet.
pub(super) fn add_label(ws: &mut Workspace, db: &str, rid: &str, pid: &str, name: &str, actions: &mut Vec<DbAction>) {
    if let Some(p) = ws.dbs.get_mut(db).and_then(|d| d.schema.properties.iter_mut().find(|p| p.id == pid))
        && p.option(name).is_none()
    {
        let color = COLORS[(p.options.len() + 1) % COLORS.len()].to_string();
        p.options.push(database::SelectOption { name: name.to_string(), color, group: None });
        save_schema(ws, db, actions);
    }
    let Some(p) = ws.dbs[db].schema.prop(pid).cloned() else { return };
    if p.kind == PropKind::Select {
        set_row_value(ws, db, rid, &p, PropValue::Select(name.to_string()), actions);
        return;
    }
    let mut selected = values_of(ws, db, rid, &p);
    if !selected.iter().any(|v| v == name) {
        selected.push(name.to_string());
        set_row_value(ws, db, rid, &p, PropValue::Multi(selected), actions);
    }
}

fn date_ui(
    ui: &mut Ui,
    ws: &mut Workspace,
    db: &str,
    rid: &str,
    prop: Option<&Property>,
    names: [&'static str; 3],
    pal: &Palette,
    lang: Lang,
    actions: &mut Vec<DbAction>,
) {
    let current = prop.and_then(|p| match ws.dbs[db].rows.get(rid).map(|r| r.value(p)) {
        Some(PropValue::Date(s)) => s.get(..10).and_then(|d| d.parse::<jiff::civil::Date>().ok()),
        _ => None,
    });
    let today = jiff::ZonedDateTime::now().date();
    let mut next = None;
    ui.horizontal_wrapped(|ui| {
        for (key, days) in [("card_today", 0), ("card_tomorrow", 1), ("card_next_week", 7)] {
            let day = today.checked_add(jiff::Span::new().days(days)).unwrap_or(today);
            let text = RichText::new(tr(lang, key)).size(13.0).color(pal.text_secondary);
            if ui.add(egui::Button::selectable(current == Some(day), text)).clicked() {
                let time = raw_date(ws, db, rid, prop);
                next = Some(PropValue::Date(with_time(day, time.as_deref().and_then(time_in))));
            }
        }
        if current.is_some() && crate::widgets::icon_button(ui, "×", tr(lang, "clear")).clicked() {
            next = Some(PropValue::Empty);
        }
    });
    if let Some(value) = next {
        let prop = prop.cloned().or_else(|| new_field(ws, db, PropKind::Date, names, lang, actions));
        if let Some(p) = prop {
            set_row_value(ws, db, rid, &p, value, actions);
        }
    }
}

/// The round mark next to the title: done or not. True when it was clicked.
fn complete_circle(
    ui: &mut Ui,
    ws: &Workspace,
    db: &str,
    rid: &str,
    gprop: &Property,
    pal: &Palette,
    lang: Lang,
) -> bool {
    if !gprop.options.iter().any(|o| o.group == Some(StatusGroup::Complete)) {
        return false;
    }
    let current = values_of(ws, db, rid, gprop);
    let done = current.iter().any(|v| gprop.option(v).is_some_and(|o| o.group == Some(StatusGroup::Complete)));
    let (rect, r) = ui.allocate_exact_size(egui::Vec2::splat(24.0), Sense::click());
    crate::widgets::a11y(&r, tr(lang, "card_complete"));
    paint_round_mark(ui, rect.center(), 10.0, done, r.hovered(), pal);
    r.on_hover_text(tr(lang, "card_complete")).clicked()
}

/// The same mark laid over the corner of a card, while the pointer is on it. Asked after the card
/// itself, so that the click is the mark's. True when it was clicked.
pub(super) fn corner_mark(ui: &mut Ui, card: egui::Rect, id: Id, title: &str, pal: &Palette, lang: Lang) -> bool {
    if !ui.rect_contains_pointer(card) {
        return false;
    }
    let centre = card.right_top() + egui::vec2(-16.0, 17.0);
    let rect = egui::Rect::from_center_size(centre, egui::Vec2::splat(22.0));
    let r = ui.interact(rect, id.with("done"), Sense::click());
    crate::widgets::a11y(&r, &format!("{}: {title}", tr(lang, "card_complete")));
    ui.painter().circle_filled(centre, 11.0, super::board::card_fill(pal));
    paint_round_mark(ui, centre, 8.0, false, r.hovered(), pal);
    r.on_hover_text(tr(lang, "card_complete")).clicked()
}

pub(super) fn paint_round_mark(ui: &Ui, center: egui::Pos2, radius: f32, done: bool, hovered: bool, pal: &Palette) {
    if done {
        ui.painter().circle_filled(center, radius, pal.accent);
        let points = [(-0.45, 0.0), (-0.12, 0.34), (0.48, -0.32)].map(|(x, y)| center + egui::vec2(x, y) * radius);
        ui.painter().line(points.to_vec(), Stroke::new(1.7, pal.bg));
    } else {
        let color = if hovered { pal.accent } else { pal.text_faint };
        ui.painter().circle_stroke(center, radius, Stroke::new(1.4, color));
    }
}

fn title_of(ws: &Workspace, db: &str, rid: &str, lang: Lang) -> String {
    match ws.dbs[db].rows.get(rid) {
        Some(r) if !r.meta.title.is_empty() => r.meta.title.clone(),
        _ => tr(lang, "untitled").to_string(),
    }
}

/// The cards this one can wait for.
fn link_menu(ui: &mut Ui, ws: &mut Workspace, db: &str, rid: &str, lang: Lang, actions: &mut Vec<DbAction>) {
    let depends = depends_on(ws, db, rid);
    let mut others: Vec<(String, String)> = ws.dbs[db]
        .live_rows()
        .map(|r| r.meta.id.clone())
        .filter(|id| id != rid && !depends.contains(id) && !waits_for(ws, db, id, rid))
        .map(|id| (title_of(ws, db, &id, lang), id))
        .collect();
    others.sort_by_key(|(title, _)| title.to_lowercase());
    ui.label(RichText::new(tr(lang, "card_depends")).size(12.0));
    egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
        for (title, id) in others {
            if ui.button(title).clicked() {
                set_dependency(ws, db, rid, &id, true, lang, actions);
                ui.close();
            }
        }
    });
}

/// What the card waits for and what waits for it. Returns a linked card to show instead.
fn links_ui(
    ui: &mut Ui,
    ws: &mut Workspace,
    db: &str,
    rid: &str,
    pal: &Palette,
    lang: Lang,
    actions: &mut Vec<DbAction>,
) -> Option<String> {
    let (mut go_to, mut remove) = (None, None);
    let depends = depends_on(ws, db, rid);
    let blocks = blocks_of(ws, db, rid);
    if depends.is_empty() && blocks.is_empty() {
        return None;
    }
    ui.add_space(10.0);
    for (key, list, can_remove) in [("card_depends", &depends, true), ("card_blocks", &blocks, false)] {
        if list.is_empty() {
            continue;
        }
        ui.horizontal_wrapped(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(18.0), Sense::hover());
            crate::icons::paint(ui.painter(), rect.shrink(1.0), Icon::Link, pal.text_faint, pal.bg);
            ui.label(small(tr(lang, key), pal));
            for other in list {
                if ui.link(title_of(ws, db, other, lang)).clicked() {
                    go_to = Some(other.clone());
                }
                if can_remove && crate::widgets::icon_button(ui, "×", tr(lang, "remove")).clicked() {
                    remove = Some(other.clone());
                }
            }
        });
    }
    if let Some(other) = remove {
        set_dependency(ws, db, rid, &other, false, lang, actions);
    }
    go_to
}

/// Pick files and join them to the card, adding the field to the board the first time.
fn attach(ws: &mut Workspace, db: &str, rid: &str, lang: Lang, actions: &mut Vec<DbAction>) {
    let Some(paths) = rfd::FileDialog::new().set_title(tr(lang, "add_files")).pick_files() else { return };
    let prop = ws.dbs[db].schema.properties.iter().find(|p| p.kind == PropKind::Files).cloned();
    let prop = prop.or_else(|| new_field(ws, db, PropKind::Files, FILES, lang, actions));
    let Some(p) = prop else { return };
    let mut files = match ws.dbs[db].rows.get(rid).map(|r| r.value(&p)) {
        Some(PropValue::Multi(v)) => v,
        _ => Vec::new(),
    };
    for path in paths {
        match ws.add_asset(&path) {
            Ok(rel) => files.push(rel),
            Err(e) => actions.push(DbAction::Error(e.to_string())),
        }
    }
    set_row_value(ws, db, rid, &p, PropValue::Multi(files), actions);
}

/// A rounded chip: its icon, then its value, or its name while it has none.
fn chip(
    ui: &mut Ui,
    pal: &Palette,
    icon: Icon,
    text: &str,
    dot: Option<Color32>,
    color: Color32,
    label: &str,
) -> egui::Response {
    let (shown, color) = if text.is_empty() { (label, pal.text_secondary) } else { (text, color) };
    let mut job = egui::text::LayoutJob::simple_singleline(shown.to_string(), FontId::proportional(13.0), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(220.0);
    let galley = ui.painter().layout_job(job);
    let dot_width = if dot.is_some() { 12.0 } else { 0.0 };
    let width = 40.0 + galley.size().x + dot_width;
    let (rect, r) = ui.allocate_exact_size(egui::vec2(width, 28.0), Sense::click());
    // in the dark the side bar is as dark as the card: the chip needs a ground of its own
    let rest = if pal.dark { Color32::from_rgb(0x2C, 0x2C, 0x2C) } else { pal.sidebar };
    let fill = if r.hovered() { pal.active } else { rest };
    ui.painter().rect_filled(rect, CornerRadius::same(crate::theme::RADIUS), fill);
    let icon_rect = egui::Rect::from_center_size(rect.left_center() + egui::vec2(16.0, 0.0), egui::Vec2::splat(15.0));
    crate::icons::paint(ui.painter(), icon_rect, icon, color, fill);
    let mut x = rect.left() + 30.0;
    if let Some(dot) = dot {
        ui.painter().circle_filled(egui::pos2(x + 4.0, rect.center().y), 4.0, dot);
        x += 12.0;
    }
    ui.painter().galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, color);
    crate::widgets::a11y(&r, label);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// An icon that does something, named on hover.
fn icon_tool(ui: &mut Ui, pal: &Palette, icon: Icon, label: &str, color: Color32) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(32.0, 28.0), Sense::click());
    let fill = if r.hovered() { pal.active } else { Color32::TRANSPARENT };
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    let inner = egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(17.0));
    let color = if ui.is_enabled() { color } else { pal.text_faint };
    crate::icons::paint(ui.painter(), inner, icon, color, pal.bg);
    crate::widgets::a11y(&r, label);
    r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(label)
}

fn date_of(ws: &Workspace, db: &str, rid: &str, prop: Option<&Property>) -> Option<jiff::civil::Date> {
    match ws.dbs[db].rows.get(rid)?.value(prop?) {
        PropValue::Date(s) => s.get(..10)?.parse().ok(),
        _ => None,
    }
}

/// A date as people say it, the same wherever it is shown: "Today", "Tomorrow", "Mon 4 Jan".
pub(super) fn day_text(day: jiff::civil::Date, today: jiff::civil::Date, lang: Lang) -> String {
    const DAYS: [[&str; 7]; 2] =
        [["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"], ["Lun", "Mar", "Mer", "Jeu", "Ven", "Sam", "Dim"]];
    const MONTHS: [[&str; 12]; 2] = [
        ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"],
        ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."],
    ];
    let l = usize::from(lang == Lang::Fr);
    if day == today {
        tr(lang, "card_today").to_string()
    } else if Some(day) == today.tomorrow().ok() {
        tr(lang, "card_tomorrow").to_string()
    } else if Some(day) == today.yesterday().ok() {
        tr(lang, "card_yesterday").to_string()
    } else {
        let week = DAYS[l][usize::from(day.weekday().to_monday_zero_offset().unsigned_abs())];
        let month = MONTHS[l][usize::from(day.month().unsigned_abs().saturating_sub(1))];
        let text = format!("{week} {} {month}", day.day());
        // the year only when it is not obvious: a day a few weeks back needs none
        let near = today.since(day).is_ok_and(|s| s.get_days().abs() < 90);
        if day.year() == today.year() || near { text } else { format!("{text} {}", day.year()) }
    }
}

/// A date and the colour that tells how urgent it is: red once past, plain today, quiet otherwise.
pub(super) fn day_label(
    day: jiff::civil::Date,
    today: jiff::civil::Date,
    pal: &Palette,
    lang: Lang,
) -> (String, Color32) {
    let color = if day < today {
        pal.danger
    } else if day == today {
        pal.text
    } else {
        pal.text_secondary
    };
    (day_text(day, today, lang), color)
}

/// Quick choices, then a small month to pick any other day.
#[allow(clippy::too_many_arguments)]
fn date_menu(
    ui: &mut Ui,
    ws: &mut Workspace,
    db: &str,
    rid: &str,
    prop: Option<&Property>,
    names: [&'static str; 3],
    month: &mut Option<jiff::civil::Date>,
    pal: &Palette,
    lang: Lang,
    actions: &mut Vec<DbAction>,
) {
    date_ui(ui, ws, db, rid, prop, names, pal, lang, actions);
    let current = date_of(ws, db, rid, prop);
    let today = jiff::ZonedDateTime::now().date();
    let first = month.unwrap_or_else(|| current.unwrap_or(today).first_of_month());
    let step = |n: i64| first.checked_add(jiff::Span::new().months(n)).unwrap_or(first);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if crate::widgets::icon_button(ui, "‹", tr(lang, "month_previous")).clicked() {
            *month = Some(step(-1));
        }
        ui.label(RichText::new(format!("{:02} / {}", first.month(), first.year())).size(13.0));
        if crate::widgets::icon_button(ui, "›", tr(lang, "month_next")).clicked() {
            *month = Some(step(1));
        }
    });
    let offset = first.weekday().to_monday_zero_offset();
    let mut picked = None;
    egui::Grid::new("card-month").spacing(egui::vec2(2.0, 2.0)).show(ui, |ui| {
        for cell in 0..offset + first.days_in_month() {
            if cell < offset {
                ui.label("");
            } else if let Ok(day) = jiff::civil::Date::new(first.year(), first.month(), cell - offset + 1) {
                let (rect, r) = ui.allocate_exact_size(egui::vec2(28.0, 24.0), Sense::click());
                let on = current == Some(day);
                if on || r.hovered() {
                    let fill = if on { pal.accent } else { pal.active };
                    ui.painter().rect_filled(rect, CornerRadius::same(crate::theme::RADIUS), fill);
                }
                let color = if on {
                    pal.bg
                } else if day == today {
                    pal.accent
                } else {
                    pal.text
                };
                let number = day.day().to_string();
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    number,
                    FontId::proportional(13.0),
                    color,
                );
                crate::widgets::a11y(&r, &day.to_string());
                if r.clicked() {
                    picked = Some(day);
                }
            }
            if cell % 7 == 6 {
                ui.end_row();
            }
        }
    });
    if let Some(day) = picked {
        let prop = prop.cloned().or_else(|| new_field(ws, db, PropKind::Date, names, lang, actions));
        if let Some(p) = prop {
            let time = raw_date(ws, db, rid, Some(&p));
            let value = with_time(day, time.as_deref().and_then(time_in));
            set_row_value(ws, db, rid, &p, PropValue::Date(value), actions);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_hour_is_read_as_people_type_it_and_kept_with_the_day() {
        for (typed, read) in [("9", "09:00"), ("9h30", "09:30"), ("1430", "14:30"), ("14:05", "14:05"), ("8h", "08:00")]
        {
            assert_eq!(read_time(typed).as_deref(), Some(read), "{typed}");
        }
        assert!(read_time("25:00").is_none() && read_time("noon").is_none() && read_time("").is_none());
        let day: jiff::civil::Date = "2027-01-05".parse().unwrap();
        assert_eq!(with_time(day, Some("14:00")), "2027-01-05T14:00");
        assert_eq!(time_in("2027-01-05T14:00"), Some("14:00"));
        assert_eq!(time_in("2027-01-05"), None);
    }

    #[test]
    fn only_a_plain_page_is_edited_from_the_card() {
        let p = |t: &str| Block::new(BlockKind::Paragraph, t);
        let task = Block::new(BlockKind::Todo { checked: true }, "x");
        let mut blocks = vec![p("a"), p("b"), task.clone()];
        assert_eq!(description_of(&blocks).as_deref(), Some("a\nb"));
        set_description(&mut blocks, "c");
        assert_eq!(blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>(), ["c", "x"]);
        assert!(description_of(&[task, p("after")]).is_none());
        assert!(description_of(&[Block::new(BlockKind::Heading(1), "h")]).is_none());
    }
}
