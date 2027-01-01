//! Drawing one block: kind specific UI, focus requests and rich text editing.

use super::*;

impl EditorState {
    pub(super) fn block_ui(
        &mut self,
        ui: &mut Ui,
        blocks: &mut [Block],
        i: usize,
        width: f32,
        env: &Env,
        deferred: &mut Vec<Deferred>,
        out: &mut Output,
    ) -> egui::Response {
        let pal = env.pal;
        let marker_w = 24.0;
        let kind = blocks[i].kind.clone();
        let bid = blocks[i].id;
        match &kind {
            BlockKind::Divider => {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::click());
                ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, pal.border));
                if resp.clicked() {
                    self.sel_anchor = None;
                    self.selected = Some(bid);
                }
                resp
            }
            BlockKind::ColumnsStart | BlockKind::ColumnBreak | BlockKind::ColumnsEnd => {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 18.0), Sense::click());
                ui.painter().text(
                    rect.left_center(),
                    Align2::LEFT_CENTER,
                    format!("▥ {}", tr(env.lang, "columns")),
                    FontId::proportional(12.0),
                    pal.text_faint,
                );
                if resp.clicked() {
                    self.sel_anchor = None;
                    self.selected = Some(bid);
                }
                resp
            }
            BlockKind::Equation => self.equation_ui(
                ui,
                blocks,
                &BlockCx { i, width, env },
                &mut Sink { deferred: &mut *deferred, out: &mut *out },
            ),
            BlockKind::Bookmark { url } => self.bookmark_ui(
                ui,
                blocks,
                &BlockCx { i, width, env },
                &mut Sink { deferred: &mut *deferred, out: &mut *out },
                url,
            ),
            BlockKind::Table => self.table_ui(
                ui,
                blocks,
                &BlockCx { i, width, env },
                &mut Sink { deferred: &mut *deferred, out: &mut *out },
            ),
            BlockKind::Database => self.database_ui(
                ui,
                blocks,
                &BlockCx { i, width, env },
                &mut Sink { deferred: &mut *deferred, out: &mut *out },
            ),
            BlockKind::Meeting => meeting_card::meeting_card(ui, blocks, i, width, env, out),
            BlockKind::Toc => self.toc_ui(ui, blocks, &BlockCx { i, width, env }),
            BlockKind::Image { path } => self.image_ui(
                ui,
                blocks,
                &BlockCx { i, width, env },
                &mut Sink { deferred: &mut *deferred, out: &mut *out },
                path,
            ),
            BlockKind::File { path } => {
                let sealed = crate::sealed::about(path);
                let name = match (&sealed, blocks[i].text.is_empty()) {
                    (_, false) => blocks[i].text.clone(),
                    (Some((name, _)), true) => name.clone(),
                    (None, true) => path.clone(),
                };
                let size = match sealed {
                    Some((_, size)) => size,
                    None => std::fs::metadata(env.root.join(path)).map(|m| m.len()).unwrap_or(0),
                };
                let resp = ui
                    .add(
                        egui::Button::new(RichText::new(format!("📎  {name}")).size(15.0).color(pal.text))
                            .right_text(RichText::new(human_size(size)).size(12.0).color(pal.text_faint))
                            .fill(pal.code_bg)
                            .corner_radius(CornerRadius::same(6))
                            .min_size(Vec2::new(width.min(440.0), 34.0)),
                    )
                    .on_hover_text(path.as_str());
                if resp.clicked() {
                    deferred.push(Deferred::Open(path.clone()));
                }
                let readable = path.to_lowercase().ends_with(".pdf") && !crate::sealed::is_sealed(path);
                if readable {
                    resp.context_menu(|ui| {
                        if ui.button(tr(env.lang, "img_read")).on_hover_text(tr(env.lang, "pdf_read_tip")).clicked() {
                            if let Some(file) = notecraft_core::fsutil::confined_file(env.root, path) {
                                let (tx, ctx2) = (self.ocr_tx.clone(), ui.ctx().clone());
                                std::thread::spawn(move || {
                                    let _ = tx.send((bid, notecraft_meeting::ocr::read_document(&file)));
                                    ctx2.request_repaint();
                                });
                            }
                            ui.close();
                        }
                    });
                }
                if resp.secondary_clicked() {
                    self.sel_anchor = None;
                    self.selected = Some(bid);
                }
                resp
            }
            BlockKind::Code { lang } => self.code_ui(
                ui,
                blocks,
                &BlockCx { i, width, env },
                &mut Sink { deferred: &mut *deferred, out: &mut *out },
                lang,
            ),
            BlockKind::Callout { icon } => self.callout_ui(
                ui,
                blocks,
                &BlockCx { i, width, env },
                &mut Sink { deferred: &mut *deferred, out: &mut *out },
                icon,
            ),
            _ => {
                let r = ui.horizontal_top(|ui| {
                    let line_h = base_for(&kind, &blocks[i].color, pal).size * 1.5;
                    let mut text_width = width;
                    let gap = ui.spacing().item_spacing.x;
                    match &kind {
                        BlockKind::Bulleted => {
                            let (rect, _) = ui.allocate_exact_size(Vec2::new(marker_w, line_h), Sense::hover());
                            // one simple dot at every level, a little lighter when nested
                            let colour = if blocks[i].depth == 0 { pal.text } else { pal.text_faint };
                            ui.painter().circle_filled(rect.center() + Vec2::new(0.0, 1.0), 2.6, colour);
                            text_width -= marker_w + gap;
                        }
                        BlockKind::Numbered => {
                            let n = blocks::numbered_index(blocks, i);
                            let (rect, _) = ui.allocate_exact_size(Vec2::new(marker_w, line_h), Sense::hover());
                            ui.painter().text(
                                rect.right_center() - Vec2::new(3.0, 0.0),
                                Align2::RIGHT_CENTER,
                                number_label(n, blocks[i].depth),
                                FontId::proportional(theme::BODY_SIZE),
                                pal.text,
                            );
                            text_width -= marker_w + gap;
                        }
                        BlockKind::Todo { checked } => {
                            let (rect, resp) = ui.allocate_exact_size(Vec2::new(marker_w, line_h), Sense::click());
                            widgets::paint_checkbox(ui, rect, *checked, resp.hovered(), pal);
                            let checked_now = *checked;
                            resp.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::accesskit::Role::CheckBox,
                                    true,
                                    checked_now,
                                    tr(env.lang, "todo_placeholder"),
                                )
                            });
                            if resp.clicked() {
                                deferred.push(Deferred::ToggleCheck(i));
                            }
                            text_width -= marker_w + gap;
                        }
                        BlockKind::Toggle { open } => {
                            let (rect, resp) = ui.allocate_exact_size(Vec2::new(marker_w, line_h), Sense::click());
                            if resp.hovered() {
                                ui.painter().rect_filled(rect.shrink(2.0), CornerRadius::same(4), pal.hover);
                            }
                            let tri = if *open { "▾" } else { "▸" };
                            widgets::a11y(&resp, tr(env.lang, if *open { "a11y_collapse" } else { "a11y_expand" }));
                            ui.painter().text(
                                rect.center(),
                                Align2::CENTER_CENTER,
                                tri,
                                FontId::proportional(16.0),
                                pal.text,
                            );
                            if resp.clicked() {
                                deferred.push(Deferred::ToggleOpen(i));
                            }
                            text_width -= marker_w + gap;
                        }
                        BlockKind::Quote => {
                            ui.add_space(16.0);
                            text_width -= 16.0 + gap;
                        }
                        _ => {}
                    }
                    self.rich_text(ui, blocks, i, text_width, env, out)
                });
                if kind == BlockKind::Quote {
                    let rr = r.response.rect;
                    let x = rr.min.x + 1.5;
                    ui.painter().line_segment(
                        [egui::pos2(x, rr.min.y + 3.0), egui::pos2(x, rr.max.y - 3.0)],
                        Stroke::new(3.0, pal.text),
                    );
                }
                r.response
            }
        }
    }

    pub(super) fn apply_focus_request(&mut self, ctx: &egui::Context, b: &Block, id: Id) {
        if let Some((fb, caret)) = self.focus {
            if fb == b.id {
                ctx.memory_mut(|m| m.request_focus(id));
                set_cursor(ctx, id, caret, char_len(&b.text));
                self.clear_focus();
                self.focused_block = Some(b.id);
                self.selected = None;
                self.sel_anchor = None;
            }
        }
    }

    pub(super) fn track_rows(&mut self, o: &egui::text_edit::TextEditOutput) {
        if let Some(r) = o.cursor_range {
            let lc = o.galley.layout_from_cursor(r.primary);
            self.at_first_row = lc.row == 0;
            self.at_last_row = lc.row + 1 >= o.galley.rows.len().max(1);
        }
    }

    pub(super) fn rich_text(
        &mut self,
        ui: &mut Ui,
        blocks: &mut [Block],
        i: usize,
        width: f32,
        env: &Env,
        out: &mut Output,
    ) -> egui::Response {
        let pal = env.pal;
        let bid = blocks[i].id;
        let id = text_id(bid);
        let ctx = ui.ctx().clone();
        let was_focused = ctx.memory(|m| m.has_focus(id));
        // a paragraph that is only a page mention renders as a page link block
        if !was_focused && blocks[i].kind == BlockKind::Paragraph && self.focus.map(|f| f.0) != Some(bid) {
            if let Some(title) = sole_mention(&blocks[i].text) {
                let target = env.titles.get(&title.to_lowercase()).cloned();
                let (icon, color) = match &target {
                    Some((DocId::Database(_), icon)) => {
                        (if icon.is_empty() { "🗂".to_string() } else { icon.clone() }, pal.text)
                    }
                    Some((_, icon)) => (if icon.is_empty() { "📄".to_string() } else { icon.clone() }, pal.text),
                    None => ("📄".to_string(), pal.text_faint),
                };
                let resp = ui.add(
                    egui::Button::new(crate::widgets::icon_title(&icon, title, theme::BODY_SIZE, color))
                        .min_size(Vec2::new(0.0, theme::BODY_SIZE * 1.5)),
                );
                let resp = resp.on_hover_text(if target.is_some() {
                    tr(env.lang, "click_open")
                } else {
                    tr(env.lang, "missing_page")
                });
                if resp.clicked() {
                    match target {
                        Some((doc, _)) => out.actions.push(Action::Navigate(doc)),
                        None => out.actions.push(Action::CreateMentioned(title.to_string())),
                    }
                }
                if resp.secondary_clicked() {
                    self.request_focus(bid, Caret::End);
                }
                return resp;
            }
        }
        self.apply_focus_request(&ctx, &blocks[i], id);
        let focused_now = ctx.memory(|m| m.has_focus(id)) || was_focused;
        let base = base_for(&blocks[i].kind, &blocks[i].color, pal);
        let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, wrap: f32| -> Arc<egui::Galley> {
            let job = inline_job(buf.as_str(), &base, pal, wrap);
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let before = blocks[i].text.clone();
        let mut te = egui::TextEdit::multiline(&mut blocks[i].text)
            .id(id)
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .desired_rows(1)
            .desired_width(width)
            .lock_focus(true)
            .return_key(Some(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter)))
            .layouter(&mut layouter);
        if before.is_empty() {
            if let Some(ph) = placeholder(&blocks[i].kind, focused_now, env.lang) {
                te = te.hint_text(RichText::new(ph).size(base.size).color(pal.text_faint));
            }
        }
        let o = te.show(ui);
        paint_underlines(ui.painter(), &o, &blocks[i].text, pal, base.color);
        let resp = o.response.response.clone();
        if resp.has_focus() {
            self.focused_block = Some(bid);
            self.selected = None;
            self.sel_anchor = None;
            self.track_rows(&o);
            if let Some(r) = o.cursor_range {
                let (a, b) = (r.primary.index.0, r.secondary.index.0);
                let here = o.galley.pos_from_cursor(r.primary);
                self.caret_x = here.center().x;
                let low = if a <= b { r.primary } else { r.secondary };
                let at = o.galley_pos + o.galley.pos_from_cursor(low).left_top().to_vec2();
                if a != b {
                    self.fmt_bar = Some((bid, a.min(b), a.max(b), at));
                    self.link_card = None;
                } else {
                    self.fmt_bar = None;
                    self.link_card = link_target_at(&blocks[i].text, a).map(|(_, d0, d1)| LinkCard {
                        bid,
                        pos: o.galley_pos + o.galley.pos_from_cursor(r.primary).left_bottom().to_vec2(),
                        url: blocks[i].text[d0..d1].replace("%20", " "),
                        caret: a,
                    });
                }
                if a == b {
                    // a caret must never rest between hidden markers
                    let snapped = inline::snap_caret(&blocks[i].text, a);
                    if snapped != a {
                        set_cursor(&ctx, id, Caret::At(snapped), char_len(&blocks[i].text));
                    }
                    self.last_selection = None;
                } else {
                    self.last_selection = Some((bid, a.min(b), a.max(b)));
                }
            }
        }
        // ⌘ click on a link opens it
        if resp.clicked() && ctx.input(|i| i.modifiers.command) {
            if let Some(r) = o.cursor_range {
                if let Some((_, d0, d1)) = link_target_at(&blocks[i].text, r.primary.index.0) {
                    out.actions.push(open_link(&blocks[i].text[d0..d1]));
                }
            }
        }
        if resp.drag_started() {
            self.drag_origin = Some(bid);
        }
        if let Some((gb, x, bottom, fr)) = self.goal {
            if gb == bid {
                if resp.has_focus() {
                    let y = if bottom { o.galley.rect.height() - 2.0 } else { 2.0 };
                    let c = o.galley.cursor_from_pos(egui::vec2(x, y));
                    set_cursor(&ctx, id, Caret::At(c.index.0), char_len(&blocks[i].text));
                    ctx.request_repaint();
                    self.goal = None;
                } else if self.frame > fr + 3 {
                    self.goal = None;
                }
            }
        }
        // clicking a link or mention: a page link opens, a web link opens with Cmd (a card shows it otherwise)
        if resp.clicked() {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                let c = o.galley.cursor_from_pos(pos - o.galley_pos);
                if let Some(style) = inline::link_at(&blocks[i].text, c.index.0) {
                    if let Some(m) = style.mention {
                        match env.titles.get(&m.to_lowercase()) {
                            Some((doc, _)) => out.actions.push(Action::Navigate(doc.clone())),
                            None => out.actions.push(Action::CreateMentioned(m)),
                        }
                    } else if let (Some(url), true) = (style.link, ui.input(|i| i.modifiers.command)) {
                        out.actions.push(open_link(&url));
                    }
                }
            }
        }
        if blocks[i].text != before {
            let mut snap = blocks.to_vec();
            snap[i].text = before.clone();
            self.record(env.key, &snap, Some(&format!("t{bid}")));
            out.changed = true;
            let caret = o.cursor_range.map(|r| r.primary.index.0).unwrap_or(0);
            // Markdown shortcuts at the start of a line of a paragraph (a paragraph read from a
            // file can hold several lines)
            if blocks[i].kind == BlockKind::Paragraph {
                let line = blocks[i].text.chars().take(caret).enumerate().filter(|(_, c)| *c == '\n').last();
                let line = line.map(|(n, _)| n + 1).unwrap_or(0);
                let rest = |t: &str| t.chars().skip(line).collect::<String>();
                if let Some((kind, strip)) = blocks::markdown_shortcut(&rest(&blocks[i].text)) {
                    if caret == line + strip && blocks::markdown_shortcut(&rest(&before)).is_none() {
                        self.pending_shortcut = Some((bid, kind, line, strip));
                    }
                }
            }
            match slash_query(&blocks[i].text, caret) {
                Some((start, q)) if self.dismissed_slash != Some((bid, start)) => {
                    let keep = self
                        .slash
                        .as_ref()
                        // the choice is kept only while the query is the same: a new letter starts again
                        // from the best match, not from the row the pointer or the arrows left selected
                        .filter(|s| s.block == bid && s.start == start && s.query == q)
                        .map(|s| s.selected)
                        .unwrap_or(0);
                    self.slash = Some(Slash { block: bid, start, query: q, selected: keep, mode: SlashMode::Insert });
                }
                found => {
                    if found.is_none() && self.dismissed_slash.is_some_and(|(b, _)| b == bid) {
                        // the "/" is gone: typing it again must open the menu again
                        self.dismissed_slash = None;
                    }
                    if self.slash.as_ref().is_some_and(|s| s.block == bid && s.mode == SlashMode::Insert) {
                        self.slash = None;
                    }
                }
            }
        }
        resp
    }
}
