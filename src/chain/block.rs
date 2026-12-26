//! Painting one place of the diagram: the empty place, the effect box, the loop marker and the name sizes.

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Stroke, Vec2};

use super::{bh, Cell};
use crate::theme::*;

pub(super) fn draw_block(ui: &egui::Ui, rect: Rect, cell: &Cell, selected: bool, hovered: bool, can_add: bool) {
    let p = ui.painter();
    match cell {
        Cell::Empty => {
            let small = Rect::from_center_size(rect.center(), Vec2::new(46.0, bh()));
            let col = if selected {
                accent()
            } else if hovered {
                muted()
            } else {
                // Visible enough to find, quiet enough not to compete with the effects.
                muted().gamma_multiply(0.4)
            };
            p.rect_filled(small, CornerRadius::same(8), bg());
            p.rect_stroke(small, CornerRadius::same(8), Stroke::new(1.0_f32, col), egui::StrokeKind::Inside);
            if can_add {
                p.text(small.center(), egui::Align2::CENTER_CENTER, "+", egui::FontId::proportional(20.0), col);
            }
        }
        Cell::Block { title, subtitle, colour, on, detail, category, symbol } => {
            let look =
                StudioBlock { title, subtitle, colour: *colour, on: *on, detail: detail.as_deref(), category, symbol, selected, hovered };
            draw_studio_block(ui, rect, look);
        }
    }
}

/// What a Studio effect box shows.
struct StudioBlock<'a> {
    title: &'a str,
    subtitle: &'a str,
    colour: Color32,
    on: bool,
    detail: Option<&'a str>,
    category: &'a str,
    symbol: &'a str,
    selected: bool,
    hovered: bool,
}

/// The effect box: a colourful gradient in the effect type's colour, its icon
/// tile with the type beside it, the name in bold at the bottom, and the on/off light.
fn draw_studio_block(ui: &egui::Ui, rect: Rect, look: StudioBlock) {
    let StudioBlock { title, subtitle, colour, on, detail, category, symbol, selected, hovered } = look;
    let p = ui.painter();
    // Sends, returns and FX loops aren't effects: they're drawn as a loop off the line.
    if category == "Send/Return" {
        return draw_loop_marker(ui, rect, title, on, selected, hovered);
    }
    let rad = 12.0;
    let r = CornerRadius::same(rad as u8);
    // A glow around the picked block, a soft ring on hover.
    if selected {
        p.rect_stroke(
            rect.expand(4.0),
            CornerRadius::same(15),
            Stroke::new(4.0_f32, accent().gamma_multiply(0.35)),
            egui::StrokeKind::Outside,
        );
    } else if hovered {
        p.rect_stroke(
            rect.expand(3.0),
            CornerRadius::same(14),
            Stroke::new(3.0_f32, colour.gamma_multiply(0.3)),
            egui::StrokeKind::Outside,
        );
    }
    // Flat, like the rest of the window: the effect type's colour (dull grey when off).
    let fill = if on { mix(colour, bg(), 0.18) } else { mix(panel(), card_hi(), 0.3) };
    p.rect_filled(rect, r, fill);
    let stroke = if selected {
        Stroke::new(2.0_f32, accent())
    } else {
        Stroke::new(1.0_f32, if on { colour.gamma_multiply(0.55) } else { crate::theme::line() })
    };
    p.rect_stroke(rect, r, stroke, egui::StrokeKind::Inside);
    // The icon tile, and the effect type (or the capture a NAM block plays) beside it.
    let icon = Rect::from_min_size(rect.left_top() + Vec2::new(9.0, 9.0), Vec2::splat(34.0));
    let mut text_x = 9.0;
    let tint = if on { Color32::WHITE } else { Color32::from_white_alpha(90) };
    let base = if crate::icons::is_amp_cab(category) { "Amp" } else { category };
    if crate::icons::for_model(ui.ctx(), base, symbol, title).is_some() {
        p.rect_filled(icon.expand(1.5), CornerRadius::same(9), Color32::from_black_alpha(if on { 90 } else { 40 }));
        crate::icons::paint_model(p, ui.ctx(), icon, category, symbol, title, tint);
        text_x = 50.0;
    }
    let side_w = (rect.width() - text_x - 22.0).max(20.0);
    let small = |s: &str, col: Color32, y: f32| {
        let mut job = egui::text::LayoutJob::simple(s.to_owned(), egui::FontId::proportional(11.0), col, side_w);
        job.wrap.max_rows = 1;
        let g = p.layout_job(job);
        p.galley(rect.left_top() + Vec2::new(text_x, y), g, col);
    };
    let bright_fill =
        on && crate::theme::is_light() && (0.299 * colour.r() as f32 + 0.587 * colour.g() as f32 + 0.114 * colour.b() as f32) > 140.0;
    let sub_col = if bright_fill {
        Color32::from_black_alpha(190)
    } else if on {
        Color32::from_white_alpha(200)
    } else {
        muted()
    };
    let wide = side_w >= 56.0;
    let pink = if on { Color32::from_rgb(255, 196, 230) } else { muted() };
    match (detail, wide) {
        (Some(d), true) => {
            small(subtitle, sub_col, 11.0);
            small(d, pink, 26.0);
        }
        (None, true) => small(subtitle, sub_col, 19.0),
        // Narrow box: the icon says the type; a NAM block's capture goes under the icon.
        (Some(d), false) => {
            let mut job = egui::text::LayoutJob::simple(d.to_owned(), egui::FontId::proportional(10.5), pink, rect.width() - 18.0);
            job.wrap.max_rows = 1;
            let g = p.layout_job(job);
            p.galley(rect.left_top() + Vec2::new(9.0, 46.0), g, pink);
        }
        (None, false) => {}
    }
    // The on/off light (clickable), glowing while on.
    let light = rect.right_top() + Vec2::new(-12.0, 18.0);
    if on {
        p.circle_filled(light, 7.5, good().gamma_multiply(0.3));
        p.circle_filled(light, 4.5, good());
    } else {
        p.circle_stroke(light, 4.5, Stroke::new(1.5_f32, Color32::from_gray(110)));
    }
    // The name, bold, at the bottom (two lines at most).
    // On a bright block (the light palette darkens colours only a little), dark text reads better.
    let bright =
        on && crate::theme::is_light() && (0.299 * colour.r() as f32 + 0.587 * colour.g() as f32 + 0.114 * colour.b() as f32) > 140.0;
    let tc = if bright {
        Color32::from_rgb(0x14, 0x17, 0x1c)
    } else if on {
        Color32::WHITE
    } else {
        muted()
    };
    // A long name steps down in size until it fits whole (the hover tip always has it in full);
    // the lane's other names follow it, so a row reads evenly.
    let rows = if detail.is_some() && !wide { 1 } else { 2 };
    let (g, _) = fit_name(p, title, tc, rect.width() - 20.0, rows, NAME_SIZE.with(|c| c.get()).unwrap_or(14.5));
    let at = Pos2::new(rect.left() + 10.0, rect.bottom() - 9.0 - g.size().y);
    // A faint shadow behind the name keeps it readable on bright colours.
    p.galley_with_override_text_color(
        at + Vec2::new(0.0, 1.0),
        g.clone(),
        if bright { Color32::from_white_alpha(110) } else { Color32::from_black_alpha(140) },
    );
    p.galley(at, g, tc);
    if !on {
        let pill = Rect::from_min_size(rect.right_top() + Vec2::new(-52.0, 11.0), Vec2::new(28.0, 15.0));
        p.rect_filled(pill, CornerRadius::same(4), card_hi());
        p.text(pill.center(), egui::Align2::CENTER_CENTER, "OFF", egui::FontId::proportional(9.5), muted());
    }
}

