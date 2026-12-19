//! The editor for .hlx files: chain, block panel, snapshots and controller assignment.

mod block;
mod panels;
mod paths;

use super::*;
use block::block_panel;
use panels::{io_panel, split_panel};
use paths::{block_costs, chain_section, strip, View};

// ---------------------------------------------------------------- .hlx file ---

/// What is being dragged in a .hlx chain: a block by its DSP and key.
#[derive(Clone)]
struct HlxDrag {
    dsp: String,
    key: String,
}
/// A JSON value of an .hlx block as the editors' value type, following the parameter's kind when it is known.
fn msg_value(v: &serde_json::Value, value_type: Option<i64>) -> Option<Value> {
    match (v, value_type) {
        (serde_json::Value::Bool(x), _) => Some(Value::Bool(*x)),
        (serde_json::Value::Number(x), Some(2)) => Some(Value::Bool(x.as_f64().unwrap_or(0.0) != 0.0)),
        (serde_json::Value::Number(x), Some(0)) => Some(Value::int(x.as_f64().unwrap_or(0.0).round() as i64)),
        (serde_json::Value::Number(x), Some(1)) => Some(Value::F64(x.as_f64().unwrap_or(0.0))),
        (serde_json::Value::Number(x), _) if x.is_i64() || x.is_u64() => Some(Value::int(x.as_i64().unwrap_or(0))),
        (serde_json::Value::Number(x), _) => Some(Value::F64(x.as_f64().unwrap_or(0.0))),
        _ => None,
    }
}

fn json_value(v: &Value) -> serde_json::Value {
    match v {
        Value::Bool(x) => serde_json::Value::Bool(*x),
        Value::Int(i, _) => serde_json::json!(i),
        other => serde_json::json!(other.as_f64().unwrap_or(0.0)),
    }
}

/// An .hlx block under the Focus pad. The pad counts parameters as the pedal does; `params` (id, kind, default, in that order)
/// gives the file's name for each.
struct HlxTarget<'a> {
    json: &'a mut serde_json::Value,
    block: &'a hlx::HlxBlock,
    params: &'a [(String, i64, f64)],
}

impl focus_pad::PadTarget for HlxTarget<'_> {
    fn values(&self) -> Vec<Value> {
        let obj = hlx::block(self.json, self.block);
        self.params
            .iter()
            .map(|(id, kind, default)| {
                obj.and_then(|o| o.get(id)).and_then(|v| msg_value(v, Some(*kind))).unwrap_or_else(|| match kind {
                    2 => Value::Bool(*default != 0.0),
                    0 => Value::int(default.round() as i64),
                    _ => Value::F64(*default),
                })
            })
            .collect()
    }

    fn set(&mut self, index: usize, value: Value) {
        let Some((id, ..)) = self.params.get(index) else { return };
        // Only a knob the file has: the pad never adds one.
        if let Some(v) = hlx::block_mut(self.json, self.block).and_then(|o| o.get_mut(id)) {
            *v = json_value(&value);
        }
    }

    fn command(&self, _: usize, _: Value) -> Option<crate::device::Cmd> {
        None
    }
}

