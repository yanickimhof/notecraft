//! The board view: cards in columns, filtered by project and ordered by hand.

use super::links::{depends_on, depends_prop};
use super::*;
use crate::icons::Icon;
use eframe::egui::{Rect, Stroke, StrokeKind};
use notecraft_core::card_time::format_duration;
use notecraft_core::database::StatusGroup;

const CARD_WIDTH: f32 = 236.0;

/// The ground of a column of cards.
pub(super) fn column_fill(pal: &Palette) -> Color32 {
    if pal.dark { Color32::from_rgb(0x20, 0x20, 0x20) } else { Color32::from_rgb(0xF6, 0xF5, 0xF4) }
}

/// A card sits above its column: lighter than it in both themes.
pub(super) fn card_fill(pal: &Palette) -> Color32 {
    if pal.dark { Color32::from_rgb(0x2A, 0x2A, 0x2A) } else { pal.popup_bg }
}

/// A card let go over a column.
/// A column held by its title.
struct ColumnDrag(String);

/// What the right click on a card offers.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum CardPick {
    Open,
    Done,
    Priority(Option<u8>),
    Due(i64),
    Duplicate,
    Archive,
    Trash,
}

fn card_menu(ui: &mut Ui, pal: &Palette, lang: Lang, done: bool, locked: bool) -> Option<CardPick> {
    let mut pick = None;
    let mut item = |ui: &mut Ui, text: RichText, what: CardPick| {
        if ui.button(text).clicked() {
            pick = Some(what);
            ui.close();
        }
    };
    let word = |key: &str| RichText::new(tr(lang, key));
    item(ui, word("open"), CardPick::Open);
    if locked {
        return pick;
    }
    item(ui, word(if done { "card_reopen" } else { "card_complete" }), CardPick::Done);
    ui.menu_button(word("card_priority"), |ui| {
        for level in 0..3u8 {
            item(ui, RichText::new(super::quick::level_name(level, lang)), CardPick::Priority(Some(level)));
        }
        item(ui, word("keys_no_priority"), CardPick::Priority(None));
    });
    item(ui, word("card_today"), CardPick::Due(0));
    item(ui, word("card_tomorrow"), CardPick::Due(1));
    ui.separator();
    item(ui, word("card_duplicate"), CardPick::Duplicate);
    item(ui, word("card_archive"), CardPick::Archive);
    item(ui, word("card_trash").color(pal.danger), CardPick::Trash);
    pick
}

struct Drop {
    row: String,
    /// Group value of the column.
    key: Option<String>,
    /// Cards the column showed.
    column: Vec<String>,
    /// Card it was dropped above, `None` at the bottom.
    before: Option<String>,
}

/// The relation that stands for the project of a card: the first one pointing to another database.
fn project_prop<'a>(schema: &'a database::Schema, db: &str) -> Option<&'a Property> {
    schema.properties.iter().find(|p| p.kind == PropKind::Relation && p.relation_db.as_deref().is_some_and(|t| t != db))
}

fn linked(ws: &Workspace, db: &str, rid: &str, p: &Property) -> Vec<String> {
    match ws.dbs[db].rows[rid].value(p) {
        PropValue::Multi(ids) => ids,
        _ => Vec::new(),
    }
}

/// Text and urgency of a due date: 2 late, 1 today or tomorrow, 0 later.
fn due_label(date: &str, today: jiff::civil::Date, done: bool, lang: Lang) -> Option<(String, u8)> {
    let day: jiff::civil::Date = date.get(..10)?.parse().ok()?;
    let short = super::card::day_text(day, today, lang);
    Some(if done {
        (short, 0)
    } else if day < today {
        (format!("{} · {short}", tr(lang, "due_late")), 2)
    } else {
        let soon = day == today || Some(day) == today.tomorrow().ok();
        (short, u8::from(soon))
    })
}

fn is_done(ws: &Workspace, db: &str, rid: &str, status: Option<&Property>) -> bool {
    status.is_some_and(|p| database::is_complete(p, &ws.dbs[db].rows[rid]))
}

fn progress_bar(ui: &mut Ui, pal: &Palette, done: usize, total: usize, width: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 4.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(2), pal.border);
    let mut fill = rect;
    fill.set_width(rect.width() * done as f32 / total.max(1) as f32);
    ui.painter().rect_filled(fill, CornerRadius::same(2), pal.accent);
}

