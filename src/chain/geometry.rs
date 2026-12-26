//! Where everything of one diagram sits, and the lines that join its lanes.

use eframe::egui::{self, Pos2, Rect, Stroke, Vec2};

use super::terminals::TERMINAL_R;
use super::{bh, bw, Chain, BW, GAP, IO_W, MIN_BW, ROW_GAP};
use crate::theme::*;

pub(super) fn col_x(left: f32, col: usize) -> f32 {
    // Positions start one gap to the right of the IN box.
    left + IO_W + GAP + col as f32 * (bw() + GAP)
}

/// Where everything of one diagram sits: the lanes' columns and rows, and the lines that join them.
#[derive(Clone, Copy)]
pub(super) struct Geom {
    pub(super) cols: usize,
    pub(super) lower_end: usize,
    /// Lanes that don't merge again: lane B runs to its own OUT under lane A's.
    pub(super) separate: bool,
    pub(super) total_cols: usize,
    pub(super) area: Rect,
    pub(super) left: f32,
    pub(super) main_y: f32,
    pub(super) low_y: f32,
    pub(super) mid_y: f32,
    pub(super) line: Stroke,
    pub(super) in_rect: Rect,
    pub(super) out_rect: Rect,
    pub(super) lx_start: f32,
    pub(super) lx_end: f32,
    pub(super) sx: f32,
    pub(super) mx: f32,
}

impl Geom {
    /// The rectangle of the cell at a lane and column.
    pub(super) fn cell_rect(&self, lane: usize, col: usize) -> Rect {
        let y = if lane == 0 { self.main_y } else { self.low_y };
        Rect::from_center_size(Pos2::new(col_x(self.left, col) + bw() / 2.0, y), Vec2::new(bw(), bh()))
    }
}

impl Chain<'_> {
    /// Sizes the diagram, takes its room in the ui and works out where its lanes and lines go.
    pub(super) fn geometry(&self, ui: &mut egui::Ui) -> Geom {
        let cols = self.cols;
        let lower_end = self.lower.as_ref().map(|l| l.len().max(self.split)).unwrap_or(0);
        // Lanes that don't merge again: lane B runs to its own OUT under lane A's.
        let separate = self.lower.is_some() && self.lower_output.is_some();
        // Lane B's OUT sits in the last column's place: keep the "+" after lane B clear of it.
        let extra = usize::from(separate && self.can_extend_lower && lower_end >= cols);
        let total_cols = cols.max(lower_end) + extra;
        let rows = if self.lower.is_some() { 2 } else { 1 };
        // Blocks share the visible width (inside a sideways scroll area, the clip is what's seen).
        let view = self.width;
        let fit = (view - 8.0 - 2.0 * IO_W - (total_cols as f32 + 1.0) * GAP) / total_cols.max(1) as f32;
        BW.with(|c| c.set(fit.clamp(MIN_BW, 170.0)));
        let width = 2.0 * IO_W + (total_cols as f32 + 1.0) * GAP + total_cols as f32 * bw();
        let height = rows as f32 * bh() + (rows - 1) as f32 * ROW_GAP + 8.0;
        let (area, _) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::hover());
        let left = area.left();
        let top = area.top() + 4.0;
        let main_y = top + bh() / 2.0;
        let low_y = top + bh() + ROW_GAP + bh() / 2.0;
        let mid_y = (main_y + low_y) / 2.0;
        let line = Stroke::new(2.0_f32, muted());
        let in_rect = Rect::from_min_size(Pos2::new(left, top), Vec2::new(IO_W, bh()));
        let out_rect = Rect::from_min_size(Pos2::new(col_x(left, total_cols), top), Vec2::new(IO_W, bh()));

        // The lower lane and its connections.
        let merge_visual_col = if self.merge >= cols { total_cols } else { self.merge };
        // (A merge right on the split is drawn splayed so the two lines don't overlap; with no merge
        // there is nothing to splay, and the lane would step sideways for no reason.)
        let splay = if merge_visual_col == self.split && !separate { 5.0 } else { 0.0 };
        let lx_start = col_x(left, self.split) - GAP / 2.0;
        let lx_end = col_x(left, lower_end) - GAP / 2.0;
        let sx = lx_start - splay;
        let mx = col_x(left, merge_visual_col) - GAP / 2.0 + splay;
        Geom { cols, lower_end, separate, total_cols, area, left, main_y, low_y, mid_y, line, in_rect, out_rect, lx_start, lx_end, sx, mx }
    }

    /// The main line, and the lower lane's lines up to the split and the merge.
    pub(super) fn draw_lines(&self, p: &egui::Painter, g: &Geom) {
        let Geom { separate, main_y, low_y, mid_y, line, in_rect, out_rect, lx_start, lx_end, sx, mx, .. } = *g;
        let (line_from, line_to) = (in_rect.center().x + TERMINAL_R, out_rect.center().x - TERMINAL_R);
        p.line_segment([Pos2::new(line_from, main_y), Pos2::new(line_to, main_y)], line);
        if self.lower.is_some() {
            if (sx - lx_start).abs() < 1.0 {
                p.line_segment([Pos2::new(sx, main_y), Pos2::new(sx, low_y)], line);
            } else {
                p.line_segment([Pos2::new(sx, main_y), Pos2::new(sx, mid_y)], line);
                p.line_segment([Pos2::new(sx, mid_y), Pos2::new(lx_start, mid_y)], line);
                p.line_segment([Pos2::new(lx_start, mid_y), Pos2::new(lx_start, low_y)], line);
            }
            if separate {
                // No merge: lane B ends in its own OUT, not back on lane A.
                p.line_segment([Pos2::new(lx_start, low_y), Pos2::new(out_rect.center().x - TERMINAL_R, low_y)], line);
            } else if lx_end <= mx + 1.0 {
                p.line_segment([Pos2::new(lx_start, low_y), Pos2::new(mx, low_y)], line);
                p.line_segment([Pos2::new(mx, low_y), Pos2::new(mx, main_y)], line);
            } else {
                p.line_segment([Pos2::new(lx_start, low_y), Pos2::new(lx_end, low_y)], line);
                p.line_segment([Pos2::new(lx_end, low_y), Pos2::new(lx_end, mid_y)], line);
                p.line_segment([Pos2::new(lx_end, mid_y), Pos2::new(mx, mid_y)], line);
                p.line_segment([Pos2::new(mx, mid_y), Pos2::new(mx, main_y)], line);
            }
        }
    }
}
