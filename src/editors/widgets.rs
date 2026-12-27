//! Knobs and the other value widgets: wheel and drag steps, the round knob, switches, capture picker.

use super::*;

/// `v` on the nearest whole number of steps, so that the value shown is a round one.
fn snapped(v: f64, step: f64) -> f64 {
    if step <= 0.0 {
        v
    } else {
        (v / step).round() * step
    }
}

/// How many steps a wheel notch counts for on a long-range knob, by the seconds since the one before.
fn wheel_times(gap: f64) -> f64 {
    match gap {
        g if g < 0.06 => 100.0,
        g if g < 0.12 => 20.0,
        _ => 1.0,
    }
}

/// How many steps a point of dragging counts for on a long-range knob, by the pointer's speed (points a second).
fn drag_times(speed: f32) -> f64 {
    match speed {
        s if s < 120.0 => 1.0,
        s if s < 400.0 => 5.0,
        _ => 20.0,
    }
}

/// The wheel over a knob between frames.
#[derive(Clone, Copy, Default)]
struct Wheel {
    /// When the last notch came, and which way it went.
    last: f64,
    dir: f64,
    /// Scrolled and not yet a whole notch (a touchpad or a fine wheel sends parts of one).
    rest: f32,
}

impl Wheel {
    /// Take `scrolled` notches at `now`: the whole notches to move and how many steps each counts for.
    fn take(&mut self, scrolled: f32, now: f64) -> (f64, u32, f64) {
        let dir = f64::from(scrolled.signum());
        if dir != self.dir {
            self.rest = 0.0;
        }
        let total = self.rest + scrolled.abs();
        // A hair under one still counts: parts that add up to a notch must not fall short by rounding.
        let notches = (total + 0.001).floor();
        self.rest = (total - notches).max(0.0);
        let turned_back = dir != self.dir;
        self.dir = dir;
        if notches < 1.0 {
            return (dir, 0, 1.0);
        }
        let times = if turned_back { 1.0 } else { wheel_times((now - self.last) / f64::from(notches)) };
        self.last = now;
        (dir, notches as u32, times)
    }
}

/// Where on a knob's 270-degree track a point `from` its centre is, 0 to 1; `None` inside the cap, outside the
/// knob and in the gap at the bottom.
fn ring_at(from: Vec2, size: f32) -> Option<f64> {
    let distance = from.length();
    // The cap's edge is 10 points in from the knob's (see the drawing).
    if distance < size / 2.0 - 10.0 || distance > size / 2.0 + 2.0 {
        return None;
    }
    let sweep = std::f32::consts::PI * 1.5;
    let turned = (from.y.atan2(from.x) - std::f32::consts::PI * 0.75).rem_euclid(std::f32::consts::TAU);
    // A little past either end still means that end.
    let slack = 0.12;
    if turned <= sweep + slack {
        Some(f64::from((turned / sweep).min(1.0)))
    } else if turned >= std::f32::consts::TAU - slack {
        Some(0.0)
    } else {
        None
    }
}

/// egui doesn't give a widget the focus when it is clicked, so do it here: the wheel works only on the control that
/// has the focus, and a click or the start of a drag is what arms it. A click anywhere else takes the focus away.
pub(super) fn arm_wheel(resp: &egui::Response) {
    if resp.clicked() || resp.drag_started() {
        resp.request_focus();
    }
}

/// The wheel's turn this frame, straight from the events (egui's own scroll amount is smoothed over several frames and
/// taken by the scroll areas). Positive is up. Ctrl or Cmd with the wheel is a zoom, and Shift turns it sideways: neither counts.
pub(super) fn wheel_y(ui: &egui::Ui) -> f32 {
    ui.input(|i| {
        i.events
            .iter()
            .map(|e| match e {
                egui::Event::MouseWheel { delta, modifiers, .. } if !(modifiers.ctrl || modifiers.command || modifiers.shift) => delta.y,
                _ => 0.0,
            })
            .sum()
    })
}

/// Whether the wheel belongs to this control: the pointer is over it and it was clicked (see `arm_wheel`). Then the
/// scroll areas around it must not move, so the rest of egui's smoothed scroll (it is spread over several frames) is
/// dropped, on both axes, every frame the control keeps the wheel. Scroll areas take it after their content is built.
pub(super) fn wheel_is_mine(ui: &egui::Ui, resp: &egui::Response) -> bool {
    let mine = resp.hovered() && resp.has_focus();
    if mine {
        ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
    }
    mine
}

