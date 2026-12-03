//! The table block: cells, rows and columns, keyboard moves between cells.

use super::*;

mod bar;
mod grid;
mod keys;
mod layout;
mod select;

use grid::Drawn;

const GRIP_W: f32 = 14.0;
/// Height of the strip above the columns (select a column, delete it).
const STRIP_H: f32 = 18.0;

/// The table being drawn this frame.
struct Grid {
    bid: u64,
    rows: usize,
    cols: usize,
    /// The selected rectangle (first row, first column, last row, last column).
    selected: Option<(usize, usize, usize, usize)>,
}

impl Grid {
    fn selected_cells(&self) -> Vec<(usize, usize)> {
        cells_in(self.selected)
    }
}

fn cells_in(rect: Option<(usize, usize, usize, usize)>) -> Vec<(usize, usize)> {
    let Some((r0, c0, r1, c1)) = rect else { return Vec::new() };
    (r0..=r1).flat_map(|r| (c0..=c1).map(move |c| (r, c))).collect()
}

impl EditorState {
    fn select_cells(&mut self, ctx: &egui::Context, bid: u64, a: (usize, usize), b: (usize, usize)) {
        self.table_sel = Some((bid, a, b));
        self.table_range = None;
        ctx.memory_mut(|m| {
            if let Some(f) = m.focused() {
                m.surrender_focus(f);
            }
        });
    }

    /// The selected rectangle of this table, kept inside its size.
    fn selection_of(&self, g: &Grid) -> Option<(usize, usize, usize, usize)> {
        let (_, a, b) = self.table_sel.filter(|s| s.0 == g.bid)?;
        Some((
            a.0.min(b.0).min(g.rows - 1),
            a.1.min(b.1).min(g.cols - 1),
            a.0.max(b.0).min(g.rows - 1),
            a.1.max(b.1).min(g.cols - 1),
        ))
    }

    pub(super) fn table_ui(
        &mut self,
        ui: &mut Ui,
        blocks: &mut [Block],
        cx: &BlockCx,
        sink: &mut Sink,
    ) -> egui::Response {
        let (i, width, env) = (cx.i, cx.width, cx.env);
        let out = &mut *sink.out;
        let bid = blocks[i].id;
        let mut cells = notecraft_core::blocks::table_cells(&blocks[i].text);
        let before = cells.clone();
        // typing joins one undo step per burst; formats, links and structure changes get a step of their own
        let mut structural = false;
        let mut g = Grid { bid, rows: cells.len(), cols: cells.first().map_or(1, Vec::len), selected: None };
        g.selected = self.selection_of(&g);
        let col_ws = layout::column_widths(&cells, width);
        // a new table puts the caret in its first cell
        if self.focus.is_some_and(|(fb, _)| fb == bid) {
            self.clear_focus();
            self.table_focus = Some((bid, 0, 0));
        }
        let ctx = ui.ctx().clone();
        let focused = (0..g.rows)
            .flat_map(|r| (0..g.cols).map(move |c| (r, c)))
            .find(|&(r, c)| ctx.memory(|m| m.has_focus(Id::unique(("table-cell", bid, r, c)))));
        let (mut add_row, mut selected_now) = (false, false);
        if let Some(at) = focused {
            (add_row, selected_now) = self.cell_keys(&ctx, &g, at);
        }
        // formatting shortcuts act on the text selected in a cell, or on every selected cell
        if focused.is_some() || g.selected.is_some() {
            if let Some(kind) = crate::rich::style_shortcut(&ctx) {
                structural = true;
                let f = crate::rich::Format::Style(kind);
                self.apply_cell_format(&ctx, &mut cells, bid, focused, &g.selected_cells(), f);
            }
        }
        // ⌘K on a selection asks for a link address
        if let Some((r, c)) = focused {
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::K)) {
                self.edit_cell_link(&ctx, &cells, bid, r, c);
            }
        }
        structural |= self.selection_keys(&ctx, &g, focused, &mut cells);
        self.track_cell(&ctx, bid, focused, selected_now);
        let got = self.draw_grid(ui, &g, &mut cells, &col_ws, env);
        self.pointer_selection(&ctx, &g, &got, focused);
        structural |= self.table_bar(ui, &g, &got, &mut cells, env, out);
        structural |= self.cell_link_field(&ctx, &g, &got, &mut cells, env);
        if let Some(address) = &got.open {
            out.actions.push(open_link(address));
        }

        add_row |= got.add_row;
        structural |= got.drop_row.is_some() || got.drop_col.is_some() || add_row || got.add_col;
        if let Some(r) = got.drop_row {
            cells.remove(r);
        }
        if let Some(c) = got.drop_col {
            for row in &mut cells {
                row.remove(c);
            }
        }
        if add_row {
            cells.push(vec![String::new(); g.cols]);
        }
        if got.add_col {
            for row in &mut cells {
                row.push(String::new());
            }
        }
        if cells != before || blocks[i].text.trim().is_empty() && cells != notecraft_core::blocks::table_cells("") {
            let snapshot = blocks.to_vec();
            blocks[i].text = notecraft_core::blocks::cells_to_text(&cells);
            let group = (!structural).then(|| format!("t{bid}"));
            self.record(env.key, &snapshot, group.as_deref());
            out.changed = true;
        }
        ui.allocate_rect(ui.min_rect(), Sense::hover())
    }
}
