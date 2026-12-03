//! The keyboard inside a table: moving between cells and acting on selected cells.

use super::*;

impl EditorState {
    /// Keys inside the focused cell: Tab and Shift+Tab, Enter (cell below), the arrows at the edges of the cell
    /// text. Returns whether a row must be added (Tab or Enter in the last row), and whether cells were selected.
    pub(super) fn cell_keys(&mut self, ctx: &egui::Context, g: &Grid, (r, c): (usize, usize)) -> (bool, bool) {
        let (bid, rows, cols) = (g.bid, g.rows, g.cols);
        let (mut add_row, mut selected_now) = (false, false);
        let cid = Id::unique(("table-cell", bid, r, c));
        let edge: Option<(Id, bool, bool, bool, bool, bool, bool)> =
            ctx.data(|d| d.get_temp(Id::unique(("table-edge", bid))));
        let (first, last, start, end, at_start, at_end) = edge
            .filter(|e| e.0 == cid)
            .map(|e| (e.1, e.2, e.3, e.4, e.5, e.6))
            .unwrap_or((true, true, false, false, false, false));
        let none = Modifiers::NONE;
        let mut target: Option<(usize, usize)> = None;
        // Shift+arrow at the edge of the cell text carries on over the neighbouring cells as a cell selection
        let mut extend: Option<(usize, usize)> = None;
        ctx.input_mut(|i| {
            if first && r > 0 && i.consume_key(Modifiers::SHIFT, Key::ArrowUp) {
                extend = Some((r - 1, c));
            } else if last && r + 1 < rows && i.consume_key(Modifiers::SHIFT, Key::ArrowDown) {
                extend = Some((r + 1, c));
            } else if at_start && c > 0 && i.consume_key(Modifiers::SHIFT, Key::ArrowLeft) {
                extend = Some((r, c - 1));
            } else if at_end && c + 1 < cols && i.consume_key(Modifiers::SHIFT, Key::ArrowRight) {
                extend = Some((r, c + 1));
            } else if i.consume_key(Modifiers::SHIFT, Key::Tab) {
                target = if c > 0 {
                    Some((r, c - 1))
                } else if r > 0 {
                    Some((r - 1, cols - 1))
                } else {
                    None
                };
            } else if i.consume_key(none, Key::Tab) {
                target = Some(if c + 1 < cols { (r, c + 1) } else { (r + 1, 0) });
            } else if !i.modifiers.shift && i.consume_key(none, Key::Enter) {
                target = Some((r + 1, c));
            } else if first && r > 0 && i.consume_key(none, Key::ArrowUp) {
                target = Some((r - 1, c));
            } else if last && r + 1 < rows && i.consume_key(none, Key::ArrowDown) {
                target = Some((r + 1, c));
            } else if start && (c > 0 || r > 0) && i.consume_key(none, Key::ArrowLeft) {
                target = Some(if c > 0 { (r, c - 1) } else { (r - 1, cols - 1) });
            } else if end && (c + 1 < cols || r + 1 < rows) && i.consume_key(none, Key::ArrowRight) {
                target = Some(if c + 1 < cols { (r, c + 1) } else { (r + 1, 0) });
            }
        });
        if let Some(to) = extend {
            self.select_cells(ctx, bid, (r, c), to);
            selected_now = true;
        }
        if let Some((tr, tc)) = target {
            if tr >= rows {
                add_row = true;
            }
            self.table_focus = Some((bid, tr, tc));
        }
        (add_row, selected_now)
    }

    /// Keys on selected cells: extend with Shift+arrows, clear, copy, Escape. Returns whether cells changed.
    pub(super) fn selection_keys(
        &mut self,
        ctx: &egui::Context,
        g: &Grid,
        focused: Option<(usize, usize)>,
        cells: &mut [Vec<String>],
    ) -> bool {
        let mut changed = false;
        if let (Some((_, anchor, head)), None) = (self.table_sel.filter(|s| s.0 == g.bid), focused) {
            let mut to = head;
            ctx.input_mut(|i| {
                if i.consume_key(Modifiers::SHIFT, Key::ArrowUp) {
                    to.0 = to.0.saturating_sub(1);
                } else if i.consume_key(Modifiers::SHIFT, Key::ArrowDown) {
                    to.0 = (to.0 + 1).min(g.rows - 1);
                } else if i.consume_key(Modifiers::SHIFT, Key::ArrowLeft) {
                    to.1 = to.1.saturating_sub(1);
                } else if i.consume_key(Modifiers::SHIFT, Key::ArrowRight) {
                    to.1 = (to.1 + 1).min(g.cols - 1);
                }
            });
            if to != head {
                self.select_cells(ctx, g.bid, anchor, to);
            }
        }
        if let (true, None) = (g.selected.is_some(), focused) {
            let (mut clear, mut esc, mut copy) = (false, false, false);
            ctx.input_mut(|i| {
                clear = i.consume_key(Modifiers::NONE, Key::Backspace) || i.consume_key(Modifiers::NONE, Key::Delete);
                esc = i.consume_key(Modifiers::NONE, Key::Escape);
                copy = i.consume_key(Modifiers::COMMAND, Key::C);
            });
            if clear {
                changed = true;
                for (r, c) in g.selected_cells() {
                    let fill = inline::split_fill(&cells[r][c]).0.map(str::to_string);
                    cells[r][c] = inline::set_fill("", fill.as_deref());
                }
            }
            if copy {
                if let Some((r0, c0, r1, c1)) = g.selected {
                    let tsv: Vec<String> = (r0..=r1)
                        .map(|r| {
                            (c0..=c1)
                                .map(|c| inline::strip(&cells[r][c]).replace(['\t', '\n'], " "))
                                .collect::<Vec<_>>()
                                .join("\t")
                        })
                        .collect();
                    ctx.copy_text(tsv.join("\n"));
                }
            }
            if esc {
                self.table_sel = None;
            }
        }
        changed
    }
}