/// A round knob: drag up/down or left/right (hold Shift for fine movement), click it and scroll
/// over it, click its ring with the mouse to go there, or double-click to return to the default. The wheel and the arrows move the
/// value shown by one step (`meta` says how it is shown); on a long range, turning or
/// dragging faster moves more. Returns (changed, send now).
pub(super) fn knob(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f64,
    lo: f64,
    hi: f64,
    default: Option<f64>,
    meta: Option<&Param>,
) -> (bool, bool) {
    let size = 54.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::click_and_drag());
    let span = (hi - lo).max(1e-9);
    *value = value.clamp(lo, hi);
    arm_wheel(&resp);
    let before = *value;
    let mut commit = false;
    if resp.dragged() {
        let fine = if ui.input(|i| i.modifiers.shift) { 0.1 } else { 1.0 };
        let d = resp.drag_delta();
        let delta = (d.x - d.y) as f64;
        // Where the drag has got to between steps, so that small movements add up.
        let raw_id = resp.id.with("drag-value");
        let raw: f64 = if resp.drag_started() { *value } else { ui.data(|x| x.get_temp(raw_id)).unwrap_or(*value) };
        let step = catalog::shown_step(meta, raw, lo, hi);
        // The whole range in 150 points, but no more than a few steps a point (a long delay time would leap):
        // on a long range, as many as the pointer's speed asks for.
        let times = if catalog::long_range(meta, raw, lo, hi) { drag_times(ui.input(|i| i.pointer.velocity().length())) } else { 5.0 };
        let raw = (raw + delta * (span / 150.0).min(step * times) * fine).clamp(lo, hi);
        ui.data_mut(|x| x.insert_temp(raw_id, raw));
        *value = if raw <= lo || raw >= hi { raw } else { snapped(raw, step) };
    }
    if resp.drag_stopped() {
        commit = true;
    }
    // The wheel only works once the knob has been clicked (it then has the focus): scrolling past a knob
    // must not change a live sound by accident. Clicking the cap, or Tab, arms it without moving the value.
    if wheel_is_mine(ui, &resp) {
        // In notches: a wheel sends lines, some touchpads send points.
        let (scrolled, now) = ui.input(|i| {
            let notches: f32 = i
                .events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, .. } => Some(delta.y / 50.0),
                    egui::Event::MouseWheel { delta, .. } => Some(delta.y),
                    _ => None,
                })
                .sum();
            (notches, i.time)
        });
        if scrolled != 0.0 {
            let id = resp.id.with("wheel");
            let mut wheel: Wheel = ui.data(|x| x.get_temp(id)).unwrap_or_default();
            let (dir, notches, times) = wheel.take(scrolled, now);
            ui.data_mut(|x| x.insert_temp(id, wheel));
            let long = catalog::long_range(meta, *value, lo, hi);
            for _ in 0..notches {
                *value = catalog::fast_step_value(meta, *value, lo, hi, dir, if long { times } else { 1.0 });
                commit = true;
            }
        }
    }
    // A click on the ring goes there. The mouse only: a finger can't aim at it, and a stray tap would be heard.
    let by_touch = theme::touch() || ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Touch { .. })));
    let pointed = if by_touch { None } else { resp.hover_pos().or(resp.interact_pointer_pos()) };
    let pointed = pointed.and_then(|p| ring_at(p - rect.center(), size));
    if let Some(at) = pointed.filter(|_| resp.clicked()) {
        let v = lo + at * span;
        *value = if at <= 0.0 || at >= 1.0 { v } else { snapped(v, catalog::shown_step(meta, v, lo, hi)) };
        commit = true;
    }
    if resp.double_clicked() {
        if let Some(d) = default {
            *value = d;
            commit = true;
        }
    }
    // From the keyboard: arrows change it by one step, Page Up and Down in big steps, Home and End go to
    // the ends, Delete or Backspace to the default. The arrows stay with the knob while it has the focus.
    if resp.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(resp.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() })
        });
        let press = |ui: &mut egui::Ui, key: egui::Key| {
            ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key) || i.consume_key(egui::Modifiers::SHIFT, key))
        };
        let mut moved = false;
        for key in [egui::Key::ArrowUp, egui::Key::ArrowRight] {
            if press(ui, key) {
                *value = catalog::step_value(meta, *value, lo, hi, 1.0);
                moved = true;
            }
        }
        for key in [egui::Key::ArrowDown, egui::Key::ArrowLeft] {
            if press(ui, key) {
                *value = catalog::step_value(meta, *value, lo, hi, -1.0);
                moved = true;
            }
        }
        if press(ui, egui::Key::PageUp) {
            *value += span / 10.0;
            moved = true;
        }
        if press(ui, egui::Key::PageDown) {
            *value -= span / 10.0;
            moved = true;
        }
        if press(ui, egui::Key::Home) {
            *value = lo;
            moved = true;
        }
        if press(ui, egui::Key::End) {
            *value = hi;
            moved = true;
        }
        if let Some(d) = default {
            if press(ui, egui::Key::Delete) || press(ui, egui::Key::Backspace) {
                *value = d;
                moved = true;
            }
        }
        commit |= moved;
    }
    *value = value.clamp(lo, hi);

    // Drawing: a 270-degree track, the filled part, the cap and its pointer.
    let p = ui.painter();
    let c = rect.center();
    let r = size / 2.0 - 4.0;
    let start = std::f32::consts::PI * 0.75;
    let sweep = std::f32::consts::PI * 1.5;
    let frac = ((*value - lo) / span).clamp(0.0, 1.0) as f32;
    let arc = |from: f32, to: f32| -> Vec<egui::Pos2> {
        let n = 32;
        (0..=n)
            .map(|i| {
                let a = from + (to - from) * i as f32 / n as f32;
                c + Vec2::new(a.cos(), a.sin()) * r
            })
            .collect()
    };
    p.add(egui::Shape::line(arc(start, start + sweep), Stroke::new(4.0_f32, theme::knob_track())));
    let active = resp.hovered() || resp.dragged();
    let col = if active { accent() } else { accent().linear_multiply(0.85) };
    if frac > 0.0 {
        p.add(egui::Shape::line(arc(start, start + sweep * frac), Stroke::new(4.0_f32, col)));
    }
    p.circle(c, r - 5.0, theme::knob_cap(active), Stroke::new(1.0_f32, theme::knob_rim()));
    let a = start + sweep * frac;
    p.line_segment(
        [c + Vec2::new(a.cos(), a.sin()) * (r - 16.0), c + Vec2::new(a.cos(), a.sin()) * (r - 7.0)],
        Stroke::new(2.5_f32, ink()),
    );
    // Where a click would take it.
    if let Some(at) = pointed.filter(|_| resp.hovered() && !resp.dragged()) {
        let a = start + sweep * at as f32;
        p.circle_filled(c + Vec2::new(a.cos(), a.sin()) * r, 3.0, ink());
    }
    crate::theme::focus_ring(ui, &resp, 24);
    let shown = *value;
    resp.widget_info(|| egui::WidgetInfo::slider(true, shown, label));
    resp.on_hover_text("Drag up/down or left/right (Shift = fine), click it and then scroll, or double-click for the default. With the keyboard: arrows (Shift = fine), Page Up/Down, Home/End, Delete for the default");
    ((*value - before).abs() > span * 1e-6, commit)
}