/// A send, return or FX loop on the chain: no effect box, the line itself leaves the chain.
/// An FX loop rises from the line, runs over a jack tag ("Loop 1") and comes back down;
/// a send rises with an arrow going out; a return comes down with an arrow coming in.
fn draw_loop_marker(ui: &egui::Ui, rect: Rect, title: &str, on: bool, selected: bool, hovered: bool) {
    let p = ui.painter();
    let col = if on { accent() } else { muted() };
    let stroke = Stroke::new(2.0_f32, col);
    let cy = rect.center().y;
    let top = rect.top() + 22.0;
    if selected || hovered {
        p.rect_filled(rect, CornerRadius::same(12), if selected { accent().gamma_multiply(0.12) } else { wash(6) });
        if selected {
            p.rect_stroke(rect, CornerRadius::same(12), Stroke::new(1.5_f32, accent()), egui::StrokeKind::Inside);
        }
    }
    let arrow = |tip: Pos2, up: bool| {
        let d = if up { -1.0 } else { 1.0 };
        p.add(egui::Shape::convex_polygon(vec![tip, tip + Vec2::new(-5.0, -7.0 * d), tip + Vec2::new(5.0, -7.0 * d)], col, Stroke::NONE));
    };
    let t = title.trim();
    // "Send 1/2" and "Loop 3/4" carry two jacks.
    let stereo = t.contains('/');
    let (kind, label) = if let Some(rest) = t.strip_prefix("FX Loop") {
        (0, format!("Loop{rest}"))
    } else if t.starts_with("Send") {
        (1, t.to_owned())
    } else {
        (2, t.to_owned())
    };
    let tag = |center: Pos2| {
        let galley = p.layout_no_wrap(label.clone(), egui::FontId::proportional(11.5), if on { ink() } else { muted() });
        let r = Rect::from_center_size(center, galley.size() + Vec2::new(14.0, 6.0));
        p.rect_filled(r, CornerRadius::same(6), bg());
        p.rect_stroke(r, CornerRadius::same(6), stroke, egui::StrokeKind::Inside);
        p.galley(r.center() - galley.size() / 2.0, galley, ink());
    };
    match kind {
        0 => {
            // A stereo loop (1/2, 3/4) is two loops side by side, one inside the other.
            let insets: &[f32] = if stereo { &[0.0, 7.0] } else { &[0.0] };
            for inset in insets {
                let (l, r) = (rect.left() + 18.0 + inset, rect.right() - 18.0 - inset);
                let top = top + inset * 0.6;
                p.line_segment([Pos2::new(l, cy), Pos2::new(l, top)], stroke);
                p.line_segment([Pos2::new(l, top), Pos2::new(r, top)], stroke);
                p.line_segment([Pos2::new(r, top), Pos2::new(r, cy)], stroke);
                arrow(Pos2::new(l, top + 14.0), true);
                arrow(Pos2::new(r, cy - 10.0), false);
            }
            tag(Pos2::new(rect.center().x, top));
            // The dry line under the loop is cut: everything goes out and back. A loop that is
            // off passes the signal straight through, so the line stays.
            if on {
                p.line_segment([Pos2::new(rect.left() + 20.0, cy), Pos2::new(rect.right() - 20.0, cy)], Stroke::new(4.0_f32, bg()));
            }
        }
        1 => {
            // A stereo send leaves on two lines.
            let xs: &[f32] = if stereo { &[-6.0, 6.0] } else { &[0.0] };
            for dx in xs {
                let x = rect.center().x + dx;
                p.line_segment([Pos2::new(x, cy), Pos2::new(x, top + 10.0)], stroke);
                arrow(Pos2::new(x, top + 8.0), true);
                p.circle_filled(Pos2::new(x, cy), 4.0, col);
            }
            tag(Pos2::new(rect.center().x, top - 4.0));
        }
        _ => {
            let xs: &[f32] = if stereo { &[-6.0, 6.0] } else { &[0.0] };
            for dx in xs {
                let x = rect.center().x + dx;
                p.line_segment([Pos2::new(x, top + 4.0), Pos2::new(x, cy - 6.0)], stroke);
                arrow(Pos2::new(x, cy - 4.0), false);
                p.circle_filled(Pos2::new(x, cy), 4.0, col);
            }
            tag(Pos2::new(rect.center().x, top - 4.0));
        }
    }
    // The on/off light where the effect boxes have it.
    let light = rect.right_top() + Vec2::new(-12.0, 18.0);
    if on {
        p.circle_filled(light, 4.0, good());
    } else {
        p.circle_stroke(light, 4.0, Stroke::new(1.5_f32, Color32::from_gray(110)));
        p.text(rect.center_bottom() + Vec2::new(0.0, -10.0), egui::Align2::CENTER_BOTTOM, "OFF", egui::FontId::proportional(10.0), muted());
    }
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// Name sizes tried in turn, largest first; the smallest may use a third line.
const NAME_SIZES: [(f32, usize); 5] = [(14.5, 0), (13.5, 0), (12.5, 0), (11.5, 0), (10.5, 1)];

thread_local! {
    /// The size the effect names of the lane being drawn share (set by `Chain::show`).
    pub(super) static NAME_SIZE: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) };
}

