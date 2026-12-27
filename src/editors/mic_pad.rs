//! A pad for the microphone of a cab with a mic (the "Cab" blocks that model one): across is the mic's Position, down
//! is its Distance (close at the top). It moves the same two knobs that sit beside it, in the same way, so the knobs
//! follow and the pedal hears each change as it would a turn of the knob.

use super::*;

/// One axis of the pad: a knob's index and its range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Axis {
    pub index: usize,
    pub lo: f64,
    pub hi: f64,
}

impl Axis {
    /// Where `v` sits along the axis, 0 to 1.
    fn unit(&self, v: f64) -> f64 {
        if self.hi > self.lo {
            ((v - self.lo) / (self.hi - self.lo)).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
    /// The value at `t` (0 to 1) along the axis.
    fn at(&self, t: f64) -> f64 {
        self.lo + t.clamp(0.0, 1.0) * (self.hi - self.lo)
    }
}

/// The Position and Distance knobs of a model, when it has both and each has a real range.
pub(super) fn axes(cat: &Catalog, model: i64) -> Option<(Axis, Axis)> {
    let info = cat.info(model)?;
    let find = |id: &str| {
        let index = cat.default_values(model).iter().position(|(i, _, _)| i == id)?;
        let p = info.params.iter().find(|p| p.id == id).filter(|p| p.value_type == 1 && p.max > p.min)?;
        Some(Axis { index, lo: p.min, hi: p.max })
    };
    Some((find("Position")?, find("Distance")?))
}

/// Position and Distance among a model's parameters (index = place in `params`), for a file's block.
fn hlx_axes(info: &crate::catalog::ModelInfo) -> Option<(Axis, Axis)> {
    let find = |id: &str| {
        let index = info.params.iter().position(|p| p.id == id)?;
        let p = &info.params[index];
        (p.value_type == 1 && p.max > p.min).then_some(Axis { index, lo: p.min, hi: p.max })
    };
    Some((find("Position")?, find("Distance")?))
}

/// The two values for a point of the pad: `(x, y)` are 0 to 1 from the left and from the top.
pub(super) fn values_at(x: f64, y: f64, position: Axis, distance: Axis) -> (f64, f64) {
    (position.at(x), distance.at(y))
}

/// Where the puck sits for the knobs' values, as 0 to 1 from the left and from the top.
pub(super) fn point_of(position_value: f64, distance_value: f64, position: Axis, distance: Axis) -> (f64, f64) {
    (position.unit(position_value), distance.unit(distance_value))
}

/// The pad itself: draws it with the puck at `at` (0 to 1 from the left and the top) and returns where the pointer put it
/// this frame, if it did, and whether that ends the gesture (a release or a tap).
/// `tile` is the room of the photo column the pad stands in for: then the pad fills it.
fn pad_widget(ui: &mut egui::Ui, at: (f64, f64), symbol: Option<&str>, tile: Option<Vec2>) -> (Option<(f64, f64)>, bool) {
    let photo = symbol.and_then(|s| crate::modelinfo::photo(ui.ctx(), s));
    let size = tile.unwrap_or(match (theme::touch(), photo.is_some()) {
        (true, true) => Vec2::new(340.0, 240.0),
        (true, false) => Vec2::new(240.0, 170.0),
        (false, true) => Vec2::new(260.0, 180.0),
        (false, false) => Vec2::new(180.0, 130.0),
    });
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
    let inner = rect.shrink(8.0);
    let puck = egui::pos2(inner.left() + at.0 as f32 * inner.width(), inner.top() + at.1 as f32 * inner.height());
    let p = ui.painter();
    let stroke = if let Some(tex) = &photo {
        // As in Focus: the cab's photo, dimmed, on a dark card (it is dark in both palettes), the cross-hair in white.
        p.rect_filled(rect, CornerRadius::same(8), Color32::from_rgb(0x10, 0x11, 0x14));
        let img = tex.resolution_vec2();
        let k = (rect.width() / img.x.max(1.0)).min(rect.height() / img.y.max(1.0));
        let shown = egui::Rect::from_center_size(rect.center(), img * k);
        p.image(tex.id(), shown, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::from_gray(135));
        p.rect_stroke(rect, CornerRadius::same(8), Stroke::new(1.0_f32, line()), egui::StrokeKind::Inside);
        Stroke::new(1.0_f32, Color32::from_white_alpha(70))
    } else {
        // A step off the panel in both palettes (the card colour is nearly the panel's on the light one).
        p.rect_filled(rect, CornerRadius::same(6), card_hi());
        p.rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0_f32, knob_rim()), egui::StrokeKind::Inside);
        Stroke::new(1.0_f32, knob_rim())
    };
    p.line_segment([egui::pos2(inner.left(), puck.y), egui::pos2(inner.right(), puck.y)], stroke);
    p.line_segment([egui::pos2(puck.x, inner.top()), egui::pos2(puck.x, inner.bottom())], stroke);
    p.circle_filled(puck, 7.0, accent());
    let mut hit = None;
    if resp.dragged() || resp.clicked() || resp.drag_started() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = |v: f32, lo: f32, len: f32| ((v - lo) / len.max(1.0)).clamp(0.0, 1.0) as f64;
            hit = Some((t(pos.x, inner.left(), inner.width()), t(pos.y, inner.top(), inner.height())));
        }
    }
    (hit, resp.drag_stopped() || resp.clicked())
}

