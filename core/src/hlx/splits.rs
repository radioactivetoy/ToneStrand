//! Splits and merges: finding, adding, removing and changing them.

use serde_json::{json, Map, Value};

#[cfg(test)]
use super::dsps;
use super::{block_mut, blocks, default_json, dsp_index, fit_lanes, set_lower_slots, split_active, HlxBlock, ParamValue, POSITIONS};

// ------------------------------------------------------- splits and merges ---

/// The split types a path can use: (model id, name).
pub const SPLITS: [(&str, &str); 4] = [
    ("HD2_AppDSPFlowSplitY", "Split Y"),
    ("HD2_AppDSPFlowSplitAB", "Split A/B"),
    ("HD2_AppDSPFlowSplitXOver", "Split Crossover"),
    ("HD2_AppDSPFlowSplitDyn", "Split Dynamic"),
];
pub const JOIN_MODEL: &str = "HD2_AppDSPFlowJoin";

/// Where a path splits and merges: (split model, split position, merge position).
pub fn split_of(doc: &Value, dsp: &str) -> Option<(String, i64, i64)> {
    let section = doc.pointer(&format!("/data/tone/{dsp}"))?;
    let split = section.get("split")?;
    let join = section.get("join");
    Some((
        split.get("@model").and_then(Value::as_str).unwrap_or(SPLITS[0].0).to_owned(),
        split.get("@position").and_then(Value::as_i64).unwrap_or(0),
        join.and_then(|j| j.get("@position")).and_then(Value::as_i64).unwrap_or(POSITIONS),
    ))
}

/// Make sure a path that uses its lower lane has a split and a merge around it
/// (and the matching topology), with every split/merge knob at its default.
pub fn ensure_split(doc: &mut Value, dsp: &str, defaults: &dyn Fn(&str) -> Vec<ParamValue>) {
    let lane_b: Vec<i64> = blocks(doc).iter().filter(|b| b.dsp == dsp && b.path == 1).map(|b| b.position).collect();
    if lane_b.is_empty() {
        return;
    }
    let first = *lane_b.iter().min().unwrap_or(&0);
    let last = *lane_b.iter().max().unwrap_or(&0);
    make_split(doc, dsp, first, last + 1, defaults);
}

/// Split the path before position `at` (the first free place when None), merging one place later.
pub fn add_split_at(doc: &mut Value, dsp: &str, at: Option<i64>, defaults: &dyn Fn(&str) -> Vec<ParamValue>) {
    // A split and merge left in the file from a single-lane path start over where they're needed.
    if split_of(doc, dsp).is_some() && !split_active(doc, dsp) {
        if let Some(section) = doc.pointer_mut(&format!("/data/tone/{dsp}")).and_then(Value::as_object_mut) {
            section.remove("split");
            section.remove("join");
        }
    }
    let fam = crate::snapshots::family(doc);
    let used: Vec<i64> =
        blocks(doc).iter().filter(|b| b.dsp == dsp && b.path == 0 && b.key.starts_with("block")).map(|b| b.position).collect();
    let at = at.map(|a| a.clamp(0, fam.positions - 1)).unwrap_or_else(|| (0..fam.positions).find(|p| !used.contains(p)).unwrap_or(0));
    make_split(doc, dsp, at, (at + 1).min(POSITIONS), defaults);
    set_lower_slots(doc, dsp, 1);
    fit_lanes(doc, dsp, fam.positions);
}

/// Take a split away again: the lower lane's blocks go in series into the main lane where the lanes merged, keeping
/// both lanes' order. Main-lane blocks only slide as far as they must to make room.
/// Returns false, changing nothing, when the main lane has no room for them (the unit's
/// `positions` is the limit, not the file format's).
pub fn remove_split(doc: &mut Value, dsp: &str, positions: i64) -> bool {
    let positions = positions.min(POSITIONS);
    let on = |doc: &Value, path: i64| -> Vec<HlxBlock> {
        let mut v: Vec<HlxBlock> =
            blocks(doc).into_iter().filter(|b| b.dsp == dsp && b.path == path && b.key.starts_with("block")).collect();
        v.sort_by_key(|b| b.position);
        v
    };
    let (main, lower) = (on(doc, 0), on(doc, 1));
    if (main.len() + lower.len()) as i64 > positions {
        return false;
    }
    if !lower.is_empty() {
        let (sp, jp) = split_of(doc, dsp).map_or((0, positions), |s| (s.1, s.2));
        let before = main.iter().filter(|b| b.position < jp).count();
        let after_parallel = main[..before].last().map_or(0, |b| b.position + 1);
        let mut seq: Vec<(HlxBlock, i64)> = main.iter().map(|b| (b.clone(), b.position)).collect();
        for (i, b) in lower.iter().enumerate() {
            seq.insert(before + i, (b.clone(), after_parallel.max(sp) + i as i64));
        }
        // Left to right nothing stacks, then right to left nothing runs past the end.
        let mut next = 0;
        for (_, col) in &mut seq {
            *col = (*col).max(next);
            next = *col + 1;
        }
        let mut limit = positions - 1;
        for (_, col) in seq.iter_mut().rev() {
            *col = (*col).min(limit);
            limit = *col - 1;
        }
        for (b, col) in seq {
            if let Some(obj) = block_mut(doc, &b) {
                obj.insert("@path".into(), json!(0));
                obj.insert("@position".into(), json!(col));
            }
        }
    }
    if let Some(section) = doc.pointer_mut(&format!("/data/tone/{dsp}")).and_then(Value::as_object_mut) {
        section.remove("split");
        section.remove("join");
    }
    let key = format!("@topology{}", dsp_index(dsp));
    if let Some(g) = doc.pointer_mut("/data/tone/global").and_then(Value::as_object_mut) {
        g.insert(key, json!("A"));
    }
    true
}

