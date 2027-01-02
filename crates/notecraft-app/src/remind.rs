//! Reminders: a window to set one on a page, and a check that fires the ones that are due
//! (a macOS notification and a message in the app).

use crate::app::NcApp;
use eframe::egui::{self, RichText};
use notecraft_core::reminder::{self, Preset};
use notecraft_core::reminder_watch::{self, Ledger};
use notecraft_core::workspace::{DocId, Workspace};
use std::time::{Duration, Instant};

pub struct ReminderEdit {
    pub page: String,
    pub text: String,
}

fn notify_os(text: &str) {
    if cfg!(target_os = "macos") {
        let _ = crate::background::notification(text).spawn();
    }
}

/// Locked or encrypted, itself or through what holds it: its title stays out of the notifications.
fn private(ws: &Workspace, doc: &DocId) -> bool {
    let mut at = Some(doc.clone());
    for _ in 0..64 {
        let Some(d) = at else { break };
        if matches!(&d, DocId::Page(id) if ws.pages.get(id).is_some_and(|p| p.meta.encrypted)) {
            return true;
        }
        at = ws.parent(&d);
    }
    ws.is_locked(doc)
}

impl NcApp {
    /// Open the reminder window for the current page.
    pub fn edit_reminder(&mut self, page: &str) {
        let current =
            self.ws.as_ref().and_then(|w| w.pages.get(page)).map(|p| p.meta.reminder.clone()).unwrap_or_default();
        let text =
            if current.is_empty() { reminder::preset(Preset::Tomorrow, &jiff::ZonedDateTime::now()) } else { current };
        self.reminder_edit = Some(ReminderEdit { page: page.to_string(), text });
    }

    /// Fire the reminders that are due; checked every few seconds, and on start for the ones missed.
    pub fn poll_reminders(&mut self, ctx: &egui::Context) {
        ctx.request_repaint_after(Duration::from_secs(20));
        if self.last_reminder_check.elapsed() < Duration::from_secs(15) {
            return;
        }
        self.last_reminder_check = Instant::now();
        self.tell_background();
        let now = reminder::now_local();
        let due: Vec<(String, String, String)> = match self.ws.as_ref() {
            Some(ws) => ws.reminders().into_iter().filter(|(_, _, when)| reminder::is_due(when, &now)).collect(),
            None => return,
        };
        self.ring_cards(&now);
        for (id, title, when) in due {
            let private = self.ws.as_ref().is_some_and(|w| private(w, &DocId::Page(id.clone())));
            let key = reminder_watch::key(&id, &when);
            // clear first, so a failure to save cannot make it ring every 15 seconds
            if let Some(ws) = self.ws.as_mut() {
                let _ = ws.set_reminder(&id, "");
            }
            self.ring(&key, &title, private);
        }
    }

    /// The system notification and the message in the application. With the background reminders
    /// on, the notification may already have been shown while the application was closed.
    fn ring(&mut self, key: &str, title: &str, private: bool) {
        let unsaid = !self.prefs.remind_closed
            || Ledger::in_dir(&notecraft_net::dirs::data_dir())
                .claim(key, jiff::ZonedDateTime::now().date())
                .unwrap_or(true);
        if unsaid {
            notify_os(&crate::background::body(self.prefs.lang, title, private));
        }
        let name = if title.is_empty() { self.t("untitled") } else { title };
        let message = format!("⏰ {name}");
        self.notify(message);
    }

    /// Keep the background reminders looking at the open folder, in the language of the application.
    fn tell_background(&mut self) {
        if !self.prefs.remind_closed || self.shot.is_some() {
            return;
        }
        let Some(root) = self.ws.as_ref().map(|w| w.root.clone()) else { return };
        let watch = crate::background::Watch { workspace: root, lang: self.prefs.lang };
        if self.reminder_watch.as_ref() == Some(&watch) {
            return;
        }
        if self.reminder_watch.is_none() {
            crate::background::repair();
        }
        if let Err(e) = crate::background::save_watch(&notecraft_net::dirs::data_dir(), &watch) {
            notecraft_core::log::warn(&format!("background reminders: {e}"));
        }
        self.reminder_watch = Some(watch);
    }

    /// The switch of the settings: register or remove the LaunchAgent. It stays as it was on failure.
    pub fn set_remind_closed(&mut self, on: bool) {
        let done = if on {
            let Some(root) = self.ws.as_ref().map(|w| w.root.clone()) else { return };
            let watch = crate::background::Watch { workspace: root, lang: self.prefs.lang };
            crate::background::install(&watch).map(|()| self.reminder_watch = Some(watch))
        } else {
            crate::background::remove().map(|()| self.reminder_watch = None)
        };
        match done {
            Ok(()) => self.prefs.remind_closed = on,
            Err(key) => {
                let message = self.t(key);
                self.notify(message);
            }
        }
    }