/// Lay out an effect's name at the largest size (no bigger than `max_size`) at which it fits
/// whole (no word cut) in `rows` lines (the smallest size gets one more when `rows` is 2). Returns the text
/// and the size used.
pub(super) fn fit_name(
    p: &egui::Painter,
    title: &str,
    colour: Color32,
    width: f32,
    rows: usize,
    max_size: f32,
) -> (std::sync::Arc<egui::Galley>, f32) {
    let mut last = None;
    for (size, extra) in NAME_SIZES.into_iter().filter(|(s, _)| *s <= max_size) {
        let mut job = egui::text::LayoutJob::simple(title.to_owned(), egui::FontId::proportional(size), colour, width);
        job.wrap.max_rows = rows + if rows == 2 { extra } else { 0 };
        job.wrap.break_anywhere = false;
        let laid = p.layout_job(job);
        // A word wider than the box is cut in the middle by the layout without being "elided": that is not "whole" either.
        let widest = title
            .split_whitespace()
            .map(|w| p.layout_no_wrap(w.to_owned(), egui::FontId::proportional(size), colour).size().x)
            .fold(0.0_f32, f32::max);
        let fits = !laid.elided && widest <= width;
        last = Some((laid, size));
        if fits {
            break;
        }
    }
    last.expect("at least one size was tried")
}