/// The room for the pad in a photo column of this size (a line under it holds its label).
pub(super) fn tile_size(w: f32, h: f32) -> Vec2 {
    Vec2::new(w, (h - 24.0).max(60.0))
}

/// Under a pad that stands in for the photo: its name and a "?" with what the two directions do.
fn tile_label(ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Mic placement").small().color(muted()));
        theme::help(ui, "Drag the dot to place the mic. Across is its Position, down is its Distance (close at the top).");
    });
}

/// Whether a catalog model has a mic's two knobs (so the pad can stand in for its photo).
pub(super) fn has_pad(cat: Option<&Catalog>, model: Option<i64>) -> bool {
    cat.zip(model).is_some_and(|(c, m)| axes(c, m).is_some())
}

/// Whether a file's block model has a mic's two knobs.
pub(super) fn hlx_has_pad(info: Option<&crate::catalog::ModelInfo>) -> bool {
    info.and_then(hlx_axes).is_some()
}

/// The pad's labels, beside it.
fn pad_labels(ui: &mut egui::Ui) {
    ui.vertical(|ui| {
        ui.label(RichText::new("Mic placement").small().color(muted()));
        ui.label(RichText::new("across: Position").small().color(muted()));
        ui.label(RichText::new("down: Distance (close at the top)").small().color(muted()));
    });
}

/// The same pad for a block of an `.hlx` file (`block` is the cab's own block for an amp's cab). Moved knobs go
/// under snapshot control as when turned by hand.
pub(super) fn hlx_mic_pad(
    ui: &mut egui::Ui,
    json: &mut serde_json::Value,
    block: &crate::hlx::HlxBlock,
    symbol: &str,
    info: Option<&crate::catalog::ModelInfo>,
    dirty: &mut bool,
    tile: Option<Vec2>,
) {
    let Some((px, py)) = info.and_then(hlx_axes) else { return };
    let (kx, ky) = (info.map(|i| i.params[px.index].id.clone()), info.map(|i| i.params[py.index].id.clone()));
    let (Some(kx), Some(ky)) = (kx, ky) else { return };
    let read = |json: &serde_json::Value, k: &str| crate::hlx::block(json, block).and_then(|o| o.get(k)).and_then(|v| v.as_f64());
    let (Some(vx), Some(vy)) = (read(json, &kx), read(json, &ky)) else { return };
    let mut body = |ui: &mut egui::Ui| {
        let (hit, _) = pad_widget(ui, point_of(vx, vy, px, py), Some(symbol), tile);
        if let Some((x, y)) = hit {
            let (nx, ny) = values_at(x, y, px, py);
            for (k, old, nv) in [(&kx, vx, nx), (&ky, vy, ny)] {
                if (old - nv).abs() > 1e-6 {
                    let prev = crate::hlx::block(json, block).and_then(|o| o.get(k.as_str())).cloned();
                    if let (Some(prev), Some(slot)) = (prev, crate::hlx::block_mut(json, block).and_then(|o| o.get_mut(k.as_str()))) {
                        *slot = serde_json::json!(nv);
                        *dirty = true;
                        crate::snapshots::knob_moved(json, block, k, &prev);
                    }
                }
            }
        }
    };
    if tile.is_some() {
        ui.vertical(|ui| {
            body(ui);
            tile_label(ui);
        });
    } else {
        ui.horizontal(|ui| {
            body(ui);
            pad_labels(ui);
        });
        ui.add_space(4.0);
    }
}

