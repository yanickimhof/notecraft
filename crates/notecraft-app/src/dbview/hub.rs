//! Beside "Today": the week as a planner, and the list of boards.

use super::board::{card_fill, column_fill, meta, thin_bar};
use super::card::{corner_mark, day_text, due_prop, in_board_order, time_in, with_time};
use super::quick::{level_of, titled};
use super::*;
use notecraft_core::card_time::format_duration;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HubTab {
    #[default]
    Today,
    Week,
    Boards,
}

#[derive(Clone, Copy, PartialEq)]
enum Column {
    Late,
    NoDate,
    Day(jiff::civil::Date),
}

fn day_and_month(d: jiff::civil::Date) -> String {
    format!("{:02}.{:02}", d.day(), d.month())
}

/// A card picked up in the planner: database and row.
struct Planned(String, String);

struct Entry {
    db: String,
    row: String,
    title: String,
    board: String,
    due: Option<jiff::civil::Date>,
    time: Option<String>,
    level: Option<u8>,
    minutes: u32,
}

/// Every open card of every board, with its due date.
fn entries(ws: &Workspace) -> Vec<Entry> {
    let mut found = Vec::new();
    for (id, board) in crate::tasks::boards(ws) {
        let Some(d) = ws.dbs.get(&id) else { continue };
        let status = d.schema.properties.iter().find(|p| p.kind == PropKind::Status);
        let due = due_prop(&d.schema);
        for row in d.live_rows().filter(|r| !r.meta.archived) {
            let group = status.and_then(|s| s.option(&row.value(s).display())).and_then(|o| o.group);
            if group == Some(StatusGroup::Complete) {
                continue;
            }
            let raw = due.map(|p| row.value(p));
            let (date, time) = match &raw {
                Some(PropValue::Date(s)) => (s.get(..10).and_then(|s| s.parse().ok()), time_in(s).map(str::to_string)),
                _ => (None, None),
            };
            found.push(Entry {
                db: id.clone(),
                row: row.meta.id.clone(),
                title: row.meta.title.clone(),
                board: board.clone(),
                due: date,
                time,
                level: level_of(&d.schema, row),
                minutes: row.meta.duration,
            });
        }
    }
    // by hour, the cards without one last, then by priority
    let order =
        |e: &Entry| (e.time.is_none(), e.time.clone(), e.level.unwrap_or(3), e.title.to_lowercase(), e.row.clone());
    found.sort_by_key(order);
    found
}

/// Monday of the week `offset` weeks from the one of `today`.
pub(super) fn monday(today: jiff::civil::Date, offset: i64) -> jiff::civil::Date {
    let back = i64::from(today.weekday().to_monday_zero_offset());
    today.checked_add(jiff::Span::new().days(offset * 7 - back)).unwrap_or(today)
}

