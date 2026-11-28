//! Quick note: a small window opened from the menu bar icon. What is typed there is appended to
//! the page called "Inbox" (created at the top level when it does not exist).

use crate::app::NcApp;
use crate::i18n::tr;
use eframe::egui::{self, Align2, Key, Modifiers, TextEdit};
use notecraft_core::blocks::{Block, BlockKind};
use notecraft_core::DocId;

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

    /// The window itself; call once per frame.
    pub fn quick_note_ui(&mut self, ctx: &egui::Context) {
        let Some((mut text, mut fresh)) = self.quick_note.take() else { return };
        let lang = self.prefs.lang;
        let save_key = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
        let escape = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let mut save = save_key;
        let mut cancel = escape;
        egui::Window::new(tr(lang, "tray_quick_note"))
            .collapsible(false)
            .resizable(true)
            .anchor(Align2::CENTER_TOP, egui::vec2(0.0, 80.0))
            .default_width(420.0)
            .show(ctx, |ui| {
                ui.label(tr(lang, "qn_hint"));
                let r = ui.add(TextEdit::multiline(&mut text).desired_rows(5).desired_width(f32::INFINITY));
                if fresh {
                    r.request_focus();
                    fresh = false;
                }
                ui.horizontal(|ui| {
                    if ui.button(tr(lang, "save")).clicked() {
                        save = true;
                    }
                    if ui.button(tr(lang, "cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
        if save {
            if !text.trim().is_empty() {
                self.save_quick_note(&text);
            }
        } else if !cancel {
            self.quick_note = Some((text, fresh));
        }
    }

    fn save_quick_note(&mut self, text: &str) {
        self.flush_save();
        let saved = tr(self.prefs.lang, "qn_saved");
        let Some(ws) = self.ws.as_mut() else { return };
        let id = match ws.resolve_title("Inbox") {
            Some(DocId::Page(id)) => id,
            _ => match ws.create_page(None, "Inbox") {
                Ok(id) => id,
                Err(e) => return self.notify(e.to_string()),
            },
        };
        let stamp = jiff::Zoned::now().strftime("%Y-%m-%d %H:%M").to_string();
        if let Some(p) = ws.pages.get_mut(&id) {
            p.blocks.retain(|b| !(b.kind == BlockKind::Paragraph && b.text.is_empty()));
            p.blocks.extend(note_blocks(&stamp, text));
        }
        match ws.save_page(&id) {
            Ok(()) => self.notify(saved),
            Err(e) => self.notify(e.to_string()),
        }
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
