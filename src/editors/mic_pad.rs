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

/// The two values for a point of the pad: `(x, y)` are 0 to 1 from the left and from the top.
pub(super) fn values_at(x: f64, y: f64, position: Axis, distance: Axis) -> (f64, f64) {
    (position.at(x), distance.at(y))
}

/// Where the puck sits for the knobs' values, as 0 to 1 from the left and from the top.
pub(super) fn point_of(position_value: f64, distance_value: f64, position: Axis, distance: Axis) -> (f64, f64) {
    (position.unit(position_value), distance.unit(distance_value))
}

/// Draw the pad for the cab (`cab`: the second one of an amp's block or a dual cab) of block `s`. Does nothing for a
/// model without a mic's two knobs.
pub(super) fn mic_pad(ui: &mut egui::Ui, ed: DeviceEdit, s: &SlotView, cab: bool) {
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
    let size = if theme::touch() { Vec2::new(240.0, 170.0) } else { Vec2::new(180.0, 130.0) };
    ui.horizontal(|ui| {
        let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        let inner = rect.shrink(8.0);
        let (ux, uy) = point_of(vx, vy, px, py);
        let puck = egui::pos2(inner.left() + ux as f32 * inner.width(), inner.top() + uy as f32 * inner.height());
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(6), card_bg());
        p.rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0_f32, line()), egui::StrokeKind::Inside);
        p.line_segment([egui::pos2(inner.left(), puck.y), egui::pos2(inner.right(), puck.y)], Stroke::new(1.0_f32, line()));
        p.line_segment([egui::pos2(puck.x, inner.top()), egui::pos2(puck.x, inner.bottom())], Stroke::new(1.0_f32, line()));
        p.circle_filled(puck, 7.0, accent());
        let mut moved = false;
        if resp.dragged() || resp.clicked() || resp.drag_started() {
            if let Some(at) = resp.interact_pointer_pos() {
                let t = |v: f32, lo: f32, len: f32| ((v - lo) / len.max(1.0)).clamp(0.0, 1.0) as f64;
                let (nx, ny) = values_at(t(at.x, inner.left(), inner.width()), t(at.y, inner.top(), inner.height()), px, py);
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
        }
        if moved {
            *dirty = true;
        }
        let commit = resp.drag_stopped() || resp.clicked();
        if live && pacing::live_send(ui, ("mic-pad", s.global, cab), moved, commit) {
            let now =
                if cab { preset.paired_values(s.path, s.position) } else { preset.slot_at(s.global).map(|x| x.values).unwrap_or_default() };
            for axis in [px, py] {
                if let Some(value) = now.get(axis.index).cloned() {
                    cmds.push(Cmd::SetParam { block: s.wire_block(), path: cab as i64, index: axis.index as i64, value });
                }
            }
        }
        ui.vertical(|ui| {
            ui.label(RichText::new("Mic placement").small().color(muted()));
            ui.label(RichText::new("across: Position").small().color(muted()));
            ui.label(RichText::new("down: Distance (close at the top)").small().color(muted()));
        });
    });
    ui.add_space(4.0);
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
        let plain = cat.number_of_symbol("HD2_Cab1x12USDeluxe").unwrap();
        assert!(axes(&cat, plain).is_none());
    }
}