impl DbUi {
    pub(super) fn board(
        &mut self,
        ui: &mut Ui,
        ws: &mut Workspace,
        db: &str,
        view: &View,
        pal: &Palette,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) {
        if let Err(e) = crate::tasks::renew(ws, db) {
            actions.push(DbAction::Error(e.to_string()));
        }
        let schema = ws.dbs[db].schema.clone();
        let Some(gprop) = database::group_prop(&schema, view).cloned() else {
            ui.label(small(tr(lang, "group"), pal));
            return;
        };
        let mut groups = database::query(&ws.dbs[db], view);
        let project = project_prop(&schema, db).cloned();
        let status = schema.properties.iter().find(|p| p.kind == PropKind::Status).cloned();
        let key = (db.to_string(), view.id.clone());
        let picked =
            project.as_ref().and_then(|p| self.project_bar(ui, ws, db, &key, p, &groups, &status, pal, lang, actions));
        if let (Some(p), Some(id)) = (&project, &picked) {
            for g in &mut groups {
                g.rows.retain(|rid| linked(ws, db, rid, p).contains(id));
            }
        }
        // the project bar above already says it for a picked project
        let progress = database::board_progress(ws.dbs[db].live_rows(), status.as_ref()).filter(|_| picked.is_none());
        self.search_bar(ui, ws, db, &key, &mut groups, &gprop, &schema, progress, pal, lang);
        let visible = schema.visible_props(view);
        let dates: Vec<Property> = visible
            .iter()
            .filter(|p| p.kind == PropKind::Date && !super::card::is_start(p))
            .map(|p| (*p).clone())
            .collect();
        let props: Vec<Property> = visible
            .into_iter()
            .filter(|p| depends_prop(&schema, db).is_none_or(|d| d.id != p.id))
            .filter(|p| p.kind != PropKind::Title && p.id != gprop.id && project.as_ref().is_none_or(|d| d.id != p.id))
            .filter(|p| super::quick::priority_prop(&schema).is_none_or(|q| q.id != p.id))
            .cloned()
            .collect();
        let today = jiff::ZonedDateTime::now().date();
        // how many cards wait for each one, counted once and not again for every card
        let mut waited_for: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        if depends_prop(&schema, db).is_some() {
            for r in ws.dbs[db].live_rows() {
                for d in depends_on(ws, db, &r.meta.id) {
                    *waited_for.entry(d).or_default() += 1;
                }
            }
        }
        let mut dropped_card: Option<Drop> = None;
        let mut ticked: Option<String> = None;
        let mut menu_pick: Option<(String, CardPick)> = None;
        let board_locked = ws.is_locked(&DocId::Database(db.to_string()));
        let mut to_archive: Vec<String> = Vec::new();
        let mut moved_column: Option<(String, Option<String>)> = None;
        let keys: Vec<String> = groups.iter().filter_map(|g| g.key.clone()).collect();
        let column_bg = column_fill(pal);
        let mut under = false;
        // every column is as tall as the fullest one, measured on the frame before
        let height_id = Id::unique(("board-height", db, &view.id));
        let level: f32 = ui.data(|d| d.get_temp(height_id)).unwrap_or(160.0);
        let mut tallest = 160.0_f32;
        egui::ScrollArea::horizontal().id_salt(("board", db, &view.id)).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                for g in &groups {
                    if g.key.is_none() && g.rows.is_empty() {
                        continue;
                    }
                    let frame = egui::Frame::NONE
                        .inner_margin(egui::Margin::same(8))
                        .corner_radius(CornerRadius::same(crate::theme::RADIUS_BOX))
                        .fill(column_bg);
                    let mut places: Vec<(String, Rect)> = Vec::new();
                    // read before the drop zone below, which empties whatever is released over it
                    let held = egui::DragAndDrop::payload::<ColumnDrag>(ui.ctx());
                    let (column, dropped) = ui.dnd_drop_zone::<CardDrag, ()>(frame, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(CARD_WIDTH + 26.0);
                            let typing = self
                                .renaming
                                .as_ref()
                                .is_some_and(|(v, old, _)| *v == view.id && g.key.as_ref() == Some(old));
                            if typing {
                                self.list_name_field(ui, ws, db, &gprop, actions);
                            }
                            let header = ui.horizontal(|ui| {
                                if typing {
                                    return;
                                }
                                ui.style_mut().interaction.selectable_labels = false;
                                ui.add_space(4.0);
                                let option = g.key.as_deref().and_then(|k| gprop.option(k));
                                if let Some(o) = option {
                                    let (dot, _) = ui.allocate_exact_size(Vec2::new(8.0, 18.0), Sense::hover());
                                    ui.painter().circle_filled(dot.center(), 4.0, pal.option_tokens(&o.color).2);
                                }
                                if let Some(name) = g.key.as_deref() {
                                    ui.label(RichText::new(name).size(13.0).strong().color(pal.text));
                                    ui.label(small(&g.rows.len().to_string(), pal));
                                } else {
                                    ui.label(RichText::new(tr(lang, "no_list")).size(13.0).color(pal.text_secondary));
                                    ui.label(small(&g.rows.len().to_string(), pal));
                                }
                                ui.allocate_space(egui::vec2(ui.available_width(), 0.0));
                            });
                            // the title is the handle of the column
                            if let Some(key) = g.key.as_ref().filter(|_| gprop.kind.has_options() && !typing) {
                                let id = Id::unique(("column", db, &view.id, key));
                                let r = ui.interact(header.response.rect, id, Sense::click_and_drag());
                                crate::widgets::a11y(&r, &format!("{}: {key}", tr(lang, "card_list")));
                                r.context_menu(|ui| {
                                    super::cells::option_menu(ui, ws, db, &gprop, key, pal, lang, actions)
                                });
                                if r.clicked() {
                                    self.renaming = Some((view.id.clone(), key.clone(), key.clone()));
                                }
                                if r.dragged() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                                    r.dnd_set_drag_payload(ColumnDrag(key.clone()));
                                } else {
                                    r.on_hover_cursor(egui::CursorIcon::Grab);
                                }
                            }
                            ui.add_space(6.0);
                            for rid in &g.rows {
                                let id = Id::unique(("card", db, rid, g.key.clone()));
                                let dragging = ui.ctx().is_being_dragged(id);
                                // a card scrolled out of sight only keeps its place: large boards stay fluid
                                let size_id = id.with("size");
                                let size: Option<Vec2> = ui.data(|d| d.get_temp(size_id));
                                if let Some(size) = size.filter(|_| !dragging)
                                    && !ui.is_rect_visible(Rect::from_min_size(ui.cursor().min, size))
                                {
                                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                                    places.push((rid.clone(), rect));
                                    let chosen = self.cursor.as_ref().is_some_and(|(d, r)| d == db && r == rid);
                                    if chosen && self.cursor_reveal {
                                        self.cursor_reveal = false;
                                        ui.scroll_to_rect(rect, None);
                                    }
                                    ui.add_space(4.0);
                                    continue;
                                }
                                let body = |ui: &mut Ui| {
                                    let r = egui::Frame::NONE
                                        .fill(card_fill(pal))
                                        .stroke(Stroke::new(1.0, pal.border))
                                        .corner_radius(CornerRadius::same(crate::theme::RADIUS_BOX))
                                        .shadow(egui::epaint::Shadow {
                                            offset: [0, 2],
                                            blur: 8,
                                            spread: 0,
                                            color: Color32::from_black_alpha(if pal.dark { 70 } else { 16 }),
                                        })
                                        .inner_margin(egui::Margin::same(12))
                                        .show(ui, |ui| {
                                            ui.vertical(|ui| {
                                                ui.set_width(CARD_WIDTH);
                                                // selectable text would take the click meant for the card
                                                ui.style_mut().interaction.selectable_labels = false;
                                                ui.spacing_mut().item_spacing.y = 6.0;
                                                let row = &ws.dbs[db].rows[rid];
                                                let labels = super::card::labels_prop(&schema, &gprop.id);
                                                if let Some(p) = &project {
                                                    let names = ws.display_value(db, row, p);
                                                    if !names.is_empty() {
                                                        ui.label(small(&names, pal));
                                                    }
                                                }
                                                let title = if row.meta.title.is_empty() {
                                                    tr(lang, "untitled")
                                                } else {
                                                    &row.meta.title
                                                };
                                                let icon = if row.meta.icon.is_empty() {
                                                    String::new()
                                                } else {
                                                    format!("{} ", row.meta.icon)
                                                };
                                                ui.horizontal_top(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 5.0;
                                                    if let Some(p) = labels {
                                                        label_dots(ui, p, &row.value(p), pal);
                                                    }
                                                    let level = super::quick::level_of(&schema, row);
                                                    let text = format!("{icon}{title}");
                                                    let text = super::quick::titled(level, &text, 14.0, pal);
                                                    ui.add(egui::Label::new(text).wrap());
                                                });
                                                // the due date of a card: its first date that is filled in
                                                let due =
                                                    dates.iter().find(|p| matches!(row.value(p), PropValue::Date(_)));
                                                for p in props
                                                    .iter()
                                                    .filter(|p| due.is_none_or(|d| d.id != p.id))
                                                    .filter(|p| labels.is_none_or(|l| l.id != p.id))
                                                {
                                                    show_value_readonly(ui, ws, db, rid, p, pal);
                                                }
                                                let date = due.and_then(|p| match row.value(p) {
                                                    PropValue::Date(d) => {
                                                        let done = is_done(ws, db, rid, status.as_ref());
                                                        due_label(&d, today, done, lang).map(|(text, urgency)| {
                                                            match super::card::time_in(&d) {
                                                                Some(t) => (format!("{text} {t}"), urgency),
                                                                None => (text, urgency),
                                                            }
                                                        })
                                                    }
                                                    _ => None,
                                                });
                                                let waiting = depends_on(ws, db, rid)
                                                    .iter()
                                                    .filter(|d| !is_done(ws, db, d, status.as_ref()))
                                                    .count();
                                                let blocking = waited_for.get(rid).copied().unwrap_or(0);
                                                let tasks = database::checklist(&row.blocks);
                                                let done_card = is_done(ws, db, rid, status.as_ref());
                                                let by_hand = usize::from(row.meta.progress).min(100);
                                                let repeats = !row.meta.repeat.is_empty();
                                                let reminds = !row.meta.reminder.is_empty();
                                                let minutes = row.meta.duration;
                                                if date.is_some()
                                                    || tasks.is_some()
                                                    || waiting + blocking > 0
                                                    || repeats
                                                    || reminds
                                                    || minutes > 0
                                                {
                                                    ui.horizontal_wrapped(|ui| {
                                                        ui.spacing_mut().item_spacing.x = 10.0;
                                                        let faint = pal.text_secondary;
                                                        if let Some((text, urgency)) = &date {
                                                            let color = match urgency {
                                                                2 => pal.danger,
                                                                1 => pal.text,
                                                                _ => faint,
                                                            };
                                                            // the red date says it is late
                                                            let short =
                                                                text.rsplit(" · ").next().unwrap_or(text.as_str());
                                                            meta(ui, Icon::Calendar, short, color, text, pal);
                                                        }
                                                        if let Some((done, total)) = tasks {
                                                            let text = format!("{done}/{total}");
                                                            meta(ui, Icon::Check, &text, faint, &text, pal);
                                                        }
                                                        if waiting > 0 {
                                                            let label =
                                                                format!("{} · {waiting}", tr(lang, "card_waiting"));
                                                            let color = pal.option_tokens("orange").1;
                                                            let n = waiting.to_string();
                                                            meta(ui, Icon::Clock, &n, color, &label, pal);
                                                        }
                                                        if blocking > 0 {
                                                            let label =
                                                                format!("{} · {blocking}", tr(lang, "card_blocks"));
                                                            let n = blocking.to_string();
                                                            meta(ui, Icon::Link, &n, faint, &label, pal);
                                                        }
                                                        if minutes > 0 {
                                                            ui.label(small(&format_duration(minutes), pal));
                                                        }
                                                        if repeats {
                                                            let label =
                                                                super::card::repeat_label(lang, &row.meta.repeat);
                                                            meta(ui, Icon::Repeat, "", faint, &label, pal);
                                                        }
                                                        if reminds {
                                                            meta(ui, Icon::Bell, "", faint, &row.meta.reminder, pal);
                                                        }
                                                    });
                                                }
                                                // a thin line: how far the card has gone
                                                let part = match tasks {
                                                    Some((done, total)) => Some((done, total)),
                                                    None => (by_hand > 0 && !done_card).then_some((by_hand, 100)),
                                                };
                                                if let Some((done, total)) = part {
                                                    thin_bar(ui, pal, done, total);
                                                }
                                            })
                                        });
                                    r.response.rect
                                };
                                // a card in the hand floats under the pointer
                                let rect = if dragging {
                                    let layer = egui::LayerId::new(egui::Order::Tooltip, id);
                                    let ghost = ui.scope_builder(egui::UiBuilder::new().layer_id(layer), body);
                                    if let Some(p) = ui.ctx().pointer_interact_pos() {
                                        let delta = p - ghost.response.rect.center();
                                        let shift = egui::emath::TSTransform::from_translation(delta);
                                        ui.ctx().transform_layer_shapes(layer, shift);
                                    }
                                    ghost.inner
                                } else {
                                    ui.scope(body).inner
                                };
                                ui.data_mut(|d| d.insert_temp(size_id, rect.size()));
                                // one widget for both gestures: a click opens the card, a drag carries it
                                let card = ui.interact(rect, id, Sense::click_and_drag());
                                card.dnd_set_drag_payload(CardDrag { row: rid.clone() });
                                if card.hovered() && !dragging {
                                    ui.painter().rect_stroke(
                                        card.rect,
                                        CornerRadius::same(crate::theme::RADIUS_BOX),
                                        Stroke::new(1.0, pal.text_faint),
                                        StrokeKind::Inside,
                                    );
                                }
                                places.push((rid.clone(), rect));
                                if card.clicked() {
                                    let keys = ui.input(|i| i.modifiers);
                                    if keys.command {
                                        self.toggle_selected(db, rid);
                                    } else if keys.shift && self.is_selecting(db) {
                                        self.select_through(db, &g.rows, rid);
                                    } else {
                                        self.selected.1.clear();
                                        self.open_card(ws, db, rid);
                                    }
                                }
                                if self.is_selected(db, rid) {
                                    ui.painter().rect(
                                        rect,
                                        CornerRadius::same(crate::theme::RADIUS_BOX),
                                        pal.accent.gamma_multiply(0.12),
                                        Stroke::new(2.0, pal.accent),
                                        StrokeKind::Outside,
                                    );
                                }
                                let locked = board_locked || ws.is_locked(&DocId::Row(db.to_string(), rid.clone()));
                                let done = is_done(ws, db, rid, status.as_ref());
                                card.context_menu(|ui| {
                                    if let Some(pick) = card_menu(ui, pal, lang, done, locked) {
                                        menu_pick = Some((rid.clone(), pick));
                                    }
                                });
                                // the card under a moving pointer is the one the keys act on
                                if card.hovered() && ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
                                    self.cursor = Some((db.to_string(), rid.clone()));
                                    self.cursor_by_mouse = true;
                                }
                                under |= ui.rect_contains_pointer(rect)
                                    && self.cursor.as_ref().is_some_and(|(_, r)| r == rid);
                                let title = &ws.dbs[db].rows[rid].meta.title;
                                let open_card = !dragging && !is_done(ws, db, rid, status.as_ref());
                                if open_card && super::card::corner_mark(ui, rect, id, title, pal, lang) {
                                    ticked = Some(rid.clone());
                                }
                                if self.cursor.as_ref().is_some_and(|(d, r)| d == db && r == rid) {
                                    if self.cursor_reveal {
                                        self.cursor_reveal = false;
                                        ui.scroll_to_rect(rect, None);
                                    }
                                    if !card.hovered() {
                                        ui.painter().rect_stroke(
                                            rect,
                                            CornerRadius::same(crate::theme::RADIUS_BOX),
                                            Stroke::new(2.0, pal.accent),
                                            StrokeKind::Outside,
                                        );
                                    }
                                }
                                ui.add_space(4.0);
                            }
                            let column = (view.id.clone(), g.key.clone());
                            let finished = g.key.as_ref().and_then(|k| gprop.option(k)).and_then(|o| o.group)
                                == Some(StatusGroup::Complete);
                            if finished
                                && !g.rows.is_empty()
                                && self.show_archived.as_ref() != Some(&key)
                                && ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(tr(lang, "board_archive_done"))
                                                .size(13.0)
                                                .color(pal.text_secondary),
                                        )
                                        .frame_when_inactive(false),
                                    )
                                    .clicked()
                            {
                                to_archive = g.rows.clone();
                            }
                            if self.composer.as_ref() == Some(&column) {
                                let mut wanted = self.composer_field(ui, pal, lang).map(|title| (title, None));
                                if self.composer.is_some()
                                    && let Some(picked) = self.composer_extras(ui, ws, db, pal, lang)
                                {
                                    let title = std::mem::take(&mut self.composer_text).trim().to_string();
                                    wanted = Some((title, Some(picked)));
                                    self.composer = None;
                                }
                                if let Some((title, template)) = wanted {
                                    let group = Some((gprop.id.clone(), g.key.clone()));
                                    let project = project.as_ref().zip(picked.as_ref());
                                    let template = template.as_deref();
                                    if !self.add_card(ws, db, &view.id, group, &title, template, project, lang, actions)
                                    {
                                        self.composer = Some(column.clone());
                                        self.composer_text = title;
                                    }
                                }
                            } else {
                                let add = ui.add(
                                    egui::Button::new(
                                        RichText::new(format!("+  {}", tr(lang, "new_row")))
                                            .size(13.0)
                                            .color(pal.text_secondary),
                                    )
                                    .frame_when_inactive(false),
                                );
                                if add.clicked() {
                                    self.composer = Some(column);
                                    self.composer_text.clear();
                                    self.composer_focus = true;
                                }
                            }
                            let filled = ui.min_rect().height();
                            tallest = tallest.max(filled);
                            ui.add_space((level - filled).max(0.0));
                        })
                        .inner
                    });
                    // where a column held over this one would land: before it or after it
                    if let (Some(held), Some(key), Some(p)) = (held, &g.key, ui.input(|i| i.pointer.interact_pos())) {
                        let rect = column.response.rect;
                        if rect.contains(p) {
                            let after = p.x > rect.center().x;
                            let x = if after { rect.max.x + 6.0 } else { rect.min.x - 6.0 };
                            ui.painter().vline(x, rect.y_range(), Stroke::new(3.0, pal.accent));
                            if ui.input(|i| i.pointer.any_released()) {
                                let next = keys.iter().skip_while(|k| *k != key).nth(1).cloned();
                                let before = if after { next } else { Some(key.clone()) };
                                moved_column = Some((held.0.clone(), before));
                            }
                        }
                    }
                    // where a card held over this column would land
                    let holding = egui::DragAndDrop::has_payload_of_type::<CardDrag>(ui.ctx());
                    let pointer = ui.input(|i| i.pointer.interact_pos());
                    let over = pointer.filter(|p| column.response.rect.contains(*p));
                    let before = over.and_then(|p| places.iter().find(|(_, r)| r.center().y > p.y));
                    if view.sorts.is_empty() && holding && over.is_some() {
                        let y = before.map(|(_, r)| r.min.y - 4.0).or(places.last().map(|(_, r)| r.max.y + 4.0));
                        if let Some(y) = y {
                            let x = column.response.rect.x_range().shrink(10.0);
                            ui.painter().hline(x, y, Stroke::new(2.0, pal.accent));
                        }
                    }
                    if let Some(p) = dropped {
                        let before = before.map(|(id, _)| id.clone());
                        dropped_card =
                            Some(Drop { row: p.row.clone(), key: g.key.clone(), column: g.rows.clone(), before });
                    }
                }
                if gprop.kind.has_options() {
                    self.add_list(ui, ws, db, &gprop, pal, lang, actions);
                }
            });
        });
        if (tallest - level).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(height_id, tallest));
            ui.ctx().request_repaint();
        }
        // a card reached by the pointer is let go with it: no key changes a card no longer pointed at
        if self.cursor_by_mouse && !under && self.cursor.as_ref().is_some_and(|(d, _)| d == db) {
            self.cursor = None;
        }
        if let Some(rid) = ticked {
            self.remember(ws, db, &rid, "done_completed");
            super::keys::toggle_done(ws, db, &rid, actions);
        }
        if let Some((rid, pick)) = menu_pick {
            // on one of several picked cards, the choice is for all of them
            if pick != CardPick::Open && self.is_selected(db, &rid) {
                self.pick_selected(ws, db, pick, lang, actions);
            } else {
                self.card_pick(ws, db, &rid, pick, lang, actions);
            }
        }
        self.keep_selected(db, &groups);
        let ordered = super::card::in_board_order(&gprop, Some(view));
        self.board_keys(ui, ws, db, view, &groups, &gprop, lang, actions);
        self.keys_help(ui.ctx(), pal, lang);
        self.selection_bar(ui.ctx(), ws, db, &gprop, pal, lang, actions);
        self.card_dialog(ui.ctx(), ws, db, &ordered, pal, lang, actions);
        for rid in to_archive {
            super::card::set_archived(ws, db, &rid, true, actions);
        }
        if let Some((moved, before)) = moved_column
            && before.as_deref() != Some(moved.as_str())
        {
            let columns = database::move_card(&keys, &keys, &moved, before.as_deref());
            edit_view(ws, db, &view.id, actions, |v| v.columns = columns);
        }
        let Some(Drop { row: rid, key, column, before }) = dropped_card else { return };
        if view.sorts.is_empty() && before.as_deref() != Some(rid.as_str()) {
            let shown = database::sorted_rows(&ws.dbs[db], view);
            let mut order = database::move_card(&shown, &column, &rid, before.as_deref());
            // cards hidden by the view's filter keep their rank
            order.extend(view.order.iter().filter(|id| !shown.contains(id)).cloned());
            edit_view(ws, db, &view.id, actions, |v| v.order = order);
        }
        if !column.contains(&rid) {
            set_row_value(ws, db, &rid, &gprop, group_value(&gprop, key), actions);
        }
    }

    /// The title of a column while it is renamed: Enter or a click elsewhere keeps it, Escape does not.
    fn list_name_field(
        &mut self,
        ui: &mut Ui,
        ws: &mut Workspace,
        db: &str,
        gprop: &Property,
        actions: &mut Vec<DbAction>,
    ) {
        let Some((_, old, text)) = &mut self.renaming else { return };
        let r = ui.add(egui::TextEdit::singleline(text).hint_text(old.as_str()).desired_width(f32::INFINITY));
        if !r.lost_focus() {
            if !r.has_focus() {
                r.request_focus();
            }
            return;
        }
        let (old, new) = (old.clone(), text.trim().to_string());
        self.renaming = None;
        if !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            super::cells::rename_option(ws, db, gprop, &old, &new, actions);
        }
    }

    /// A field to find cards by title or label, and the switch to the archived ones.
    #[allow(clippy::too_many_arguments)]
    fn search_bar(
        &mut self,
        ui: &mut Ui,
        ws: &Workspace,
        db: &str,
        key: &(String, String),
        groups: &mut [database::Group],
        gprop: &Property,
        schema: &database::Schema,
        progress: Option<(usize, usize, usize)>,
        pal: &Palette,
        lang: Lang,
    ) {
        let rows = &ws.dbs[db].rows;
        let put_away = groups.iter().flat_map(|g| &g.rows).filter(|r| rows[*r].meta.archived).count();
        let mut showing = self.show_archived.as_ref() == Some(key) && put_away > 0;
        let mut text = self.board_search.get(key).cloned().unwrap_or_default();
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut text)
                    .hint_text(RichText::new(tr(lang, "board_search")).color(pal.text_faint))
                    .margin(egui::Margin::symmetric(10, 5))
                    .desired_width(220.0),
            );
            if !text.is_empty() && ui.link(tr(lang, "clear")).clicked() {
                text.clear();
            }
            let keys = ui.add(
                egui::Button::new(RichText::new("?").size(13.0).color(pal.text_faint))
                    .frame(false)
                    .min_size(egui::vec2(22.0, 22.0)),
            );
            crate::widgets::a11y(&keys, tr(lang, "keys_title"));
            if keys.on_hover_text(tr(lang, "keys_title")).clicked() {
                self.keys_shown = true;
            }
            if put_away > 0 {
                let label = if showing {
                    tr(lang, "board_back").to_string()
                } else {
                    format!("{} ({put_away})", tr(lang, "board_archived"))
                };
                if ui.link(RichText::new(label).size(13.0)).clicked() {
                    showing = !showing;
                }
            }
            // one measure, in words; the bar also counts the cards partly done
            if let Some((percent, done, total)) = progress {
                ui.add_space(16.0);
                progress_bar(ui, pal, percent, 100, 140.0);
                let text = format!("{done} {} {total} {}", tr(lang, "board_of"), tr(lang, "board_progress"));
                ui.label(small(&text, pal)).on_hover_text(format!("{percent}%"));
            }
        });
        self.show_archived = match showing {
            true => Some(key.clone()),
            false => self.show_archived.take().filter(|k| k != key),
        };
        let needle = text.trim().to_lowercase();
        let labels = super::card::labels_prop(schema, &gprop.id);
        for g in groups {
            g.rows.retain(|rid| {
                let row = &rows[rid];
                let found = needle.is_empty()
                    || row.meta.title.to_lowercase().contains(&needle)
                    || labels.is_some_and(|p| row.value(p).display().to_lowercase().contains(&needle));
                row.meta.archived == showing && found
            });
        }
        self.board_search.insert(key.clone(), text);
        ui.add_space(8.0);
    }

    /// The button after the last column that adds a list (an option of the grouping property).
    #[allow(clippy::too_many_arguments)]
    fn add_list(
        &mut self,
        ui: &mut Ui,
        ws: &mut Workspace,
        db: &str,
        gprop: &Property,
        pal: &Palette,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) {
        let Some(name) = &mut self.new_list else {
            let add = egui::Button::new(
                RichText::new(format!("+  {}", tr(lang, "board_add_list"))).size(13.0).color(pal.text_secondary),
            );
            if ui.add(add).clicked() {
                self.new_list = Some(String::new());
            }
            return;
        };
        let r = ui.add(
            egui::TextEdit::singleline(name)
                .hint_text(RichText::new(tr(lang, "board_list_name")).color(pal.text_faint))
                .desired_width(CARD_WIDTH)
                .margin(egui::Margin::same(12)),
        );
        if !r.lost_focus() {
            if !r.has_focus() {
                r.request_focus();
            }
            return;
        }
        let name = name.trim().to_string();
        self.new_list = None;
        if name.is_empty() || !ui.input(|i| i.key_pressed(egui::Key::Enter)) || gprop.option(&name).is_some() {
            return;
        }
        let group = (gprop.kind == PropKind::Status).then_some(StatusGroup::InProgress);
        if let Some(p) = ws.dbs.get_mut(db).and_then(|d| d.schema.properties.iter_mut().find(|p| p.id == gprop.id)) {
            p.options.push(database::SelectOption { name, color: "gray".into(), group });
        }
        save_schema(ws, db, actions);
    }

    /// The title field at the bottom of a column. Returns a title to turn into a card: on Enter the
    /// field stays for the next one, on Escape or a click elsewhere it goes away.
    fn composer_field(&mut self, ui: &mut Ui, pal: &Palette, lang: Lang) -> Option<String> {
        // it looks like the card it is about to become
        let field = egui::TextEdit::singleline(&mut self.composer_text)
            .hint_text(RichText::new(tr(lang, "card_title")).color(pal.text_faint))
            .frame(
                egui::Frame::NONE
                    .fill(card_fill(pal))
                    .stroke(Stroke::new(1.0, pal.accent))
                    .corner_radius(CornerRadius::same(crate::theme::RADIUS_BOX))
                    .inner_margin(egui::Margin::same(12)),
            )
            .desired_width(CARD_WIDTH);
        let r = ui.add(field);
        if std::mem::take(&mut self.composer_focus) {
            r.request_focus();
            r.scroll_to_me(None);
        }
        if !r.lost_focus() {
            return None;
        }
        // a click on a template right under the field must not close it first
        let to_template = self.template_area.is_some_and(|area| {
            ui.input(|i| {
                (i.pointer.any_down() || i.pointer.any_released())
                    && i.pointer.interact_pos().is_some_and(|p| area.contains(p))
            })
        });
        if to_template {
            return None;
        }
        let (enter, escape) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
        let title = std::mem::take(&mut self.composer_text).trim().to_string();
        if enter && !title.is_empty() {
            self.composer_focus = true;
        } else {
            self.composer = None;
        }
        (!escape && !title.is_empty()).then_some(title)
    }

    /// Under the new card field: what was understood, and the templates of the board.
    /// Returns the template that was clicked.
    fn composer_extras(
        &mut self,
        ui: &mut Ui,
        ws: &mut Workspace,
        db: &str,
        pal: &Palette,
        lang: Lang,
    ) -> Option<String> {
        let today = jiff::ZonedDateTime::now().date();
        let typed = crate::capture::read(&self.composer_text, today, &[]);
        let said = super::quick::understood(&typed, today, pal, lang);
        if !said.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                ui.label(RichText::new(said.join("  ·  ")).size(12.0).color(pal.accent));
            });
        }
        let templates: Vec<(String, String)> =
            ws.dbs.get(db)?.templates.iter().map(|(id, t)| (id.clone(), t.meta.title.clone())).collect();
        if templates.is_empty() {
            self.template_area = None;
            return None;
        }
        let mut picked = None;
        let mut removed = None;
        let area = ui
            .horizontal_wrapped(|ui| {
                ui.set_max_width(CARD_WIDTH + 24.0);
                ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                ui.add_space(8.0);
                ui.label(small(tr(lang, "board_templates"), pal));
                for (id, name) in &templates {
                    let name = if name.is_empty() { tr(lang, "untitled") } else { name };
                    let r = ui.add(egui::Button::new(RichText::new(name).size(12.0).color(pal.text_secondary)));
                    crate::widgets::a11y(&r, &format!("{}: {name}", tr(lang, "templates")));
                    r.context_menu(|ui| {
                        if ui.button(tr(lang, "remove")).clicked() {
                            removed = Some(id.clone());
                            ui.close();
                        }
                    });
                    if r.on_hover_text(tr(lang, "templates")).clicked() {
                        picked = Some(id.clone());
                    }
                }
            })
            .response
            .rect;
        self.template_area = Some(area);
        if let Some(id) = removed {
            super::undo::keep_board(ws, db, "done_removed");
            crate::disk::kept(ws.delete_template(db, &id));
        }
        picked
    }

    /// Add a titled card to a column without leaving the board.
    #[allow(clippy::too_many_arguments)]
    fn add_card(
        &mut self,
        ws: &mut Workspace,
        db: &str,
        view_id: &str,
        group: Option<(String, Option<String>)>,
        line: &str,
        template: Option<&str>,
        project: Option<(&Property, &String)>,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) -> bool {
        let before = actions.len();
        let typed = crate::capture::read(line, jiff::ZonedDateTime::now().date(), &[]);
        let named = template.and_then(|t| ws.dbs.get(db)?.templates.get(t)).map(|t| t.meta.title.clone());
        let title = if typed.title.is_empty() { named.unwrap_or_default() } else { typed.title.clone() };
        let Some(rid) = self.add_row(ws, db, view_id, template, group, actions) else { return false };
        // a new row normally opens as a page: a card stays on its board
        let mut at = 0;
        actions.retain(|a| {
            at += 1;
            at <= before || !matches!(a, DbAction::Open(_))
        });
        if let Some(row) = ws.dbs.get_mut(db).and_then(|d| d.rows.get_mut(&rid)) {
            row.meta.title = title;
            // a card added under a project belongs to it
            if let Some((p, id)) = project {
                row.set_value(p, PropValue::Multi(vec![id.clone()]));
            }
            row.touch();
        }
        if let Err(e) = ws.save_row(db, &rid) {
            actions.push(DbAction::Error(e.to_string()));
        }
        super::quick::apply(ws, db, &rid, &typed, typed.day, lang, actions);
        true
    }

    /// The project chips above a board, with the progress of the picked one. Returns the picked row id.
    #[allow(clippy::too_many_arguments)]
    fn project_bar(
        &mut self,
        ui: &mut Ui,
        ws: &Workspace,
        db: &str,
        key: &(String, String),
        project: &Property,
        groups: &[database::Group],
        status: &Option<Property>,
        pal: &Palette,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) -> Option<String> {
        let target = project.relation_db.clone()?;
        let mut projects: Vec<(String, String)> =
            ws.dbs.get(&target)?.live_rows().map(|r| (r.meta.title.clone(), r.meta.id.clone())).collect();
        projects.sort_by_key(|(title, _)| title.to_lowercase());
        let mut picked = self.board_project.get(key).cloned().filter(|id| projects.iter().any(|(_, p)| p == id));
        ui.horizontal_wrapped(|ui| {
            let chip = |ui: &mut Ui, name: &str, on: bool| {
                let (bg, fg) = if on { (pal.text, pal.bg) } else { (pal.bg, pal.text) };
                ui.add(
                    egui::Button::new(RichText::new(name).size(13.0).color(fg))
                        .fill(bg)
                        .stroke(Stroke::new(1.0, if on { pal.text } else { pal.border }))
                        .corner_radius(CornerRadius::same(crate::theme::RADIUS))
                        .min_size(Vec2::new(0.0, 28.0)),
                )
                .clicked()
            };
            if chip(ui, tr(lang, "board_all"), picked.is_none()) {
                picked = None;
            }
            for (title, id) in &projects {
                let title = if title.is_empty() { tr(lang, "untitled") } else { title };
                if chip(ui, title, picked.as_ref() == Some(id)) {
                    picked = Some(id.clone());
                }
            }
        });
        match &picked {
            Some(id) => {
                self.board_project.insert(key.clone(), id.clone());
                let cards: Vec<&String> = groups
                    .iter()
                    .flat_map(|g| &g.rows)
                    .filter(|rid| linked(ws, db, rid, project).contains(id))
                    .collect();
                let done = cards.iter().filter(|rid| is_done(ws, db, rid, status.as_ref())).count();
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    progress_bar(ui, pal, done, cards.len(), 220.0);
                    let of = tr(lang, "board_of");
                    ui.label(small(&format!("{done} {of} {} {}", cards.len(), tr(lang, "board_progress")), pal));
                    ui.add_space(12.0);
                    if ui.link(tr(lang, "board_open_project")).clicked() {
                        actions.push(DbAction::Open(DocId::Row(target.clone(), id.clone())));
                    }
                });
            }
            None => {
                self.board_project.remove(key);
            }
        }
        ui.add_space(10.0);
        picked
    }
}