impl DbUi {
    /// The name of the tab shown, for the top bar.
    pub fn hub_title(&self) -> &'static str {
        match self.hub_tab {
            HubTab::Today => "nav_today",
            HubTab::Week => "hub_week",
            HubTab::Boards => "hub_boards",
        }
    }

    /// Today, Week, Boards: same size for all, so that none moves when another is chosen.
    pub(super) fn hub_tabs(&mut self, ui: &mut Ui, pal: &Palette, lang: Lang) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 22.0;
            for tab in [HubTab::Today, HubTab::Week, HubTab::Boards] {
                let on = self.hub_tab == tab;
                let key = match tab {
                    HubTab::Today => "nav_today",
                    HubTab::Week => "hub_week",
                    HubTab::Boards => "hub_boards",
                };
                let colour = if on { pal.text } else { pal.text_secondary };
                let text = RichText::new(tr(lang, key)).size(20.0).color(colour);
                let r = ui.add(egui::Button::new(text).frame(false));
                if on {
                    let line = r.rect.bottom() + 5.0;
                    ui.painter().hline(r.rect.x_range(), line, Stroke::new(2.0, pal.accent));
                }
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.hub_tab = tab;
                }
            }
        });
    }

    /// Seven days side by side; a card dragged to another day takes that date.
    pub(super) fn week_ui(
        &mut self,
        ui: &mut Ui,
        ws: &mut Workspace,
        pal: &Palette,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) -> Option<(String, String)> {
        let today = jiff::ZonedDateTime::now().date();
        let start = monday(today, self.week_offset);
        let end = start.checked_add(jiff::Span::new().days(6)).unwrap_or(start);
        let found = entries(ws);
        let (mut open, mut moved, mut done) = (None, None, None);
        ui.horizontal(|ui| {
            if ui.button("‹").clicked() {
                self.week_offset -= 1;
            }
            if ui.button("›").clicked() {
                self.week_offset += 1;
            }
            ui.add_space(6.0);
            let range = format!("{} – {}", day_and_month(start), day_and_month(end));
            ui.label(RichText::new(range).size(13.0).color(pal.text));
            if self.week_offset != 0 {
                ui.add_space(6.0);
                if ui.button(tr(lang, "hub_this_week")).clicked() {
                    self.week_offset = 0;
                }
            }
            ui.add_space(6.0);
            if ui.button(tr(lang, "ics_export_short")).clicked() {
                // what the planner shows: the days of the week, and what is overdue in this one
                let shown = found.iter().filter(|e| {
                    e.due.is_some_and(|d| (start..=end).contains(&d) || (self.week_offset == 0 && d < today))
                });
                let cards = shown.map(|e| (e.db.clone(), e.row.clone())).collect();
                let name = format!("{} {start}", tr(lang, "hub_week"));
                actions.push(DbAction::ExportCalendar(cards, name));
            }
        });
        let answer = self.calendar.week(ui.ctx(), start);
        if let Some(Err(problem)) = &answer {
            ui.add_space(4.0);
            ui.label(RichText::new(tr(lang, problem.key())).size(13.0).color(pal.text_secondary));
        }
        let events = answer.and_then(Result::ok).unwrap_or_default();
        let zone = jiff::tz::TimeZone::system();
        let on = |column: Column| match column {
            Column::Day(d) => crate::calendar::on_day(&events, d, &zone),
            Column::Late | Column::NoDate => Vec::new(),
        };
        ui.add_space(8.0);
        // what was due before this week and is still open has a column of its own
        let overdue = |e: &Entry| e.due.is_some_and(|d| d < start && d < today);
        let late = self.week_offset == 0 && found.iter().any(overdue);
        let days = (0..7).map(|n| start.checked_add(jiff::Span::new().days(n)).map_or(Column::NoDate, Column::Day));
        let columns: Vec<Column> =
            late.then_some(Column::Late).into_iter().chain([Column::NoDate]).chain(days).collect();
        let holds = |column: Column, e: &Entry| match column {
            Column::Late => overdue(e),
            Column::NoDate => e.due.is_none(),
            Column::Day(d) => e.due == Some(d),
        };
        let count = columns.len() as f32;
        let width = ((ui.available_width() - (count - 1.0) * 6.0) / count).clamp(112.0, 200.0);
        // every day is as tall as the fullest one
        let fullest = columns.iter().map(|c| found.iter().filter(|e| holds(*c, e)).count()).max().unwrap_or(0);
        let busiest = columns.iter().map(|c| on(*c).len()).max().unwrap_or(0);
        let tall = (fullest as f32 * 66.0 + busiest as f32 * 34.0 + 32.0).max(320.0);
        // on a narrow window the planner opens with today in sight
        let seen = Id::unique("week-seen");
        let frame_nr = ui.ctx().cumulative_frame_nr();
        let opening = ui.data(|d| d.get_temp::<u64>(seen)).is_none_or(|last| last + 2 < frame_nr);
        ui.data_mut(|d| d.insert_temp(seen, frame_nr));
        egui::ScrollArea::horizontal().id_salt("week").show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for column in columns {
                    let now = column == Column::Day(today);
                    let frame = egui::Frame::NONE
                        .fill(column_fill(pal))
                        .corner_radius(CornerRadius::same(crate::theme::RADIUS_BOX))
                        .inner_margin(egui::Margin::same(6));
                    let (zone, dropped) = ui.dnd_drop_zone::<Planned, ()>(frame, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(width - 12.0);
                            ui.set_min_height(tall);
                            let (name, colour) = match column {
                                Column::Late => (tr(lang, "today_late").to_string(), pal.danger),
                                Column::NoDate => (tr(lang, "hub_no_date").to_string(), pal.text_secondary),
                                Column::Day(d) => (
                                    format!("{} {}", weekday(lang, d), d.day()),
                                    if now { pal.accent } else { pal.text_secondary },
                                ),
                            };
                            let total: u32 = found.iter().filter(|e| holds(column, e)).map(|e| e.minutes).sum();
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(name).size(12.0).strong().color(colour));
                                // what a day holds; the cards without a date are no day's work
                                if total > 0 && matches!(column, Column::Day(_)) {
                                    ui.label(small(&format_duration(total), pal));
                                }
                            });
                            // the calendar of the system, above the cards: read only
                            for line in on(column) {
                                let time = match (&line.from, &line.to) {
                                    (Some(from), _) => from.clone(),
                                    (None, Some(to)) => format!("–{to}"),
                                    (None, None) => tr(lang, "calendar_all_day").to_string(),
                                };
                                let title = if line.title.is_empty() { tr(lang, "untitled") } else { &line.title };
                                let text = format!("{time}  {title}");
                                let text = RichText::new(text).size(12.0).color(pal.text_secondary);
                                ui.add(egui::Label::new(text).truncate()).on_hover_text(title);
                            }
                            for e in found.iter().filter(|e| holds(column, e)) {
                                let id = Id::unique(("planned", &e.db, &e.row));
                                let title = if e.title.is_empty() { tr(lang, "untitled") } else { &e.title };
                                let rect = egui::Frame::NONE
                                    .fill(card_fill(pal))
                                    .stroke(Stroke::new(1.0, pal.border))
                                    .corner_radius(CornerRadius::same(crate::theme::RADIUS_BOX))
                                    .inner_margin(egui::Margin::same(8))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.style_mut().interaction.selectable_labels = false;
                                        ui.add(egui::Label::new(titled(e.level, title, 13.0, pal)).wrap());
                                        ui.horizontal_wrapped(|ui| {
                                            // in the overdue column the card says which day it was
                                            if let Some(d) = e.due.filter(|_| column == Column::Late) {
                                                let text = day_text(d, today, lang);
                                                ui.label(RichText::new(text).size(12.0).color(pal.danger));
                                            }
                                            if column != Column::Late && e.due.is_some_and(|d| d < today) {
                                                let text = tr(lang, "due_late");
                                                ui.label(RichText::new(text).size(12.0).color(pal.danger));
                                            }
                                            if let Some(t) = &e.time {
                                                let past = e.due.is_some_and(|d| d < today);
                                                let colour = if past { pal.danger } else { pal.text_secondary };
                                                meta(ui, crate::icons::Icon::Clock, t, colour, t, pal);
                                            }
                                            if e.minutes > 0 {
                                                ui.label(small(&format_duration(e.minutes), pal));
                                            }
                                            ui.add(egui::Label::new(small(&e.board, pal)).truncate());
                                        });
                                    })
                                    .response
                                    .rect;
                                let r = ui.interact(rect, id, Sense::click_and_drag());
                                crate::widgets::a11y(&r, title);
                                r.dnd_set_drag_payload(Planned(e.db.clone(), e.row.clone()));
                                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    open = Some((e.db.clone(), e.row.clone()));
                                }
                                if corner_mark(ui, rect, id, title, pal, lang) {
                                    done = Some((e.db.clone(), e.row.clone()));
                                }
                            }
                            if let Column::Day(d) = column {
                                self.day_composer(ui, ws, Some(d), pal, lang, actions);
                            }
                        });
                    });
                    if now {
                        if opening {
                            zone.response.scroll_to_me(Some(egui::Align::Center));
                        }
                        let r = zone.response.rect;
                        ui.painter().hline(r.x_range().shrink(8.0), r.top() + 1.0, Stroke::new(2.0, pal.accent));
                    }
                    if let Some(p) = dropped {
                        // nothing is dragged back into the past by its column
                        match column {
                            Column::Late => {}
                            Column::NoDate => moved = Some((p.0.clone(), p.1.clone(), None)),
                            Column::Day(d) => moved = Some((p.0.clone(), p.1.clone(), Some(d))),
                        }
                    }
                }
            });
        });
        if let Some((db, rid, day)) = moved {
            self.remember(ws, &db, &rid, "done_dated");
            reschedule(ws, &db, &rid, day, actions);
        }
        if let Some((db, rid)) = done {
            self.remember(ws, &db, &rid, "done_completed");
            super::keys::toggle_done(ws, &db, &rid, actions);
        }
        open
    }

    /// A card typed straight into a day of the planner; the field only shows where the pointer is.
    fn day_composer(
        &mut self,
        ui: &mut Ui,
        ws: &mut Workspace,
        day: Option<jiff::civil::Date>,
        pal: &Palette,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) {
        let Some(day) = day else { return };
        if self.week_composer != Some(day) {
            let column = ui.max_rect();
            let over = ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| column.x_range().contains(p.x));
            let add =
                egui::Button::new(RichText::new(format!("+  {}", tr(lang, "new_row"))).size(13.0).color(if over {
                    pal.text_faint
                } else {
                    Color32::TRANSPARENT
                }))
                .frame(false);
            let r = ui.add(add);
            crate::widgets::a11y(&r, &format!("{} {:02}.{:02}", tr(lang, "new_row"), day.day(), day.month()));
            if r.clicked() {
                self.week_composer = Some(day);
                self.composer_text.clear();
                self.composer_focus = true;
            }
            return;
        }
        let r = ui.add(
            egui::TextEdit::singleline(&mut self.composer_text)
                .hint_text(RichText::new(tr(lang, "card_title")).color(pal.text_faint))
                .desired_width(f32::INFINITY),
        );
        if std::mem::take(&mut self.composer_focus) {
            r.request_focus();
        }
        let today = jiff::ZonedDateTime::now().date();
        let typed = crate::capture::read(&self.composer_text, today, &[]);
        let said = super::quick::understood(&typed, today, pal, lang);
        if !said.is_empty() {
            ui.label(RichText::new(said.join("  ·  ")).size(12.0).color(pal.accent));
        }
        if !r.lost_focus() {
            return;
        }
        let (enter, escape) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
        let line = std::mem::take(&mut self.composer_text).trim().to_string();
        if !escape
            && !line.is_empty()
            && super::today::add_on(ws, &line, day, &self.task_inbox, lang, actions).is_none()
        {
            self.composer_text = line;
            return;
        }
        if enter && !line.is_empty() {
            self.composer_focus = true;
        } else {
            self.week_composer = None;
        }
    }

    /// Every board with what is left to do on it, and a field for a new one.
    pub(super) fn boards_ui(
        &mut self,
        ui: &mut Ui,
        ws: &mut Workspace,
        pal: &Palette,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) {
        let found = entries(ws);
        let today = jiff::ZonedDateTime::now().date();
        for (id, title) in crate::tasks::boards(ws) {
            let open = found.iter().filter(|e| e.db == id).count();
            let late = found.iter().filter(|e| e.db == id && e.due.is_some_and(|d| d < today)).count();
            let name = if title.is_empty() { tr(lang, "untitled") } else { &title };
            let progress = ws.dbs.get(&id).and_then(|d| {
                let status = d.schema.properties.iter().find(|p| p.kind == PropKind::Status);
                database::board_progress(d.live_rows(), status)
            });
            let rect = egui::Frame::NONE
                .fill(card_fill(pal))
                .stroke(Stroke::new(1.0, pal.border))
                .corner_radius(CornerRadius::same(crate::theme::RADIUS_BOX))
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.style_mut().interaction.selectable_labels = false;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(name).size(14.0).color(pal.text));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if late > 0 {
                                let text = format!("{late} {}", tr(lang, "due_late").to_lowercase());
                                ui.label(RichText::new(text).size(13.0).color(pal.danger));
                            }
                            ui.label(small(&format!("{open} {}", tr(lang, "hub_open")), pal));
                        });
                    });
                    if let Some((percent, ..)) = progress {
                        thin_bar(ui, pal, percent, 100);
                    }
                })
                .response
                .rect;
            let r = ui.interact(rect, Id::unique(("hub-board", &id)), Sense::click());
            crate::widgets::a11y(&r, name);
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                actions.push(DbAction::Open(DocId::Database(id.clone())));
            }
            ui.add_space(6.0);
        }
        ui.add_space(6.0);
        if !self.naming_board {
            let text = RichText::new(format!("+  {}", tr(lang, "hub_new_board"))).size(13.0).color(pal.text_secondary);
            if ui.add(egui::Button::new(text).frame_when_inactive(false)).clicked() {
                self.naming_board = true;
                self.new_board.clear();
            }
            return;
        }
        let r = ui.add(
            egui::TextEdit::singleline(&mut self.new_board)
                .hint_text(RichText::new(tr(lang, "board_name")).color(pal.text_faint))
                .margin(egui::Margin::same(8))
                .desired_width(f32::INFINITY),
        );
        if !r.lost_focus() {
            if !r.has_focus() {
                r.request_focus();
            }
            return;
        }
        let name = self.new_board.trim().to_string();
        self.naming_board = false;
        if ui.input(|i| i.key_pressed(egui::Key::Enter)) && !name.is_empty() {
            match new_board(ws, &name) {
                Ok(id) => actions.push(DbAction::Open(DocId::Database(id))),
                Err(e) => actions.push(DbAction::Error(e.to_string())),
            }
        }
    }

    /// The card opened from the planner or the Today list, over the page.
    pub(super) fn hub_card(
        &mut self,
        ui: &mut Ui,
        ws: &mut Workspace,
        pal: &Palette,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) {
        let Some(db) = self.card.as_ref().map(|c| c.db.clone()) else { return };
        let ordered = ws.dbs.get(&db).and_then(|d| {
            let view = d.schema.views.iter().find(|v| v.kind == ViewKind::Board);
            let status = d.schema.properties.iter().find(|p| p.kind == PropKind::Status);
            status.map(|p| in_board_order(p, view))
        });
        if let Some(gprop) = ordered {
            self.card_dialog(ui.ctx(), ws, &db, &gprop, pal, lang, actions);
        }
    }
}

