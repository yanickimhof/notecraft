//! A board worked from the keyboard: one card is the current one (the last the pointer went over,
//! or the one the arrows reached) and single keys act on it.

use super::card::{due_prop, time_in};
use super::*;
use eframe::egui::{Key, Modifiers};

/// The keys of a board, as listed by "?".
const HELP: [(&str, &str); 13] = [
    ("↑ ↓ ← →", "keys_move"),
    ("⇧ ↑ ↓ ← →", "keys_carry"),
    ("Enter  E", "keys_open"),
    ("X  ⌘+click", "keys_select"),
    ("Space", "card_complete"),
    ("N", "keys_new"),
    ("T", "card_today"),
    ("M", "card_tomorrow"),
    ("1 2 3", "card_priority"),
    ("0", "keys_no_priority"),
    ("Esc", "keys_leave"),
    ("⌘Z", "keys_undo"),
    ("?", "keys_help"),
];

/// Where `rid` stands: column and place in it.
fn find(columns: &[database::Group], rid: &str) -> Option<(usize, usize)> {
    columns.iter().enumerate().find_map(|(c, g)| g.rows.iter().position(|r| r == rid).map(|i| (c, i)))
}

/// The card reached from `at` by one arrow; columns without cards are stepped over.
fn reach(columns: &[database::Group], at: (usize, usize), across: i64, down: i64) -> Option<String> {
    let (c, i) = at;
    if down != 0 {
        let rows = &columns.get(c)?.rows;
        let i = (i as i64 + down).clamp(0, rows.len() as i64 - 1);
        return rows.get(i as usize).cloned();
    }
    let mut next = c as i64 + across;
    while let Some(g) = usize::try_from(next).ok().and_then(|n| columns.get(n)) {
        if let Some(last) = g.rows.len().checked_sub(1) {
            return g.rows.get(i.min(last)).cloned();
        }
        next += across;
    }
    None
}

impl DbUi {
    /// Read the keys of a board; nothing happens while something else has the keyboard.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn board_keys(
        &mut self,
        ui: &mut Ui,
        ws: &mut Workspace,
        db: &str,
        view: &View,
        columns: &[database::Group],
        gprop: &Property,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) {
        let busy = self.card.is_some()
            || self.composer.is_some()
            || self.renaming.is_some()
            || self.new_list.is_some()
            || self.keys_shown
            || self.covered
            || !ui.is_enabled()
            || ws.is_locked(&DocId::Database(db.to_string()))
            || ui.memory(|m| m.focused()).is_some()
            || ui.memory(|m| m.top_modal_layer()).is_some()
            || egui::Popup::is_any_open(ui.ctx());
        if busy {
            return;
        }
        if ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Text(t) if t == "?"))) {
            self.keys_shown = true;
            return;
        }
        let at = self.cursor.as_ref().filter(|(d, _)| d == db).and_then(|(_, rid)| find(columns, rid));
        let pressed = |ui: &mut Ui, m: Modifiers, k: Key| ui.input_mut(|i| i.consume_key(m, k));
        let arrows = [(Key::ArrowUp, 0, -1), (Key::ArrowDown, 0, 1), (Key::ArrowLeft, -1, 0), (Key::ArrowRight, 1, 0)];
        let Some((c, i)) = at else {
            // the first key only picks a card
            let first = columns.iter().find_map(|g| g.rows.first());
            if let Some(first) = first
                && arrows.iter().any(|(k, ..)| pressed(ui, Modifiers::NONE, *k))
            {
                self.point_at(db, first);
            }
            if pressed(ui, Modifiers::NONE, Key::N) {
                let column = columns.iter().find(|g| g.key.is_some()).and_then(|g| g.key.clone());
                self.type_new(ui, &view.id, column);
            }
            return;
        };
        let rid = columns[c].rows[i].clone();
        if pressed(ui, Modifiers::NONE, Key::X) {
            self.toggle_selected(db, &rid);
            return;
        }
        // with cards picked, the keys act on all of them
        if self.is_selecting(db) && self.selection_keys(ui, ws, db, lang, actions) {
            return;
        }

        // Shift first: a plain arrow would also match it
        for (key, across, down) in arrows {
            if !pressed(ui, Modifiers::SHIFT, key) {
                continue;
            }
            if across != 0 {
                let target = usize::try_from(c as i64 + across).ok().and_then(|n| columns.get(n));
                if let Some(target) = target.filter(|g| g.key.is_some()) {
                    set_row_value(ws, db, &rid, gprop, group_value(gprop, target.key.clone()), actions);
                    self.point_at(db, &rid);
                }
            } else if view.sorts.is_empty() {
                let column = &columns[c].rows;
                // place it before the card that will follow it
                let before = match down {
                    -1 if i > 0 => Some(column[i - 1].clone()),
                    1 if i + 1 < column.len() => column.get(i + 2).cloned(),
                    _ => return,
                };
                let shown = database::sorted_rows(&ws.dbs[db], view);
                let mut order = database::move_card(&shown, column, &rid, before.as_deref());
                order.extend(view.order.iter().filter(|id| !shown.contains(id)).cloned());
                edit_view(ws, db, &view.id, actions, |v| v.order = order);
                self.point_at(db, &rid);
            }
            return;
        }
        for (key, across, down) in arrows {
            if pressed(ui, Modifiers::NONE, key) {
                if let Some(next) = reach(columns, (c, i), across, down) {
                    self.point_at(db, &next);
                }
                return;
            }
        }
        let key = |ui: &mut Ui, k: Key| pressed(ui, Modifiers::NONE, k);
        if key(ui, Key::Enter) || key(ui, Key::E) {
            self.open_card(ws, db, &rid);
        } else if key(ui, Key::N) {
            self.type_new(ui, &view.id, columns[c].key.clone());
        } else if key(ui, Key::Space) {
            self.remember(ws, db, &rid, "done_completed");
            toggle_done(ws, db, &rid, actions);
        } else if key(ui, Key::T) {
            self.remember(ws, db, &rid, "done_dated");
            due_in(ws, db, &rid, 0, lang, actions);
        } else if key(ui, Key::M) {
            self.remember(ws, db, &rid, "done_dated");
            due_in(ws, db, &rid, 1, lang, actions);
        } else if key(ui, Key::Num1) {
            super::quick::set_priority(ws, db, &rid, Some(0), lang, actions);
        } else if key(ui, Key::Num2) {
            super::quick::set_priority(ws, db, &rid, Some(1), lang, actions);
        } else if key(ui, Key::Num3) {
            super::quick::set_priority(ws, db, &rid, Some(2), lang, actions);
        } else if key(ui, Key::Num0) {
            super::quick::set_priority(ws, db, &rid, None, lang, actions);
        } else if key(ui, Key::Escape) {
            self.cursor = None;
        }
    }

    fn point_at(&mut self, db: &str, rid: &str) {
        self.cursor = Some((db.to_string(), rid.to_string()));
        self.cursor_reveal = true;
        self.cursor_by_mouse = false;
    }

    fn type_new(&mut self, ui: &mut Ui, view: &str, column: Option<String>) {
        // the letter itself must not end up in the new card
        ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
        self.composer = Some((view.to_string(), column));
        self.composer_text.clear();
        self.composer_focus = true;
    }

    /// The list of keys, opened by "?".
    pub(super) fn keys_help(&mut self, ctx: &egui::Context, pal: &Palette, lang: Lang) {
        if !self.keys_shown {
            return;
        }
        let modal = egui::Modal::new(Id::unique("board-keys")).show(ctx, |ui| {
            ui.set_width(320.0);
            ui.label(RichText::new(tr(lang, "keys_title")).size(17.0).strong().color(pal.text));
            ui.add_space(8.0);
            egui::Grid::new("board-keys-grid").num_columns(2).spacing([20.0, 8.0]).show(ui, |ui| {
                for (keys, what) in HELP {
                    egui::Frame::NONE
                        .stroke(Stroke::new(1.0, pal.border))
                        .corner_radius(CornerRadius::same(crate::theme::RADIUS))
                        .inner_margin(egui::Margin::symmetric(8, 2))
                        .show(ui, |ui| {
                            ui.label(RichText::new(crate::platform::text(keys)).size(12.0).color(pal.text));
                        });
                    ui.label(RichText::new(tr(lang, what)).size(13.0).color(pal.text));
                    ui.end_row();
                }
            });
            ui.add_space(10.0);
            ui.label(small(tr(lang, "keys_typing"), pal));
        });
        if modal.should_close() {
            self.keys_shown = false;
        }
    }
}

