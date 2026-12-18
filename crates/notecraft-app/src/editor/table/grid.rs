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
    /// Sort the rows below the header by this column, ascending or not.
    pub(super) sort: Option<(usize, bool)>,
    /// Merge the cells of a row, from a column to another; or split a merged cell.
    pub(super) merge: Option<(usize, usize, usize)>,
    /// Merge a column's rows downwards: (column, first row, last row).
    pub(super) vmerge: Option<(usize, usize, usize)>,
    pub(super) split: Option<(usize, usize)>,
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
            sort: None,
            merge: None,
            vmerge: None,
            split: None,
            drop_row: None,
            drop_col: None,
            add_row: false,
            add_col: false,
            open: None,
        };
        // rows that do not hold the text typed in a column menu are left out of view
        let filter = self.table_filter.get(&bid).filter(|f| !f.1.is_empty() && f.0 < cols).cloned();
        let shown_rows = filter
            .as_ref()
            .map_or(rows, |f| cells.iter().enumerate().filter(|(ri, row)| *ri == 0 || row_matches(row, f)).count());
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
                            egui::Popup::menu(&resp)
                                .id(Id::unique(("table-col-menu", bid, c)))
                                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                                .show(|ui| {
                                    if ui.button(tr(env.lang, "sort_az")).clicked() {
                                        got.sort = Some((c, true));
                                        ui.close();
                                    }
                                    if ui.button(tr(env.lang, "sort_za")).clicked() {
                                        got.sort = Some((c, false));
                                        ui.close();
                                    }
                                    ui.separator();
                                    ui.label(
                                        RichText::new(tr(env.lang, "table_filter")).size(12.0).color(pal.text_faint),
                                    );
                                    let mut text = self
                                        .table_filter
                                        .get(&bid)
                                        .filter(|f| f.0 == c)
                                        .map_or(String::new(), |f| f.1.clone());
                                    if ui.add(egui::TextEdit::singleline(&mut text).desired_width(160.0)).changed() {
                                        if text.is_empty() {
                                            self.table_filter.remove(&bid);
                                        } else {
                                            self.table_filter.insert(bid, (c, text));
                                        }
                                    }
                                });
                            if resp.clicked() {
                                if cols > 1 && resp.interact_pointer_pos().is_some_and(|p| cross.contains(p)) {
                                    got.drop_col = Some(c);
                                } else {
                                    got.strip_clicked = Some(c);
                                }
                            }
                        }
                    });
                    // for each cell: the row of the cell it is merged under, and whether a cell hangs below it
                    let owner_row: Vec<Vec<usize>> = (0..rows)
                        .map(|r| {
                            (0..cols)
                                .map(|c| {
                                    let mut o = r;
                                    while o > 0 && cells[o].get(c).is_some_and(|t| inline::is_under(t)) {
                                        o -= 1;
                                    }
                                    o
                                })
                                .collect()
                        })
                        .collect();
                    let owner_fill: Vec<Vec<Option<String>>> = (0..rows)
                        .map(|r| {
                            (0..cols)
                                .map(|c| {
                                    cells[owner_row[r][c]]
                                        .get(c)
                                        .and_then(|t| inline::split_fill(t).0.map(str::to_string))
                                })
                                .collect()
                        })
                        .collect();
                    let has_below: Vec<Vec<bool>> = (0..rows)
                        .map(|r| {
                            (0..cols)
                                .map(|c| r + 1 < rows && cells[r + 1].get(c).is_some_and(|t| inline::is_under(t)))
                                .collect()
                        })
                        .collect();
                    for (ri, row) in cells.iter_mut().enumerate() {
                        if ri > 0 && filter.as_ref().is_some_and(|f| !row_matches(row, f)) {
                            continue;
                        }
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
                            .filter(|(_, c)| inline::span_of(c) != 0)
                            .map(|(ci, c)| {
                                let w = span_width(col_ws, ci, inline::span_of(c));
                                let job = inline_job(inline::split_fill(c).1, &row_base, pal, w - 18.0);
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
                                let span = inline::span_of(cell);
                                if span == 0 {
                                    continue;
                                }
                                let cell_w = span_width(col_ws, ci, span);
                                if ri > 0 && inline::is_under(cell) {
                                    // merged with the cell above: same fill, no line between, a click goes up
                                    let fill = match owner_fill[ri][ci].as_deref() {
                                        Some(n) => pal.option_tokens(n).0,
                                        None => Color32::TRANSPARENT,
                                    };
                                    let shown = egui::Frame::NONE
                                        .stroke(Stroke::new(1.0, pal.border))
                                        .fill(fill)
                                        .inner_margin(egui::Margin::symmetric(8, 5))
                                        .show(ui, |ui| ui.set_min_size(Vec2::new(cell_w - 18.0, row_h)));
                                    let rect = shown.response.rect;
                                    let cover = if fill == Color32::TRANSPARENT { pal.bg } else { fill };
                                    ui.painter().hline(
                                        rect.min.x + 1.0..=rect.max.x - 1.0,
                                        rect.min.y,
                                        Stroke::new(2.0, cover),
                                    );
                                    let hit =
                                        ui.interact(rect, Id::unique(("table-under", bid, ri, ci)), Sense::click());
                                    if hit.clicked() {
                                        self.table_focus = Some((bid, owner_row[ri][ci], ci));
                                    }
                                    for k in 0..span.max(1) {
                                        if ci + k < cols {
                                            got.cell_rects[ri][ci + k] = rect;
                                        }
                                    }
                                    continue;
                                }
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
                                        .desired_width(cell_w - 18.0)
                                        .layouter(&mut cell_layouter)
                                        .show(ui);
                                    super::text_paint::paint_underlines(ui.painter(), &o, &buf, pal, cell_base.color);
                                    let resp = o.response.clone();
                                    resp.context_menu(|ui| {
                                        let one_row = g.selected.filter(|s| s.0 == s.2 && s.3 > s.1);
                                        if ui
                                            .add_enabled(
                                                one_row.is_some(),
                                                egui::Button::new(tr(env.lang, "cell_merge")),
                                            )
                                            .clicked()
                                        {
                                            if let Some((r, c0, _, c1)) = one_row {
                                                got.merge = Some((r, c0, c1));
                                            }
                                            ui.close();
                                        }
                                        let one_col = g.selected.filter(|s| s.1 == s.3 && s.2 > s.0);
                                        if ui
                                            .add_enabled(
                                                one_col.is_some(),
                                                egui::Button::new(tr(env.lang, "cell_merge_v")),
                                            )
                                            .clicked()
                                        {
                                            if let Some((r0, c, r1, _)) = one_col {
                                                got.vmerge = Some((c, r0, r1));
                                            }
                                            ui.close();
                                        }
                                        if ui
                                            .add_enabled(
                                                span > 1 || has_below[ri][ci],
                                                egui::Button::new(tr(env.lang, "cell_split")),
                                            )
                                            .clicked()
                                        {
                                            got.split = Some((ri, ci));
                                            ui.close();
                                        }
                                    });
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
                                    *cell = inline::set_span(&inline::set_fill(buf.trim(), fill_name.as_deref()), span);
                                    if self.table_focus == Some((bid, ri, ci)) {
                                        resp.request_focus();
                                        self.table_focus = None;
                                    }
                                });
                                for k in 0..span.max(1) {
                                    if ci + k < cols {
                                        got.cell_rects[ri][ci + k] = shown.response.rect;
                                    }
                                }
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
                if filter.is_some() {
                    let label = format!("{} / {}  ·  {}", shown_rows, rows, tr(env.lang, "table_show_all"));
                    if ui
                        .add(egui::Button::new(RichText::new(label).size(12.0).color(pal.accent)).frame(false))
                        .clicked()
                    {
                        self.table_filter.remove(&bid);
                    }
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

/// The width of a cell over `span` columns from `from`.
fn span_width(col_ws: &[f32], from: usize, span: usize) -> f32 {
    col_ws[from..(from + span).min(col_ws.len())].iter().sum()
}

/// Merge the cells `c0..=c1` of a row into the first one, whose text takes the others' text.
pub(super) fn merge_cells(cells: &mut [Vec<String>], r: usize, c0: usize, c1: usize) {
    // a merge already reaching into the range is undone first
    for c in 0..cells[r].len() {
        let n = inline::span_of(&cells[r][c]);
        if n > 1 && c <= c1 && c + n > c0 {
            split_cell(cells, r, c);
        }
    }
    let mut text = inline::split_fill(&cells[r][c0]).1.trim().to_string();
    for cell in cells[r].iter_mut().take(c1 + 1).skip(c0 + 1) {
        let other = inline::split_fill(cell).1.trim().to_string();
        if !other.is_empty() {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&other);
        }
        *cell = inline::set_span("", 0);
    }
    let fill = inline::split_fill(&cells[r][c0]).0.map(str::to_string);
    cells[r][c0] = inline::set_span(&inline::set_fill(&text, fill.as_deref()), c1 - c0 + 1);
}

/// Merge the cells `r0..=r1` of a column into the first one, whose text takes the others' text.
/// Cells already merged sideways are left alone (nothing happens).
pub(super) fn merge_down(cells: &mut [Vec<String>], c: usize, r0: usize, r1: usize) {
    if r1 >= cells.len() || r0 >= r1 || (r0..=r1).any(|r| cells[r].get(c).is_none_or(|t| inline::span_of(t) != 1)) {
        return;
    }
    for row in cells.iter_mut().take(r1 + 1).skip(r0) {
        if inline::is_under(&row[c]) {
            row[c] = inline::set_under(&row[c], false);
        }
    }
    let mut text = inline::split_fill(&cells[r0][c]).1.trim().to_string();
    for row in cells.iter_mut().take(r1 + 1).skip(r0 + 1) {
        let other = inline::split_fill(&row[c]).1.trim().to_string();
        if !other.is_empty() {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&other);
        }
        row[c] = inline::set_under("", true);
    }
    let fill = inline::split_fill(&cells[r0][c]).0.map(str::to_string);
    cells[r0][c] = inline::set_fill(&text, fill.as_deref());
}

