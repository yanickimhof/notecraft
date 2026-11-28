//! Row layout: one row per block (or column group), skipping off-screen rows and drag selection across blocks.

use super::*;

impl EditorState {
    /// A row may be left out when it is far off screen and nothing asks for it: no focus or selection,
    /// no menu, no drag, and a plain kind of block (text, list, quote, code, divider).
    pub(super) fn can_skip_row(&self, blocks: &[Block], i: usize, rc: &RowCtx) -> bool {
        if rc.dragging
            || rc.selected_range.is_some()
            || self.focus.is_some()
            || self.focus_later.is_some()
            || self.toc_target.is_some()
            || self.slash.is_some()
            || self.selected.is_some()
            || self.sel_anchor.is_some()
            || self.link_edit.is_some()
            || self.focused_block == Some(blocks[i].id)
            || self.table_focus.is_some()
            || self.block_menu.is_some()
        {
            return false;
        }
        matches!(
            blocks[i].kind,
            BlockKind::Paragraph
                | BlockKind::Heading(_)
                | BlockKind::Bulleted
                | BlockKind::Numbered
                | BlockKind::Todo { .. }
                | BlockKind::Quote
                | BlockKind::Divider
        ) && callout_group(blocks, i).is_none()
    }

    /// One block row: the block, its colour and selection backgrounds, and its "+" and handle.
    pub(super) fn show_row(
        &mut self,
        ui: &mut Ui,
        blocks: &mut [Block],
        i: usize,
        full_width: f32,
        rc: &RowCtx,
        env: &Env,
        rects: &mut Vec<(usize, Rect)>,
        deferred: &mut Vec<Deferred>,
        out: &mut Output,
    ) {
        let ctx = ui.ctx().clone();
        let gutter = rc.gutter;
        if rc.hidden[i] {
            return;
        }
        let extra_top = match blocks[i].kind {
            BlockKind::Heading(1) => 14.0,
            BlockKind::Heading(2) => 10.0,
            BlockKind::Heading(3) => 6.0,
            _ => 1.0,
        };
        ui.add_space(extra_top);
        let top = ui.cursor().min;
        let grp_slot = ui.painter().add(egui::Shape::Noop);
        let bg_slot = ui.painter().add(egui::Shape::Noop);
        let sel_slot = ui.painter().add(egui::Shape::Noop);
        let indent = blocks[i].depth as f32 * 26.0;
        let in_callout = callout_group(blocks, i).is_some();
        let content_width = (full_width - gutter - indent - if in_callout { 18.0 } else { 0.0 }).max(60.0);
        let row = ui.horizontal_top(|ui| {
            ui.add_space(gutter + indent);
            self.block_ui(ui, blocks, i, content_width, env, deferred, out)
        });
        let row_rect =
            Rect::from_min_max(top, egui::pos2(top.x + full_width, row.response.rect.max.y.max(top.y + 20.0)));
        // children of a callout sit on its background
        if let Some((c, last)) = callout_group(blocks, i) {
            let gap = ui.spacing().item_spacing.y;
            let x0 = row_rect.min.x + gutter + blocks[c].depth as f32 * 26.0;
            let rect = Rect::from_min_max(
                egui::pos2(x0, row_rect.min.y - extra_top - gap),
                egui::pos2(row_rect.min.x + full_width, row_rect.max.y + if last { 8.0 } else { gap }),
            );
            let rounding = if last { CornerRadius { nw: 0, ne: 0, sw: 6, se: 6 } } else { CornerRadius::ZERO };
            let mut shapes = Vec::new();
            if let Some((_, Some(bg))) = theme::block_color(&blocks[c].color, env.pal.dark) {
                let wide = Rect::from_min_max(egui::pos2(rect.min.x - 6.0, rect.min.y), rect.max);
                shapes.push(egui::epaint::RectShape::filled(wide, CornerRadius::ZERO, bg).into());
            }
            shapes.push(egui::epaint::RectShape::filled(rect, rounding, env.pal.callout_bg).into());
            ui.painter().set(grp_slot, egui::Shape::Vec(shapes));
            if last {
                ui.add_space(8.0);
            }
        }
        rects.push((i, row_rect));
        if self.toc_target == Some(blocks[i].id) {
            ui.scroll_to_rect(row_rect, Some(egui::Align::Center));
            self.toc_target = None;
        }
        if let Some((_, Some(bg))) = theme::block_color(&blocks[i].color, env.pal.dark) {
            let rect = Rect::from_min_max(
                egui::pos2(row_rect.min.x + gutter + indent - 6.0, row_rect.min.y - 1.0),
                egui::pos2(row_rect.max.x, row_rect.max.y + 1.0),
            );
            ui.painter().set(bg_slot, egui::epaint::RectShape::filled(rect, CornerRadius::same(4), bg));
        }
        if rc.selected_range.is_some_and(|(a, b)| (a..b).contains(&i)) {
            // painted into the slot reserved before the block, so the text stays on top
            let rect = Rect::from_min_max(
                egui::pos2(row_rect.min.x + gutter + indent - 4.0, row_rect.min.y - 1.0),
                egui::pos2(row_rect.max.x, row_rect.max.y + 1.0),
            );
            ui.painter()
                .set(sel_slot, egui::epaint::RectShape::filled(rect, CornerRadius::same(4), env.pal.accent_soft));
        }
        let hovered = ui.rect_contains_pointer(row_rect) && !rc.dragging;
        if hovered {
            self.insert_hint = Some(i);
        }
        if hovered || self.block_menu == Some(blocks[i].id) {
            let first_line_h = match blocks[i].kind {
                BlockKind::Heading(l) => theme::heading_size(l) * 1.5,
                BlockKind::Divider => row_rect.height(),
                BlockKind::Toc => 30.0,
                BlockKind::Meeting
                | BlockKind::Database
                | BlockKind::Table
                | BlockKind::Bookmark { .. }
                | BlockKind::Equation => 40.0,
                BlockKind::Image { .. } | BlockKind::File { .. } | BlockKind::Code { .. } => 30.0,
                BlockKind::Callout { .. } => 48.0,
                _ => theme::BODY_SIZE * 1.5,
            };
            let cy = row_rect.min.y + first_line_h.min(row_rect.height()) / 2.0;
            let x0 = row_rect.min.x + indent;
            let plus = Rect::from_center_size(egui::pos2(x0 + 12.0, cy), Vec2::new(20.0, 22.0));
            let handle = Rect::from_center_size(egui::pos2(x0 + 32.0, cy), Vec2::new(16.0, 22.0));
            let pr = ui.interact(plus, Id::unique(("nc-plus", blocks[i].id)), Sense::click());
            let hr = ui.interact(handle, Id::unique(("nc-handle", blocks[i].id)), Sense::click_and_drag());
            widgets::a11y(&pr, tr(env.lang, "a11y_add_block"));
            widgets::a11y(&hr, tr(env.lang, "a11y_block_menu"));
            let p = ui.painter();
            if pr.hovered() {
                p.rect_filled(plus, CornerRadius::same(4), env.pal.hover);
            }
            if hr.hovered() {
                p.rect_filled(handle, CornerRadius::same(4), env.pal.hover);
            }
            p.text(plus.center(), Align2::CENTER_CENTER, "+", FontId::proportional(18.0), env.pal.text_faint);
            for dy in [-5.0f32, 0.0, 5.0] {
                for dx in [-2.5f32, 2.5] {
                    p.circle_filled(handle.center() + Vec2::new(dx, dy), 1.3, env.pal.text_faint);
                }
            }
            if pr.clicked() {
                deferred.push(Deferred::PlusAfter(i));
            }
            if hr.drag_started() {
                egui::DragAndDrop::set_payload(&ctx, DragBlock(blocks[i].id));
            }
            if hr.clicked() {
                self.block_menu = Some(blocks[i].id);
                self.block_menu_frame = ctx.cumulative_frame_nr();
                // the menu acts on the whole selection when this block is part of one
                if self.multi_range(blocks, i).is_none() {
                    self.sel_anchor = None;
                    self.selected = Some(blocks[i].id);
                }
                ctx.memory_mut(|m| m.surrender_focus(text_id(blocks[i].id)));
            }
        }
        if self.block_menu == Some(blocks[i].id) {
            let pos = egui::pos2(row_rect.min.x + indent + 24.0, row_rect.min.y + 24.0);
            self.block_menu_ui(&ctx, blocks, i, pos, env, deferred);
        }
    }