/// The menu that puts a knob on a controller: snapshots, an expression pedal,
/// a footswitch or MIDI CC, with its low and high ends.
fn assign_menu(ui: &mut egui::Ui, json: &mut serde_json::Value, b: &hlx::HlxBlock, knob: &str, meta: Option<&Param>, dirty: &mut bool) {
    let fam = snapshots::family(json);
    let current = snapshots::controller(json, b, knob);
    let label = current.map(|c| c.0.short()).unwrap_or_else(|| "assign".into());
    let col = if current.is_some() { orange() } else { muted().gamma_multiply(0.85) };
    // Quiet until it means something: no frame when nothing is assigned, an orange tag when it is.
    {
        let w = &mut ui.style_mut().visuals.widgets;
        let fill = if current.is_some() { orange().gamma_multiply(0.16) } else { Color32::TRANSPARENT };
        w.inactive.weak_bg_fill = fill;
        w.inactive.bg_fill = fill;
        w.inactive.bg_stroke = Stroke::NONE;
    }
    ui.menu_button(RichText::new(label).small().color(col), |ui| {
        ui.set_min_width(220.0);
        ui.label(RichText::new(format!("What moves {}", meta.map(|m| m.name.as_str()).unwrap_or(knob))).strong());
        let (lo, hi) = meta.filter(|m| m.max > m.min).map(|m| (m.min, m.max)).unwrap_or((0.0, 1.0));
        let (mut min, mut max) = current.map(|c| (c.1, c.2)).unwrap_or((lo, hi));
        let mut choice: Option<Option<snapshots::Source>> = None;
        if ui.selectable_label(current.is_none(), "Nothing").clicked() {
            choice = Some(None);
        }
        let mut options = vec![snapshots::Source::Snapshots];
        options.extend((1..=fam.exp_count).map(snapshots::Source::Exp));
        for n in 1..=fam.fs_count {
            options.push(snapshots::Source::Footswitch(n));
        }
        options.push(snapshots::Source::Midi);
        for o in options {
            if ui.selectable_label(current.map(|c| c.0) == Some(o), o.label()).clicked() {
                choice = Some(Some(o));
            }
        }
        if let Some((src, _, _, cc)) = current {
            if src != snapshots::Source::Snapshots {
                ui.separator();
                let mut changed = false;
                ui.horizontal(|ui| {
                    ui.label("Low");
                    let speed = crate::catalog::drag_speed(meta, min, lo, hi);
                    changed |= ui.add(egui::DragValue::new(&mut min).range(lo..=hi).speed(speed)).changed();
                    ui.label("High");
                    let speed = crate::catalog::drag_speed(meta, max, lo, hi);
                    changed |= ui.add(egui::DragValue::new(&mut max).range(lo..=hi).speed(speed)).changed();
                });
                let mut cc_v = cc.unwrap_or(1);
                if src == snapshots::Source::Midi {
                    ui.horizontal(|ui| {
                        ui.label("CC number");
                        changed |= ui.add(egui::DragValue::new(&mut cc_v).range(1..=127)).changed();
                    });
                }
                if changed {
                    snapshots::assign(json, b, knob, Some(src), min, max, Some(cc_v));
                    *dirty = true;
                }
            }
        }
        if let Some(c) = choice {
            match c {
                Some(snapshots::Source::Snapshots) => {
                    snapshots::assign(json, b, knob, Some(snapshots::Source::Snapshots), lo, hi, None);
                    snapshots::block_switched(json);
                    snapshots::knob_changed(json, b, knob);
                }
                Some(src) => {
                    if current.map(|x| x.0) == Some(snapshots::Source::Snapshots) {
                        snapshots::release(json, b, knob);
                    }
                    snapshots::assign(json, b, knob, Some(src), lo, hi, Some(1));
                }
                None => snapshots::release(json, b, knob),
            }
            *dirty = true;
            ui.close_menu();
        }
    });
}
pub(super) const GUITAR_IN_Z: [&str; 9] = ["Auto", "10k Ohm", "22k Ohm", "32k Ohm", "70k Ohm", "90k Ohm", "136k Ohm", "230k Ohm", "1M Ohm"];
pub(super) const GUITAR_PAD: [&str; 3] = ["Global", "Off", "On"];

/// A drop-down for a whole-number setting with named choices.
pub(super) fn choice_combo(ui: &mut egui::Ui, id: &str, value: &mut i64, choices: &[(i64, &str)]) -> bool {
    choice_combo_w(ui, id, value, choices, 200.0)
}

/// A drop-down of named values, of the given width.
pub(super) fn choice_combo_w(ui: &mut egui::Ui, id: &str, value: &mut i64, choices: &[(i64, &str)], width: f32) -> bool {
    let shown = choices.iter().find(|(v, _)| v == value).map(|(_, n)| n.to_string()).unwrap_or_else(|| value.to_string());
    let mut changed = false;
    egui::ComboBox::from_id_salt(id).selected_text(shown).width(width).show_ui(ui, |ui| {
        for (v, n) in choices {
            if ui.selectable_label(*value == *v, *n).clicked() {
                *value = *v;
                changed = true;
            }
        }
    });
    changed
}