/// One labelled control in the knob row.
pub(super) fn param_cell(ui: &mut egui::Ui, name: &str, meta: Option<&Param>, v: &Value) -> (Option<Value>, bool) {
    let mut out = (None, false);
    let salt = meta.map(|m| m.id.as_str()).unwrap_or(name);
    ui.push_id(salt, |ui| {
        ui.allocate_ui_with_layout(Vec2::new(104.0, 104.0), egui::Layout::top_down(egui::Align::Center), |ui| {
            ui.set_width(104.0);
            ui.add(egui::Label::new(RichText::new(name).small().color(muted())).truncate());
            out = value_widget(ui, meta, v);
        });
    });
    out
}

/// One line naming the capture a NAM block plays, for the chain.
pub(super) fn nam_detail(v: f64) -> String {
    let slot = v.trunc() as i64;
    if !(1..=128).contains(&slot) {
        return "no capture".into();
    }
    match crate::nam::ir_name(slot) {
        Some(n) => format!("{slot} · {n}"),
        None => format!("capture slot {slot}"),
    }
}

/// A pedal IR slot to play: for the NAM block (`nam`) captures first, for an IR block IRs first.
/// Returns the slot picked (from 1; 0 = empty, NAM only).
fn capture_picker(ui: &mut egui::Ui, cur: i64, nam: bool) -> Option<i64> {
    let lo = if nam { 0 } else { 1 };
    let names = crate::nam::ir_names();
    let shown = match crate::nam::ir_name(cur) {
        Some(n) if (1..=128).contains(&cur) => n,
        _ if (1..=128).contains(&cur) => format!("Slot {cur}"),
        _ => "<EMPTY>".to_owned(),
    };
    // A slot holding the other kind won't sound right.
    let warn = (1..=128).contains(&cur) && crate::nam::slot_is_capture(cur) == Some(!nam);
    let mut picked = None;
    let r = egui::ComboBox::from_id_salt(if nam { "nam-capture" } else { "ir-select" })
        .selected_text(RichText::new(&shown).color(if warn { orange() } else { ink() }))
        .width(96.0)
        .height(420.0)
        .show_ui(ui, |ui| {
            ui.set_min_width(280.0);
            let captures: Vec<&(i64, String)> = names.iter().filter(|(s, _)| crate::nam::slot_is_capture(*s) == Some(true)).collect();
            let unknown: Vec<&(i64, String)> = names.iter().filter(|(s, _)| crate::nam::slot_is_capture(*s).is_none()).collect();
            let irs: Vec<&(i64, String)> = names.iter().filter(|(s, _)| crate::nam::slot_is_capture(*s) == Some(false)).collect();
            if names.is_empty() {
                ui.label(
                    RichText::new("Connect the pedal to list its IR slots.\nOr type the slot number under the list.")
                        .small()
                        .color(muted()),
                );
            }
            let mut section = |ui: &mut egui::Ui, title: &str, list: &[&(i64, String)], col: Color32| {
                if list.is_empty() {
                    return;
                }
                ui.label(RichText::new(title).small().strong().color(muted()));
                for (s, n) in list {
                    if ui.selectable_label(*s == cur, RichText::new(format!("{s:>3}  {n}")).monospace().color(col)).clicked() {
                        picked = Some(*s);
                    }
                }
                ui.add_space(4.0);
            };
            if nam {
                section(ui, "NAM CAPTURES", &captures, pink());
                section(ui, "NOT SORTED YET", &unknown, ink());
                section(ui, "IRS (NOT CAPTURES - WON'T SOUND RIGHT)", &irs, muted());
                if ui.selectable_label(!(1..=128).contains(&cur), "<EMPTY>").clicked() {
                    picked = Some(0);
                }
                ui.separator();
                if ui.button("Find more captures on TONE3000...").on_hover_text("Open the TONE3000 page in the IRs area").clicked() {
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique(crate::window::T3K_OPEN_REQUEST), true));
                    ui.close();
                }
            } else {
                section(ui, "IRS", &irs, ink());
                section(ui, "NOT SORTED YET", &unknown, ink());
                section(ui, "NAM CAPTURES (NOT IRS - WON'T SOUND RIGHT)", &captures, muted());
            }
        });
    let r = r.response.on_hover_text(match (warn, nam) {
        (true, true) => "This slot holds a plain IR, not a NAM capture",
        (true, false) => "This slot holds a NAM capture, not an IR",
        (false, true) => "The NAM capture this block plays (a User IR slot on the pedal)",
        (false, false) => "The IR this block plays (a User IR slot on the pedal)",
    });
    arm_wheel(&r);
    if wheel_is_mine(ui, &r) {
        let scroll = wheel_y(ui);
        if scroll != 0.0 {
            picked = Some((cur + if scroll > 0.0 { -1 } else { 1 }).clamp(lo, 128));
        }
    }
    let mut n = cur.clamp(lo, 128);
    ui.horizontal(|ui| {
        ui.add_space(18.0);
        ui.label(RichText::new("slot").small().color(muted()));
        if ui.add(egui::DragValue::new(&mut n).range(lo..=128).speed(0.1)).changed() {
            picked = Some(n);
        }
    });
    picked.filter(|p| *p != cur)
}

