//! Quick note: a small window opened from the menu bar icon. What is typed there is appended to
//! the page called "Inbox" (created at the top level when it does not exist).

use crate::app::NcApp;
use crate::i18n::tr;
use eframe::egui::{self, Key, Modifiers, TextEdit};
use notecraft_core::DocId;
use notecraft_core::blocks::{Block, BlockKind};

/// The Inbox lines for a note: the first line is stamped, further lines are nested under it.
pub fn note_blocks(stamp: &str, text: &str) -> Vec<Block> {
    let mut out = Vec::new();
    for (i, line) in text.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).enumerate() {
        let mut b = if i == 0 {
            Block::new(BlockKind::Bulleted, format!("{stamp} {}", line.trim()))
        } else {
            Block::new(BlockKind::Bulleted, line.trim().to_string())
        };
        if i > 0 {
            b.depth = 1;
        }
        out.push(b);
    }
    out
}

impl NcApp {
    /// Open the quick note window with an empty note.
    pub fn open_quick_note(&mut self) {
        self.quick_note = Some((String::new(), true));
    }

    /// The window itself, a small system window of its own so that the main window stays where
    /// it is; call once per frame.
    pub fn quick_note_ui(&mut self, ctx: &egui::Context) {
        let Some((mut text, mut fresh)) = self.quick_note.take() else { return };
        let lang = self.prefs.lang;
        let (title, hint) = (tr(lang, "tray_quick_note"), tr(lang, "qn_hint"));
        let (save_label, keys) = (tr(lang, "save"), tr(lang, "qn_keys"));
        let builder = egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size([270.0, 230.0])
            .with_min_inner_size([220.0, 150.0])
            .with_always_on_top()
            .with_active(true)
            // the content runs under the title bar, so the window is one dark (or light) card
            .with_fullsize_content_view(true)
            .with_title_shown(false)
            .with_titlebar_buttons_shown(false);
        let (mut save, mut cancel, mut task) = (false, false, false);
        let task_label = tr(lang, "qn_task");
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("quick_note"), builder, |ui, _class| {
            let ctx = ui.ctx().clone();
            task = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Enter));
            save = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
            cancel = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
                || ctx.input(|i| i.viewport().close_requested());
            let frame = egui::Frame::new().fill(ctx.global_style().visuals.panel_fill).inner_margin(egui::Margin {
                left: 14,
                right: 14,
                top: 30,
                bottom: 12,
            });
            egui::CentralPanel::default().frame(frame).show(ui, |ui| {
                let bottom = 28.0;
                let h = (ui.available_height() - bottom).max(40.0);
                let r = ui
                    .allocate_ui(egui::vec2(ui.available_width(), h), |ui| {
                        egui::ScrollArea::vertical()
                            .show(ui, |ui| {
                                ui.add_sized(
                                    ui.available_size(),
                                    TextEdit::multiline(&mut text)
                                        .frame(egui::Frame::new())
                                        .hint_text(hint)
                                        .font(egui::TextStyle::Body)
                                        .lock_focus(true)
                                        .desired_width(f32::INFINITY),
                                )
                            })
                            .inner
                    })
                    .inner;
                if fresh {
                    r.request_focus();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    fresh = false;
                }
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(keys).small().weak());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(save_label).small()).clicked() {
                            save = true;
                        }
                        if ui.add(egui::Button::new(task_label).small()).on_hover_text("⌘⇧↩").clicked() {
                            task = true;
                        }
                    });
                });
            });
            // the whole card moves with the mouse, since there is no title bar to grab
            if ctx.input(|i| i.pointer.primary_pressed() && i.pointer.hover_pos().is_some_and(|p| p.y < 24.0)) {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
        });
        if task {
            if !text.trim().is_empty() {
                self.save_quick_tasks(&text);
            }
        } else if save {
            if !text.trim().is_empty() {
                self.save_quick_note(&text);
            }
        } else if !cancel {
            self.quick_note = Some((text, fresh));
        }
    }

    /// Each line becomes a task of the inbox, due today.
    fn save_quick_tasks(&mut self, text: &str) {
        let lang = self.prefs.lang;
        let inbox = self.prefs.task_inbox.clone();
        let Some(ws) = self.ws.as_mut() else { return };
        let mut actions = Vec::new();
        let mut kept = Vec::new();
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            if crate::dbview::add_task(ws, line, &inbox, lang, &mut actions).is_none() {
                kept.push(line);
            }
        }
        // what could not be added stays in the window
        if !kept.is_empty() {
            self.quick_note = Some((kept.join("\n"), false));
        }
        if actions.is_empty() {
            self.notify(tr(lang, "task_added").to_string());
        }
        self.handle_db_actions(actions);
    }

    fn save_quick_note(&mut self, text: &str) {
        self.flush_save();
        let lang = self.prefs.lang;
        let title = match self.prefs.quick_note_page.trim() {
            "" => "Inbox".to_string(),
            t => t.to_string(),
        };
        let pin = !self.prefs.quick_note_pinned;
        let Some(ws) = self.ws.as_mut() else { return };
        let (id, created) = match ws.resolve_title(&title) {
            Some(DocId::Page(id)) => (id, false),
            _ => match ws.create_page(None, &title) {
                Ok(id) => (id, true),
                Err(e) => return self.notify(e.to_string()),
            },
        };
        if ws.pages.get(&id).is_some_and(|p| p.is_locked()) {
            // nothing can be added to a locked page: the note stays in its window
            self.quick_note = Some((text.to_string(), false));
            self.notify(format!("{} {title}", tr(lang, "qn_locked")));
            return;
        }
        let stamp = jiff::ZonedDateTime::now().strftime("%Y-%m-%d %H:%M").to_string();
        if let Some(p) = ws.pages.get_mut(&id) {
            p.blocks.retain(|b| !(b.kind == BlockKind::Paragraph && b.text.is_empty()));
            p.blocks.extend(note_blocks(&stamp, text));
        }
        if let Err(e) = ws.save_page(&id) {
            // the note stays in its window rather than be lost
            self.quick_note = Some((text.to_string(), false));
            return self.notify(e.to_string());
        }
        // the first time, the page goes to the favourites so it is one click away
        let doc = DocId::Page(id);
        if pin || created {
            crate::disk::kept(ws.set_favorite(&doc, true));
            self.prefs.quick_note_pinned = true;
        }
        self.notify(format!("{} {title}", tr(lang, "qn_saved")));
        self.toast_open = Some(doc);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_becomes_a_stamped_bullet_with_nested_lines() {
        let bl = note_blocks("2026-11-28 22:40", "call the notary\n\n  bring the deed  \n");
        assert_eq!(bl.len(), 2);
        assert_eq!(bl[0].text, "2026-11-28 22:40 call the notary");
        assert_eq!(bl[0].depth, 0);
        assert_eq!(bl[1].text, "bring the deed");
        assert_eq!(bl[1].depth, 1);
        assert!(note_blocks("x", "  \n\n").is_empty());
    }
}
