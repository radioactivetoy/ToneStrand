//! Preset files kept on the computer.
//!
//! `.hlx` is the JSON preset file Helix editors export. `.hxpreset` is the
//! pedal's own document saved byte for byte, which can go back to any slot.

mod blocks;
mod documents;
mod lanes;
mod routing;
mod splits;

#[cfg(test)]
mod lane_tests;
#[cfg(test)]
mod narrowing_tests;
#[cfg(test)]
mod parallel_tests;
#[cfg(test)]
mod restore_tests;

#[cfg(test)]
pub use blocks::move_block;
pub use blocks::{drop_knob_controllers, move_to, place_model, remove_block, restore_block, NewModel};
pub use documents::{blank, blank_for, close_columns, ensure_paths, sample};
pub use lanes::{
    block_count, extend_lower, fit_lanes, fit_split, lower_slots_of, move_split_or_join, move_to_extend_lower, set_lower_slots,
};
pub use routing::{input_route, io_lane_mut, io_mut, lanes_merge, output_route, split_active};
#[cfg(test)]
pub use splits::clear_split;
pub use splits::{add_split_at, ensure_split, remove_split, set_split_model, set_split_position, split_mut, split_of, JOIN_MODEL, SPLITS};

use serde_json::{json, Map, Value};

/// One knob value for a block: (parameter id, value type, value).
pub type ParamValue = (String, i64, f64);

#[derive(Clone, Debug)]
pub struct HlxBlock {
    pub dsp: String,
    pub key: String,
    pub model: String,
    pub enabled: Option<bool>,
    pub path: i64,
    pub position: i64,
}

pub fn name(doc: &Value) -> String {
    doc.pointer("/data/meta/name").and_then(Value::as_str).unwrap_or("Untitled").to_owned()
}

pub fn set_name(doc: &mut Value, name: &str) {
    if let Some(meta) = doc.pointer_mut("/data/meta").and_then(Value::as_object_mut) {
        meta.insert("name".into(), Value::String(name.to_owned()));
    }
}

pub fn tempo(doc: &Value) -> Option<f64> {
    doc.pointer("/data/tone/global/@tempo").and_then(Value::as_f64)
}

pub fn set_tempo(doc: &mut Value, bpm: f64) {
    if let Some(g) = doc.pointer_mut("/data/tone/global").and_then(Value::as_object_mut) {
        g.insert("@tempo".into(), json!(bpm));
    }
}

/// The DSP sections present (dsp0, dsp1).
pub fn dsps(doc: &Value) -> Vec<String> {
    let mut out: Vec<String> = doc
        .pointer("/data/tone")
        .and_then(Value::as_object)
        .map(|t| t.keys().filter(|k| k.starts_with("dsp")).cloned().collect())
        .unwrap_or_default();
    out.sort();
    out
}

/// Every effect block and cab, in signal order.
pub fn blocks(doc: &Value) -> Vec<HlxBlock> {
    let mut out = Vec::new();
    for dsp in dsps(doc) {
        let Some(section) = doc.pointer(&format!("/data/tone/{dsp}")).and_then(Value::as_object) else {
            continue;
        };
        for (k, v) in section {
            let is_block = k.starts_with("block") || k.starts_with("cab");
            if !is_block || !v.is_object() {
                continue;
            }
            out.push(HlxBlock {
                dsp: dsp.clone(),
                key: k.clone(),
                model: v.get("@model").and_then(Value::as_str).unwrap_or("?").to_owned(),
                enabled: v.get("@enabled").and_then(Value::as_bool),
                path: v.get("@path").and_then(Value::as_i64).unwrap_or(0),
                position: v.get("@position").and_then(Value::as_i64).unwrap_or(if k.starts_with("cab") { 99 } else { 0 }),
            });
        }
    }
    out.sort_by(|a, b| (&a.dsp, a.path, a.position, &a.key).cmp(&(&b.dsp, b.path, b.position, &b.key)));
    out
}

pub fn block<'a>(doc: &'a Value, b: &HlxBlock) -> Option<&'a Map<String, Value>> {
    doc.pointer(&format!("/data/tone/{}/{}", b.dsp, b.key)).and_then(Value::as_object)
}

pub fn block_mut<'a>(doc: &'a mut Value, b: &HlxBlock) -> Option<&'a mut Map<String, Value>> {
    doc.pointer_mut(&format!("/data/tone/{}/{}", b.dsp, b.key)).and_then(Value::as_object_mut)
}

/// A readable model name: `HD2_AmpBritPlexiBrt` becomes `Amp Brit Plexi Brt`.
pub fn pretty_model(model: &str) -> String {
    let core = model.split_once('_').map(|(_, r)| r).unwrap_or(model);
    let mut out = String::new();
    let mut prev_lower = false;
    for c in core.chars() {
        if c.is_uppercase() && prev_lower {
            out.push(' ');
        }
        prev_lower = c.is_lowercase() || c.is_ascii_digit();
        out.push(c);
    }
    out
}

/// The family a model belongs to, for colouring its tile.
pub fn family(model: &str) -> &'static str {
    let m = model.to_ascii_lowercase();
    let core = m.split_once('_').map(|(_, r)| r.to_owned()).unwrap_or(m.clone());
    for (prefix, fam) in [
        ("ampcab", "amp"),
        ("amp", "amp"),
        ("preamp", "amp"),
        ("cab", "cab"),
        ("ir", "cab"),
        ("dist", "drive"),
        ("drive", "drive"),
        ("fuzz", "drive"),
        ("comp", "dynamics"),
        ("gate", "dynamics"),
        ("dl", "delay"),
        ("delay", "delay"),
        ("rev", "reverb"),
        ("verb", "reverb"),
        ("mod", "modulation"),
        ("chorus", "modulation"),
        ("flanger", "modulation"),
        ("phaser", "modulation"),
        ("trem", "modulation"),
        ("wah", "filter"),
        ("filter", "filter"),
        ("eq", "eq"),
        ("pitch", "pitch"),
        ("vol", "volume"),
        ("looper", "volume"),
    ] {
        if core.starts_with(prefix) {
            return fam;
        }
    }
    "other"
}

/// How many block positions a path has.
/// The most positions any lane has (the unit decides how many are shown).
pub const POSITIONS: i64 = 16;

/// A parameter's default as JSON, by its type (0 whole number, 1 decimal, 2 on/off).
fn default_json(vt: i64, d: f64) -> Value {
    match vt {
        2 => Value::Bool(d == 1.0),
        0 => json!(d.round() as i64),
        _ => json!(d),
    }
}

fn dsp_index(dsp: &str) -> String {
    dsp.trim_start_matches("dsp").to_owned()
}

/// Read a .hlx file's text as JSON, tolerating the byte-order mark some editors add.
pub fn parse_text(text: &str) -> Result<Value, String> {
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())
}
