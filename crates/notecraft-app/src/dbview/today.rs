//! "Today": what is due today or overdue, across every board, and one place to type new tasks.

use super::card::{due_prop, paint_round_mark, time_in};
use super::*;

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
            });
        }
    }
    // by day, then by hour, the cards without one last
    found.sort_by_key(|t| (t.when, t.due, t.time.is_none(), t.time.clone(), t.title.to_lowercase(), t.row.clone()));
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

/// A new task, due today.
pub(crate) fn add_task(ws: &mut Workspace, title: &str, chosen: &str, lang: Lang, actions: &mut Vec<DbAction>) {
    let db = match tasks_board(ws, chosen, lang) {
        Ok(db) => db,
        Err(e) => return actions.push(DbAction::Error(e.to_string())),
    };
    let rid = match ws.add_row(&db, None, title) {
        Ok(rid) => rid,
        Err(e) => return actions.push(DbAction::Error(e.to_string())),
    };
    if let Some(p) = due_prop(&ws.dbs[&db].schema).cloned() {
        let today = jiff::ZonedDateTime::now().date().to_string();
        set_row_value(ws, &db, &rid, &p, PropValue::Date(today), actions);
    }
    if let Some(p) = status_of(&ws.dbs[&db].schema).cloned() {
        if let Some(first) = p.options.first() {
            set_row_value(ws, &db, &rid, &p, PropValue::Select(first.name.clone()), actions);
        }
    }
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
        let (mut open, mut done) = (None, None);
        egui::ScrollArea::vertical().id_salt("today-page").auto_shrink([false, false]).show(ui, |ui| {
            let avail = ui.available_width();
            let widest = if self.hub_tab == super::hub::HubTab::Week { 1600.0 } else { 760.0 };
            let col = (avail - 48.0).clamp(320.0, widest);
            ui.add_space(52.0);
            ui.horizontal_top(|ui| {
                ui.add_space(((avail - col) / 2.0).max(16.0));
                ui.vertical(|ui| {
                    ui.set_width(col);
                    ui.style_mut().interaction.selectable_labels = false;
                    self.hub_tabs(ui, pal, lang);
                    ui.add_space(12.0);
                    match self.hub_tab {
                        super::hub::HubTab::Week => {
                            open = self.week_ui(ui, ws, pal, lang, actions);
                            return;
                        }
                        super::hub::HubTab::Boards => return self.boards_ui(ui, ws, pal, lang, actions),
                        super::hub::HubTab::Today => {}
                    }
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut self.today_text)
                            .hint_text(RichText::new(tr(lang, "today_add")).color(pal.text_faint))
                            .margin(egui::Margin::same(10))
                            .desired_width(f32::INFINITY),
                    );
                    if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        let title = self.today_text.trim().to_string();
                        if !title.is_empty() {
                            add_task(ws, &title, &self.task_inbox, lang, actions);
                            self.today_text.clear();
                            field.request_focus();
                        }
                    }
                    if let Some(current) = inbox_of(ws, &self.task_inbox) {
                        let boards = crate::tasks::boards(ws);
                        let name = boards.iter().find(|(id, _)| *id == current).map_or("", |(_, t)| t.as_str());
                        ui.add_space(4.0);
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
                            ui.label(RichText::new(tr(lang, key)).size(13.0).strong().color(colour));
                            ui.add_space(4.0);
                        }
                        ui.horizontal(|ui| {
                            let (rect, check) = ui.allocate_exact_size(egui::Vec2::splat(22.0), Sense::click());
                            crate::widgets::a11y(&check, &format!("{}: {}", tr(lang, "card_complete"), t.title));
                            paint_round_mark(ui, rect.center(), 8.0, false, check.hovered(), pal);
                            if check.clicked() {
                                done = Some((t.db.clone(), t.row.clone()));
                            }
                            let name = if t.title.is_empty() { tr(lang, "untitled") } else { &t.title };
                            let mut date =
                                t.due.map(|d| format!("{:02}.{:02}", d.day(), d.month())).unwrap_or_default();
                            if let Some(time) = &t.time {
                                date = format!("{date}  {time}");
                            }
                            let line = egui::Button::new(RichText::new(name).color(pal.text))
                                .frame_when_inactive(false)
                                .min_size(egui::vec2(ui.available_width(), 28.0))
                                .right_text(
                                    RichText::new(format!("{}   {date}", t.board)).size(12.0).color(pal.text_faint),
                                );
                            if ui.add(line).clicked() {
                                open = Some((t.db.clone(), t.row.clone()));
                            }
                        });
                    }
                    if found.is_empty() {
                        ui.add_space(20.0);
                        ui.label(RichText::new(tr(lang, "today_empty")).color(pal.text_faint));
                    }
                });
            });
            ui.add_space(120.0);
        });
        if let Some((db, rid)) = done {
            let status = status_of(&ws.dbs[&db].schema).cloned();
            if let Some(p) = status {
                if let Some(o) = p.options.iter().find(|o| o.group == Some(StatusGroup::Complete)) {
                    set_row_value(ws, &db, &rid, &p, PropValue::Select(o.name.clone()), actions);
                }
            }
        }
        if let Some((db, rid)) = open {
            self.open_card(ws, &db, &rid);
        }
        self.hub_card(ui, ws, pal, lang, actions);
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