/// Undo every vertical merge (before rows are moved, removed or sorted).
pub(super) fn unmerge_vertical(cells: &mut [Vec<String>]) {
    for row in cells.iter_mut() {
        for cell in row.iter_mut() {
            if inline::is_under(cell) {
                *cell = inline::set_under(cell, false);
            }
        }
    }
}

/// Give a merged cell back its columns and rows.
pub(super) fn split_cell(cells: &mut [Vec<String>], r: usize, c: usize) {
    for row in cells.iter_mut().skip(r + 1) {
        match row.get(c) {
            Some(t) if inline::is_under(t) => row[c] = inline::set_under(&row[c], false),
            _ => break,
        }
    }
    let n = inline::span_of(&cells[r][c]);
    if n > 1 {
        for k in 0..n {
            if let Some(cell) = cells[r].get_mut(c + k) {
                *cell = inline::set_span(cell, 1);
            }
        }
    }
}

/// Undo every merge of a table (before columns are added, removed or moved).
pub(super) fn split_all(cells: &mut [Vec<String>]) {
    for r in 0..cells.len() {
        for c in 0..cells[r].len() {
            split_cell(cells, r, c);
        }
    }
}

/// Whether a row has the filter text (any case) in the filtered column.
fn row_matches(row: &[String], filter: &(usize, String)) -> bool {
    row.get(filter.0).is_some_and(|c| inline::split_fill(c).1.to_lowercase().contains(&filter.1.to_lowercase()))
}