/// Done becomes to do again, anything else becomes done.
pub(super) fn toggle_done(ws: &mut Workspace, db: &str, rid: &str, actions: &mut Vec<DbAction>) {
    let Some(d) = ws.dbs.get(db) else { return };
    let Some(status) = d.schema.properties.iter().find(|p| p.kind == PropKind::Status).cloned() else { return };
    let Some(row) = d.rows.get(rid) else { return };
    let group = status.option(&row.value(&status).display()).and_then(|o| o.group);
    let wanted = if group == Some(StatusGroup::Complete) { StatusGroup::ToDo } else { StatusGroup::Complete };
    if let Some(o) = status.options.iter().find(|o| o.group.unwrap_or(StatusGroup::ToDo) == wanted) {
        set_row_value(ws, db, rid, &status, PropValue::Select(o.name.clone()), actions);
    }
}

/// Due `days` from today, keeping the hour the card had.
pub(super) fn due_in(ws: &mut Workspace, db: &str, rid: &str, days: i64, lang: Lang, actions: &mut Vec<DbAction>) {
    let Some(d) = ws.dbs.get(db) else { return };
    let old = due_prop(&d.schema).and_then(|p| d.rows.get(rid).map(|r| r.value(p).display()));
    let time = old.as_deref().and_then(time_in).map(str::to_string);
    let today = jiff::ZonedDateTime::now().date();
    let day = today.checked_add(jiff::Span::new().days(days)).unwrap_or(today);
    let typed = crate::capture::Typed { time, ..Default::default() };
    super::quick::apply(ws, db, rid, &typed, Some(day), lang, actions);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(rows: &[&str]) -> database::Group {
        database::Group { key: Some("x".into()), rows: rows.iter().map(|r| r.to_string()).collect() }
    }

    #[test]
    fn arrows_walk_the_board_and_step_over_empty_columns() {
        let board = [column(&["a", "b", "c"]), column(&[]), column(&["d"])];
        assert_eq!(find(&board, "c"), Some((0, 2)));
        assert_eq!(reach(&board, (0, 0), 0, 1).as_deref(), Some("b"));
        assert_eq!(reach(&board, (0, 0), 0, -1).as_deref(), Some("a"));
        assert_eq!(reach(&board, (0, 2), 1, 0).as_deref(), Some("d"));
        assert_eq!(reach(&board, (2, 0), -1, 0).as_deref(), Some("a"));
        assert_eq!(reach(&board, (2, 0), 1, 0), None);
    }
}