/// One knob, switch or chooser for a value of the pedal's document.
/// Returns the new value and whether it should be sent now (released or clicked).
/// A switch or one of a few fixed choices, drawn as a button in both states: filled with the accent when on, and a framed button (not bare
/// text that seems to float) when off. Returns true when clicked.
pub(super) fn switch_button(ui: &mut egui::Ui, text: &str, on: bool) -> bool {
    switch_response(ui, text, on).clicked()
}

/// `switch_button`, with the response (for a tooltip).
pub(super) fn switch_response(ui: &mut egui::Ui, text: &str, on: bool) -> egui::Response {
    let label = RichText::new(text).color(if on { on_accent() } else { ink() });
    let mut b = egui::Button::new(label).min_size(Vec2::new(56.0, 26.0)).corner_radius(CornerRadius::same(6));
    b = if on { b.fill(accent_fill()) } else { b.fill(card_hi()).stroke(Stroke::new(1.0_f32, line())) };
    crate::theme::add_steady(ui, b)
}

fn value_widget(ui: &mut egui::Ui, meta: Option<&Param>, v: &Value) -> (Option<Value>, bool) {
    // The NAM block's capture and an IR block's IR Select: a pedal IR slot, picked by name.
    if let Some(nam) = meta.and_then(|m| match m.display.as_str() {
        "nam_slot" => Some(true),
        "ir_select" => Some(false),
        _ => None,
    }) {
        let cur = v.as_f64().unwrap_or(0.0).trunc() as i64;
        let mut out = (None, false);
        ui.add_space(10.0);
        if let Some(slot) = capture_picker(ui, cur, nam) {
            let nv = match v {
                Value::Int(_, f) => Value::Int(slot, *f),
                Value::F64(_) => Value::F64(slot as f64),
                _ => Value::F32(slot as f32),
            };
            out = (Some(nv), true);
        }
        return out;
    }
    // A few fixed choices in HX Edit (its "segmented" control): a cab mic's Angle is 0° or 45°.
    // Only when there really are two settings: a Ratio (2:1 ... 20:1) stays a knob.
    let two_state = |m: &Param| {
        if m.id.contains("Angle") || m.name.contains("Angle") {
            return true;
        }
        let (a, b) = (catalog::format_value(Some(m), m.min), catalog::format_value(Some(m), m.max));
        [0.25, 0.5, 0.75].iter().all(|t| {
            let s = catalog::format_value(Some(m), m.min + (m.max - m.min) * t);
            s == a || s == b
        })
    };
    if let Some(m) = meta.filter(|m| m.spec.segmented && m.max > m.min && !matches!(v, Value::Bool(_)) && two_state(m)) {
        let cur = v.as_f64().unwrap_or(m.min);
        let mut out = (None, false);
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for target in [m.min, m.max] {
                let label = crate::catalog::format_value(Some(m), target);
                let on = (cur - target).abs() < (m.max - m.min) / 4.0;
                if switch_button(ui, &label, on) && !on {
                    let nv = match v {
                        Value::Int(..) => Value::int(target.round() as i64),
                        _ => Value::F32(target as f32),
                    };
                    out = (Some(nv), true);
                }
            }
        });
        return out;
    }
    match v {
        Value::Bool(b) => {
            let mut bb = *b;
            let choices = meta.map(|m| m.choices.as_slice()).unwrap_or(&[]);
            if choices.len() >= 2 && !matches!(choices[0].as_str(), "Off" | "OFF" | "False") {
                let shown = &choices[if bb { 1 } else { 0 }];
                let mut changed = false;
                ui.add_space(10.0);
                egui::ComboBox::from_id_salt("bool-choice").selected_text(shown.as_str()).width(94.0).show_ui(ui, |ui| {
                    for (idx, lbl) in choices.iter().take(2).enumerate() {
                        let target = idx == 1;
                        if ui.selectable_label(bb == target, lbl).clicked() && bb != target {
                            bb = target;
                            changed = true;
                        }
                    }
                });
                if changed {
                    return (Some(Value::Bool(bb)), true);
                }
            } else {
                let (off_lbl, on_lbl) = if choices.len() >= 2 { (choices[0].as_str(), choices[1].as_str()) } else { ("Off", "On") };
                let label = if bb { on_lbl } else { off_lbl };
                ui.add_space(10.0);
                if switch_button(ui, label, bb) {
                    return (Some(Value::Bool(!bb)), true);
                }
            }
        }
        Value::Int(n, fmt) => {
            let mut x = *n;
            if let Some(m) = meta.filter(|m| !m.choices.is_empty()) {
                let base = m.min.round() as i64;
                let max_v = (m.max.round() as i64).max(base + m.choices.len() as i64 - 1);
                let hi_v = (m.max.round() as i64).min(max_v).max(base);
                x = x.clamp(base, hi_v);
                let shown = m.choice_label(x).unwrap_or("—").to_owned();
                let mut changed = false;
                ui.add_space(10.0);
                let r = egui::ComboBox::from_id_salt("int-choice")
                    .selected_text(shown)
                    .width(94.0)
                    .show_ui(ui, |ui| {
                        for (idx, lbl) in m.choices.iter().enumerate() {
                            let val = base + idx as i64;
                            if val > hi_v {
                                break;
                            }
                            if ui.selectable_label(x == val, lbl).clicked() && x != val {
                                x = val;
                                changed = true;
                            }
                        }
                    })
                    .response;
                arm_wheel(&r);
                if wheel_is_mine(ui, &r) {
                    let scroll = wheel_y(ui);
                    if scroll != 0.0 {
                        let next = (x + if scroll > 0.0 { -1 } else { 1 }).clamp(base, hi_v);
                        if next != x {
                            x = next;
                            changed = true;
                        }
                    }
                }
                if changed {
                    return (Some(Value::Int(x, *fmt)), true);
                }
            } else {
                let mut dv = egui::DragValue::new(&mut x).speed(0.1);
                if let Some(m) = meta {
                    dv = dv
                        .custom_formatter(|n, _| crate::catalog::format_value(Some(m), n))
                        .custom_parser(|s| crate::catalog::parse_shown(Some(m), s).map(f64::round));
                }
                if let Some(m) = meta.filter(|m| m.max > m.min) {
                    dv = dv.range(m.min as i64..=m.max as i64);
                }
                ui.add_space(10.0);
                let r = ui.add(dv);
                if r.changed() {
                    let commit = r.drag_stopped() || !r.dragged();
                    return (Some(Value::Int(x, *fmt)), commit);
                } else if r.drag_stopped() {
                    return (None, true);
                }
            }
        }
        Value::F32(_) | Value::F64(_) => {
            if let Some(m) = meta.filter(|m| m.value_type == 0 && !m.choices.is_empty()) {
                let cur = v.as_f64().unwrap_or(m.default).round() as i64;
                if let (Some(Value::Int(nx, _)), commit) = value_widget(ui, Some(m), &Value::int(cur)) {
                    let nv = match v {
                        Value::F64(_) => Value::F64(nx as f64),
                        _ => Value::F32(nx as f32),
                    };
                    return (Some(nv), commit);
                }
                return (None, false);
            }
            let mut f = v.as_f64().unwrap_or(0.0);
            if let Some(m) = meta {
                if m.min == 0.0 && m.max == 1.0 && (m.spec.scale - 10.0).abs() < 1e-6 && f > 1.0 && f <= 10.0 {
                    f /= 10.0;
                }
            }
            let (lo, hi) = match meta {
                Some(m) if m.max > m.min => (m.min, m.max),
                _ if (0.0..=1.0).contains(&f) => (0.0, 1.0),
                _ => (0.0, 10.0_f64.max(f.abs())),
            };
            let default = meta.map(|m| m.default);
            let label = meta.map(|m| m.name.as_str()).unwrap_or("Value");
            let (mut changed, mut commit) = knob(ui, label, &mut f, lo, hi, default, meta);
            // Click the number to type a value.
            let edit_id = ui.scope_id().with("num-edit");
            let editing: Option<(String, bool)> = ui.data(|d| d.get_temp(edit_id));
            if let Some((mut text, started)) = editing {
                let r = ui.add(
                    egui::TextEdit::singleline(&mut text)
                        .desired_width(90.0)
                        .align(egui::Align2::CENTER_CENTER)
                        .font(egui::TextStyle::Monospace),
                );
                if !started {
                    r.request_focus();
                }
                if r.lost_focus() || (started && !r.has_focus()) {
                    ui.data_mut(|d| d.remove::<(String, bool)>(edit_id));
                    if !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        if let Some(nf) = catalog::parse_typed(meta, &text, lo, hi) {
                            f = nf;
                            changed = true;
                            commit = true;
                        }
                    }
                } else {
                    ui.data_mut(|d| d.insert_temp(edit_id, (text, true)));
                }
            } else {
                let shown = catalog::format_value(meta, f);
                let r = ui
                    .add(egui::Label::new(RichText::new(&shown).monospace().color(ink())).sense(egui::Sense::click()))
                    .on_hover_cursor(egui::CursorIcon::Text)
                    .on_hover_text("Click to type a value");
                if r.clicked() {
                    ui.data_mut(|d| d.insert_temp(edit_id, (shown, false)));
                }
            }
            if changed {
                let nv = match v {
                    Value::F64(_) => Value::F64(f),
                    _ => Value::F32(f as f32),
                };
                return (Some(nv), commit);
            } else if commit {
                return (None, true);
            }
        }
        other => {
            ui.label(RichText::new(other.summary()).small().color(muted()));
        }
    }
    (None, false)
}

