//! "Today": what is due today or overdue, across every board, and one place to type new tasks.

use super::card::{day_text, due_prop, paint_round_mark, time_in};
use super::quick::{level_of, titled, understood};
use super::*;
use crate::capture::{self, Typed};
use notecraft_core::card_time::format_duration;

/// Names under which a board is taken as the inbox when none was chosen; the first two name a new one.
const TASKS: [&str; 4] = ["Tâches", "Tasks", "To-do", "To do"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum When {
    Late,
    Today,
}

struct Task {
    when: When,
    due: Option<jiff::civil::Date>,
    time: Option<String>,
    db: String,
    row: String,
    title: String,
    board: String,
    level: Option<u8>,
    minutes: u32,
}

/// The status property of a database, which is what makes its rows tasks.
fn status_of(schema: &database::Schema) -> Option<&Property> {
    schema.properties.iter().find(|p| p.kind == PropKind::Status)
}

/// Every unfinished card that is due today or overdue.
fn tasks(ws: &Workspace, today: jiff::civil::Date) -> Vec<Task> {
    let mut found = Vec::new();
    for (id, d) in &ws.dbs {
        let Some(status) = status_of(&d.schema) else { continue };
        if d.schema.trashed.is_some() || d.schema.locked {
            continue;
        }
        let due = due_prop(&d.schema);
        for row in d.live_rows().filter(|r| !r.meta.archived) {
            let group = status.option(&row.value(status).display()).and_then(|o| o.group);
            if group == Some(StatusGroup::Complete) {
                continue;
            }
            let date = due.and_then(|p| match row.value(p) {
                PropValue::Date(s) => s.get(..10).and_then(|s| s.parse::<jiff::civil::Date>().ok()),
                _ => None,
            });
            let when = match date {
                Some(x) if x < today => When::Late,
                Some(x) if x == today => When::Today,
                _ => continue,
            };
            let time = due.map(|p| row.value(p).display()).and_then(|s| time_in(&s).map(str::to_string));
            found.push(Task {
                when,
                due: date,
                time,
                db: id.clone(),
                row: row.meta.id.clone(),
                title: row.meta.title.clone(),
                board: d.schema.title.clone(),
                level: level_of(&d.schema, row),
                minutes: row.meta.duration,
            });
        }
    }
    // by day, then by hour, the cards without one last, then by priority
    found.sort_by_key(|t| {
        let level = t.level.unwrap_or(3);
        (t.when, t.due, t.time.is_none(), t.time.clone(), level, t.title.to_lowercase(), t.row.clone())
    });
    found
}

/// The board where typed tasks go: the chosen one, else one by its name.
fn inbox_of(ws: &Workspace, chosen: &str) -> Option<String> {
    let boards = crate::tasks::boards(ws);
    let named = || TASKS.iter().find_map(|n| boards.iter().find(|(_, title)| title.eq_ignore_ascii_case(n)));
    boards.iter().find(|(id, _)| id == chosen).or_else(named).map(|(id, _)| id.clone())
}

/// The inbox, made the first time a task is typed if there is none.
fn tasks_board(ws: &mut Workspace, chosen: &str, lang: Lang) -> notecraft_core::Result<String> {
    if let Some(id) = inbox_of(ws, chosen) {
        return Ok(id);
    }
    let title = if lang == Lang::Fr { TASKS[0] } else { TASKS[1] };
    let id = ws.create_database(None, title)?;
    if let Some(d) = ws.dbs.get_mut(&id) {
        d.schema.views.insert(0, View::new("Board", ViewKind::Board));
    }
    ws.save_schema(&id)?;
    Ok(id)
}

/// Where a typed task went.
pub(crate) struct Added {
    pub board: String,
    pub day: jiff::civil::Date,
    /// The database and the card made.
    pub db: String,
    pub row: String,
}

/// What a typed line says, `@` naming one of the boards.
fn typed(ws: &Workspace, line: &str, today: jiff::civil::Date) -> Typed {
    let names: Vec<String> = crate::tasks::boards(ws).into_iter().map(|(_, title)| title).collect();
    capture::read(line, today, &names)
}

/// A new task from a typed line: due the day it names, else on `day`.
pub(super) fn add_on(
    ws: &mut Workspace,
    line: &str,
    day: jiff::civil::Date,
    chosen: &str,
    lang: Lang,
    actions: &mut Vec<DbAction>,
) -> Option<Added> {
    let typed = typed(ws, line, jiff::ZonedDateTime::now().date());
    let boards = crate::tasks::boards(ws);
    let named = typed.board.as_ref().and_then(|n| boards.iter().find(|(_, title)| title == n));
    let db = match named.map(|(id, _)| Ok(id.clone())).unwrap_or_else(|| tasks_board(ws, chosen, lang)) {
        Ok(db) => db,
        Err(e) => {
            actions.push(DbAction::Error(e.to_string()));
            return None;
        }
    };
    let rid = match ws.add_row(&db, None, &typed.title) {
        Ok(rid) => rid,
        Err(e) => {
            actions.push(DbAction::Error(e.to_string()));
            return None;
        }
    };
    if let Some(p) = status_of(&ws.dbs[&db].schema).cloned()
        && let Some(first) = p.options.first()
    {
        set_row_value(ws, &db, &rid, &p, PropValue::Select(first.name.clone()), actions);
    }
    let day = typed.day.unwrap_or(day);
    super::quick::apply(ws, &db, &rid, &typed, Some(day), lang, actions);
    let board = ws.dbs[&db].schema.title.clone();
    Some(Added { board, day, db, row: rid })
}

/// A new task, due today unless the line says otherwise.
pub(crate) fn add_task(
    ws: &mut Workspace,
    line: &str,
    chosen: &str,
    lang: Lang,
    actions: &mut Vec<DbAction>,
) -> Option<Added> {
    add_on(ws, line, jiff::ZonedDateTime::now().date(), chosen, lang, actions)
}

impl DbUi {
    /// The page listing today's work, with the clicked card opened over it.
    pub fn today_page(
        &mut self,
        ui: &mut Ui,
        ws: &mut Workspace,
        pal: &Palette,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) {
        let today = jiff::ZonedDateTime::now().date();
        for (id, _) in crate::tasks::boards(ws) {
            if let Err(e) = crate::tasks::renew(ws, &id) {
                actions.push(DbAction::Error(e.to_string()));
            }
        }
        let found = tasks(ws, today);
        // the name of a board is only worth saying when the list mixes several
        let mixed = found.windows(2).any(|w| w[0].db != w[1].db);
        let (mut open, mut done) = (None, None);
        egui::ScrollArea::vertical().id_salt("today-page").auto_shrink([false, false]).show(ui, |ui| {
            let avail = ui.available_width();
            let narrow = (avail - 48.0).clamp(320.0, 640.0);
            ui.add_space(48.0);
            // the tabs stay where they are, whatever the page under them takes
            ui.horizontal_top(|ui| {
                ui.add_space(((avail - narrow) / 2.0).max(16.0));
                ui.vertical(|ui| {
                    ui.set_width(narrow);
                    self.hub_tabs(ui, pal, lang);
                });
            });
            ui.add_space(20.0);
            let week = self.hub_tab == super::hub::HubTab::Week;
            let col = if week { (avail - 48.0).clamp(320.0, 1440.0) } else { narrow };
            ui.horizontal_top(|ui| {
                ui.add_space(((avail - col) / 2.0).max(16.0));
                ui.vertical(|ui| {
                    ui.set_width(col);
                    ui.style_mut().interaction.selectable_labels = false;
                    match self.hub_tab {
                        super::hub::HubTab::Week => {
                            open = self.week_ui(ui, ws, pal, lang, actions);
                            return;
                        }
                        super::hub::HubTab::Boards => return self.boards_ui(ui, ws, pal, lang, actions),
                        super::hub::HubTab::Today => {}
                    }
                    self.today_field(ui, ws, today, pal, lang, actions);
                    self.today_events(ui, today, pal, lang);
                    let mut section = None;
                    for t in &found {
                        if section != Some(t.when) {
                            section = Some(t.when);
                            let key = match t.when {
                                When::Late => "today_late",
                                When::Today => "nav_today",
                            };
                            ui.add_space(20.0);
                            let colour = if t.when == When::Late { pal.danger } else { pal.text_secondary };
                            // the time the cards of the section are expected to take, when any says
                            let total: u32 = found.iter().filter(|x| x.when == t.when).map(|x| x.minutes).sum();
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(tr(lang, key)).size(13.0).strong().color(colour));
                                if total > 0 {
                                    ui.label(small(&format_duration(total), pal));
                                }
                            });
                            ui.add_space(4.0);
                        }
                        ui.horizontal(|ui| {
                            let (rect, check) = ui.allocate_exact_size(egui::vec2(22.0, 32.0), Sense::click());
                            crate::widgets::a11y(&check, &format!("{}: {}", tr(lang, "card_complete"), t.title));
                            paint_round_mark(ui, rect.center(), 8.0, false, check.hovered(), pal);
                            if check.clicked() {
                                done = Some((t.db.clone(), t.row.clone()));
                            }
                            let name = if t.title.is_empty() { tr(lang, "untitled") } else { &t.title };
                            // under "Today" the day goes without saying
                            let mut said = Vec::new();
                            if mixed {
                                said.push((t.board.clone(), pal.text_secondary));
                            }
                            if let Some(d) = t.due.filter(|_| t.when == When::Late) {
                                said.push((day_text(d, today, lang), pal.danger));
                            }
                            if let Some(time) = &t.time {
                                let colour = if t.when == When::Late { pal.danger } else { pal.text_secondary };
                                said.push((time.clone(), colour));
                            }
                            if t.minutes > 0 {
                                said.push((format_duration(t.minutes), pal.text_secondary));
                            }
                            let mut job = egui::text::LayoutJob::default();
                            for (n, (text, color)) in said.into_iter().enumerate() {
                                let font_id = egui::FontId::proportional(12.0);
                                let format = egui::TextFormat { font_id, color, ..Default::default() };
                                job.append(&text, if n == 0 { 0.0 } else { 12.0 }, format);
                            }
                            // the words on the right, even none, keep the title on the left
                            let line = egui::Button::new(titled(t.level, name, 14.0, pal))
                                .frame_when_inactive(false)
                                .min_size(egui::vec2(ui.available_width(), 32.0))
                                .right_text(job);
                            if ui.add(line).clicked() {
                                open = Some((t.db.clone(), t.row.clone()));
                            }
                        });
                    }
                    if found.is_empty() {
                        ui.add_space(20.0);
                        ui.label(RichText::new(tr(lang, "today_empty")).color(pal.text_secondary));
                    } else {
                        ui.add_space(20.0);
                        let text = RichText::new(tr(lang, "ics_export_short")).size(13.0).color(pal.text_secondary);
                        if ui.add(egui::Button::new(text).frame_when_inactive(false)).clicked() {
                            let cards = found.iter().map(|t| (t.db.clone(), t.row.clone())).collect();
                            actions.push(DbAction::ExportCalendar(cards, tr(lang, "nav_today").to_string()));
                        }
                    }
                });
            });
            ui.add_space(120.0);
        });
        if let Some((db, rid)) = done {
            let status = status_of(&ws.dbs[&db].schema).cloned();
            if let Some(p) = status {
                self.remember(ws, &db, &rid, "done_completed");
                if let Some(o) = p.options.iter().find(|o| o.group == Some(StatusGroup::Complete)) {
                    set_row_value(ws, &db, &rid, &p, PropValue::Select(o.name.clone()), actions);
                }
            }
        }
        if let Some((db, rid)) = open {
            self.open_card(ws, &db, &rid);
        }
        self.hub_card(ui, ws, pal, lang, actions);
        self.undo_ui(ui.ctx(), ws, pal, lang, actions);
    }

    /// The day's events of the system calendar, above the tasks; nothing there can be changed.
    fn today_events(&mut self, ui: &mut Ui, today: jiff::civil::Date, pal: &Palette, lang: Lang) {
        let Some(answer) = self.calendar.week(ui.ctx(), super::hub::monday(today, 0)) else { return };
        let lines = match &answer {
            Ok(events) => crate::calendar::on_day(events, today, &jiff::tz::TimeZone::system()),
            Err(_) => Vec::new(),
        };
        if answer.is_ok() && lines.is_empty() {
            return;
        }
        ui.add_space(20.0);
        ui.label(RichText::new(tr(lang, "calendar")).size(13.0).strong().color(pal.text_secondary));
        ui.add_space(4.0);
        if let Err(problem) = answer {
            ui.label(RichText::new(tr(lang, problem.key())).size(13.0).color(pal.text_secondary));
        }
        for line in lines {
            ui.horizontal_top(|ui| {
                let time = match (&line.from, &line.to) {
                    (None, None) => tr(lang, "calendar_all_day").to_string(),
                    (from, to) => format!("{}–{}", from.as_deref().unwrap_or(""), to.as_deref().unwrap_or("")),
                };
                ui.allocate_ui_with_layout(
                    egui::vec2(100.0, 20.0),
                    egui::Layout::left_to_right(egui::Align::Min),
                    |ui| {
                        ui.set_min_width(100.0);
                        ui.label(RichText::new(time).size(12.0).color(pal.text_secondary));
                    },
                );
                let title = if line.title.is_empty() { tr(lang, "untitled") } else { &line.title };
                ui.add(egui::Label::new(RichText::new(title).size(13.0).color(pal.text)).wrap());
            });
        }
    }

    /// The one field where tasks are typed, and under it where the task goes and what was understood.
    fn today_field(
        &mut self,
        ui: &mut Ui,
        ws: &mut Workspace,
        today: jiff::civil::Date,
        pal: &Palette,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) {
        let id = Id::unique("today-add");
        let edge = if ui.memory(|m| m.has_focus(id)) { pal.accent } else { pal.border };
        let field = ui.add(
            egui::TextEdit::singleline(&mut self.today_text)
                .id(id)
                .hint_text(RichText::new(tr(lang, "today_add")).color(pal.text_faint))
                .frame(
                    egui::Frame::NONE
                        .stroke(egui::Stroke::new(1.0, edge))
                        .corner_radius(CornerRadius::same(crate::theme::RADIUS_BOX))
                        .inner_margin(egui::Margin::same(10)),
                )
                .desired_width(f32::INFINITY),
        );
        // N goes to the field when nothing else is being typed
        if self.card.is_none()
            && !self.covered
            && ui.memory(|m| m.top_modal_layer()).is_none()
            && ui.memory(|m| m.focused()).is_none()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::N))
        {
            ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
            field.request_focus();
        }
        if field.changed() {
            self.today_note = None;
        }
        if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            let line = self.today_text.trim().to_string();
            if !line.is_empty() {
                if let Some(added) = add_task(ws, &line, &self.task_inbox, lang, actions) {
                    // a task for another day does not show here: say where it went
                    self.today_note = (added.day > today).then(|| {
                        let day = day_text(added.day, today, lang);
                        format!("{} {} · {day}", tr(lang, "task_added"), added.board)
                    });
                    self.today_text.clear();
                }
                field.request_focus();
            }
        }
        ui.add_space(4.0);
        let mut read = typed(ws, &self.today_text, today);
        let named = read.board.take();
        let said = understood(&read, today, pal, lang);
        ui.horizontal_wrapped(|ui| {
            if said.is_empty()
                && named.is_none()
                && let Some(note) = &self.today_note
            {
                ui.label(RichText::new(note).size(13.0).color(pal.text_secondary));
                return;
            }
            // where the task goes stays in sight while it is typed
            if let Some(current) = inbox_of(ws, &self.task_inbox) {
                let boards = crate::tasks::boards(ws);
                let usual = boards.iter().find(|(id, _)| *id == current).map_or("", |(_, t)| t.as_str());
                let name = named.as_deref().unwrap_or(usual);
                let label = format!("{} {name}  ▾", tr(lang, "today_into"));
                ui.menu_button(RichText::new(label).size(13.0).color(pal.text_secondary), |ui| {
                    for (id, title) in &boards {
                        if ui.selectable_label(*id == current, title).clicked() {
                            self.task_inbox = id.clone();
                            ui.close();
                        }
                    }
                });
            }
            if !said.is_empty() {
                ui.label(RichText::new(said.join("  ·  ")).size(13.0).color(pal.accent));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_lists_what_is_late_or_due_today() {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::open(dir.path().join("w")).unwrap();
        let mut actions = Vec::new();
        add_task(&mut ws, "now", "", Lang::Fr, &mut actions);
        let db = tasks_board(&mut ws, "", Lang::En).unwrap();
        assert_eq!(ws.dbs[&db].schema.title, "Tâches", "one board, whatever the language");
        let today = jiff::ZonedDateTime::now().date();
        let day = |n: i64| today.checked_add(jiff::Span::new().days(n)).unwrap().to_string();
        let date = due_prop(&ws.dbs[&db].schema).unwrap().clone();
        let status = status_of(&ws.dbs[&db].schema).unwrap().clone();
        for (title, due, state) in [
            ("late", Some(-2), "Not started"),
            ("soon", Some(3), "Not started"),
            ("far", Some(30), "Not started"),
            ("doing", None, "In progress"),
            ("finished", Some(-1), "Done"),
        ] {
            let id = ws.add_row(&db, None, title).unwrap();
            if let Some(n) = due {
                set_row_value(&mut ws, &db, &id, &date, PropValue::Date(day(n)), &mut actions);
            }
            set_row_value(&mut ws, &db, &id, &status, PropValue::Select(state.into()), &mut actions);
        }
        let found: Vec<(When, String)> = tasks(&ws, today).into_iter().map(|t| (t.when, t.title)).collect();
        let expect = [(When::Late, "late"), (When::Today, "now")];
        assert_eq!(found, expect.map(|(w, t)| (w, t.to_string())));
        assert!(actions.is_empty());
        let mine = ws.create_database(None, "Errands").unwrap();
        add_task(&mut ws, "bread", &mine, Lang::Fr, &mut actions);
        assert_eq!(ws.dbs[&mine].live_rows().count(), 1, "the chosen board receives the task");
    }
}