    /// The reminders of cards; a repeating one moves on to its next time.
    fn ring_cards(&mut self, now: &str) {
        let Some(ws) = self.ws.as_mut() else { return };
        let today = jiff::ZonedDateTime::now().date();
        let mut rung = Vec::new();
        for (db, row, title, when) in ws.row_reminders() {
            if !reminder::is_due(&when, now) {
                continue;
            }
            let meta = &ws.dbs[&db].rows[&row].meta;
            let (next, day) =
                crate::tasks::next_reminder(&when, &meta.repeat, meta.remind_day, today).unwrap_or_default();
            if let Some(r) = ws.dbs.get_mut(&db).and_then(|d| d.rows.get_mut(&row)) {
                r.meta.remind_day = day;
            }
            let _ = ws.set_row_reminder(&db, &row, &next);
            let private = private(ws, &DocId::Row(db.clone(), row.clone()));
            rung.push((reminder_watch::key(&format!("{db}/{row}"), &when), title, private));
        }
        for (key, title, private) in rung {
            self.ring(&key, &title, private);
        }
    }

    pub fn reminder_window(&mut self, ctx: &egui::Context) {
        let Some(mut edit) = self.reminder_edit.take() else { return };
        let mut keep = true;
        let mut save = false;
        let mut clear = false;
        let lang = self.prefs.lang;
        egui::Window::new(crate::i18n::tr(lang, "remind_me"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                let now = jiff::ZonedDateTime::now();
                ui.horizontal(|ui| {
                    for (key, p) in [
                        ("in_one_hour", Preset::InOneHour),
                        ("tomorrow_9", Preset::Tomorrow),
                        ("next_monday_9", Preset::NextMonday),
                    ] {
                        if ui.button(crate::i18n::tr(lang, key)).clicked() {
                            edit.text = reminder::preset(p, &now);
                        }
                    }
                });
                ui.add_space(6.0);
                ui.label(
                    RichText::new(crate::i18n::tr(lang, "reminder_format")).size(12.0).color(self.pal.text_secondary),
                );
                let r = ui.add(egui::TextEdit::singleline(&mut edit.text).desired_width(220.0));
                let valid = reminder::normalize(&edit.text).is_some();
                if !valid {
                    ui.label(
                        RichText::new(crate::i18n::tr(lang, "reminder_invalid")).size(12.0).color(self.pal.danger),
                    );
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && valid {
                    save = true;
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled(valid, egui::Button::new(crate::i18n::tr(lang, "save"))).clicked() {
                        save = true;
                    }
                    if ui.button(crate::i18n::tr(lang, "reminder_clear")).clicked() {
                        clear = true;
                    }
                    if ui.button(crate::i18n::tr(lang, "cancel")).clicked() {
                        keep = false;
                    }
                });
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            keep = false;
        }
        if save || clear {
            let when = if clear { String::new() } else { edit.text.clone() };
            if let Some(ws) = self.ws.as_mut() {
                match ws.set_reminder(&edit.page, &when) {
                    Ok(()) => {
                        if !when.is_empty() {
                            let msg = format!("⏰ {}", reminder::normalize(&when).unwrap_or(when));
                            self.notify(msg);
                        }
                    }
                    Err(e) => self.notify(e.to_string()),
                }
            }
            keep = false;
        }
        if keep {
            self.reminder_edit = Some(edit);
        }
    }

    /// Every reminder of the workspace, soonest first; a click opens the page.
    pub fn reminders_list(&mut self, ctx: &egui::Context) {
        if !self.reminders_open {
            return;
        }
        let lang = self.prefs.lang;
        let mut list: Vec<(DocId, String, String)> = Vec::new();
        if let Some(w) = self.ws.as_ref() {
            list.extend(w.reminders().into_iter().map(|(id, title, when)| (DocId::Page(id), title, when)));
            list.extend(w.row_reminders().into_iter().map(|(db, row, t, when)| (DocId::Row(db, row), t, when)));
        }
        list.sort_by(|a, b| a.2.cmp(&b.2));
        let now = reminder::now_local();
        let mut open_page: Option<DocId> = None;
        let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        egui::Window::new(crate::i18n::tr(lang, "reminders"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_min_width(320.0);
                if list.is_empty() {
                    ui.label(
                        RichText::new(crate::i18n::tr(lang, "reminders_none"))
                            .size(13.0)
                            .color(self.pal.text_secondary),
                    );
                }
                for (id, title, when) in &list {
                    let late = reminder::is_due(when, &now);
                    ui.horizontal(|ui| {
                        let color = if late { self.pal.danger } else { self.pal.text_secondary };
                        ui.label(RichText::new(when).monospace().size(13.0).color(color));
                        let label = if title.is_empty() { "Untitled" } else { title.as_str() };
                        if ui.link(label).clicked() {
                            open_page = Some(id.clone());
                        }
                    });
                }
                ui.add_space(8.0);
                if ui.button(crate::i18n::tr(lang, "cancel")).clicked() {
                    close = true;
                }
            });
        if let Some(id) = open_page {
            self.navigate(crate::app::Target::Doc(id));
            close = true;
        }
        if close {
            self.reminders_open = false;
        }
    }
}
