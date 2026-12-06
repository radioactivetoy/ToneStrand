//! The .hlx editor's panels for a path's split or merge, and for its input and output.

use super::paths::View;
use super::*;

/// The settings of a path's split or merge, when one is selected. Returns true when it was (nothing more is drawn).
pub(super) fn split_panel(ui: &mut egui::Ui, json: &mut serde_json::Value, selected: Option<usize>, dirty: &mut bool, v: View) -> bool {
    let View { cat, unit, dsps, .. } = v;
    let Some(code) = selected.filter(|s| (40_000..60_000).contains(s)) else { return false };
    let merge = code >= 50_000;
    let di = code % 10_000;
    let Some(dsp) = dsps.get(di).cloned() else { return true };
    let Some((model, sp, jp)) = hlx::split_of(json, &dsp) else { return true };
    let mut removed = false;
    theme::card(ui, |ui| {
        ui.horizontal(|ui| {
            block_header(ui, family_colour("io"), if merge { "Merge" } else { "Split" }, "");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(RichText::new("Remove split").color(bad()))
                    .on_hover_text("Back to a single lane; the lower lane's effects go in series where the lanes merged")
                    .clicked()
                {
                    if hlx::remove_split(json, &dsp, unit.positions) {
                        *dirty = true;
                        removed = true;
                    } else {
                        note(ui.ctx(), "The main lane has no room for the parallel lane's effects: remove some first.");
                    }
                }
            });
        });
        if removed {
            return;
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if !merge {
                ui.label(RichText::new("Type").color(muted()));
                let current = hlx::SPLITS.iter().find(|s| s.0 == model).map(|s| s.1).unwrap_or("Split");
                egui::ComboBox::from_id_salt(format!("split-{dsp}")).selected_text(current).show_ui(ui, |ui| {
                    for (m, n) in hlx::SPLITS {
                        if ui.selectable_label(m == model, n).clicked() {
                            let params = cat.and_then(|c| c.number_for_hlx(m, false).map(|x| c.default_values(x))).unwrap_or_default();
                            hlx::set_split_model(json, &dsp, m, &params);
                            *dirty = true;
                        }
                    }
                });
                ui.add_space(12.0);
            }
            ui.label(RichText::new("Position").color(muted()));
            let main_cols = unit.positions;
            let lower_slots = hlx::lower_slots_of(json, &dsp).max(1);
            let min_p = if merge { sp } else { 0 };
            let max_p = if merge { main_cols } else { jp.min(main_cols).min(unit.positions - lower_slots).max(0) };
            let mut p = (if merge { jp } else { sp }).clamp(min_p, max_p);
            let mut moved = false;
            if ui.add_enabled(p > min_p, egui::Button::new("◀").small()).on_hover_text("Move earlier in the chain").clicked() {
                p -= 1;
                moved = true;
            }
            if ui
                .add(egui::DragValue::new(&mut p).range(min_p..=max_p))
                .on_hover_text("Which chain position it sits before (or drag the dot on the path)")
                .changed()
            {
                moved = true;
            }
            if ui.add_enabled(p < max_p, egui::Button::new("▶").small()).on_hover_text("Move later in the chain").clicked() {
                p += 1;
                moved = true;
            }
            if moved {
                hlx::move_split_or_join(json, &dsp, merge, p, unit.positions);
                *dirty = true;
            }
        });
        ui.add_space(8.0);
        let model_id = if merge { hlx::JOIN_MODEL.to_owned() } else { model.clone() };
        let info = cat.and_then(|c| c.info_for_symbol(&model_id)).cloned();
        let Some(obj) = hlx::split_mut(json, &dsp, merge) else { return };
        let keys: Vec<String> = obj.keys().filter(|k| !k.starts_with('@')).cloned().collect();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 12.0);
            for k in keys {
                let meta = info.as_ref().and_then(|i| i.params.iter().find(|p| p.id == k)).cloned();
                let label = meta.as_ref().map(|m| m.name.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| k.clone());
                let Some(v) = obj.get_mut(&k) else { continue };
                let val = match &*v {
                    serde_json::Value::Bool(b) => Value::Bool(*b),
                    serde_json::Value::Number(x) if x.is_i64() => Value::int(x.as_i64().unwrap_or(0)),
                    other => Value::F64(other.as_f64().unwrap_or(0.0)),
                };
                if let (Some(nv), _) = param_cell(ui, &label, meta.as_ref(), &val) {
                    *v = match nv {
                        Value::Bool(b) => serde_json::Value::Bool(b),
                        Value::Int(i, _) => serde_json::json!(i),
                        other => serde_json::json!(other.as_f64().unwrap_or(0.0)),
                    };
                    *dirty = true;
                }
            }
        });
    });
    true
}