/// The labels of a card as dots of their colour before the title; the name shows on hover.
fn label_dots(ui: &mut Ui, labels: &Property, value: &PropValue, pal: &Palette) {
    let chosen = match value {
        PropValue::Multi(v) => v.clone(),
        PropValue::Select(s) => vec![s.clone()],
        _ => return,
    };
    for o in labels.options.iter().filter(|o| chosen.contains(&o.name)) {
        let (rect, r) = ui.allocate_exact_size(egui::vec2(9.0, 18.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 4.0, pal.option_tokens(&o.color).2);
        r.on_hover_text(&o.name);
    }
}

impl DbUi {
    pub(super) fn card_pick(
        &mut self,
        ws: &mut Workspace,
        db: &str,
        rid: &str,
        pick: CardPick,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) {
        match pick {
            CardPick::Open => self.open_card(ws, db, rid),
            CardPick::Done => {
                self.remember(ws, db, rid, "done_completed");
                super::keys::toggle_done(ws, db, rid, actions);
            }
            CardPick::Priority(level) => super::quick::set_priority(ws, db, rid, level, lang, actions),
            CardPick::Due(days) => {
                self.remember(ws, db, rid, "done_dated");
                super::keys::due_in(ws, db, rid, days, lang, actions);
            }
            CardPick::Duplicate => {
                if let Err(e) = ws.duplicate_row(db, rid) {
                    actions.push(DbAction::Error(e.to_string()));
                }
            }
            CardPick::Archive => {
                self.remember(ws, db, rid, "done_archived");
                super::card::set_archived(ws, db, rid, true, actions);
            }
            CardPick::Trash => {
                self.remember(ws, db, rid, "done_trashed");
                if let Err(e) = ws.trash_doc(&DocId::Row(db.to_string(), rid.to_string())) {
                    actions.push(DbAction::Error(e.to_string()));
                }
            }
        }
    }
}

/// One fact about a card: a small icon and, when it helps, a few characters.
pub(super) fn meta(ui: &mut Ui, icon: Icon, text: &str, color: Color32, label: &str, pal: &Palette) {
    let galley = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(12.0), color);
    let width = 13.0 + if text.is_empty() { 0.0 } else { galley.size().x + 4.0 };
    let (rect, r) = ui.allocate_exact_size(egui::vec2(width, 16.0), Sense::hover());
    let at = egui::Rect::from_center_size(rect.left_center() + egui::vec2(6.5, 0.0), Vec2::splat(13.0));
    crate::icons::paint(ui.painter(), at, icon, color, card_fill(pal));
    ui.painter().galley(egui::pos2(rect.left() + 17.0, rect.center().y - galley.size().y / 2.0), galley, color);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Label, true, label));
    r.on_hover_text(label);
}

pub(super) fn thin_bar(ui: &mut Ui, pal: &Palette, done: usize, total: usize) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 3.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(2), pal.active);
    let mut fill = rect;
    fill.set_width(rect.width() * done as f32 / total.max(1) as f32);
    ui.painter().rect_filled(fill, CornerRadius::same(2), pal.accent);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_due_date_says_how_urgent_it_is() {
        let today: jiff::civil::Date = "2027-01-05".parse().unwrap();
        let urgency = |d: &str, done| due_label(d, today, done, Lang::En).unwrap().1;
        assert_eq!(urgency("2027-01-04", false), 2);
        assert_eq!(urgency("2027-01-05T10:00:00Z", false), 1);
        assert_eq!(urgency("2027-01-06", false), 1);
        assert_eq!(urgency("2027-01-20", false), 0);
        assert_eq!(urgency("2027-01-04", true), 0, "a finished card is never late");
        assert!(due_label("soon", today, false, Lang::En).is_none());
    }
}
