//! Keyboard keys for the selected block.

use eframe::egui;

use super::geometry::Geom;
use super::{Cell, Chain, Hit, Selected};

impl Chain<'_> {
    /// Keys for the selected block: Space on/off, Delete removes, Enter changes it, arrows pick the next block.
    pub(super) fn keys(&self, ui: &mut egui::Ui, g: &Geom, hits: &mut Vec<Hit>) {
        let Geom { cols, total_cols, .. } = *g;
        if let Selected::Cell(lane, col) = self.selected {
            let cells = if lane == 0 { Some(&self.main) } else { self.lower.as_ref() };
            let is_block = |l: usize, c: usize| {
                let cs = if l == 0 { Some(&self.main) } else { self.lower.as_ref() };
                cs.and_then(|cs| cs.get(c)).is_some_and(|x| matches!(x, Cell::Block { .. }))
            };
            if cells.and_then(|c| c.get(col)).is_some_and(|c| matches!(c, Cell::Block { .. })) && !ui.ctx().egui_wants_keyboard_input() {
                let (space, del, enter, left, right, up, down) = ui.input(|i| {
                    (
                        i.key_pressed(egui::Key::Space),
                        i.key_pressed(egui::Key::Delete),
                        i.key_pressed(egui::Key::Enter),
                        i.key_pressed(egui::Key::ArrowLeft),
                        i.key_pressed(egui::Key::ArrowRight),
                        i.key_pressed(egui::Key::ArrowUp),
                        i.key_pressed(egui::Key::ArrowDown),
                    )
                });
                if space {
                    hits.push(Hit::Toggle(lane, col));
                }
                if del {
                    hits.push(Hit::Remove(lane, col));
                }
                if enter && self.can_add {
                    hits.push(Hit::Change(lane, col));
                }
                let width = total_cols.max(cols);
                if left {
                    if let Some(c) = (0..col).rev().find(|c| is_block(lane, *c)) {
                        hits.push(Hit::Click(lane, c));
                    }
                }
                if right {
                    if let Some(c) = (col + 1..width).find(|c| is_block(lane, *c)) {
                        hits.push(Hit::Click(lane, c));
                    }
                }
                if (up && lane == 1) || (down && lane == 0 && self.lower.is_some()) {
                    let other = 1 - lane;
                    let near = (0..width).filter(|c| is_block(other, *c)).min_by_key(|c| (*c as i64 - col as i64).abs());
                    if let Some(c) = near {
                        hits.push(Hit::Click(other, c));
                    }
                }
            }
        }
    }
}
