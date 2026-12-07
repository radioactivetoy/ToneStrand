//! The round IN and OUT terminals, and the line from path 1 into path 2.

use eframe::egui::{self, Pos2, Rect, Stroke, Vec2};

use super::geometry::Geom;
use super::{bh, Chain, Ends, Hit, Selected, IO_W};
use crate::theme::*;

/// Radius of the round IN / OUT terminals.
pub(super) const TERMINAL_R: f32 = 21.0;

fn io_box(ui: &egui::Ui, rect: Rect, text: &str, selected: bool, hovered: bool) {
    let p = ui.painter();
    // A small round terminal; click it for the input or output settings.
    let c = rect.center();
    p.circle_filled(c, TERMINAL_R, if hovered { card_hi() } else { panel() });
    p.circle_stroke(
        c,
        TERMINAL_R,
        Stroke::new(if selected { 2.0_f32 } else { 1.0_f32 }, if selected { accent() } else { crate::theme::line() }),
    );
    p.text(c, egui::Align2::CENTER_CENTER, text, egui::FontId::monospace(11.5), if hovered || selected { ink() } else { muted() });
}

/// The route under a terminal, small.
fn terminal_caption(ui: &egui::Ui, centre: Pos2, text: &str) {
    if !text.is_empty() {
        ui.painter().text(
            centre + Vec2::new(0.0, TERMINAL_R + 3.0),
            egui::Align2::CENTER_TOP,
            text,
            egui::FontId::proportional(10.5),
            muted(),
        );
    }
}

/// Path 1 flowing into path 2: a line from path 1's OUT (`from`, a terminal centre) out to its
/// right, down past the bottom of path 1's diagram (`bottom`), left to above path 2's IN (`to`)
/// and down into it, with an arrowhead. The two diagrams are separate widgets, so the editor
/// draws this after both, from the `Ends` each returned.
pub fn draw_feed(painter: &egui::Painter, from: Pos2, bottom: f32, to: Pos2) {
    let line = Stroke::new(2.0_f32, muted());
    let xr = from.x + TERMINAL_R + 5.0;
    let y_run = bottom + 3.0;
    let tip = Pos2::new(to.x, to.y - TERMINAL_R - 1.0);
    painter.line_segment([Pos2::new(from.x + TERMINAL_R, from.y), Pos2::new(xr, from.y)], line);
    painter.line_segment([Pos2::new(xr, from.y), Pos2::new(xr, y_run)], line);
    painter.line_segment([Pos2::new(xr, y_run), Pos2::new(to.x, y_run)], line);
    painter.line_segment([Pos2::new(to.x, y_run), Pos2::new(to.x, tip.y - 6.0)], line);
    // egui's fonts have no arrow: paint the head.
    painter.add(egui::Shape::convex_polygon(
        vec![tip, Pos2::new(to.x - 5.5, tip.y - 8.0), Pos2::new(to.x + 5.5, tip.y - 8.0)],
        muted(),
        Stroke::NONE,
    ));
}

/// How far to the left of path 2's diagram its "PATH 2" title must start so the line coming down
/// into its IN (`draw_feed`) doesn't cross it.
pub const FED_TITLE_INDENT: f32 = IO_W + 4.0;

impl Chain<'_> {
    /// The round IN and OUT terminals (and lane B's own OUT), and where they were drawn.
    pub(super) fn terminals(&self, ui: &mut egui::Ui, g: &Geom, hits: &mut Vec<Hit>) -> Ends {
        let Geom { separate, area, low_y, in_rect, out_rect, .. } = *g;
        // Input and output.
        let lower_out_rect = Rect::from_min_size(Pos2::new(out_rect.left(), low_y - bh() / 2.0), out_rect.size());
        let terminals = [
            (in_rect, "IN", "in", Selected::Input, (|| Hit::Input) as fn() -> Hit, Some(&self.input), "Input of this path"),
            (out_rect, "OUT", "out", Selected::Output, (|| Hit::Output) as fn() -> Hit, Some(&self.output), "Output of this path"),
            (
                lower_out_rect,
                "OUT",
                "out-b",
                Selected::LowerOutput,
                (|| Hit::LowerOutput) as fn() -> Hit,
                self.lower_output.as_ref().filter(|_| separate),
                "Output of this path's lane B",
            ),
        ];
        for (rect, text, salt, sel, hit, term, info) in terminals {
            let Some(term) = term else { continue };
            let r = ui.interact(rect, ui.id().with((self.id, salt)), egui::Sense::click());
            io_box(ui, rect, text, self.selected == sel, r.hovered());
            terminal_caption(ui, rect.center(), &term.label);
            crate::theme::focus_ring(ui, &r, 20);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, info));
            let r = if term.tip.is_empty() { r } else { r.on_hover_text(&term.tip) };
            if r.clicked() {
                hits.push(hit());
            }
        }
        Ends {
            input: in_rect.center(),
            output: out_rect.center(),
            lower_output: separate.then(|| lower_out_rect.center()),
            bottom: area.bottom(),
        }
    }
}