/// The blocks the chain shows (cabs that ride with an amp are shown with it). Nothing picked yet (just opened): picks the
/// amp, or else the first effect. Also brings the file's shape to what the unit allows.
fn shown_blocks(
    json: &mut serde_json::Value,
    selected: &mut Option<usize>,
    cat: Option<&Catalog>,
    unit: snapshots::Family,
) -> Vec<hlx::HlxBlock> {
    // A Helix file with only Path 1 still shows Path 2, ready to fill.
    hlx::ensure_paths(json, unit.paths);
    if unit.lanes {
        let defaults = |m: &str| cat.and_then(|c| c.number_for_hlx(m, false).map(|n| c.default_values(n))).unwrap_or_default();
        for dsp in hlx::dsps(json) {
            hlx::ensure_split(json, &dsp, &defaults);
            hlx::fit_lanes(json, &dsp, unit.positions);
        }
    }
    // The blocks shown in the chain; cabs that ride with an amp are shown with it.
    let all = hlx::blocks(json);
    let riding: Vec<String> = all
        .iter()
        .filter_map(|b| hlx::block(json, b).and_then(|o| o.get("@cab")).and_then(|v| v.as_str()).map(|c| format!("{}/{c}", b.dsp)))
        .collect();
    let blocks: Vec<hlx::HlxBlock> = all.into_iter().filter(|b| !riding.contains(&format!("{}/{}", b.dsp, b.key))).collect();
    if selected.is_none() {
        let is_amp = |b: &hlx::HlxBlock| cat.and_then(|c| c.category_of_symbol(&b.model)).is_some_and(|(n, _)| n.starts_with("Amp"));
        *selected = blocks.iter().position(is_amp).or(if blocks.is_empty() { None } else { Some(0) });
    }
    blocks
}

/// What the editor does to the file just by showing it, done up front: the file's shape for the unit and the selected block's
/// values brought into range. It is not an edit (no undo step, the file is not marked changed), so the window calls this
/// before it takes the copy it compares against. Showing the block afterwards finds nothing left to change.
pub fn hlx_prepare(json: &mut serde_json::Value, selected: &mut Option<usize>, cat: Option<&Catalog>) {
    let unit = snapshots::family(json);
    let blocks = shown_blocks(json, selected, cat, unit);
    if let Some(b) = selected.and_then(|s| blocks.get(s)) {
        block::normalize_selected(json, b, cat);
    }
}

pub fn hlx_editor(
    ui: &mut egui::Ui,
    json: &mut serde_json::Value,
    selected: &mut Option<usize>,
    dirty: &mut bool,
    cat: Option<&Catalog>,
    picker: &mut Option<PickerState>,
    doc_id: u64,
) {
    // Unit and block counts; tempo and snapshots sit in the top bar.
    // What the unit can do: parallel lanes and paths.
    let unit = snapshots::family(json);
    let blocks = shown_blocks(json, selected, cat, unit);
    if strip_part() {
        strip(ui, json, selected, cat, unit, &blocks);
        return;
    }
    let dsps: Vec<String> = hlx::dsps(json).into_iter().take(unit.paths).collect();
    let costs = block_costs(json, cat, &blocks);
    let view = View { cat, unit, blocks: &blocks, dsps: &dsps, costs: &costs };
    if chain_part() && chain_section(ui, json, selected, dirty, picker, view) {
        return;
    }
    if !panel_part() {
        return;
    }
    // Split or merge settings, then input or output settings, then the selected block.
    if split_panel(ui, json, *selected, dirty, view) || io_panel(ui, json, *selected, dirty, view) {
        return;
    }
    block_panel(ui, json, selected, dirty, picker, view, doc_id);
}

#[cfg(test)]
mod tests {
    use super::focus_pad::PadTarget;
    use super::*;

    #[test]
    fn the_focus_pad_reads_and_writes_a_file_block_by_the_pedals_numbers() {
        let mut json =
            serde_json::json!({"data": {"tone": {"dsp0": {"block0": {"@model": "HD2_AmpX", "Drive": 0.5, "Bright": true, "Mode": 2}}}}});
        let block = hlx::blocks(&json).remove(0);
        let params = [("Drive".to_owned(), 1, 0.2), ("Bright".to_owned(), 2, 0.0), ("Mode".to_owned(), 0, 0.0), ("Sag".to_owned(), 1, 0.4)];
        let mut t = HlxTarget { json: &mut json, block: &block, params: &params };
        assert_eq!(t.values(), vec![Value::F64(0.5), Value::Bool(true), Value::int(2), Value::F64(0.4)]);
        t.set(0, Value::F32(0.75));
        t.set(1, Value::Bool(false));
        t.set(2, Value::int(3));
        // A parameter the file does not have is not added, and a number past the list changes nothing.
        t.set(3, Value::F32(0.9));
        t.set(9, Value::F32(0.9));
        let obj = hlx::block(&json, &block).unwrap();
        assert_eq!(obj.get("Drive"), Some(&serde_json::json!(0.75)));
        assert_eq!(obj.get("Bright"), Some(&serde_json::json!(false)));
        assert_eq!(obj.get("Mode"), Some(&serde_json::json!(3)));
        assert_eq!(obj.get("Sag"), None);
    }
}
