//! Drawing the grid: the strip above the columns, the cells, and the buttons that add and remove.

use super::*;

/// What the person clicked in the grid this frame, and where the cells are.
pub(super) struct Drawn {
    pub(super) cell_rects: Vec<Vec<Rect>>,
    pub(super) grip_clicked: Option<usize>,
    pub(super) strip_clicked: Option<usize>,
    /// A row (grip) or column (strip) being dragged, and whether the mouse was just released.
    pub(super) row_drag: Option<(usize, bool)>,
    pub(super) col_drag: Option<(usize, bool)>,
    pub(super) drop_row: Option<usize>,
    pub(super) drop_col: Option<usize>,
    pub(super) add_row: bool,
    pub(super) add_col: bool,
    /// A link address clicked with ⌘.
    pub(super) open: Option<String>,
}

impl EditorState {
    pub(super) fn draw_grid(
        &mut self,
        ui: &mut Ui,
        g: &Grid,
        cells: &mut [Vec<String>],
        col_ws: &[f32],
        env: &Env,
    ) -> Drawn {
        let (bid, rows, cols, pal) = (g.bid, g.rows, g.cols, env.pal);
        let mut got = Drawn {
            cell_rects: vec![vec![Rect::NOTHING; cols]; rows],
            grip_clicked: None,
            strip_clicked: None,
            row_drag: None,
            col_drag: None,
            drop_row: None,
            drop_col: None,
            add_row: false,
            add_col: false,
            open: None,
        };
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 0.0);
            egui::ScrollArea::horizontal().id_salt(("table-scroll", bid)).auto_shrink([false, true]).show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.add_space(GRIP_W);
                        for (c, &cw) in col_ws.iter().enumerate() {
                            let (r, resp) = ui.allocate_exact_size(Vec2::new(cw, STRIP_H), Sense::click_and_drag());
                            if ui.rect_contains_pointer(r.expand2(Vec2::new(0.0, 4.0))) {
                                ui.painter().text(
                                    r.center(),
                                    Align2::CENTER_CENTER,
                                    "▾",
                                    FontId::proportional(10.0),
                                    pal.text_faint,
                                );
                            }
                            let cross =
                                Rect::from_center_size(egui::pos2(r.max.x - 11.0, r.center().y), Vec2::splat(16.0));
                            if cols > 1 {
                                ui.painter().text(
                                    cross.center(),
                                    Align2::CENTER_CENTER,
                                    "×",
                                    FontId::proportional(15.0),
                                    pal.text_faint,
                                );
                            }
                            if resp.dragged() || resp.drag_stopped() {
                                got.col_drag = Some((c, resp.drag_stopped()));
                            }
                            if resp.clicked() {
                                if cols > 1 && resp.interact_pointer_pos().is_some_and(|p| cross.contains(p)) {
                                    got.drop_col = Some(c);
                                } else {
                                    got.strip_clicked = Some(c);
                                }
                            }
                        }
                    });
                    for (ri, row) in cells.iter_mut().enumerate() {
                        // every cell of a row takes the height of its tallest text
                        let row_base = Base {
                            size: (theme::BODY_SIZE - 1.0) * theme::body_scale(),
                            weight: if ri == 0 { 600.0 } else { 400.0 },
                            color: pal.text,
                            strike: false,
                        };
                        let row_h = row
                            .iter()
                            .enumerate()
                            .map(|(ci, c)| {
                                let job = inline_job(inline::split_fill(c).1, &row_base, pal, col_ws[ci] - 18.0);
                                ui.fonts_mut(|f| f.layout_job(job)).size().y
                            })
                            .fold(row_base.size * 1.5, f32::max);
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            let (grip, gresp) =
                                ui.allocate_exact_size(Vec2::new(GRIP_W, row_h + 10.0), Sense::click_and_drag());
                            if ui.rect_contains_pointer(grip) {
                                ui.painter().text(
                                    grip.center(),
                                    Align2::CENTER_CENTER,
                                    "⠿",
                                    FontId::proportional(11.0),
                                    pal.text_faint,
                                );
                            }
                            if gresp.dragged() || gresp.drag_stopped() {
                                got.row_drag = Some((ri, gresp.drag_stopped()));
                            }
                            if gresp.clicked() {
                                got.grip_clicked = Some(ri);
                            }
                            for (ci, cell) in row.iter_mut().enumerate() {
                                let fill_name = inline::split_fill(cell).0.map(str::to_string);
                                let fill = match fill_name.as_deref() {
                                    Some(n) => pal.option_tokens(n).0,
                                    None if ri == 0 => pal.hover,
                                    None => Color32::TRANSPARENT,
                                };
                                let frame = egui::Frame::NONE
                                    .stroke(Stroke::new(1.0, pal.border))
                                    .fill(fill)
                                    .inner_margin(egui::Margin::symmetric(8, 5));
                                let shown = frame.show(ui, |ui| {
                                    ui.set_min_height(row_h);
                                    // long text wraps inside the cell; a cell stays one line of text
                                    // inline styles (bold, links, colours...) render inside cells too
                                    let cell_base = Base {
                                        size: (theme::BODY_SIZE - 1.0) * theme::body_scale(),
                                        weight: if ri == 0 { 600.0 } else { 400.0 },
                                        color: pal.text,
                                        strike: false,
                                    };
                                    let mut cell_layouter =
                                        |ui: &Ui, buf: &dyn egui::TextBuffer, wrap: f32| -> Arc<egui::Galley> {
                                            let job = inline_job(buf.as_str(), &cell_base, pal, wrap);
                                            ui.fonts_mut(|f| f.layout_job(job))
                                        };
                                    // the text being typed keeps its spaces; the stored cell is trimmed
                                    let cid = Id::unique(("table-cell", bid, ri, ci));
                                    let raw_id = Id::unique(("table-raw", bid, ri, ci));
                                    let body = inline::split_fill(cell).1.to_string();
                                    let mut buf: String = ui
                                        .data(|d| d.get_temp::<String>(raw_id))
                                        .filter(|r| r.trim() == body.as_str())
                                        .unwrap_or_else(|| body.clone());
                                    if self.table_focus == Some((bid, ri, ci)) {
                                        if let Some((a, b)) = self.table_range_set.take() {
                                            set_cursor(ui.ctx(), cid, Caret::Select(a, b), buf.chars().count());
                                        }
                                    }
                                    let o = egui::TextEdit::multiline(&mut buf)
                                        .desired_rows(1)
                                        .return_key(Some(egui::KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter)))
                                        .id(cid)
                                        .frame(egui::Frame::NONE)
                                        .desired_width(col_ws[ci] - 18.0)
                                        .layouter(&mut cell_layouter)
                                        .show(ui);
                                    super::text_paint::paint_underlines(ui.painter(), &o, &buf, pal, cell_base.color);
                                    let resp = o.response.clone();
                                    // ⌘ click on a link opens it
                                    if resp.clicked() && ui.input(|i| i.modifiers.command) {
                                        let at = o.cursor_range.map(|r| r.primary.index.0);
                                        if let Some((_, d0, d1)) = at.and_then(|at| link_target_at(&buf, at)) {
                                            got.open = Some(buf[d0..d1].to_string());
                                        }
                                    }
                                    if resp.has_focus() {
                                        if let Some(r) = o.cursor_range {
                                            let here = o.galley.pos_from_cursor(r.primary);
                                            let first = here.min.y <= 1.0;
                                            let last = here.max.y >= o.galley.rect.max.y - 1.0;
                                            let collapsed = r.primary.index.0 == r.secondary.index.0;
                                            let start = collapsed && r.primary.index.0 == 0;
                                            let end = collapsed && r.primary.index.0 >= o.galley.text().chars().count();
                                            let n = o.galley.text().chars().count();
                                            let at_start = r.primary.index.0 == 0;
                                            let at_end = r.primary.index.0 >= n;
                                            ui.data_mut(|d| {
                                                d.insert_temp(
                                                    Id::unique(("table-edge", bid)),
                                                    (cid, first, last, start, end, at_start, at_end),
                                                )
                                            });
                                        }
                                    }
                                    let buf = buf.replace('\r', "");
                                    ui.data_mut(|d| d.insert_temp(raw_id, buf.clone()));
                                    *cell = inline::set_fill(buf.trim(), fill_name.as_deref());
                                    if self.table_focus == Some((bid, ri, ci)) {
                                        resp.request_focus();
                                        self.table_focus = None;
                                    }
                                });
                                got.cell_rects[ri][ci] = shown.response.rect;
                            }
                            if rows > 1
                                && ui
                                    .add(
                                        egui::Button::new(RichText::new("×").size(15.0).color(pal.text_faint))
                                            .frame(false),
                                    )
                                    .clicked()
                            {
                                got.drop_row = Some(ri);
                            }
                        });
                    }
                });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!("+ {}", tr(env.lang, "table_row"))).size(12.0).color(pal.text_faint),
                        )
                        .frame(false),
                    )
                    .clicked()
                {
                    got.add_row = true;
                }
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!("+ {}", tr(env.lang, "table_col"))).size(12.0).color(pal.text_faint),
                        )
                        .frame(false),
                    )
                    .clicked()
                {
                    got.add_col = true;
                }
            });
        });
        got
    }
}