/// The rows under the header ordered by one column: numbers as numbers, the rest as text without case.
pub(super) fn sort_rows(cells: &mut [Vec<String>], col: usize, ascending: bool) {
    let key = |row: &Vec<String>| -> String {
        row.get(col).map(|c| inline::split_fill(c).1.trim().to_lowercase()).unwrap_or_default()
    };
    let number = |s: &str| s.replace(['\'', ' ', '\u{a0}'], "").replace(',', ".").parse::<f64>().ok();
    unmerge_vertical(cells);
    if let Some((_, rest)) = cells.split_first_mut() {
        rest.sort_by(|a, b| {
            let (ka, kb) = (key(a), key(b));
            let o = match (number(&ka), number(&kb)) {
                (Some(x), Some(y)) => x.total_cmp(&y),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => ka.cmp(&kb),
            };
            if ascending {
                o
            } else {
                o.reverse()
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(rows: &[[&str; 2]]) -> Vec<Vec<String>> {
        rows.iter().map(|r| r.iter().map(|c| c.to_string()).collect()).collect()
    }

    #[test]
    fn rows_sort_by_number_then_text_and_the_header_stays() {
        let mut t = table(&[["Name", "Qty"], ["b", "10"], ["a", "9"], ["c", "1 250"], ["d", "x"]]);
        sort_rows(&mut t, 1, true);
        let names: Vec<&str> = t.iter().map(|r| r[0].as_str()).collect();
        assert_eq!(names, ["Name", "a", "b", "c", "d"]);
        sort_rows(&mut t, 1, false);
        let names: Vec<&str> = t.iter().map(|r| r[0].as_str()).collect();
        assert_eq!(names, ["Name", "d", "c", "b", "a"]);
    }

    #[test]
    fn cells_merge_and_split_in_a_row() {
        let mut t = table(&[["a", "b"], ["c", "d"]]);
        t[1].push("e".into());
        t[0].push("f".into());
        merge_cells(&mut t, 1, 0, 1);
        assert_eq!(inline::span_of(&t[1][0]), 2);
        assert_eq!(inline::split_fill(&t[1][0]).1, "c d");
        assert_eq!(inline::span_of(&t[1][1]), 0);
        // merging again over a wider range replaces the first merge
        merge_cells(&mut t, 1, 0, 2);
        assert_eq!(inline::span_of(&t[1][0]), 3);
        split_cell(&mut t, 1, 0);
        assert!((0..3).all(|c| inline::span_of(&t[1][c]) == 1));
    }

    #[test]
    fn rows_merge_downwards_and_split_again() {
        let mut t = table(&[["H1", "H2"], ["a", "x"], ["b", "y"], ["c", "z"]]);
        merge_down(&mut t, 0, 1, 3);
        assert_eq!(inline::split_fill(&t[1][0]).1, "a b c");
        assert!(inline::is_under(&t[2][0]) && inline::is_under(&t[3][0]));
        assert!(!inline::is_under(&t[2][1]));
        split_cell(&mut t, 1, 0);
        assert!((1..4).all(|r| !inline::is_under(&t[r][0])));
        merge_down(&mut t, 1, 1, 2);
        sort_rows(&mut t, 0, false);
        assert!(t.iter().all(|r| !inline::is_under(&r[1])), "a sort undoes vertical merges");
    }

    #[test]
    fn a_filter_keeps_rows_holding_the_text_whatever_the_case() {
        let t = table(&[["Anna", "x"], ["BOB", "y"]]);
        assert!(row_matches(&t[1], &(0, "bo".into())));
        assert!(!row_matches(&t[0], &(0, "bo".into())));
    }
}