#[cfg(test)]
mod step_tests {
    use super::snapped;

    #[test]
    fn a_wheel_turned_faster_counts_for_more() {
        use super::Wheel;
        let mut w = Wheel::default();
        assert_eq!(w.take(1.0, 10.0), (1.0, 1, 1.0), "the first notch");
        assert_eq!(w.take(1.0, 10.5), (1.0, 1, 1.0), "slowly");
        assert_eq!(w.take(1.0, 10.59), (1.0, 1, 20.0), "briskly");
        assert_eq!(w.take(1.0, 10.62), (1.0, 1, 100.0), "a spin");
        assert_eq!(w.take(-1.0, 10.64), (-1.0, 1, 1.0), "turning back is careful again");
        // A touchpad's parts of a notch add up.
        let mut w = Wheel::default();
        assert_eq!(w.take(0.4, 20.0).1, 0);
        assert_eq!(w.take(0.4, 20.01).1, 0);
        assert_eq!(w.take(0.4, 20.02).1, 1);
    }

    #[test]
    fn the_ring_runs_from_bottom_left_to_bottom_right() {
        use super::{ring_at, Vec2};
        let at = |x: f32, y: f32| ring_at(Vec2::new(x, y), 54.0);
        let near = |a: Option<f64>, b: f64| a.is_some_and(|a| (a - b).abs() < 0.01);
        assert!(near(at(0.0, -23.0), 0.5), "the top");
        assert!(near(at(-23.0, 0.0), 1.0 / 6.0), "the left");
        assert!(near(at(23.0, 0.0), 5.0 / 6.0), "the right");
        assert!(near(at(-16.3, 16.3), 0.0) && near(at(16.3, 16.3), 1.0), "the ends");
        assert_eq!(at(0.0, 23.0), None, "the gap at the bottom");
        assert_eq!(at(0.0, -8.0), None, "the cap");
        assert_eq!(at(0.0, -35.0), None, "outside");
    }

