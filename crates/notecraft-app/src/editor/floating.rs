//! Floating UI over the text: the formatting bar and the link card.

use super::*;

impl EditorState {
    /// Floating formatting bar over a text selection.
    pub(super) fn fmt_bar_ui(&mut self, ctx: &egui::Context, blocks: &mut [Block], env: &Env) {
        let Some((bid, a, b, pos)) = self.fmt_bar else {
            self.bar_rect = None;
            self.fmt_colors = false;
            self.fmt_marks = false;
            return;
        };
        let Some(i) = blocks.iter().position(|x| x.id == bid) else {
            self.fmt_bar = None;
            return;
        };
        let lang = env.lang;
        let mut style: Option<inline::StyleKind> = None;
        let mut link = false;
        let mut turn = false;
        let mut color_pick: Option<Option<&'static str>> = None;
        let mut toggle_colors = false;
        let mut mark_pick: Option<Option<&'static str>> = None;
        let mut toggle_marks = false;
        let marks_open = self.fmt_marks;
        let colors_open = self.fmt_colors;
        let top = (pos.y - 40.0 - if colors_open || marks_open { 32.0 } else { 0.0 }).max(4.0);
        let area = egui::Area::new(Id::unique("nc-fmt-bar"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2((pos.x - 8.0).max(4.0), top))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    if marks_open {
                        mark_pick = crate::rich::highlight_swatches(ui, env.pal, lang);
                    }
                    if colors_open {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let r = ui.button("×").on_hover_text(tr(lang, "color_text_default"));
                            if r.clicked() {
                                color_pick = Some(None);
                            }
                            for name in blocks::BLOCK_COLORS {
                                let dot = env.pal.option_tokens(name).2;
                                let (rect, r) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                                let r = r.on_hover_text(tr(lang, &format!("color_{name}")));
                                let radius = if r.hovered() { 9.0 } else { 7.5 };
                                ui.painter().circle_filled(rect.center(), radius, dot);
                                if r.clicked() {
                                    color_pick = Some(Some(name));
                                }
                            }
                        });
                    }
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        if ui.button("Aa ▾").on_hover_text(tr(lang, "fmt_turn_into")).clicked() {
                            turn = true;
                        }
                        ui.separator();
                        let items: [(RichText, inline::StyleKind, &str); 5] = [
                            (RichText::new("B").strong(), inline::StyleKind::Bold, "fmt_bold"),
                            (RichText::new("I").italics(), inline::StyleKind::Italic, "fmt_italic"),
                            (RichText::new("U").underline(), inline::StyleKind::Underline, "fmt_underline"),
                            (RichText::new("S").strikethrough(), inline::StyleKind::Strike, "fmt_strike"),
                            (RichText::new("</>").monospace(), inline::StyleKind::Code, "fmt_code"),
                        ];
                        for (label, kind, tip) in items {
                            let r = ui.button(label).on_hover_text(tr(lang, tip));
                            crate::widgets::a11y(&r, tr(lang, tip));
                            if r.clicked() {
                                style = Some(kind);
                            }
                        }
                        let r = ui
                            .button(RichText::new("A").color(env.pal.accent))
                            .on_hover_text(tr(lang, "color_text_title"));
                        crate::widgets::a11y(&r, tr(lang, "color_text_title"));
                        if r.clicked() {
                            toggle_colors = true;
                        }
                        let r =
                            ui.button(crate::rich::highlight_label(env.pal)).on_hover_text(tr(lang, "fmt_highlight"));
                        crate::widgets::a11y(&r, tr(lang, "fmt_highlight"));
                        if r.clicked() {
                            toggle_marks = true;
                        }
                        ui.separator();
                        let r = ui.button("🔗").on_hover_text(tr(lang, "fmt_link"));
                        crate::widgets::a11y(&r, tr(lang, "fmt_link"));
                        if r.clicked() {
                            link = true;
                        }
                    });
                });
            });
        self.bar_rect = Some(area.response.rect);
        if toggle_colors {
            self.fmt_colors = !self.fmt_colors;
            self.fmt_marks = false;
            ctx.request_repaint();
        }
        if toggle_marks {
            self.fmt_marks = !self.fmt_marks;
            self.fmt_colors = false;
            ctx.request_repaint();
        }
        if let Some(pick) = mark_pick {
            let before = blocks.to_vec();
            let (t, sel) = inline::set_highlight(&blocks[i].text, (a, b), pick);
            blocks[i].text = t;
            self.request_focus(bid, Caret::Select(sel.0, sel.1));
            self.record(env.key, &before, None);
            self.fmt_marks = false;
            ctx.request_repaint();
        } else if let Some(pick) = color_pick {
            let before = blocks.to_vec();
            let (t, sel) = inline::set_color(&blocks[i].text, (a, b), pick);
            blocks[i].text = t;
            self.request_focus(bid, Caret::Select(sel.0, sel.1));
            self.record(env.key, &before, None);
            self.fmt_colors = false;
            ctx.request_repaint();
        } else if let Some(kind) = style {
            let before = blocks.to_vec();
            let (t, sel) = inline::toggle_style(&blocks[i].text, (a, b), kind);
            blocks[i].text = t;
            self.request_focus(bid, Caret::Select(sel.0, sel.1));
            self.record(env.key, &before, None);
            ctx.request_repaint();
        } else if link {
            self.link_edit = Some((bid, a, b, String::new()));
            self.link_replace = None;
            self.fmt_bar = None;
        } else if turn {
            self.slash =
                Some(Slash { block: bid, start: 0, query: String::new(), selected: 0, mode: SlashMode::TurnInto });
            self.request_focus(bid, Caret::Select(a, b));
        }
    }

    /// Small card under a link while the caret is in it: address, open, edit.
    pub(super) fn link_card_ui(&mut self, ctx: &egui::Context, blocks: &[Block], env: &Env, out: &mut Output) {
        let Some(card) = self.link_card.clone() else {
            self.card_rect = None;
            return;
        };
        let lang = env.lang;
        let pal = env.pal;
        let (mut open, mut edit) = (false, false);
        let area = egui::Area::new(Id::unique("nc-link-card"))
            .order(egui::Order::Foreground)
            .fixed_pos(card.pos + egui::vec2(0.0, 6.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        // the address gets a fixed share and is cut with "…"; the buttons keep their room
                        ui.allocate_ui_with_layout(
                            Vec2::new(260.0, 24.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.add(egui::Label::new(RichText::new(&card.url).color(pal.text_secondary)).truncate())
                                    .on_hover_text(&card.url);
                            },
                        );
                        ui.add_space(6.0);
                        if ui.button(tr(lang, "open")).clicked() {
                            open = true;
                        }
                        if ui.button(tr(lang, "link_edit")).clicked() {
                            edit = true;
                        }
                    });
                });
            });
        self.card_rect = Some(area.response.rect);
        if open {
            out.actions.push(open_link(&card.url));
        } else if edit {
            if let Some(b) = blocks.iter().find(|b| b.id == card.bid) {
                let text = b.text.clone();
                if self.begin_link_edit(card.bid, &text, card.caret) {
                    self.link_card = None;
                }
            }
        }
    }
}