/// The settings of a path's input or output, when one is selected. Returns true when it was (nothing more is drawn).
/// (30_000 + path: lane B's own output, when the lanes don't merge again.)
pub(super) fn io_panel(ui: &mut egui::Ui, json: &mut serde_json::Value, selected: Option<usize>, dirty: &mut bool, v: View) -> bool {
    let dsps = v.dsps;
    let Some(code) = selected.filter(|s| (10_000..40_000).contains(s)) else { return false };
    let input = code < 20_000;
    let lane_b = code >= 30_000;
    let di = code % 10_000;
    let Some(dsp) = dsps.get(di).cloned() else { return true };
    let fam = snapshots::family(json);
    theme::card(ui, |ui| {
        let title = match (input, lane_b) {
            (true, _) => "Input",
            (false, false) => "Output",
            (false, true) => "Output B",
        };
        ui.horizontal(|ui| block_header(ui, line(), title, ""));
        ui.add_space(6.0);
        // Guitar input impedance and pad live with the preset's global settings.
        if input {
            let global = json.pointer_mut("/data/tone/global").and_then(|g| g.as_object_mut());
            if let Some(g) = global {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Guitar In-Z").color(muted()));
                    let mut z = g.get("@guitarinputZ").and_then(|v| v.as_i64()).unwrap_or(0);
                    let choices: Vec<(i64, &str)> = GUITAR_IN_Z.iter().enumerate().map(|(i, n)| (i as i64, *n)).collect();
                    if choice_combo(ui, "inz", &mut z, &choices) {
                        g.insert("@guitarinputZ".into(), serde_json::json!(z));
                        *dirty = true;
                    }
                    ui.add_space(12.0);
                    ui.label(RichText::new("Guitar Pad").color(muted()));
                    let mut pad = g.get("@guitarpad").and_then(|v| v.as_i64()).unwrap_or(0);
                    for (i, n) in GUITAR_PAD.iter().enumerate() {
                        if ui.selectable_label(pad == i as i64, *n).clicked() {
                            pad = i as i64;
                            g.insert("@guitarpad".into(), serde_json::json!(pad));
                            *dirty = true;
                        }
                    }
                });
                ui.add_space(4.0);
            }
        }
        let Some(obj) = hlx::io_lane_mut(json, &dsp, input, lane_b) else {
            ui.label(RichText::new("This preset has no settings here.").color(muted()));
            return;
        };
        let route_key = if input { "@input" } else { "@output" };
        let mut route = obj.get(route_key).and_then(|v| v.as_i64()).unwrap_or(1);
        ui.horizontal(|ui| {
            ui.label(RichText::new(if input { "Source" } else { "Destination" }).color(muted()));
            if choice_combo(ui, &format!("route-{dsp}-{input}-{lane_b}"), &mut route, &crate::routes::route_names(fam, input, di > 0)) {
                obj.insert(route_key.into(), serde_json::json!(route));
                *dirty = true;
            }
        });
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 12.0);
            for (label, meta) in io_params(input) {
                let Some(v) = obj.get_mut(&meta.id) else { continue };
                let val = match &*v {
                    serde_json::Value::Bool(b) => Value::Bool(*b),
                    other => Value::F64(other.as_f64().unwrap_or(0.0)),
                };
                if let (Some(nv), _) = param_cell(ui, label, Some(&meta), &val) {
                    *v = match nv {
                        Value::Bool(b) => serde_json::Value::Bool(b),
                        other => serde_json::json!(other.as_f64().unwrap_or(0.0)),
                    };
                    *dirty = true;
                }
            }
        });
    });
    true
}
