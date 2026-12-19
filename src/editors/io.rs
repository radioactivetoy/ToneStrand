//! The input and output panels: their settings, jack picture and header.

use super::*;

/// Names and ranges of the input's and output's knobs, in the pedal's order
/// (input: noise gate, threshold, decay; output: level, pan).
/// The settings of a pedal preset's input or output, in the order the pedal stores them. An output keeps its pan before its
/// level (read off real presets, issue #3), the other way round from a `.hlx`'s `gain`, `pan`.
pub(super) fn io_params_pedal(input: bool) -> Vec<(&'static str, Param)> {
    let mut v = io_params(input);
    if !input {
        v.reverse();
    }
    v
}

pub(super) fn io_params(input: bool) -> Vec<(&'static str, Param)> {
    let p = |id: &str, name: &str, vt: i64, display: &str, min: f64, max: f64, default: f64| Param {
        id: id.into(),
        name: name.into(),
        value_type: vt,
        display: display.into(),
        min,
        max,
        default,
        choices: catalog::builtin_choices(display),
        spec: catalog::DisplaySpec::default(),
    };
    if input {
        vec![
            ("Noise Gate", p("noiseGate", "Noise Gate", 2, "off_on", 0.0, 1.0, 0.0)),
            ("Threshold", p("threshold", "Threshold", 1, "volume", -96.0, 0.0, -48.0)),
            ("Decay", p("decay", "Decay", 1, "time_ms", 0.001, 1.0, 0.1)),
        ]
    } else {
        vec![("Level", p("gain", "Level", 1, "volume", -120.0, 20.0, 0.0)), ("Pan", p("pan", "Pan", 1, "pan", 0.0, 1.0, 0.5))]
    }
}

/// The picture beside an input's or output's settings, where an effect has its photo: a jack with an arrow
/// showing which way the sound goes.
fn io_tile(ui: &mut egui::Ui, input: bool, width: f32) {
    egui::Frame::new()
        .fill(Color32::from_rgb(0x10, 0x11, 0x14))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(6))
        .show(ui, |ui| {
            ui.set_width(width - 12.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width - 24.0, 110.0), egui::Sense::hover());
            let p = ui.painter();
            let c = rect.center() + Vec2::new(if input { 14.0 } else { -14.0 }, -6.0);
            let steel = Color32::from_rgb(0x8a, 0x90, 0x9a);
            // The jack: a nut, its sleeve, and the hole.
            p.circle_filled(c, 30.0, Color32::from_rgb(0x2a, 0x2d, 0x33));
            p.circle_stroke(c, 30.0, Stroke::new(2.0_f32, steel.linear_multiply(0.55)));
            p.circle_filled(c, 21.0, steel.linear_multiply(0.75));
            p.circle_filled(c, 13.0, Color32::from_rgb(0x08, 0x09, 0x0b));
            p.circle_filled(c, 4.0, steel.linear_multiply(0.5));
            // An arrow into the jack (input) or out of it (output).
            let y = c.y;
            let (from, to) = if input { (c.x - 78.0, c.x - 38.0) } else { (c.x + 38.0, c.x + 78.0) };
            // This picture is dark in both palettes (like an effect's photo), so its colours are the dark palette's.
            let rgb = accent_rgb();
            let col = Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8);
            p.line_segment([egui::pos2(from, y), egui::pos2(to, y)], Stroke::new(3.0_f32, col));
            let tip = to;
            p.add(egui::Shape::convex_polygon(
                vec![egui::pos2(tip + 8.0, y), egui::pos2(tip - 2.0, y - 7.0), egui::pos2(tip - 2.0, y + 7.0)],
                col,
                Stroke::NONE,
            ));
            p.text(
                egui::pos2(rect.center().x, rect.bottom() - 8.0),
                egui::Align2::CENTER_CENTER,
                if input { "Input" } else { "Output" },
                egui::FontId::proportional(11.0),
                Color32::from_rgb(0x9a, 0xa2, 0xb6),
            );
        });
}

/// An input's or output's panel, laid out like an effect's: the picture on the left, the settings on the right.
pub(super) fn io_panel(ui: &mut egui::Ui, preset: &mut DevicePreset, s: &SlotView, live: bool, cmds: &mut Vec<Cmd>, dirty: &mut bool) {
    let input = s.kind == Kind::Input;
    let full = ui.available_width();
    let side = full > 700.0;
    let body_h = BODY_H;
    ui.horizontal_top(|ui| {
        ui.set_min_height(body_h);
        if side {
            ui.vertical(|ui| {
                ui.set_width(SIDE_W);
                io_tile(ui, input, SIDE_W);
            });
            ui.add_space(10.0);
            let (r, _) = ui.allocate_exact_size(Vec2::new(1.0, body_h), egui::Sense::hover());
            ui.painter().rect_filled(r, CornerRadius::ZERO, line());
            ui.add_space(10.0);
        }
        let rest = if side { full - SIDE_W - 21.0 } else { full };
        ui.vertical(|ui| {
            ui.set_max_width(rest);
            ui.set_min_width(rest.min(200.0));
            io_controls(ui, preset, s, live, cmds, dirty);
        });
    });
}

