//! "Today": what is late, due or being worked on, across every board.

use super::card::due_prop;
use super::*;

/// The board that receives the tasks typed on this page.
const TASKS: [&str; 2] = ["Tâches", "Tasks"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum When {
    Late,
    Today,
    Week,
    Doing,
}

struct Task {
    when: When,
    due: Option<jiff::civil::Date>,
    db: String,
    row: String,
    title: String,
    board: String,
}

/// The status property of a database, which is what makes its rows tasks.
fn status_of(schema: &database::Schema) -> Option<&Property> {
    schema.properties.iter().find(|p| p.kind == PropKind::Status)
}

/// Every unfinished card that is late, due within a week, or in progress.
fn tasks(ws: &Workspace, today: jiff::civil::Date) -> Vec<Task> {
    let week = today.checked_add(jiff::Span::new().days(7)).unwrap_or(today);
    let mut found = Vec::new();
    for (id, d) in &ws.dbs {
        let Some(status) = status_of(&d.schema) else { continue };
        if d.schema.trashed.is_some() || d.schema.locked {
            continue;
        }
        let due = due_prop(&d.schema);
        for row in d.live_rows() {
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
                Some(x) if x <= week => When::Week,
                _ if group == Some(StatusGroup::InProgress) => When::Doing,
                _ => continue,
            };
            found.push(Task {
                when,
                due: date,
                db: id.clone(),
                row: row.meta.id.clone(),
                title: row.meta.title.clone(),
                board: d.schema.title.clone(),
            });
        }
    }
    found.sort_by(|a, b| {
        (a.when, a.due, a.title.to_lowercase(), &a.row).cmp(&(b.when, b.due, b.title.to_lowercase(), &b.row))
    });
    found
}

/// The board for quick tasks, made the first time one is typed.
fn tasks_board(ws: &mut Workspace, lang: Lang) -> notecraft_core::Result<String> {
    let found = ws
        .dbs
        .iter()
        .find(|(_, d)| d.schema.trashed.is_none() && !d.schema.locked && TASKS.contains(&d.schema.title.as_str()));
    if let Some((id, _)) = found {
        return Ok(id.clone());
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
fn add_task(ws: &mut Workspace, title: &str, lang: Lang, actions: &mut Vec<DbAction>) {
    let db = match tasks_board(ws, lang) {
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
        let found = tasks(ws, today);
        let (mut open, mut done) = (None, None);
        egui::ScrollArea::vertical().id_salt("today-page").auto_shrink([false, false]).show(ui, |ui| {
            let avail = ui.available_width();
            let col = (avail - 96.0).clamp(320.0, 760.0);
            ui.add_space(52.0);
            ui.horizontal_top(|ui| {
                ui.add_space(((avail - col) / 2.0).max(16.0));
                ui.vertical(|ui| {
                    ui.set_width(col);
                    ui.style_mut().interaction.selectable_labels = false;
                    ui.label(RichText::new(tr(lang, "nav_today")).size(38.0).color(pal.text));
                    ui.add_space(8.0);
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut self.today_text)
                            .hint_text(RichText::new(tr(lang, "today_add")).color(pal.text_faint))
                            .margin(egui::Margin::same(10))
                            .desired_width(f32::INFINITY),
                    );
                    if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        let title = self.today_text.trim().to_string();
                        if !title.is_empty() {
                            add_task(ws, &title, lang, actions);
                            self.today_text.clear();
                            field.request_focus();
                        }
                    }
                    let mut section = None;
                    for t in &found {
                        if section != Some(t.when) {
                            section = Some(t.when);
                            let key = match t.when {
                                When::Late => "today_late",
                                When::Today => "nav_today",
                                When::Week => "today_week",
                                When::Doing => "today_doing",
                            };
                            ui.add_space(20.0);
                            let colour = if t.when == When::Late { pal.danger } else { pal.text_secondary };
                            ui.label(RichText::new(tr(lang, key)).size(13.0).strong().color(colour));
                            ui.add_space(4.0);
                        }
                        ui.horizontal(|ui| {
                            let (rect, check) = ui.allocate_exact_size(egui::Vec2::splat(22.0), Sense::click());
                            crate::widgets::a11y(&check, &format!("{}: {}", tr(lang, "card_complete"), t.title));
                            let ring = if check.hovered() { pal.accent } else { pal.text_faint };
                            ui.painter().circle_stroke(rect.center(), 8.0, Stroke::new(1.5, ring));
                            if check.clicked() {
                                done = Some((t.db.clone(), t.row.clone()));
                            }
                            let name = if t.title.is_empty() { tr(lang, "untitled") } else { &t.title };
                            let date = t.due.map(|d| format!("{:02}.{:02}", d.day(), d.month())).unwrap_or_default();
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
        let shown = self.card.as_ref().map(|c| c.db.clone());
        if let Some(db) = shown {
            if let Some(gprop) = ws.dbs.get(&db).and_then(|d| status_of(&d.schema)).cloned() {
                self.card_dialog(ui.ctx(), ws, &db, &gprop, pal, lang, actions);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_lists_what_is_late_due_or_in_progress() {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::open(dir.path().join("w")).unwrap();
        let mut actions = Vec::new();
        add_task(&mut ws, "now", Lang::Fr, &mut actions);
        let db = tasks_board(&mut ws, Lang::En).unwrap();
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
        let expect = [(When::Late, "late"), (When::Today, "now"), (When::Week, "soon"), (When::Doing, "doing")];
        assert_eq!(found, expect.map(|(w, t)| (w, t.to_string())));
        assert!(actions.is_empty());
    }
}