fn weekday(lang: Lang, d: jiff::civil::Date) -> &'static str {
    const EN: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    const FR: [&str; 7] = ["Lun", "Mar", "Mer", "Jeu", "Ven", "Sam", "Dim"];
    let n = d.weekday().to_monday_zero_offset().unsigned_abs() as usize;
    if lang == Lang::Fr { FR[n] } else { EN[n] }
}

/// Give a card the due date `day`, or take it off.
fn reschedule(ws: &mut Workspace, db: &str, rid: &str, day: Option<jiff::civil::Date>, actions: &mut Vec<DbAction>) {
    let Some(p) = ws.dbs.get(db).and_then(|d| due_prop(&d.schema)).cloned() else { return };
    let time = match ws.dbs[db].rows.get(rid).map(|r| r.value(&p)) {
        Some(PropValue::Date(s)) => time_in(&s).map(str::to_string),
        _ => None,
    };
    let value = day.map_or(PropValue::Empty, |d| PropValue::Date(with_time(d, time.as_deref())));
    set_row_value(ws, db, rid, &p, value, actions);
}

/// A new database shown as a board.
fn new_board(ws: &mut Workspace, title: &str) -> notecraft_core::Result<String> {
    let id = ws.create_database(None, title)?;
    if let Some(d) = ws.dbs.get_mut(&id) {
        d.schema.views.insert(0, View::new("Board", ViewKind::Board));
    }
    ws.save_schema(&id)?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_planner_holds_open_cards_and_moves_them_between_days() {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::open(dir.path().join("w")).unwrap();
        let db = new_board(&mut ws, "Home").unwrap();
        let id = ws.add_row(&db, None, "Paint").unwrap();
        let day: jiff::civil::Date = "2027-01-06".parse().unwrap();
        assert_eq!(monday(day, 0).to_string(), "2027-01-04");
        assert_eq!(monday(day, -1).to_string(), "2026-12-28");
        assert_eq!(entries(&ws)[0].due, None);
        let mut actions = Vec::new();
        reschedule(&mut ws, &db, &id, Some(day), &mut actions);
        assert_eq!(entries(&ws)[0].due, Some(day));
        assert!(actions.is_empty());
    }
}
