//! Drawing the pad: the photo, the cross-hair, the tone names and the puck.

use eframe::egui::{self, Color32, CornerRadius, FontId, Pos2, Rect, Stroke, Vec2};
use tonestrand_core::focus::{FocusModel, RegionKey};

use crate::theme::*;

use super::geometry::{nearest_tone, pos_of, Look};
use super::state::Shown;

/// How faded a name is while the puck is near it.
const FADE_ALPHA: f32 = 0.35;
/// Darkening laid over the photo so it reads as a texture behind the controls.
const PHOTO_DIM: u8 = 120;
/// The most a photo is enlarged (1.0 = its own pixels).
pub(super) const PHOTO_MAX_SCALE: f32 = 1.0;
/// How far (in points) a photo's edge fades into the card.
const PHOTO_FEATHER: f32 = 22.0;

/// Whether a tone's name (its rectangle) is faded because the puck is close to it.
pub(super) fn label_faded(puck: Option<Pos2>, label: Rect, radius: f32) -> bool {
    puck.is_some_and(|p| label.distance_to_pos(p) < radius)
}

/// Opacity of a photo at `dist` points from its nearest edge: 0 at the edge, 1 from `width` inward, smooth in between.
pub(super) fn feather(dist: f32, width: f32) -> f32 {
    let t = (dist / width.max(1e-3)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The photo as a mesh whose edges fade to nothing over `PHOTO_FEATHER`, with the dimming in the vertex colours (so the dim
/// fades too and no rectangle is left): 4x4 vertices, 9 quads.
fn photo_mesh(tex: &egui::TextureHandle, img: Rect) -> egui::Mesh {
    let f = PHOTO_FEATHER.min(img.width() / 2.0).min(img.height() / 2.0);
    let xs = [0.0, f, img.width() - f, img.width()];
    let ys = [0.0, f, img.height() - f, img.height()];
    let k = 1.0 - f32::from(PHOTO_DIM) / 255.0;
    let mut mesh = egui::Mesh::with_texture(tex.id());
    for y in ys {
        for x in xs {
            let a = feather(x.min(img.width() - x), f) * feather(y.min(img.height() - y), f);
            let c = (255.0 * k * a).round() as u8;
            let color = Color32::from_rgba_premultiplied(c, c, c, (255.0 * a).round() as u8);
            let uv = Pos2::new(x / img.width(), y / img.height());
            mesh.vertices.push(egui::epaint::Vertex { pos: img.min + Vec2::new(x, y), uv, color });
        }
    }
    for r in 0..3u32 {
        for c in 0..3u32 {
            let i = r * 4 + c;
            mesh.indices.extend_from_slice(&[i, i + 1, i + 5, i, i + 5, i + 4]);
        }
    }
    mesh
}

/// Where a whole picture of `tex` size goes in `rect`: centred at its own aspect ratio, never cropped or stretched, scaled down to fit
/// but never up past `PHOTO_MAX_SCALE` (so small art stays crisp).
pub(super) fn contain_rect(tex: Vec2, rect: Rect) -> Rect {
    let (tw, th) = (tex.x.max(1.0), tex.y.max(1.0));
    let scale = (rect.width() / tw).min(rect.height() / th).min(PHOTO_MAX_SCALE);
    Rect::from_center_size(rect.center(), Vec2::new(tw * scale, th * scale))
}

/// Where a tone's name sits: inside its corner of the pad (left corners left-aligned, right ones right-aligned, top at the top, bottom
/// at the bottom), the centre one just below the centre ring. `size` is the pill's size.
fn label_rect(rect: Rect, at: Pos2, x: f64, y: f64, size: Vec2) -> Rect {
    let m = 6.0;
    let ring = 12.0;
    let (min_x, min_y) = if x < 0.0 {
        (rect.left() + m, if y > 0.0 { rect.top() + m } else { rect.bottom() - m - size.y })
    } else if x > 0.0 {
        (rect.right() - m - size.x, if y > 0.0 { rect.top() + m } else { rect.bottom() - m - size.y })
    } else {
        (at.x - size.x / 2.0, at.y + ring)
    };
    Rect::from_min_size(Pos2::new(min_x, min_y), size)
}

pub(super) fn paint_pad(ui: &egui::Ui, rect: Rect, inner: Rect, model: &FocusModel, symbol: &str, what: Shown, look: Look) {
    let p = ui.painter();
    let round = CornerRadius::same(8);
    p.rect_filled(rect, round, Color32::from_rgb(0x10, 0x11, 0x14));
    // The model's whole photo, centred at its own aspect ratio (never cropped or stretched), dimmed; the rest stays the dark card.
    if let Some(tex) = crate::modelinfo::photo(ui.ctx(), symbol) {
        let img = contain_rect(tex.resolution_vec2(), rect);
        p.add(egui::Shape::mesh(photo_mesh(&tex, img)));
    }
    p.rect_stroke(rect, round, Stroke::new(1.0_f32, line()), egui::StrokeKind::Inside);
    // Cross-hair through the centre.
    let faint = Stroke::new(1.0_f32, Color32::from_white_alpha(40));
    let c = inner.center();
    p.line_segment([Pos2::new(c.x, inner.top()), Pos2::new(c.x, inner.bottom())], faint);
    p.line_segment([Pos2::new(inner.left(), c.y), Pos2::new(inner.right(), c.y)], faint);

    let at_puck = match what {
        Shown::Solid(x, y) | Shown::Ghost(x, y) => Some((x, y)),
        _ => None,
    };
    let puck_at = at_puck.map(|(x, y)| pos_of(inner, x, y));
    let leading = at_puck.map(|(x, y)| nearest_tone(x, y));
    let font = FontId::proportional(look.text);
    for key in RegionKey::ALL {
        let (x, y) = key.at();
        let at = pos_of(inner, x, y);
        p.circle_stroke(at, look.ring, Stroke::new(1.5_f32, Color32::from_white_alpha(170)));
        // The centre's name is under the pad (it was hard to read on the photo, under the puck).
        if key == RegionKey::Origin {
            continue;
        }
        let lead = leading == Some(key);
        let colour = if lead { accent() } else { Color32::from_gray(0xE4) };
        let galley = p.layout_no_wrap(model.region_name(key).to_owned(), font.clone(), colour);
        let pill = label_rect(rect, at, x, y, galley.size() + Vec2::new(12.0, 6.0));
        let fade = if label_faded(puck_at, pill, look.fade) { FADE_ALPHA } else { 1.0 };
        p.rect_filled(pill, CornerRadius::same(6), Color32::from_black_alpha(150).gamma_multiply(fade));
        if lead {
            p.rect_stroke(pill, CornerRadius::same(6), Stroke::new(1.0_f32, accent().gamma_multiply(fade)), egui::StrokeKind::Inside);
        }
        p.galley_with_override_text_color(pill.center() - galley.size() / 2.0, galley, colour.gamma_multiply(fade));
    }
    if let Some(at) = puck_at {
        let halo_w = if look.halo > 20.0 { 2.0_f32 } else { 1.0 };
        if matches!(what, Shown::Solid(..)) {
            let fill = accent_fill();
            p.circle_filled(at, look.halo, fill.gamma_multiply(0.25));
            p.circle_stroke(at, look.halo, Stroke::new(halo_w, fill.gamma_multiply(0.6)));
            p.circle_filled(at, look.puck, fill);
            p.circle_stroke(at, look.puck, Stroke::new(2.0_f32, Color32::from_black_alpha(200)));
            p.circle_stroke(at, look.puck + 1.5, Stroke::new(1.0_f32, Color32::WHITE));
        } else {
            // A ghost: the same puck as an outline only, so it reads as "the values are here" and not "you put it here".
            p.circle_stroke(at, look.halo, Stroke::new(halo_w, accent().gamma_multiply(0.5)));
            p.circle_filled(at, look.puck, Color32::from_black_alpha(60));
            p.circle_stroke(at, look.puck, Stroke::new(3.0_f32, Color32::from_black_alpha(200)));
            p.circle_stroke(at, look.puck, Stroke::new(2.0_f32, accent()));
        }
    }
}
