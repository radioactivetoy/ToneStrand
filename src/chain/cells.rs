//! The cells of both lanes: clicks, drag and drop, the right-click menu and the warnings under them.

use eframe::egui::{self, CornerRadius, Rect, RichText, Stroke, Vec2};

use super::block::{draw_block, fit_name, NAME_SIZE};
use super::geometry::Geom;
use super::{bw, loop_jacks, Cell, Chain, DragCell, Hit, Selected};
use crate::theme::*;

impl Chain<'_> {
    /// Cells of both lanes.
    pub(super) fn cells(&self, ui: &mut egui::Ui, g: &Geom, hits: &mut Vec<Hit>) {
        let Geom { cols, lower_end, .. } = *g;
        let mut lanes: Vec<(usize, &Vec<Cell>)> = vec![(0, &self.main)];
        if let Some(l) = &self.lower {
            lanes.push((1, l));
        }
        for (lane, cells) in lanes {
            // One name size for the whole lane, so a row of effects reads evenly.
            let lane_size = cells
                .iter()
                .filter_map(|c| match c {
                    Cell::Block { title, category, .. } if category != "Send/Return" => {
                        Some(fit_name(ui.painter(), title, ink(), bw() - 20.0, 2, 14.5).1)
                    }
                    _ => None,
                })
                .fold(14.5_f32, f32::min)
                // A floor: short names stay readable; only a long one goes smaller on its own.
                .max(12.5);
            NAME_SIZE.with(|c| c.set(Some(lane_size)));
            let range = if lane == 0 { 0..cols } else { self.split..lower_end };
            // The lower lane shows its effects and one free place after them; past that the
            // line runs on to the merge without empty boxes.
            let lower_last = if lane == 1 {
                cells.iter().rposition(|c| matches!(c, Cell::Block { .. })).map(|i| i + 1).unwrap_or(self.split).max(self.split)
            } else {
                usize::MAX
            };
            for col in range {
                let cell = cells.get(col).cloned().unwrap_or(Cell::Empty);
                if lane == 1 && col > lower_last && matches!(cell, Cell::Empty) {
                    continue;
                }
                let rect = g.cell_rect(lane, col);
                self.cell(ui, hits, rect, lane, col, &cell);
            }
        }
    }

    /// One cell: its drawing, the light that switches it, drag and drop, clicks, the right-click menu and the hover text.
    fn cell(&self, ui: &mut egui::Ui, hits: &mut Vec<Hit>, rect: Rect, lane: usize, col: usize, cell: &Cell) {
        let is_block = matches!(cell, Cell::Block { .. });
        let sense = if is_block { egui::Sense::click_and_drag() } else { egui::Sense::click() };
        let r = ui.interact(rect, ui.id().with((self.id, lane, col)), sense);
        draw_block(ui, rect, cell, self.selected == Selected::Cell(lane, col), r.hovered(), self.can_add);
        crate::theme::focus_ring(ui, &r, 12);
        r.widget_info(|| {
            let text = match cell {
                Cell::Block { title, subtitle, on, .. } => format!("{title}, {subtitle}, {}", if *on { "on" } else { "off" }),
                Cell::Empty => "Empty place, press Enter to add an effect".to_owned(),
            };
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, text)
        });
        if is_block {
            r.dnd_set_drag_payload(DragCell(lane, col));
        }
        if r.dnd_hover_payload::<DragCell>().is_some() {
            ui.painter().rect_stroke(rect.expand(2.0), CornerRadius::same(11), Stroke::new(2.0_f32, orange()), egui::StrokeKind::Outside);
        }
        if let Some(from) = r.dnd_release_payload::<DragCell>() {
            if (from.0, from.1) != (lane, col) {
                hits.push(Hit::Drop((from.0, from.1), (lane, col)));
            }
        }
        // The light in the corner switches the block on or off.
        let mut light_hit = false;
        if let Cell::Block { on, .. } = cell {
            let light = Rect::from_center_size(rect.right_top() + Vec2::new(-12.0, 18.0), Vec2::splat(18.0));
            let lr = ui.interact(light, ui.id().with((self.id, lane, col, "light")), egui::Sense::click());
            crate::theme::focus_ring(ui, &lr, 9);
            lr.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, *on, "Block on"));
            if lr.hovered() {
                ui.painter().circle_stroke(light.center(), 7.0, Stroke::new(1.5_f32, ink()));
            }
            if lr.clicked() {
                light_hit = true;
                hits.push(Hit::Toggle(lane, col));
            }
            lr.on_hover_text(if *on { "On - click to switch off" } else { "Off - click to switch on" });
        }
        if light_hit {
        } else if r.double_clicked() {
            hits.push(Hit::DoubleClick(lane, col));
        } else if r.clicked() {
            hits.push(Hit::Click(lane, col));
        }
        // A right-click selects the block too, so its knobs show beside the menu that opens.
        if r.secondary_clicked() && matches!(cell, Cell::Block { .. }) {
            hits.push(Hit::Click(lane, col));
        }
        r.context_menu(|ui| {
            if let Cell::Block { on, .. } = cell {
                if ui.button(if *on { "Switch off" } else { "Switch on" }).clicked() {
                    hits.push(Hit::Toggle(lane, col));
                    ui.close_menu();
                }
                if self.can_add && ui.button("Change effect...").clicked() {
                    hits.push(Hit::Change(lane, col));
                    ui.close_menu();
                }
                ui.separator();
                if ui.button(RichText::new("Remove").color(bad())).clicked() {
                    hits.push(Hit::Remove(lane, col));
                    ui.close_menu();
                }
            } else if self.can_add {
                if ui.button("Add effect...").clicked() {
                    hits.push(Hit::Click(lane, col));
                    ui.close_menu();
                }
            } else {
                ui.label("Empty position");
            }
        });
        if let Cell::Block { title, .. } = cell {
            let jacks = loop_jacks(self.unit, title).map(|j| format!("\n{j}")).unwrap_or_default();
            r.on_hover_text(format!("{title}{jacks}\nClick to edit · light or Space: on/off · right-click for more · drag to move\nSelected: Delete removes, Enter changes the effect, arrows pick the next block"));
        } else if self.can_add {
            r.on_hover_text("Empty - click to add an effect, or drop a block here");
        }
    }

    /// A return before its own send can't work: say so under it.
    /// Both lanes count: the lower lane's columns line up with the main lane's.
    pub(super) fn return_warnings(&self, p: &egui::Painter, g: &Geom) {
        let named: Vec<(usize, usize, String)> = [(0usize, Some(&self.main)), (1, self.lower.as_ref())]
            .into_iter()
            .flat_map(|(lane, cells)| {
                cells.into_iter().flat_map(move |cells| {
                    cells.iter().enumerate().filter_map(move |(c, cell)| match cell {
                        Cell::Block { title, category, .. } if category == "Send/Return" => Some((lane, c, title.trim().to_owned())),
                        _ => None,
                    })
                })
            })
            .collect();
        for (lane, c, t) in &named {
            if let Some(n) = t.strip_prefix("Return") {
                let send = format!("Send{n}");
                if named.iter().any(|(_, c2, t2)| c2 > c && *t2 == send) {
                    let r = g.cell_rect(*lane, *c);
                    p.text(
                        r.center_bottom() + Vec2::new(0.0, 4.0),
                        egui::Align2::CENTER_TOP,
                        "before its send",
                        egui::FontId::proportional(10.5),
                        bad(),
                    );
                }
            }
        }
    }
}