/// The settings of a path's input or output: where the sound comes from or goes, and its knobs.
fn io_controls(ui: &mut egui::Ui, preset: &mut DevicePreset, s: &SlotView, live: bool, cmds: &mut Vec<Cmd>, dirty: &mut bool) {
    let input = s.kind == Kind::Input;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(if input { "Source" } else { "Destination" }).color(muted()));
        if let Some(route) = preset.io_route(s.path, s.position) {
            // The jacks by name, numbered as in .hlx files (the same numbers the pedal keeps).
            let fam = snapshots::family_of_device(preset.unit_for(crate::nam::unit(), live));
            let mut names: Vec<(i64, String)> =
                crate::routes::route_names(fam, input, s.path > 0).into_iter().map(|(v, n)| (v, n.to_owned())).collect();
            if !names.iter().any(|(v, _)| *v == route) {
                names.push((route, format!("Other ({route})")));
            }
            let shown = names.iter().find(|(v, _)| *v == route).map(|(_, n)| n.clone()).unwrap_or_default();
            let mut pick = route;
            egui::ComboBox::from_id_salt(("dev-route", s.global)).selected_text(shown).width(150.0).show_ui(ui, |ui| {
                for (v, n) in &names {
                    ui.selectable_value(&mut pick, *v, n);
                }
            });
            if pick != route {
                preset.set_io_route(s.path, s.position, pick);
                *dirty = true;
                if live {
                    cmds.push(Cmd::SetRoute { block: s.wire_block(), input, value: pick });
                }
            }
            theme::help(ui, if input { "Where this path's sound comes from." } else { "Where this path's sound goes." });
        }
        // The guitar input impedance and pad belong to the preset; they sit with the first path's input.
        if input && s.path == 0 {
            ui.add_space(14.0);
            device::guitar_input_controls(ui, preset, live, cmds, dirty);
        }
    });
    ui.add_space(8.0);
    let names = io_params_pedal(input);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 12.0);
        for (vi, v) in s.values.iter().enumerate() {
            let (name, meta) =
                names.get(vi).map(|(n, m)| (n.to_string(), Some(m.clone()))).unwrap_or((format!("Setting {}", vi + 1), None));
            let (nv, commit) = param_cell(ui, &name, meta.as_ref(), v);
            if let Some(nv) = &nv {
                preset.set_value(s.path, s.position, vi, nv.clone());
                *dirty = true;
            }
            if live && pacing::live_send(ui, ("io", s.global, vi), nv.is_some(), commit) {
                if let Some(value) = preset.slot_at(s.global).and_then(|x| x.values.get(vi).cloned()) {
                    cmds.push(Cmd::SetParam { block: s.wire_block(), path: 0, index: vi as i64, value });
                }
            }
        }
    });
}

/// An input's or output's title with a small tile of its own where an effect has its icon: a jack and an
/// arrow, in the colour of the tile's border.
pub(super) fn io_header(ui: &mut egui::Ui, input: bool, title: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(34.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(6), Color32::from_rgb(0x10, 0x11, 0x14));
    p.rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.5_f32, accent()), egui::StrokeKind::Inside);
    let steel = Color32::from_rgb(0x8a, 0x90, 0x9a);
    let c = rect.center() + Vec2::new(if input { 5.0 } else { -5.0 }, 0.0);
    p.circle_filled(c, 9.0, steel.linear_multiply(0.75));
    p.circle_filled(c, 5.0, Color32::from_rgb(0x08, 0x09, 0x0b));
    let (from, to) = if input { (rect.left() + 4.0, c.x - 11.0) } else { (c.x + 11.0, rect.right() - 6.0) };
    p.line_segment([egui::pos2(from, c.y), egui::pos2(to, c.y)], Stroke::new(2.0_f32, accent()));
    p.add(egui::Shape::convex_polygon(
        vec![egui::pos2(to + 3.0, c.y), egui::pos2(to - 2.0, c.y - 3.5), egui::pos2(to - 2.0, c.y + 3.5)],
        accent(),
        Stroke::NONE,
    ));
    ui.add_space(4.0);
    ui.label(RichText::new(title).size(19.0).strong().color(ink()));
}