    #[test]
    fn a_drag_lands_on_a_round_value() {
        assert!((snapped(0.6604, 0.001) - 0.660).abs() < 1e-9);
        assert_eq!(snapped(0.5, 0.0), 0.5);
    }
}

#[cfg(test)]
mod wheel_tests {
    use super::knob;
    use eframe::egui;

    /// A knob at the top of a short scroll area with plenty to scroll; returns the panel's offset.
    fn in_panel(ctx: &egui::Context, value: &mut f64, t: f64, events: Vec<egui::Event>) -> egui::Vec2 {
        let raw = egui::RawInput {
            time: Some(t),
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 300.0))),
            events,
            ..Default::default()
        };
        let mut offset = egui::Vec2::ZERO;
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let out = egui::ScrollArea::both()
                    .id_salt("panel")
                    .scroll_source(
                        egui::containers::scroll_area::ScrollSource::MOUSE_WHEEL | egui::containers::scroll_area::ScrollSource::SCROLL_BAR,
                    )
                    .max_height(120.0)
                    .show(ui, |ui| {
                        knob(ui, "t", value, 0.0, 10.0, None, None);
                        ui.allocate_space(egui::vec2(600.0, 800.0));
                    });
                offset = out.state.clamped_offset();
            });
        });
        out.textures_delta.clear();
        offset
    }

    #[test]
    fn a_knob_with_the_wheel_keeps_the_panel_still_and_otherwise_the_panel_scrolls() {
        let at = egui::pos2(8.0 + 27.0, 8.0 + 27.0);
        // Not clicked: the panel scrolls, the knob stays.
        let ctx = egui::Context::default();
        let mut v = 5.0;
        in_panel(&ctx, &mut v, 0.0, vec![]);
        in_panel(&ctx, &mut v, 0.1, vec![egui::Event::PointerMoved(at)]);
        let mut offset = in_panel(&ctx, &mut v, 0.2, vec![wheel_by(-3.0)]);
        for k in 0..10 {
            offset = in_panel(&ctx, &mut v, 0.3 + k as f64 * 0.016, vec![]);
        }
        assert_eq!(v, 5.0, "an unclicked knob keeps its value");
        assert!(offset.y > 0.0, "and the panel scrolls: {offset:?}");
        // Clicked: the knob turns, the panel does not move, not even by what is left of the smoothed notch.
        let ctx = egui::Context::default();
        let mut v = 5.0;
        for k in 0..4 {
            in_panel(&ctx, &mut v, k as f64 * 0.01, vec![]);
        }
        in_panel(&ctx, &mut v, 0.1, vec![egui::Event::PointerMoved(at)]);
        // Tab arms it like a click does (a click inside a scroll area can't be simulated in this setup).
        let tab = |pressed| egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        in_panel(&ctx, &mut v, 0.2, vec![tab(true)]);
        in_panel(&ctx, &mut v, 0.3, vec![tab(false)]);
        let mut offset = in_panel(&ctx, &mut v, 1.5, vec![wheel_by(-3.0)]);
        for k in 0..10 {
            offset = in_panel(&ctx, &mut v, 1.6 + k as f64 * 0.016, vec![]);
        }
        assert_ne!(v, 5.0, "a clicked knob turns");
        assert_eq!(offset, egui::Vec2::ZERO, "and the panel stays: {offset:?}");
        // Sideways wheel too.
        let side = wheel_event(egui::vec2(-3.0, 0.0));
        let offset = in_panel(&ctx, &mut v, 3.0, vec![side]);
        assert_eq!(offset.x, 0.0, "a sideways wheel does not move the panel either");
    }

    fn wheel_event(delta: egui::Vec2) -> egui::Event {
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn wheel_by(y: f32) -> egui::Event {
        wheel_event(egui::vec2(0.0, y))
    }

    /// One frame with `events`; returns the knob's value afterwards.
    fn frame(ctx: &egui::Context, value: &mut f64, t: f64, events: Vec<egui::Event>) {
        let raw = egui::RawInput {
            time: Some(t),
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 300.0))),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                knob(ui, "t", value, 0.0, 10.0, None, None);
            });
        });
        out.textures_delta.clear();
    }

    fn wheel() -> egui::Event {
        wheel_event(egui::vec2(0.0, 1.0))
    }

    #[test]
    fn the_wheel_waits_for_a_click_on_the_knob() {
        let ctx = egui::Context::default();
        let mut v = 5.0;
        // Lay out once to find the knob (the first panel's top left corner, 54 points square).
        frame(&ctx, &mut v, 0.0, vec![]);
        let at = egui::pos2(8.0 + 27.0, 8.0 + 27.0);
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&ctx, &mut v, 0.1, vec![egui::Event::PointerMoved(at)]);
        frame(&ctx, &mut v, 0.2, vec![wheel()]);
        assert_eq!(v, 5.0, "scrolling over a knob that was not clicked changes nothing");
        // Click the middle of the cap (not the ring), so the click itself moves nothing.
        frame(&ctx, &mut v, 0.3, vec![button(true)]);
        frame(&ctx, &mut v, 0.4, vec![button(false)]);
        assert_eq!(v, 5.0, "a click on the cap moves nothing");
        frame(&ctx, &mut v, 1.5, vec![wheel()]);
        assert_ne!(v, 5.0, "after the click the wheel turns it");
        // A click somewhere else disarms it.
        let away = egui::pos2(250.0, 250.0);
        let mut v2 = v;
        for (t, pressed) in [(2.0, true), (2.1, false)] {
            let e =
                egui::Event::PointerButton { pos: away, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            frame(&ctx, &mut v2, t, vec![egui::Event::PointerMoved(away), e]);
        }
        frame(&ctx, &mut v2, 3.0, vec![egui::Event::PointerMoved(at)]);
        let before = v2;
        frame(&ctx, &mut v2, 3.5, vec![wheel()]);
        assert_eq!(v2, before, "a click elsewhere takes the wheel away again");
    }
}