fn make_split(doc: &mut Value, dsp: &str, first: i64, merge_at: i64, defaults: &dyn Fn(&str) -> Vec<ParamValue>) {
    let last = merge_at - 1;
    let Some(section) = doc.pointer_mut(&format!("/data/tone/{dsp}")).and_then(Value::as_object_mut) else { return };
    if !section.contains_key("split") {
        let mut s = Map::new();
        s.insert("@model".into(), json!(SPLITS[0].0));
        s.insert("@position".into(), json!(first));
        s.insert("@enabled".into(), json!(true));
        s.insert("@no_snapshot_bypass".into(), json!(false));
        for (id, vt, d) in defaults(SPLITS[0].0) {
            s.insert(id, default_json(vt, d));
        }
        section.insert("split".into(), Value::Object(s));
    }
    if !section.contains_key("join") {
        let mut j = Map::new();
        j.insert("@model".into(), json!(JOIN_MODEL));
        j.insert("@position".into(), json!((last + 1).min(POSITIONS)));
        j.insert("@enabled".into(), json!(true));
        j.insert("@no_snapshot_bypass".into(), json!(false));
        for (id, vt, d) in defaults(JOIN_MODEL) {
            j.insert(id, default_json(vt, d));
        }
        section.insert("join".into(), Value::Object(j));
    }
    // A path that already names a split keeps its topology: "SAB" (lanes not merged, each with its
    // own output) must survive opening and saving the file (issue #3).
    let key = format!("@topology{}", dsp_index(dsp));
    if let Some(g) = doc.pointer_mut("/data/tone/global").and_then(Value::as_object_mut) {
        if !g.get(&key).and_then(Value::as_str).is_some_and(|t| t.starts_with('S')) {
            g.insert(key, json!("SABJ"));
        }
    }
}

/// Change the split type, keeping its position.
pub fn set_split_model(doc: &mut Value, dsp: &str, model: &str, params: &[(String, i64, f64)]) {
    if let Some(s) = doc.pointer_mut(&format!("/data/tone/{dsp}/split")).and_then(Value::as_object_mut) {
        let position = s.get("@position").cloned().unwrap_or(json!(0));
        s.retain(|k, _| k.starts_with('@'));
        s.insert("@model".into(), json!(model));
        s.insert("@position".into(), position);
        for (id, vt, d) in params {
            s.insert(id.clone(), default_json(*vt, *d));
        }
    }
}

/// Move the split or the merge to another position.
pub fn set_split_position(doc: &mut Value, dsp: &str, merge: bool, position: i64) {
    let name = if merge { "join" } else { "split" };
    if let Some(s) = doc.pointer_mut(&format!("/data/tone/{dsp}/{name}")).and_then(Value::as_object_mut) {
        s.insert("@position".into(), json!(position.clamp(0, POSITIONS)));
    }
}

/// The split or merge section, for its knobs.
pub fn split_mut<'a>(doc: &'a mut Value, dsp: &str, merge: bool) -> Option<&'a mut Map<String, Value>> {
    let name = if merge { "join" } else { "split" };
    doc.pointer_mut(&format!("/data/tone/{dsp}/{name}")).and_then(Value::as_object_mut)
}

// Used only by the tests (the editor moves blocks and splits through other helpers).

#[cfg(test)]
pub fn clear_split(doc: &mut Value) {
    for dsp in dsps(doc) {
        if let Some(section) = doc.pointer_mut(&format!("/data/tone/{dsp}")).and_then(Value::as_object_mut) {
            section.remove("split");
            section.remove("join");
        }
        let key = format!("@topology{}", dsp_index(&dsp));
        if let Some(g) = doc.pointer_mut("/data/tone/global").and_then(Value::as_object_mut) {
            g.insert(key, json!("A"));
        }
    }
}
