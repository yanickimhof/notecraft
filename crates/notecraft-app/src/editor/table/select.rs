//! Selecting cells with the pointer, and following the caret and text selection of the focused cell.

use super::*;

impl EditorState {
    /// Row grip, column strip, shift-click, drag from one cell to another, and Escape inside a cell.
    pub(super) fn pointer_selection(
        &mut self,
        ctx: &egui::Context,
        g: &Grid,
        got: &Drawn,
        focused: Option<(usize, usize)>,
    ) {
        let (bid, rows, cols) = (g.bid, g.rows, g.cols);
        // selecting cells: row grip, column strip, shift-click, drag from one cell to another
        let hit = |p: egui::Pos2| -> Option<(usize, usize)> {
            (0..rows).flat_map(|r| (0..cols).map(move |c| (r, c))).find(|&(r, c)| got.cell_rects[r][c].contains(p))
        };
        if let Some(r) = got.grip_clicked {
            self.select_cells(ctx, bid, (r, 0), (r, cols - 1));
        }
        if let Some(c) = got.strip_clicked {
            self.select_cells(ctx, bid, (0, c), (rows - 1, c));
        }
        let (pressed, down, shift, pos) = ctx.input(|i| {
            (i.pointer.primary_pressed(), i.pointer.primary_down(), i.modifiers.shift, i.pointer.interact_pos())
        });
        let on_bar = self.table_bar_rect.zip(pos).is_some_and(|(r, p)| r.contains(p));
        if pressed && !on_bar {
            if let Some(at) = pos.and_then(hit) {
                self.table_caret = (!shift).then_some((bid, at.0, at.1));
                match self.table_last.filter(|l| l.0 == bid) {
                    Some((_, lr, lc)) if shift => self.select_cells(ctx, bid, (lr, lc), at),
                    _ => {
                        self.table_press = Some((bid, at.0, at.1));
                        if self.table_sel.is_some_and(|s| s.0 == bid) {
                            self.table_sel = None;
                        }
                    }
                }
            }
        }
        if down {
            if let (Some((pb, pr, pc)), Some(at)) = (self.table_press, pos.and_then(hit)) {
                if pb == bid && (pr, pc) != at {
                    self.select_cells(ctx, bid, (pr, pc), at);
                }
            }
        } else if self.table_press.is_some_and(|p| p.0 == bid) {
            self.table_press = None;
        }
        // an Escape inside a cell selects that cell
        if let Some((r, c)) = focused {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                self.select_cells(ctx, bid, (r, c), (r, c));
            }
        }
    }

    /// Keep the text selected inside the focused cell (the format bar acts on it).
    pub(super) fn track_cell(
        &mut self,
        ctx: &egui::Context,
        bid: u64,
        focused: Option<(usize, usize)>,
        selected_now: bool,
    ) {
        // typing puts the bar away until the next click or selection
        let typed = ctx.input(|i| {
            i.events.iter().any(|e| match e {
                egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Cut => true,
                egui::Event::Key { pressed: true, modifiers, .. } => !modifiers.command,
                _ => false,
            })
        });
        if typed && self.table_caret.is_some_and(|c| c.0 == bid) {
            self.table_caret = None;
        }
        // the text selected inside the focused cell (the format bar acts on it); a clicked cell with
        // nothing selected is kept as an empty range, which formats the whole cell
        if let Some((r, c)) = focused {
            self.table_last = Some((bid, r, c));
            let cid = Id::unique(("table-cell", bid, r, c));
            let rg = egui::text_edit::TextEditState::load(ctx, cid)
                .and_then(|s| s.cursor.char_range())
                .map(|g| (g.primary.index.0.min(g.secondary.index.0), g.primary.index.0.max(g.secondary.index.0)));
            let clicked = self.table_caret == Some((bid, r, c));
            self.table_range = rg.filter(|g| g.0 != g.1 || clicked).map(|g| (bid, r, c, g.0, g.1));
            if !selected_now && self.table_sel.is_some_and(|s| s.0 == bid) {
                self.table_sel = None;
            }
        } else if self.table_range.is_some_and(|t| t.0 == bid) {
            let over =
                self.table_bar_rect.zip(ctx.input(|i| i.pointer.interact_pos())).is_some_and(|(r, p)| r.contains(p));
            if !over {
                self.table_range = None;
            }
        }
    }
}
