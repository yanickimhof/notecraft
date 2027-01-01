//! The card opened over its board: title, list, fields, description and checklist.

use super::links::{blocks_of, depends_on, depends_prop, set_dependency, waits_for};
use super::*;
use eframe::egui::StrokeKind;
use notecraft_core::blocks::{Block, BlockKind};

/// The card currently open, with the texts being typed.
pub(super) struct OpenCard {
    pub(super) db: String,
    row: String,
    title: String,
    /// `None` when the page holds more than plain text, which only the page editor can change.
    description: Option<String>,
    new_item: String,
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
            new_item: String::new(),
        });
    }

    /// Write what was typed in the title and the description, when it differs from the card.
    fn keep_card_texts(ws: &mut Workspace, card: &OpenCard, actions: &mut Vec<DbAction>) {
        let Some(row) = ws.dbs.get(&card.db).and_then(|d| d.rows.get(&card.row)) else { return };
        if row.meta.locked {
            return;
        }
        let title = card.title.trim();
        let new_title = !title.is_empty() && title != row.meta.title;
        let new_text = card
            .description
            .as_ref()
            .filter(|d| description_of(&row.blocks).is_some_and(|old| old.trim_end() != d.trim_end()));
        if !new_title && new_text.is_none() {
            return;
        }
        let (title, text) = (title.to_string(), new_text.cloned());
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
        let (rid, locked) = (card.row.clone(), row.meta.locked);
        let screen = ctx.content_rect();
        let width = (screen.width() - 64.0).clamp(420.0, 900.0);
        let mut close = false;
        let mut go_to = None;
        let modal = egui::Modal::new(Id::unique("card-dialog")).show(ctx, |ui| {
            ui.set_width(width);
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!locked, |ui| {
                    complete_circle(ui, ws, db, &rid, gprop, pal, lang, actions);
                });
                let title = egui::TextEdit::singleline(&mut card.title)
                    .font(FontId::proportional(24.0))
                    .frame(egui::Frame::NONE)
                    .hint_text(RichText::new(tr(lang, "untitled")).color(pal.text_faint))
                    .desired_width(ui.available_width() - 36.0);
                if ui.add_enabled(!locked, title).lost_focus() {
                    Self::keep_card_texts(ws, &card, actions);
                }
                if crate::widgets::icon_button(ui, "×", tr(lang, "close")).clicked() {
                    close = true;
                }
            });
            ui.add_space(10.0);
            let max = (screen.height() - 190.0).max(240.0);
            egui::ScrollArea::vertical().max_height(max).show(ui, |ui| {
                ui.add_enabled_ui(!locked, |ui| {
                    let wide = width >= 700.0;
                    let side = 290.0;
                    let main = if wide { width - side - 28.0 } else { width - 16.0 };
                    let layout = if wide {
                        egui::Layout::left_to_right(egui::Align::Min)
                    } else {
                        egui::Layout::top_down(egui::Align::Min)
                    };
                    ui.with_layout(layout, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(main);
                            self.description_ui(ui, ws, &mut card, pal, lang, actions);
                            ui.add_space(18.0);
                            self.checklist_ui(ui, ws, &mut card, pal, lang, actions);
                            ui.add_space(18.0);
                            self.files_ui(ui, ws, db, &rid, main, pal, lang, actions);
                            ui.add_space(18.0);
                            if let Some(other) = links_ui(ui, ws, db, &rid, pal, lang, actions) {
                                go_to = Some(other);
                            }
                        });
                        ui.add_space(16.0);
                        egui::Frame::NONE
                            .fill(pal.sidebar)
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(egui::Margin::same(14))
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    ui.set_width(if wide { side - 28.0 } else { main - 28.0 });
                                    self.details_ui(ui, ws, db, &rid, gprop, pal, lang, actions);
                                });
                            });
                    });
                });
            });
            ui.add_space(8.0);
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button(tr(lang, "card_open_page")).clicked() {
                    actions.push(DbAction::Open(DocId::Row(db.to_string(), rid.clone())));
                    close = true;
                }
                if ui.add_enabled(!locked, egui::Button::new(tr(lang, "card_duplicate"))).clicked() {
                    Self::keep_card_texts(ws, &card, actions);
                    if let Err(e) = ws.duplicate_row(db, &rid) {
                        actions.push(DbAction::Error(e.to_string()));
                    }
                    close = true;
                }
                let others: Vec<(String, String)> =
                    crate::tasks::boards(ws).into_iter().filter(|(id, _)| id != db).collect();
                if !others.is_empty() && !locked {
                    ui.menu_button(tr(lang, "card_move"), |ui| {
                        for (id, title) in &others {
                            if ui.button(title).clicked() {
                                Self::keep_card_texts(ws, &card, actions);
                                if let Err(e) = crate::tasks::move_card(ws, db, &rid, id) {
                                    actions.push(DbAction::Error(e.to_string()));
                                }
                                close = true;
                                ui.close();
                            }
                        }
                    });
                }
                let archived = ws.dbs[db].rows[&rid].meta.archived;
                let key = if archived { "card_restore" } else { "card_archive" };
                if ui.add_enabled(!locked, egui::Button::new(tr(lang, key))).clicked() {
                    set_archived(ws, db, &rid, !archived, actions);
                    close = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let delete = egui::Button::new(RichText::new(tr(lang, "card_trash")).color(pal.danger));
                    if ui.add_enabled(!locked, delete).clicked() {
                        if let Err(e) = ws.trash_doc(&DocId::Row(db.to_string(), rid.clone())) {
                            actions.push(DbAction::Error(e.to_string()));
                        }
                        close = true;
                    }
                });
            });
        });
        if close || modal.should_close() {
            if ws.dbs[db].rows.get(&rid).is_some_and(|r| r.meta.trashed.is_none()) {
                Self::keep_card_texts(ws, &card, actions);
            }
        } else if let Some(other) = go_to {
            Self::keep_card_texts(ws, &card, actions);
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
        heading(ui, tr(lang, "card_description"));
        match &mut card.description {
            Some(text) => {
                let r = ui.add(
                    egui::TextEdit::multiline(text)
                        .hint_text(RichText::new(tr(lang, "card_add_description")).color(pal.text_faint))
                        .margin(egui::Margin::same(10))
                        .desired_rows(5)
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
        heading(ui, tr(lang, "card_attachments"));
        if let Some(p) = ws.dbs[db].schema.properties.iter().find(|p| p.kind == PropKind::Files).cloned() {
            cell_editor(ui, ws, db, rid, &p, width, pal, lang, actions, &mut self.new_option);
        } else if ui.button(format!("+  {}", tr(lang, "add_files"))).clicked() {
            let Some(paths) = rfd::FileDialog::new().set_title(tr(lang, "add_files")).pick_files() else { return };
            let mut files = Vec::new();
            for path in paths {
                match ws.add_asset(&path) {
                    Ok(rel) => files.push(rel),
                    Err(e) => actions.push(DbAction::Error(e.to_string())),
                }
            }
            if let Some(p) = new_field(ws, db, PropKind::Files, FILES, lang, actions) {
                set_row_value(ws, db, rid, &p, PropValue::Multi(files), actions);
            }
        }
    }

    /// The side panel: everything is set with one click, without opening a menu.
    fn details_ui(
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
        let labels = schema.properties.iter().find(|p| p.kind == PropKind::MultiSelect && p.id != gprop.id);
        let start = schema.properties.iter().find(|p| p.kind == PropKind::Date && is_start(p));
        let due = due_prop(&schema);

        heading(ui, tr(lang, "card_list"));
        option_pills(ui, ws, db, rid, gprop, pal, lang, actions);

        ui.add_space(14.0);
        heading(ui, tr(lang, "card_labels"));
        if let Some(p) = labels {
            option_pills(ui, ws, db, rid, p, pal, lang, actions);
        }
        if let Some(p) = labels {
            let toggle = tr(lang, if self.edit_labels { "labels_done" } else { "labels_manage" });
            if ui.link(RichText::new(toggle).size(12.5)).clicked() {
                self.edit_labels = !self.edit_labels;
            }
            if self.edit_labels {
                manage_labels(ui, ws, db, p, pal, lang, actions);
            }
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

        for (key, prop, names) in [("card_due", due, DUE), ("card_start", start, START)] {
            ui.add_space(14.0);
            heading(ui, tr(lang, key));
            date_ui(ui, ws, db, rid, prop, names, pal, lang, actions);
        }

        ui.add_space(14.0);
        heading(ui, tr(lang, "card_reminder"));
        self.reminder_ui(ui, ws, db, rid, due, pal, lang, actions);
        ui.add_space(14.0);
        heading(ui, tr(lang, "card_repeat"));
        repeat_ui(ui, ws, db, rid, pal, lang, actions);

        let shown = [labels, due, start];
        let depends = depends_prop(&schema, db).map(|p| p.id.clone());
        for p in schema.properties.iter().filter(|p| {
            !matches!(p.kind, PropKind::Title | PropKind::Files)
                && p.id != gprop.id
                && depends.as_ref() != Some(&p.id)
                && !shown.iter().any(|s| s.is_some_and(|s| s.id == p.id))
        }) {
            ui.add_space(14.0);
            heading(ui, &p.name);
            egui::Frame::NONE
                .fill(pal.bg)
                .stroke(Stroke::new(1.0, pal.border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    cell_editor(ui, ws, db, rid, p, 230.0, pal, lang, actions, &mut self.new_option);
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
        use notecraft_core::reminder::{preset, Preset};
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
        let add = RichText::new(tr(lang, "reminder_add").to_string() + "…").size(12.5).color(pal.text_secondary);
        ui.menu_button(add, |ui| {
            for (key, p) in [
                ("in_one_hour", Preset::InOneHour),
                ("tomorrow_9", Preset::Tomorrow),
                ("next_monday_9", Preset::NextMonday),
            ] {
                if ui.button(tr(lang, key)).clicked() {
                    picked = Some(preset(p, &now));
                    ui.close();
                }
            }
            if let Some(day) = &due_day {
                if ui.button(tr(lang, "reminder_on_due")).clicked() {
                    picked = Some(format!("{day} 09:00"));
                    ui.close();
                }
            }
            if ui.button(tr(lang, "reminder_exact")).clicked() {
                exact = true;
                ui.close();
            }
        });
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
        if let Some(when) = picked {
            if let Err(e) = ws.set_row_reminder(db, rid, &when) {
                actions.push(DbAction::Error(e.to_string()));
            }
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
        let done = items.iter().filter(|(_, checked, _)| *checked).count();
        if items.is_empty() {
            heading(ui, tr(lang, "card_checklist"));
        } else {
            heading(ui, &format!("{}  {done}/{}", tr(lang, "card_checklist"), items.len()));
            let part = done as f32 / items.len() as f32;
            ui.add(egui::ProgressBar::new(part).desired_height(5.0).fill(pal.accent));
            ui.add_space(4.0);
        }
        let (mut toggle, mut remove) = (None, None);
        for (i, checked, text) in &items {
            ui.horizontal(|ui| {
                let mut on = *checked;
                if ui.checkbox(&mut on, text.as_str()).changed() {
                    toggle = Some((*i, on));
                }
                if crate::widgets::icon_button(ui, "×", tr(lang, "remove")).clicked() {
                    remove = Some(*i);
                }
            });
        }
        let r = ui.add(
            egui::TextEdit::singleline(&mut card.new_item)
                .hint_text(RichText::new(tr(lang, "card_add_item")).color(pal.text_faint))
                .desired_width(f32::INFINITY),
        );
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

const LABELS: [&str; 2] = ["Étiquettes", "Labels"];
const DUE: [&str; 3] = ["Échéance", "Due date", "Due"];
const START: [&str; 3] = ["Début", "Start date", "Start"];
const FILES: [&str; 2] = ["Pièces jointes", "Attachments"];

/// A start date is not a deadline.
pub(super) fn is_start(p: &Property) -> bool {
    START.contains(&p.name.as_str())
}

/// The field holding the deadline: one named as such, else the only other date.
pub(crate) fn due_prop(schema: &database::Schema) -> Option<&Property> {
    let dates = || schema.properties.iter().filter(|p| p.kind == PropKind::Date && !is_start(p));
    dates().find(|p| DUE.contains(&p.name.as_str())).or_else(|| dates().next())
}

/// Add a standard field to the board, the first time it is used.
fn new_field(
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

fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(13.0).strong());
    ui.add_space(4.0);
}

fn values_of(ws: &Workspace, db: &str, rid: &str, p: &Property) -> Vec<String> {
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

/// How often the card comes back once completed.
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
    let choices =
        [("", "repeat_never"), ("daily", "repeat_daily"), ("weekly", "repeat_weekly"), ("monthly", "repeat_monthly")];
    let shown = choices.iter().find(|(value, _)| *value == current).map_or("repeat_never", |(_, key)| key);
    let mut picked = None;
    let title = RichText::new(format!("{}…", tr(lang, shown))).size(12.5).color(pal.text_secondary);
    ui.menu_button(title, |ui| {
        for (value, key) in choices {
            if ui.selectable_label(current == value, tr(lang, key)).clicked() {
                picked = Some(value);
                ui.close();
            }
        }
    });
    if let Some(value) = picked {
        if let Some(row) = ws.dbs.get_mut(db).and_then(|d| d.rows.get_mut(rid)) {
            row.meta.repeat = value.to_string();
            row.touch();
        }
        if let Err(e) = ws.save_row(db, rid) {
            actions.push(DbAction::Error(e.to_string()));
        }
    }
}

/// Put a card away, or bring it back.
pub(super) fn set_archived(ws: &mut Workspace, db: &str, rid: &str, archived: bool, actions: &mut Vec<DbAction>) {
    if let Some(row) = ws.dbs.get_mut(db).and_then(|d| d.rows.get_mut(rid)) {
        row.meta.archived = archived;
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
fn add_label(ws: &mut Workspace, db: &str, rid: &str, pid: &str, name: &str, actions: &mut Vec<DbAction>) {
    if let Some(p) = ws.dbs.get_mut(db).and_then(|d| d.schema.properties.iter_mut().find(|p| p.id == pid)) {
        if p.option(name).is_none() {
            let color = COLORS[(p.options.len() + 1) % COLORS.len()].to_string();
            p.options.push(database::SelectOption { name: name.to_string(), color, group: None });
            save_schema(ws, db, actions);
        }
    }
    let Some(p) = ws.dbs[db].schema.prop(pid).cloned() else { return };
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
    if let (Some(p), Some(mut date)) = (prop, current) {
        ui.horizontal(|ui| {
            let before = date;
            ui.add(
                egui_extras::DatePickerButton::new(&mut date)
                    .id_salt(&format!("card-date-{}", p.id))
                    .show_icon(false)
                    .calendar_week(false),
            );
            if date != before {
                next = Some(PropValue::Date(date.to_string()));
            }
            if crate::widgets::icon_button(ui, "×", tr(lang, "clear")).clicked() {
                next = Some(PropValue::Empty);
            }
        });
    }
    ui.horizontal_wrapped(|ui| {
        for (key, days) in [("card_today", 0), ("card_tomorrow", 1), ("card_next_week", 7)] {
            let day = today.checked_add(jiff::Span::new().days(days)).unwrap_or(today);
            let text = RichText::new(tr(lang, key)).size(12.5).color(pal.text_secondary);
            if ui.add(egui::Button::selectable(current == Some(day), text)).clicked() {
                next = Some(PropValue::Date(day.to_string()));
            }
        }
    });
    if let Some(value) = next {
        let prop = prop.cloned().or_else(|| new_field(ws, db, PropKind::Date, names, lang, actions));
        if let Some(p) = prop {
            set_row_value(ws, db, rid, &p, value, actions);
        }
    }
}

/// The round mark next to the title: done or not.
fn complete_circle(
    ui: &mut Ui,
    ws: &mut Workspace,
    db: &str,
    rid: &str,
    gprop: &Property,
    pal: &Palette,
    lang: Lang,
    actions: &mut Vec<DbAction>,
) {
    let in_group = |g: StatusGroup| gprop.options.iter().find(|o| o.group.unwrap_or(StatusGroup::ToDo) == g);
    let Some(complete) = in_group(StatusGroup::Complete) else { return };
    let current = values_of(ws, db, rid, gprop);
    let done = current.iter().any(|v| gprop.option(v).is_some_and(|o| o.group == Some(StatusGroup::Complete)));
    let (rect, r) = ui.allocate_exact_size(egui::Vec2::splat(24.0), Sense::click());
    crate::widgets::a11y(&r, tr(lang, "card_complete"));
    let center = rect.center();
    if done {
        ui.painter().circle_filled(center, 10.0, pal.accent);
        let points = [(-4.5, 0.0), (-1.2, 3.4), (4.8, -3.2)].map(|(x, y)| center + egui::vec2(x, y));
        ui.painter().line(points.to_vec(), Stroke::new(1.8, pal.bg));
    } else {
        let color = if r.hovered() { pal.accent } else { pal.text_faint };
        ui.painter().circle_stroke(center, 10.0, Stroke::new(1.5, color));
    }
    if r.on_hover_text(tr(lang, "card_complete")).clicked() {
        let target = if done { in_group(StatusGroup::ToDo) } else { Some(complete) };
        if let Some(o) = target {
            set_row_value(ws, db, rid, gprop, PropValue::Select(o.name.clone()), actions);
        }
    }
}

fn title_of(ws: &Workspace, db: &str, rid: &str, lang: Lang) -> String {
    match ws.dbs[db].rows.get(rid) {
        Some(r) if !r.meta.title.is_empty() => r.meta.title.clone(),
        _ => tr(lang, "untitled").to_string(),
    }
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
    let (mut go_to, mut remove, mut add) = (None, None, None);
    ui.label(RichText::new(tr(lang, "card_links")).strong());
    let depends = depends_on(ws, db, rid);
    ui.horizontal_wrapped(|ui| {
        ui.label(small(tr(lang, "card_depends"), pal));
        for other in &depends {
            if ui.link(title_of(ws, db, other, lang)).clicked() {
                go_to = Some(other.clone());
            }
            if crate::widgets::icon_button(ui, "×", tr(lang, "remove")).clicked() {
                remove = Some(other.clone());
            }
        }
        ui.menu_button(format!("+  {}", tr(lang, "card_link")), |ui| {
            let mut others: Vec<(String, String)> = ws.dbs[db]
                .live_rows()
                .map(|r| r.meta.id.clone())
                .filter(|id| id != rid && !depends.contains(id) && !waits_for(ws, db, id, rid))
                .map(|id| (title_of(ws, db, &id, lang), id))
                .collect();
            others.sort_by_key(|(title, _)| title.to_lowercase());
            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                for (title, id) in others {
                    if ui.button(title).clicked() {
                        add = Some(id);
                        ui.close();
                    }
                }
            });
        });
    });
    let blocks = blocks_of(ws, db, rid);
    if !blocks.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label(small(tr(lang, "card_blocks"), pal));
            for other in &blocks {
                if ui.link(title_of(ws, db, other, lang)).clicked() {
                    go_to = Some(other.clone());
                }
            }
        });
    }
    if let Some(other) = remove {
        set_dependency(ws, db, rid, &other, false, lang, actions);
    }
    if let Some(other) = add {
        set_dependency(ws, db, rid, &other, true, lang, actions);
    }
    go_to
}

#[cfg(test)]
mod tests {
    use super::*;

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
