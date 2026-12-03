//! What floats over a table: the selection tint, the format bar and the link address field.

use super::*;
use crate::rich::{BarAction, BarOptions, Format, LinkOutcome};

impl EditorState {
    /// Apply a format to the text selected in `cell` (or the whole cell when nothing is selected), or to every
    /// cell of `many` when there is no single cell.
    pub(super) fn apply_cell_format(
        &mut self,
        ctx: &egui::Context,
        cells: &mut [Vec<String>],
        bid: u64,
        cell: Option<(usize, usize)>,
        many: &[(usize, usize)],
        f: Format,
    ) {
        let Some((r, c)) = cell else {
            for &(r, c) in many {
                cells[r][c] = crate::rich::apply(&cells[r][c], None, f).0;
            }
            return;
        };
        let range = self.cell_range(ctx, bid, r, c);
        let (t, sel) = crate::rich::apply(&cells[r][c], range, f);
        cells[r][c] = t;
        self.table_focus = Some((bid, r, c));
        self.table_range_set = sel;
        ctx.request_repaint();
    }

    /// The text selected in a cell, if any.
    fn cell_range(&self, ctx: &egui::Context, bid: u64, r: usize, c: usize) -> Option<(usize, usize)> {
        cursor_range(ctx, Id::unique(("table-cell", bid, r, c)))
            .map(|(a, b)| (a.min(b), a.max(b)))
            .filter(|g| g.0 != g.1)
            .or(self.table_range.filter(|t| (t.0, t.1, t.2) == (bid, r, c)).map(|t| (t.3, t.4)))
    }

    /// Open the link field for a cell (⌘K or the bar button).
    pub(super) fn edit_cell_link(&mut self, ctx: &egui::Context, cells: &[Vec<String>], bid: u64, r: usize, c: usize) {
        let range = self.cell_range(ctx, bid, r, c).or_else(|| {
            let caret = self.table_range.filter(|t| (t.0, t.1, t.2) == (bid, r, c));
            caret.map(|t| (t.3, t.4))
        });
        self.table_link = Some((bid, r, c, LinkEdit::new(&cells[r][c], range)));
        self.table_range = None;
        self.table_caret = None;
        ctx.request_repaint();
    }

    /// Tint the selected cells and show the format bar. Returns whether cells changed.
    pub(super) fn table_bar(
        &mut self,
        ui: &mut Ui,
        g: &Grid,
        got: &Drawn,
        cells: &mut [Vec<String>],
        env: &Env,
        out: &mut Output,
    ) -> bool {
        let (bid, pal, ctx) = (g.bid, env.pal, ui.ctx().clone());
        // the selection may have just changed under the pointer
        let selected = self.selection_of(g);
        let mut anchor: Option<Rect> = None;
        // the single cell the bar acts on, with the address of the link under its caret
        let mut single: Option<(usize, usize)> = None;
        let mut under_caret: Option<String> = None;
        if let Some((r0, c0, r1, c1)) = selected {
            let area = got.cell_rects[r0][c0].union(got.cell_rects[r1][c1]);
            ui.painter().rect_filled(area, 0.0, pal.accent.gamma_multiply(0.16));
            ui.painter().rect_stroke(area, 0.0, Stroke::new(1.5, pal.accent), egui::StrokeKind::Inside);
            // above the column strip when the first row is part of the selection
            anchor = Some(if r0 == 0 { area.translate(Vec2::new(0.0, -STRIP_H)) } else { area });
        } else if let Some((tb, r, c, a, b)) = self.table_range {
            if tb == bid && r < g.rows && c < g.cols {
                // a plain click: the bar sits above the whole table, so it never hides a neighbouring cell
                anchor = Some(if a == b || r == 0 {
                    got.cell_rects[0][c].translate(Vec2::new(0.0, -STRIP_H))
                } else {
                    got.cell_rects[r][c]
                });
                single = Some((r, c));
                let body = inline::split_fill(&cells[r][c]).1;
                under_caret = link_target_at(body, a).map(|(_, d0, d1)| body[d0..d1].to_string());
            }
        }
        let Some(anchor) = anchor.filter(|_| self.table_link.as_ref().is_none_or(|l| l.0 != bid)) else {
            // only the table that showed the bar closes it, not the other tables of the page
            if self.table_bar_owner.is_none_or(|o| o == bid) {
                self.table_bar_rect = None;
                self.table_menu = BarMenu::Closed;
                self.table_bar_owner = None;
            }
            return false;
        };
        let options = BarOptions { fill: true, link: single.is_some(), open: under_caret.is_some() };
        let id = Id::unique(("table-bar", bid));
        let (rect, action) = crate::rich::format_bar(&ctx, id, anchor, &mut self.table_menu, options, pal, env.lang);
        self.table_bar_rect = Some(rect);
        self.table_bar_owner = Some(bid);
        match action {
            Some(BarAction::Format(f)) => {
                let many: Vec<(usize, usize)> = cells_in(selected);
                self.apply_cell_format(&ctx, cells, bid, single, &many, f);
                return true;
            }
            Some(BarAction::Link) => {
                if let Some((r, c)) = single {
                    self.edit_cell_link(&ctx, cells, bid, r, c);
                }
            }
            Some(BarAction::OpenLink) => {
                if let Some(address) = under_caret {
                    out.actions.push(open_link(&address));
                }
            }
            None => {}
        }
        false
    }

    /// The link address field of a cell, below it. Returns whether the cell changed.
    pub(super) fn cell_link_field(
        &mut self,
        ctx: &egui::Context,
        g: &Grid,
        got: &Drawn,
        cells: &mut [Vec<String>],
        env: &Env,
    ) -> bool {
        let Some((bid, r, c, mut link)) = self.table_link.clone().filter(|l| l.0 == g.bid) else { return false };
        if r >= g.rows || c >= g.cols {
            self.table_link = None;
            return false;
        }
        let pos = got.cell_rects[r][c].left_bottom() + Vec2::new(0.0, 4.0);
        let (rect, outcome) = crate::rich::link_field(ctx, pos, &mut link.url, link.existing.is_some(), env.lang);
        self.table_bar_rect = Some(rect);
        self.table_bar_owner = Some(bid);
        if outcome == LinkOutcome::Typing {
            self.table_link = Some((bid, r, c, link));
            return false;
        }
        self.table_link = None;
        self.table_focus = Some((bid, r, c));
        ctx.request_repaint();
        if outcome == LinkOutcome::Cancel {
            return false;
        }
        let Some(new) = link.apply_to(&cells[r][c], outcome == LinkOutcome::Unlink) else { return false };
        cells[r][c] = new;
        true
    }
}
