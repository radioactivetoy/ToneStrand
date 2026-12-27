//! What can be clicked or dragged on the lines: the gap menus, the "+" after the lower lane and the split and merge dots.

use eframe::egui::{self, CornerRadius, Pos2, Rect, Stroke, Vec2};

use super::geometry::{col_x, Geom};
use super::{bh, bw, Chain, DragCell, Hit, Selected, GAP, IO_W};
use crate::theme::*;

impl Chain<'_> {
    /// The line between two places on the main lane: click it to split there, add an effect, add a send/return, or move the
    /// split or merge there. (Registered before the blocks, so a block always wins where they touch.)
    pub(super) fn gap_menus(&self, ui: &mut egui::Ui, p: &egui::Painter, g: &Geom, hits: &mut Vec<Hit>) {
        let Geom { cols, separate, total_cols, left, main_y, .. } = *g;
        if self.can_add {
            for c in 0..=cols {
                let x = if c == cols && cols < total_cols { col_x(left, cols) - GAP / 2.0 } else { col_x(left, c) - GAP / 2.0 };
                let rect = Rect::from_center_size(Pos2::new(x, main_y), Vec2::new(GAP + 10.0, 26.0));
                let pid = ui.scope_id().with((self.id, "gap", c));
                let r = ui.interact(rect, pid.with("hit"), egui::Sense::click());
                let open = egui::Popup::is_id_open(ui.ctx(), pid);
                if r.hovered() || r.has_focus() || open {
                    p.circle_filled(rect.center(), 8.0, accent_fill());
                    p.text(rect.center(), egui::Align2::CENTER_CENTER, "+", egui::FontId::proportional(13.0), on_accent());
                }
                if r.clicked() {
                    egui::Popup::toggle_id(ui.ctx(), pid);
                }
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Add or split here"));
                let r = r.on_hover_text("Click to split here, add an effect or a send/return");
                egui::Popup::from_response(&r)
                    .id(pid)
                    .open_memory(None)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| {
                        ui.set_min_width(230.0);
                        let mut chosen = None;
                        if self.lower.is_none() {
                            let b = ui.add_enabled(self.can_split, egui::Button::new("Split here (a parallel lane)"));
                            if b.on_disabled_hover_text("No free slot left on this path for a parallel lane").clicked() {
                                chosen = Some(Hit::GapSplit(c));
                            }
                        } else {
                            if ui.button("Move the split here").clicked() {
                                chosen = Some(Hit::MoveSplit(c));
                            }
                            if !separate && ui.button("Move the merge here").clicked() {
                                chosen = Some(Hit::MoveMerge(c));
                            }
                        }
                        if ui.button("Add an effect here...").clicked() {
                            chosen = Some(Hit::GapAdd(c));
                        }
                        ui.separator();
                        if ui
                            .button("Add an FX loop here (send + return)...")
                            .on_hover_text("One block that sends out and returns: the usual way to add pedals in a loop")
                            .clicked()
                        {
                            chosen = Some(Hit::GapSendReturn(c, 0));
                        }
                        if ui.button("Add a send here...").clicked() {
                            chosen = Some(Hit::GapSendReturn(c, 1));
                        }
                        if ui.button("Add a return here...").on_hover_text("Put it after its send").clicked() {
                            chosen = Some(Hit::GapSendReturn(c, 2));
                        }
                        if let Some(h) = chosen {
                            hits.push(h);
                            egui::Popup::close_id(ui.ctx(), pid);
                        }
                    });
            }
        }
    }

    /// One more "+" just after the lower lane, so it can hold more effects.
    /// With the path full it is only a place to drop a block on, so it shows only while one is dragged.
    pub(super) fn extend_slot(&self, ui: &mut egui::Ui, g: &Geom, hits: &mut Vec<Hit>) {
        let Geom { lower_end, total_cols, left, low_y, .. } = *g;
        if self.lower.is_some()
            && self.can_extend_lower
            && (self.can_add_lower || egui::DragAndDrop::has_payload_of_type::<DragCell>(ui.ctx()))
        {
            let ex_x = if lower_end < total_cols { col_x(left, lower_end) + bw() / 2.0 } else { col_x(left, lower_end) + IO_W / 2.0 };
            let rect = Rect::from_center_size(Pos2::new(ex_x, low_y), Vec2::new(46.0, bh() - 16.0));
            let r = ui.interact(rect, ui.scope_id().with((self.id, "extend")), egui::Sense::click());
            let col = if r.hovered() || r.dnd_hover_payload::<DragCell>().is_some() { accent() } else { crate::theme::line() };
            ui.painter().rect_filled(rect, CornerRadius::same(8), bg());
            ui.painter().rect_stroke(rect, CornerRadius::same(8), Stroke::new(1.0_f32, col), egui::StrokeKind::Inside);
            if self.can_add_lower {
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "+", egui::FontId::proportional(18.0), col);
            }
            if let Some(from) = r.dnd_release_payload::<DragCell>() {
                hits.push(Hit::DropExtend((from.0, from.1)));
            }
            let tip = if self.can_add_lower {
                "Add another effect to the parallel lane (or drop a block here)"
            } else {
                "Drop a main-lane block here to move it onto the parallel lane"
            };
            if r.on_hover_text(tip).clicked() && self.can_add_lower {
                hits.push(Hit::ExtendLower);
            }
        }
    }

    /// The split and merge dots, drawn last so they sit on the lines.
    pub(super) fn split_dots(&self, ui: &mut egui::Ui, g: &Geom, hits: &mut Vec<Hit>) {
        let Geom { cols, separate, total_cols, left, main_y, sx, mx, .. } = *g;
        if self.lower.is_some() {
            // Lanes that don't merge have no merge dot.
            let dots: &[(bool, f32, Selected)] =
                if separate { &[(true, sx, Selected::Split)] } else { &[(true, sx, Selected::Split), (false, mx, Selected::Merge)] };
            for &(is_split, x, sel) in dots {
                let c = Pos2::new(x, main_y);
                let rect = Rect::from_center_size(c, Vec2::splat(22.0));
                let id = ui.scope_id().with((self.id, if is_split { "split" } else { "merge" }));
                let r = ui.interact(rect, id, egui::Sense::click_and_drag());
                let active = self.selected == sel || r.hovered() || r.dragged();
                ui.painter().circle_filled(
                    c,
                    if active { 8.0 } else { 6.5 },
                    if self.selected == sel || r.dragged() { accent() } else { muted() },
                );
                ui.painter().circle_stroke(c, 7.5, Stroke::new(2.0_f32, bg()));
                if r.dragged() {
                    if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                        let range = if is_split { 0..=cols.saturating_sub(1) } else { self.split..=cols };
                        let x_of = |col: usize| {
                            let vcol = if !is_split && col >= cols { total_cols } else { col };
                            col_x(left, vcol) - GAP / 2.0
                        };
                        if let Some(best) = range.min_by(|&a, &b| (x_of(a) - pos.x).abs().total_cmp(&(x_of(b) - pos.x).abs())) {
                            let target_c = Pos2::new(x_of(best), main_y);
                            ui.painter().circle_stroke(target_c, 9.5, Stroke::new(1.5_f32, accent()));
                            let cur = if is_split { self.split } else { self.merge };
                            if best != cur {
                                hits.push(if is_split { Hit::MoveSplit(best) } else { Hit::MoveMerge(best) });
                            }
                        }
                    }
                }
                let tip = if is_split {
                    "Split: click for settings, or drag left/right to move"
                } else {
                    "Merge: click for settings, or drag left/right to move"
                };
                let r = r.on_hover_text(tip);
                if r.clicked() || r.drag_started() {
                    hits.push(if is_split { Hit::Split } else { Hit::Merge });
                }
            }
        }
    }
}