/// Draw the pad for the cab (`cab`: the second one of an amp's block or a dual cab) of block `s`. Does nothing for a
/// model without a mic's two knobs.
pub(super) fn mic_pad(ui: &mut egui::Ui, ed: DeviceEdit, s: &SlotView, cab: bool, tile: Option<Vec2>) {
    let DeviceEdit { preset, live, cmds, cat, dirty, .. } = ed;
    let model = if cab { s.paired } else { s.model };
    let Some((cat, model)) = cat.zip(model) else { return };
    let Some((px, py)) = axes(cat, model) else { return };
    let values = if cab {
        preset.paired_values(s.path, s.position)
    } else {
        preset.slot_at(s.global).map(|x| x.values).unwrap_or_else(|| s.values.clone())
    };
    let (Some(vx), Some(vy)) = (values.get(px.index).and_then(Value::as_f64), values.get(py.index).and_then(Value::as_f64)) else { return };
    let mut body = |ui: &mut egui::Ui| {
        let (hit, commit) = pad_widget(ui, point_of(vx, vy, px, py), cat.symbol(model), tile);
        let mut moved = false;
        if let Some((x, y)) = hit {
            let (nx, ny) = values_at(x, y, px, py);
            for (axis, nv) in [(px, nx), (py, ny)] {
                let old = values.get(axis.index).and_then(Value::as_f64).unwrap_or(nv);
                if (old - nv).abs() > 1e-6 {
                    let value = Value::F32(nv as f32);
                    if cab {
                        preset.set_paired_value(s.path, s.position, axis.index, value);
                    } else {
                        preset.set_value(s.path, s.position, axis.index, value);
                    }
                    moved = true;
                }
            }
        }
        if moved {
            *dirty = true;
        }
        if live && pacing::live_send(ui, ("mic-pad", s.global, cab), moved, commit) {
            let now =
                if cab { preset.paired_values(s.path, s.position) } else { preset.slot_at(s.global).map(|x| x.values).unwrap_or_default() };
            for axis in [px, py] {
                if let Some(value) = now.get(axis.index).cloned() {
                    cmds.push(Cmd::SetParam { block: s.wire_block(), path: cab as i64, index: axis.index as i64, value });
                }
            }
        }
    };
    if tile.is_some() {
        ui.vertical(|ui| {
            body(ui);
            tile_label(ui);
        });
    } else {
        ui.horizontal(|ui| {
            body(ui);
            pad_labels(ui);
        });
        ui.add_space(4.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const POS: Axis = Axis { index: 1, lo: 0.0, hi: 1.0 };
    const DIST: Axis = Axis { index: 2, lo: 1.0, hi: 12.0 };

    #[test]
    fn the_corners_of_the_pad_are_the_ends_of_the_ranges() {
        assert_eq!(values_at(0.0, 0.0, POS, DIST), (0.0, 1.0));
        assert_eq!(values_at(1.0, 1.0, POS, DIST), (1.0, 12.0));
        assert_eq!(values_at(2.0, -1.0, POS, DIST), (1.0, 1.0), "outside the pad stays inside the range");
    }

    #[test]
    fn the_puck_sits_where_the_values_say() {
        let (x, y) = point_of(0.19, 6.5, POS, DIST);
        assert!((x - 0.19).abs() < 1e-9 && (y - 0.5).abs() < 1e-9);
        let (x2, y2) = values_at(x, y, POS, DIST);
        assert!((x2 - 0.19).abs() < 1e-9 && (y2 - 6.5).abs() < 1e-9, "dragging back to the same point changes nothing");
        assert_eq!(point_of(-5.0, 99.0, POS, DIST), (0.0, 1.0));
    }

    #[test]
    fn mic_cabs_have_the_two_knobs_and_other_cabs_do_not() {
        let (_, pack) = crate::catalog::builtin().expect("a built-in catalog");
        let cat = Catalog::from_pack(pack).unwrap();
        let mic = cat.number_of_symbol("HD2_CabMicIr_1x12USDeluxe").unwrap();
        let (x, y) = axes(&cat, mic).expect("a mic cab has both");
        assert_eq!((x.index, y.index), (1, 2));
        assert_eq!((y.lo, y.hi), (1.0, 12.0));
        let (hx, hy) = hlx_axes(cat.info_for_symbol("HD2_CabMicIr_1x12USDeluxe").expect("info")).expect("a file's block has both");
        assert_eq!((hx.lo, hx.hi, hy.lo, hy.hi), (0.0, 1.0, 1.0, 12.0));
        let plain = cat.number_of_symbol("HD2_Cab1x12USDeluxe").unwrap();
        assert!(axes(&cat, plain).is_none());
    }
}