    /// A side-by-side layout: each column is laid out in its own child area.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn show_columns(
        &mut self,
        ui: &mut Ui,
        blocks: &mut [Block],
        start: usize,
        end: usize,
        firsts: &[usize],
        full_width: f32,
        rc: &RowCtx,
        env: &Env,
        rects: &mut Vec<(usize, Rect)>,
        deferred: &mut Vec<Deferred>,
        out: &mut Output,
    ) {
        let pal = env.pal;
        let n = firsts.len();
        // the controls only show while the pointer is over the block of columns; the strip keeps its
        // height so nothing jumps when they appear
        let hover_id = Id::unique(("columns-hover", blocks[start].id));
        let show_bar = ui.ctx().data(|d| d.get_temp::<bool>(hover_id)).unwrap_or(false);
        let region_min = ui.cursor().min;
        ui.horizontal(|ui| {
            ui.set_min_height(22.0);
            if show_bar {
                ui.add_space(rc.gutter);
                ui.label(RichText::new(format!("▥ {}", tr(env.lang, "columns"))).size(11.5).color(pal.text_faint));
                if n < 5 && widgets::icon_button(ui, "+", tr(env.lang, "add_column")).clicked() {
                    deferred.push(Deferred::AddColumn(start));
                }
                if widgets::icon_button(ui, "×", tr(env.lang, "unwrap_columns")).clicked() {
                    deferred.push(Deferred::UnwrapColumns(start));
                }
            }
        });
        let gap = 14.0;
        let col_w = ((full_width - gap * (n as f32 - 1.0)) / n as f32).max(120.0);
        let top = ui.cursor().min;
        let mut bottom = top.y;
        for (c, &first) in firsts.iter().enumerate() {
            let last = firsts.get(c + 1).map(|f| f - 1).unwrap_or(end);
            let x = top.x + c as f32 * (col_w + gap);
            let rect = Rect::from_min_size(egui::pos2(x, top.y), Vec2::new(col_w, 100_000.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(*ui.layout()));
            for i in first..last {
                if !rc.hidden[i] {
                    self.show_row(&mut child, blocks, i, col_w, rc, env, rects, deferred, out);
                }
            }
            bottom = bottom.max(child.min_rect().max.y);
            if c > 0 {
                let sx = x - gap / 2.0;
                ui.painter().vline(sx, top.y..=bottom.max(top.y + 24.0), Stroke::new(1.0, pal.border));
            }
        }
        let region = Rect::from_min_max(region_min, egui::pos2(top.x + full_width, bottom + 6.0));
        let hovered = ui.rect_contains_pointer(region);
        if hovered != show_bar {
            ui.ctx().data_mut(|d| d.insert_temp(hover_id, hovered));
            ui.ctx().request_repaint();
        }
        ui.allocate_rect(Rect::from_min_max(top, egui::pos2(top.x + full_width, bottom + 6.0)), Sense::hover());
    }

    /// Dragging the mouse from one block into another selects whole blocks.
    pub(super) fn drag_across_blocks(&mut self, ctx: &egui::Context, blocks: &[Block], rects: &[(usize, Rect)]) {
        if !ctx.input(|i| i.pointer.primary_down()) {
            self.drag_origin = None;
            return;
        }
        let (Some(origin), Some(p)) = (self.drag_origin, ctx.input(|i| i.pointer.hover_pos())) else { return };
        let (Some(first), Some(last)) = (rects.first(), rects.last()) else { return };
        let Some(oi) = blocks.iter().position(|b| b.id == origin) else { return };
        let target = if p.y < first.1.min.y {
            first.0
        } else if p.y > last.1.max.y {
            last.0
        } else {
            match rects.iter().find(|(_, r)| p.y >= r.min.y && p.y <= r.max.y) {
                Some((j, _)) => *j,
                None => return,
            }
        };
        if target != oi {
            self.sel_anchor = Some(origin);
            self.selected = Some(blocks[target].id);
            self.last_selection = None;
            self.fmt_bar = None;
            self.link_card = None;
            ctx.memory_mut(|m| m.surrender_focus(text_id(origin)));
            self.focused_block = None;
            ctx.request_repaint();
        } else if self.selected.is_some() && self.focused_block.is_none() {
            self.selected = Some(origin);
            self.sel_anchor = Some(origin);
        }
    }
}
