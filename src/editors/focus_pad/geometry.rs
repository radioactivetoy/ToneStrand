//! Sizes of the pad (mouse and touch) and the mapping between pad positions, (x, y) and the five tones.

use eframe::egui::{Pos2, Rect, Vec2};
use tonestrand_core::focus::{self, RegionKey};

/// The pad's widest size and its share of the panel's width (the pad is bigger on touch, for a finger).
pub(super) const PAD_MAX_W: f32 = 340.0;
const PAD_SHARE: f32 = 0.30;
const PAD_MAX_W_TOUCH: f32 = 640.0;
const PAD_SHARE_TOUCH: f32 = 0.55;
/// What the window's chrome above a block panel takes, for capping the pad's height on touch.
pub(super) const CHROME_H: f32 = 410.0;
/// The pad's height as a part of its width.
pub(super) const PAD_ASPECT: f32 = 0.85;

/// Sizes that depend on the input: a finger is about 10 mm wide and hides the puck, so on touch everything is bigger.
#[derive(Clone, Copy)]
pub(super) struct Look {
    /// Space between the pad's edge and its corner tones, so the rings and the puck stay inside.
    pub(super) inset: f32,
    /// A click this close (in points) to a tone lands exactly on it.
    pub(super) snap: f32,
    /// A tone name this close to the puck fades, so the puck never hides it.
    pub(super) fade: f32,
    /// The text size of tone names, the caption and the readout.
    pub(super) text: f32,
    /// The height of the caption and the readout rows.
    pub(super) row_h: f32,
    pub(super) puck: f32,
    /// The soft ring around the puck (on touch a clear halo around the fingertip).
    pub(super) halo: f32,
    pub(super) ring: f32,
    /// The least height of Centre and Revert.
    pub(super) button_h: f32,
}

impl Look {
    pub(super) fn new(touch: bool) -> Self {
        if touch {
            Self { inset: 40.0, snap: 32.0, fade: 48.0, text: 14.0, row_h: 20.0, puck: 14.0, halo: 26.0, ring: 7.0, button_h: 36.0 }
        } else {
            Self { inset: 34.0, snap: 22.0, fade: 40.0, text: 12.5, row_h: 16.0, puck: 11.0, halo: 19.0, ring: 5.0, button_h: 26.0 }
        }
    }

    /// What is under the pad: the caption row, the readout row and the buttons, with the gaps between them and the pad.
    pub(super) fn below(self) -> f32 {
        self.row_h * 2.0 + self.button_h + 12.0
    }
}

/// The pad's width in a panel `full` points wide.
pub fn pad_width(full: f32, touch: bool) -> f32 {
    if touch {
        (full * PAD_SHARE_TOUCH).clamp(260.0, PAD_MAX_W_TOUCH)
    } else {
        (full * PAD_SHARE).clamp(220.0, PAD_MAX_W)
    }
}

/// The pad's size in a panel `full` wide, in a window `screen_h` high. On touch the height is capped to what the window leaves, so
/// the panel does not outgrow the screen (the pad is then wider than tall, which is fine).
pub fn pad_size(full: f32, screen_h: f32, touch: bool) -> Vec2 {
    let w = pad_width(full, touch);
    let mut h = (w * PAD_ASPECT).round();
    if touch {
        h = h.min((screen_h - CHROME_H - Look::new(true).below() - 6.0).max(200.0));
    }
    Vec2::new(w, h)
}

/// The height of a block panel's body while it shows a pad of this size: the pad, the rows under it and a margin.
pub fn panel_height(pad: Vec2, touch: bool) -> f32 {
    pad.y + Look::new(touch).below() + 6.0
}

/// The square the puck moves in: the pad without its border.
pub(super) fn inner_rect(pad: Rect, inset: f32) -> Rect {
    pad.shrink(inset)
}

/// Pad position to (x, y) in [-1, 1] (y up), clamped.
pub(super) fn xy_at(inner: Rect, p: Pos2) -> (f64, f64) {
    let x = ((p.x - inner.left()) / inner.width().max(1.0)) as f64 * 2.0 - 1.0;
    let y = 1.0 - ((p.y - inner.top()) / inner.height().max(1.0)) as f64 * 2.0;
    (x.clamp(-1.0, 1.0), y.clamp(-1.0, 1.0))
}

/// (x, y) to a position on the pad.
pub(super) fn pos_of(inner: Rect, x: f64, y: f64) -> Pos2 {
    Pos2::new(inner.left() + (x as f32 + 1.0) / 2.0 * inner.width(), inner.top() + (1.0 - y as f32) / 2.0 * inner.height())
}

/// The tone within `radius` points of `p`, if any: its exact (x, y).
pub(super) fn snap_to_tone(inner: Rect, p: Pos2, radius: f32) -> Option<(f64, f64)> {
    RegionKey::ALL
        .iter()
        .map(|k| k.at())
        .map(|(x, y)| (x, y, pos_of(inner, x, y).distance(p)))
        .filter(|t| t.2 <= radius)
        .min_by(|a, b| a.2.total_cmp(&b.2))
        .map(|(x, y, _)| (x, y))
}

/// The tone that counts most at (x, y) (the centre wins a tie).
pub(super) fn nearest_tone(x: f64, y: f64) -> RegionKey {
    let w = focus::weights(x, y);
    let best = (0..5).fold(0, |b, k| if w[k] > w[b] { k } else { b });
    RegionKey::ALL[best]
}
