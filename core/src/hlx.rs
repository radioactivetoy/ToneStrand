//! Preset files kept on the computer.
//!
//! `.hlx` is the JSON preset file Helix editors export. `.hxpreset` is the
//! pedal's own document saved byte for byte, which can go back to any slot.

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

// -------------------------------------------------------- editing the chain ---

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

fn free_key(section: &Map<String, Value>, prefix: &str) -> String {
    (0..1000).map(|i| format!("{prefix}{i}")).find(|k| !section.contains_key(k)).unwrap_or_else(|| format!("{prefix}999"))
}

/// The model going into a block: its id, mono/stereo, knob values, and optionally the
/// amp's matching cab (id and knob values).
pub struct NewModel<'a> {
    pub model: &'a str,
    pub stereo: bool,
    pub params: &'a [ParamValue],
    pub cab: Option<(&'a str, &'a [ParamValue])>,
}

/// Put a model at a path position (adding a block), or into an existing block
/// (`key`), with every knob at its default.
pub fn place_model(doc: &mut Value, dsp: &str, path: i64, position: i64, key: Option<&str>, new: &NewModel) -> Option<String> {
    let NewModel { model, stereo, params, cab } = *new;
    let tone = doc.pointer_mut("/data/tone")?.as_object_mut()?;
    let section = tone.entry(dsp.to_owned()).or_insert_with(|| json!({})).as_object_mut()?;
    let k = key.map(str::to_owned).unwrap_or_else(|| free_key(section, "block"));
    let old = section.get(&k).and_then(Value::as_object).cloned();
    let enabled = old.as_ref().and_then(|o| o.get("@enabled")).cloned().unwrap_or(Value::Bool(true));
    // An old cab that rode with this block goes with it.
    if let Some(old_cab) = old.as_ref().and_then(|o| o.get("@cab")).and_then(Value::as_str) {
        section.remove(old_cab);
    }
    let mut block = Map::new();
    block.insert("@model".into(), json!(model));
    block.insert("@enabled".into(), enabled);
    block.insert("@path".into(), json!(path));
    block.insert("@position".into(), json!(position));
    block.insert("@stereo".into(), json!(stereo));
    block.insert("@type".into(), json!(0));
    block.insert("@no_snapshot_bypass".into(), json!(false));
    block.insert("@bypassvolume".into(), json!(1));
    for (id, vt, d) in params {
        block.insert(id.clone(), default_json(*vt, *d));
    }
    if let Some((cab_model, cab_params)) = cab {
        let ck = free_key(section, "cab");
        let mut c = Map::new();
        c.insert("@model".into(), json!(cab_model));
        c.insert("@enabled".into(), json!(true));
        c.insert("@mic".into(), json!(0));
        for (id, vt, d) in cab_params {
            c.insert(id.clone(), default_json(*vt, *d));
        }
        section.insert(ck.clone(), Value::Object(c));
        block.insert("@cab".into(), json!(ck));
    }
    section.insert(k.clone(), Value::Object(block));
    Some(k)
}

/// Take a block's knobs off their controllers, in the preset and in its snapshots. For a block that gets
/// another effect: the old one's knobs mean nothing there. Its on/off footswitch stays.
pub fn drop_knob_controllers(doc: &mut Value, dsp: &str, key: &str) {
    if let Some(m) = doc.pointer_mut(&format!("/data/tone/controller/{dsp}")).and_then(Value::as_object_mut) {
        m.remove(key);
    }
    for i in 0..8 {
        if let Some(m) = doc.pointer_mut(&format!("/data/tone/snapshot{i}/controllers/{dsp}")).and_then(Value::as_object_mut) {
            m.remove(key);
        }
    }
}

/// Put one block back as it is in `from`, an earlier copy of this preset: the effect with its cab, its
/// controllers, footswitch and what each snapshot keeps for it. Everything else stays as it is now.
pub fn restore_block(doc: &mut Value, from: &Value, dsp: &str, key: &str) -> bool {
    let block_at = format!("/data/tone/{dsp}/{key}");
    let Some(old) = from.pointer(&block_at).cloned() else { return false };
    let cab_of = |v: Option<&Value>| v.and_then(|b| b.get("@cab")).and_then(Value::as_str).map(str::to_owned);
    let now_cab = cab_of(doc.pointer(&block_at));
    let old_cab = cab_of(Some(&old));
    let Some(section) = doc.pointer_mut(&format!("/data/tone/{dsp}")).and_then(Value::as_object_mut) else { return false };
    if let Some(c) = &now_cab {
        section.remove(c);
    }
    section.insert(key.to_owned(), old);
    let mut parts: Vec<Vec<String>> = Vec::new();
    if let Some(c) = old_cab {
        parts.push(vec![dsp.to_owned(), c]);
    }
    for kind in ["controller", "footswitch"] {
        parts.push(vec![kind.to_owned(), dsp.to_owned(), key.to_owned()]);
    }
    for i in 0..8 {
        for kind in ["blocks", "controllers"] {
            parts.push(vec![format!("snapshot{i}"), kind.to_owned(), dsp.to_owned(), key.to_owned()]);
        }
    }
    for part in parts {
        let Some((last, parents)) = part.split_last() else { continue };
        match from.pointer(&format!("/data/tone/{}", part.join("/"))).cloned() {
            Some(v) => {
                let mut at = doc.pointer_mut("/data/tone");
                for name in parents {
                    at = at.and_then(Value::as_object_mut).map(|m| m.entry(name.clone()).or_insert_with(|| json!({})));
                }
                if let Some(m) = at.and_then(Value::as_object_mut) {
                    m.insert(last.clone(), v);
                }
            }
            None => {
                if let Some(m) = doc.pointer_mut(&format!("/data/tone/{}", parents.join("/"))).and_then(Value::as_object_mut) {
                    m.remove(last);
                }
            }
        }
    }
    true
}

/// Forget everything the preset keeps for a block key besides the block itself: its controllers, footswitch and what
/// each snapshot holds for it. The key is handed to the next block added, which must not inherit these.
fn drop_block_settings(doc: &mut Value, dsp: &str, key: &str) {
    for kind in ["controller", "footswitch"] {
        if let Some(m) = doc.pointer_mut(&format!("/data/tone/{kind}/{dsp}")).and_then(Value::as_object_mut) {
            m.remove(key);
        }
    }
    for i in 0..8 {
        for kind in ["blocks", "controllers"] {
            if let Some(m) = doc.pointer_mut(&format!("/data/tone/snapshot{i}/{kind}/{dsp}")).and_then(Value::as_object_mut) {
                m.remove(key);
            }
        }
    }
}

/// Take a block (and the cab riding with it) out of the preset, with its controllers, footswitch and snapshot entries.
pub fn remove_block(doc: &mut Value, b: &HlxBlock) {
    let cab =
        doc.pointer(&format!("/data/tone/{}/{}", b.dsp, b.key)).and_then(|v| v.get("@cab")).and_then(Value::as_str).map(str::to_owned);
    if let Some(section) = doc.pointer_mut(&format!("/data/tone/{}", b.dsp)).and_then(Value::as_object_mut) {
        if let Some(cab) = &cab {
            section.remove(cab);
        }
        section.remove(&b.key);
    }
    if let Some(cab) = &cab {
        drop_block_settings(doc, &b.dsp, cab);
    }
    drop_block_settings(doc, &b.dsp, &b.key);
    if b.path == 1 {
        if let Some((_, sp, _)) = split_of(doc, &b.dsp) {
            let mut lane_b: Vec<HlxBlock> =
                blocks(doc).into_iter().filter(|x| x.dsp == b.dsp && x.path == 1 && x.key.starts_with("block")).collect();
            lane_b.sort_by_key(|x| x.position);
            for (i, lb) in lane_b.iter().enumerate() {
                if let Some(obj) = block_mut(doc, lb) {
                    obj.insert("@position".into(), json!(sp + i as i64));
                }
            }
            set_lower_slots(doc, &b.dsp, (lane_b.len() as i64).max(1));
        }
    }
}

/// Move a block to a lane and position of the same DSP (a drag and drop),
/// swapping with the block already there.
pub fn move_to(doc: &mut Value, b: &HlxBlock, path: i64, to: i64) {
    if !(0..POSITIONS).contains(&to) || (path == b.path && to == b.position) {
        return;
    }
    let other = blocks(doc).into_iter().find(|x| x.dsp == b.dsp && x.path == path && x.position == to && x.key.starts_with("block"));
    let moved_from_lower_to_empty_main = b.path == 1 && path == 0 && other.is_none();
    if let Some(o) = other {
        if let Some(obj) = block_mut(doc, &o) {
            obj.insert("@position".into(), json!(b.position));
            obj.insert("@path".into(), json!(b.path));
        }
    }
    if let Some(obj) = block_mut(doc, b) {
        obj.insert("@position".into(), json!(to));
        obj.insert("@path".into(), json!(path));
    }
    if moved_from_lower_to_empty_main {
        if let Some((_, sp, _)) = split_of(doc, &b.dsp) {
            let mut lane_b: Vec<HlxBlock> =
                blocks(doc).into_iter().filter(|x| x.dsp == b.dsp && x.path == 1 && x.key.starts_with("block")).collect();
            lane_b.sort_by_key(|x| x.position);
            for (i, lb) in lane_b.iter().enumerate() {
                if let Some(obj) = block_mut(doc, lb) {
                    obj.insert("@position".into(), json!(sp + i as i64));
                }
            }
            set_lower_slots(doc, &b.dsp, (lane_b.len() as i64).max(1));
        }
    }
}

// ------------------------------------------------------- splits and merges ---

/// The split types a path can use: (model id, name).
pub const SPLITS: [(&str, &str); 4] = [
    ("HD2_AppDSPFlowSplitY", "Split Y"),
    ("HD2_AppDSPFlowSplitAB", "Split A/B"),
    ("HD2_AppDSPFlowSplitXOver", "Split Crossover"),
    ("HD2_AppDSPFlowSplitDyn", "Split Dynamic"),
];
pub const JOIN_MODEL: &str = "HD2_AppDSPFlowJoin";

fn dsp_index(dsp: &str) -> String {
    dsp.trim_start_matches("dsp").to_owned()
}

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

/// How many slot positions the parallel lane (`@path == 1`) holds on this DSP path.
pub fn lower_slots_of(doc: &Value, dsp: &str) -> i64 {
    let Some((_, sp, jp)) = split_of(doc, dsp) else { return 0 };
    let lane_b: Vec<i64> =
        blocks(doc).into_iter().filter(|b| b.dsp == dsp && b.path == 1 && b.key.starts_with("block")).map(|b| b.position).collect();
    let occupied = lane_b.iter().max().map(|&m| (m - sp + 1).max(1)).unwrap_or(0);
    let stored = doc.pointer(&format!("/data/tone/{dsp}/split/@lower_slots")).and_then(Value::as_i64);
    match stored {
        Some(n) => n.max(occupied).max(1),
        None if occupied > 0 => occupied,
        None => (jp - sp).max(1),
    }
}

pub fn set_lower_slots(doc: &mut Value, dsp: &str, count: i64) {
    if let Some(s) = doc.pointer_mut(&format!("/data/tone/{dsp}/split")).and_then(Value::as_object_mut) {
        s.insert("@lower_slots".into(), json!(count.max(1)));
    }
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

/// Keep every lower-lane block at or after the split, and the lane long enough to cover them, without moving a merge
/// placed earlier on the main lane. A lane B that starts before the split slides right: where its blocks sit changes
/// nothing in the sound, while moving the split would change which main-lane blocks run beside them. Only when they
/// don't fit before `positions` does the split move back instead.
pub fn fit_split(doc: &mut Value, dsp: &str, positions: i64) {
    let lane_b: Vec<HlxBlock> = blocks(doc).into_iter().filter(|b| b.dsp == dsp && b.path == 1 && b.key.starts_with("block")).collect();
    let (Some(min), Some(max)) = (lane_b.iter().map(|b| b.position).min(), lane_b.iter().map(|b| b.position).max()) else { return };
    let Some((_, mut sp, jp)) = split_of(doc, dsp) else { return };
    let mut last = max;
    if min < sp {
        if max + (sp - min) < positions {
            for b in &lane_b {
                if let Some(obj) = block_mut(doc, b) {
                    obj.insert("@position".into(), json!(b.position + sp - min));
                }
            }
            last = max + (sp - min);
        } else {
            sp = min;
            set_split_position(doc, dsp, false, sp);
        }
    }
    let needed = (last - sp + 1).max(1);
    if lower_slots_of(doc, dsp) < needed {
        set_lower_slots(doc, dsp, needed);
    }
    if jp < sp {
        set_split_position(doc, dsp, true, sp);
    }
}

/// How many blocks a DSP path holds, on both lanes.
pub fn block_count(doc: &Value, dsp: &str) -> i64 {
    blocks(doc).iter().filter(|b| b.dsp == dsp && b.key.starts_with("block")).count() as i64
}

/// Keep the merge and the lower lane's length within the path. Columns are not slots: a unit such as the HX Stomp
/// limits how many blocks a path holds, and both lanes still have all their places.
/// A path that isn't really split is left alone (HX files keep an unused split and merge at 0 and 8).
/// Main-lane blocks are never moved here, nor is the split (see `fit_split`).
pub fn fit_lanes(doc: &mut Value, dsp: &str, positions: i64) {
    if !split_active(doc, dsp) {
        return;
    }
    fit_split(doc, dsp, positions);
    let Some((_, sp, jp)) = split_of(doc, dsp) else { return };
    let room = (positions - sp).max(1);
    set_lower_slots(doc, dsp, lower_slots_of(doc, dsp).min(room));
    let clamped_jp = jp.clamp(sp, positions.max(sp));
    if clamped_jp != jp {
        set_split_position(doc, dsp, true, clamped_jp);
    }
}

/// Move the split or merge point along the primary lane.
/// Moving the split shifts parallel-lane blocks with it; moving the merge
/// changes where the parallel lane rejoins the primary lane without altering
/// the parallel lane's length.
pub fn move_split_or_join(doc: &mut Value, dsp: &str, merge: bool, position: i64, positions: i64) {
    let Some((_, sp, jp)) = split_of(doc, dsp) else { return };
    let lower_slots = lower_slots_of(doc, dsp);
    set_lower_slots(doc, dsp, lower_slots);
    if merge {
        let new_jp = position.clamp(sp.min(positions), positions.max(sp));
        set_split_position(doc, dsp, true, new_jp);
    } else {
        let max_sp = (positions - lower_slots).max(0);
        let new_sp = position.clamp(0, max_sp);
        let delta = new_sp - sp;
        if delta != 0 {
            let lower_blocks: Vec<HlxBlock> =
                blocks(doc).into_iter().filter(|b| b.dsp == dsp && b.path == 1 && b.key.starts_with("block")).collect();
            for b in lower_blocks {
                if let Some(obj) = block_mut(doc, &b) {
                    obj.insert("@position".into(), json!((b.position + delta).clamp(new_sp, (new_sp + lower_slots - 1).max(new_sp))));
                }
            }
        }
        set_split_position(doc, dsp, false, new_sp);
        if jp < new_sp {
            set_split_position(doc, dsp, true, new_sp);
        }
    }
    fit_lanes(doc, dsp, positions);
}

/// Move the merge one column later (or the split one earlier) without changing which main-lane blocks are before the
/// split, beside the lower lane, or after the merge: the blocks in the way slide into the nearest free column. False,
/// changing nothing, when there is no free column outside the parallel part.
fn widen_split(doc: &mut Value, dsp: &str, positions: i64) -> bool {
    let Some((_, sp, jp)) = split_of(doc, dsp) else { return false };
    let main: Vec<HlxBlock> = blocks(doc).into_iter().filter(|b| b.dsp == dsp && b.path == 0 && b.key.starts_with("block")).collect();
    let free = |col: i64| !main.iter().any(|b| b.position == col);
    let slide = |doc: &mut Value, path: i64, from: i64, to: i64, by: i64| {
        for b in blocks(doc).into_iter().filter(|b| b.dsp == dsp && b.path == path && b.key.starts_with("block")) {
            if (from..to).contains(&b.position) {
                if let Some(obj) = block_mut(doc, &b) {
                    obj.insert("@position".into(), json!(b.position + by));
                }
            }
        }
    };
    if let Some(gap) = (jp..positions).find(|c| free(*c)) {
        slide(doc, 0, jp, gap, 1);
        set_split_position(doc, dsp, true, jp + 1);
    } else if let Some(gap) = (0..sp).rev().find(|c| free(*c)) {
        slide(doc, 0, gap + 1, sp, -1);
        slide(doc, 1, sp, positions, -1);
        set_split_position(doc, dsp, false, sp - 1);
    } else {
        return false;
    }
    true
}

/// Widen the parallel lane by one slot so it can hold another effect, returning
/// the column index of the newly opened parallel slot. None, changing nothing, when it can't grow.
pub fn extend_lower(doc: &mut Value, dsp: &str, positions: i64) -> Option<usize> {
    let (_, sp, jp) = split_of(doc, dsp)?;
    let cur_lower = lower_slots_of(doc, dsp);
    if sp + cur_lower >= positions {
        return None;
    }
    // The merge follows only when it sat right at the lane's end: further on there is room already, and earlier was
    // the person's choice.
    if jp == sp + cur_lower && !widen_split(doc, dsp, positions) {
        return None;
    }
    set_lower_slots(doc, dsp, cur_lower + 1);
    fit_lanes(doc, dsp, positions);
    let (_, new_sp, _) = split_of(doc, dsp)?;
    Some((new_sp + cur_lower).max(0) as usize)
}

/// Move an existing block onto a newly opened slot at the end of the parallel lane. False, changing nothing, when the
/// lane can't grow.
pub fn move_to_extend_lower(doc: &mut Value, b: &HlxBlock, positions: i64) -> bool {
    let Some((_, sp, jp)) = split_of(doc, &b.dsp) else { return false };
    let cur_lower = lower_slots_of(doc, &b.dsp);
    let mut work = doc.clone();
    // Off the main lane first, so the column it leaves counts as free.
    if let Some(obj) = block_mut(&mut work, b) {
        obj.insert("@path".into(), json!(1));
        obj.insert("@position".into(), json!(-1));
    }
    if sp + cur_lower >= positions || (jp == sp + cur_lower && !widen_split(&mut work, &b.dsp, positions)) {
        return false;
    }
    let Some((_, sp, _)) = split_of(&work, &b.dsp) else { return false };
    if let Some(obj) = block_mut(&mut work, b) {
        obj.insert("@position".into(), json!(sp + cur_lower));
    }
    set_lower_slots(&mut work, &b.dsp, cur_lower + 1);
    fit_lanes(&mut work, &b.dsp, positions);
    *doc = work;
    true
}

/// Split a path on purpose (before any block is on the lower lane): the
/// split goes before the first free position, starting with one parallel slot.
/// Whether a path is really split: a split and merge that HX Edit keeps in the file while the
/// path is a single lane (topology "A", nothing on the lower lane) don't count.
pub fn split_active(doc: &Value, dsp: &str) -> bool {
    if split_of(doc, dsp).is_none() {
        return false;
    }
    if blocks(doc).iter().any(|b| b.dsp == dsp && b.path == 1 && b.key.starts_with("block")) {
        return true;
    }
    doc.pointer(&format!("/data/tone/global/@topology{}", dsp_index(dsp))).and_then(Value::as_str).unwrap_or("A") != "A"
}

/// Whether a split path's two lanes merge again, or each lane ends in its own Output block.
///
/// Routing rules (Line 6's manuals; issue #3): a split that is not merged always ends in two
/// Output blocks, `outputA` for lane A and `outputB` for lane B, each with its own route. So "no
/// merge" and "lane B has its own output" are one case. HX Edit gets there when the merge is dragged
/// past the end (or down onto lane B). Read from the file:
/// - no `join` section: not merged;
/// - `outputB` routed somewhere (`@output` != 0): not merged (every merged file seen keeps it at 0);
/// - `@topologyN` naming a split ("S..."): merged only when it names the join ("SABJ", not "SAB");
/// - otherwise merged.
///
/// Known: merged files carry `"SABJ"` and an `outputB` at 0. Assumed (no such file seen yet): an
/// unmerged one carries `"SAB"` and/or a routed `outputB`.
pub fn lanes_merge(doc: &Value, dsp: &str) -> bool {
    let Some(section) = doc.pointer(&format!("/data/tone/{dsp}")) else { return true };
    // The topology, when the file has one, decides: HX Edit keeps the join section (enabled, at the
    // end) and outputB's old route in files whose lanes don't merge ("SAB", issue #3's preset), and
    // may keep a routed outputB after the lanes merge again ("SABJ").
    if let Some(t) = doc.pointer(&format!("/data/tone/global/@topology{}", dsp_index(dsp))).and_then(Value::as_str) {
        return !t.starts_with('S') || t.contains('J');
    }
    if section.get("join").is_none() {
        return false;
    }
    !output_route(doc, dsp, true).is_some_and(|r| r != 0)
}

/// Where a path's output sends its sound (`outputA`, or `outputB` for lane B's own output).
pub fn output_route(doc: &Value, dsp: &str, lane_b: bool) -> Option<i64> {
    let name = if lane_b { "outputB" } else { "outputA" };
    doc.pointer(&format!("/data/tone/{dsp}/{name}/@output")).and_then(Value::as_i64)
}

/// Where a path's input takes its sound from (`inputA`).
pub fn input_route(doc: &Value, dsp: &str) -> Option<i64> {
    doc.pointer(&format!("/data/tone/{dsp}/inputA/@input")).and_then(Value::as_i64)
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

/// Fit both lanes into the first `positions` columns, for a unit with fewer than the preset used. An empty column is
/// closed up and everything after it slides one back, so the order and what runs beside what stay the same.
/// Returns how many columns were closed.
pub fn close_columns(doc: &mut Value, dsp: &str, positions: i64) -> usize {
    let mut closed = 0;
    for lane in [0, 1] {
        loop {
            let on: Vec<HlxBlock> =
                blocks(doc).into_iter().filter(|b| b.dsp == dsp && b.path == lane && b.key.starts_with("block")).collect();
            let Some(last) = on.iter().map(|b| b.position).max().filter(|p| *p >= positions) else { break };
            // Lane B never crosses the split: its columns start where the split is.
            let floor = if lane == 1 { split_of(doc, dsp).map_or(0, |(_, sp, _)| sp) } else { 0 };
            let Some(gap) = (floor..last).rev().find(|c| !on.iter().any(|b| b.position == *c)) else { break };
            for b in on.iter().filter(|b| b.position > gap) {
                if let Some(obj) = block_mut(doc, b) {
                    obj.insert("@position".into(), json!(b.position - 1));
                }
            }
            if lane == 0 {
                if let Some((_, sp, jp)) = split_of(doc, dsp) {
                    for (merge, at) in [(false, sp), (true, jp)] {
                        if at > gap {
                            set_split_position(doc, dsp, merge, at - 1);
                        }
                    }
                    // A gap before the split pulls the split left: lane B goes with it, so it stays beside the same blocks.
                    let lower: Vec<HlxBlock> = blocks(doc)
                        .into_iter()
                        .filter(|b| b.dsp == dsp && b.path == 1 && b.key.starts_with("block") && gap < sp && b.position > gap)
                        .collect();
                    for b in lower {
                        if let Some(obj) = block_mut(doc, &b) {
                            obj.insert("@position".into(), json!(b.position - 1));
                        }
                    }
                }
            }
            closed += 1;
        }
    }
    closed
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

/// The input or output section of a DSP (`inputA`, `outputA`).
pub fn io_mut<'a>(doc: &'a mut Value, dsp: &str, input: bool) -> Option<&'a mut Map<String, Value>> {
    io_lane_mut(doc, dsp, input, false)
}

/// The input or output section of either lane (`inputA`/`inputB`, `outputA`/`outputB`).
pub fn io_lane_mut<'a>(doc: &'a mut Value, dsp: &str, input: bool, lane_b: bool) -> Option<&'a mut Map<String, Value>> {
    let name = match (input, lane_b) {
        (true, false) => "inputA",
        (true, true) => "inputB",
        (false, false) => "outputA",
        (false, true) => "outputB",
    };
    doc.pointer_mut(&format!("/data/tone/{dsp}/{name}")).and_then(Value::as_object_mut)
}

/// Give a preset as many paths as its unit has: an empty Path 2 (input and
/// output only) is added for Helix units when the file has only one.
/// Returns true when something was added.
pub fn ensure_paths(doc: &mut Value, paths: usize) -> bool {
    // An HX Stomp file keeps an empty `dsp1`: that is still a path without input and output.
    let has_io = doc.pointer("/data/tone/dsp1/inputA").is_some() && doc.pointer("/data/tone/dsp1/outputA").is_some();
    if paths < 2 || has_io {
        return false;
    }
    // A file that keeps a second input and output per path (inputB, outputB) gets them here too, unrouted.
    let lane_b = |name: &str, route: &str, doc: &Value| -> Option<Value> {
        let mut v = doc.pointer(&format!("/data/tone/dsp0/{name}"))?.clone();
        v.as_object_mut()?.insert(route.into(), json!(0));
        Some(v)
    };
    let (in_b, out_b) = (lane_b("inputB", "@input", doc), lane_b("outputB", "@output", doc));
    let Some(tone) = doc.pointer_mut("/data/tone").and_then(Value::as_object_mut) else { return false };
    let mut dsp1 = json!({
        "inputA": { "@input": 0, "@model": "HD2_AppDSPFlow2Input", "noiseGate": false, "threshold": -48.0, "decay": 0.1 },
        "outputA": { "@model": "HD2_AppDSPFlowOutput", "@output": 1, "gain": 0.0, "pan": 0.5 }
    });
    if let Some(o) = dsp1.as_object_mut() {
        if let Some(v) = in_b {
            o.insert("inputB".into(), v);
        }
        if let Some(v) = out_b {
            o.insert("outputB".into(), v);
        }
    }
    // Keep whatever else the file already holds for that path.
    if let Some(Value::Object(old)) = tone.get("dsp1").cloned() {
        if let (Some(new), true) = (dsp1.as_object_mut(), !old.is_empty()) {
            for (k, v) in old {
                new.insert(k, v);
            }
        }
    }
    tone.insert("dsp1".into(), dsp1);
    if let Some(g) = tone.get_mut("global").and_then(Value::as_object_mut) {
        g.entry("@topology1").or_insert(json!("A"));
    }
    true
}

/// A new, empty preset for a unit: input and output on each of its paths,
/// and as many snapshots as the unit has.
pub fn blank_for(name: &str, device: i64) -> Value {
    let fam = crate::snapshots::family_of_device(device);
    let mut doc = blank(name);
    if let Some(d) = doc.pointer_mut("/data").and_then(Value::as_object_mut) {
        d.insert("device".into(), json!(device));
    }
    let tone = doc.pointer_mut("/data/tone").and_then(Value::as_object_mut).expect("blank has a tone");
    if fam.paths > 1 {
        tone.insert(
            "dsp1".into(),
            json!({
                "inputA": { "@input": 0, "@model": "HD2_AppDSPFlow2Input", "noiseGate": false, "threshold": -48.0, "decay": 0.1 },
                "outputA": { "@model": "HD2_AppDSPFlowOutput", "@output": 1, "gain": 0.0, "pan": 0.5 }
            }),
        );
        if let Some(g) = tone.get_mut("global").and_then(Value::as_object_mut) {
            g.insert("@topology1".into(), json!("A"));
        }
    }
    // A new preset starts with one snapshot; "+ Snapshot" adds more.
    for i in 0..fam.snapshot_count.max(3) {
        let valid = i == 0;
        tone.insert(format!("snapshot{i}"), json!({ "@name": format!("SNAPSHOT {}", i + 1), "@valid": valid }));
    }
    doc
}

/// A new, empty preset for the HX Stomp: input and output only.
pub fn blank(name: &str) -> Value {
    json!({
        "data": {
            "device": 2162694,
            "tone": {
                // As HX Edit writes an HX Stomp preset: its own I/O models, a second input and the send output, an empty dsp1.
                "dsp0": {
                    "inputA": { "@input": 1, "@model": "HelixStomp_AppDSPFlowInput", "noiseGate": false, "threshold": -48.0, "decay": 0.5 },
                    "inputB": { "@input": 0, "@model": "HelixStomp_AppDSPFlowInput", "noiseGate": false, "threshold": -48.0, "decay": 0.5 },
                    "outputA": { "@output": 1, "@model": "HelixStomp_AppDSPFlowOutputMain", "gain": 0.0, "pan": 0.5 },
                    "outputB": { "@output": 0, "@model": "HelixStomp_AppDSPFlowOutputSend", "Type": true, "gain": 0.0, "pan": 0.5 }
                },
                "dsp1": {},
                "global": { "@model": "@global_params", "@tempo": 120.0, "@topology0": "A", "@topology1": "A", "@current_snapshot": 0 },
                "snapshot0": { "@name": "SNAPSHOT 1", "@valid": true },
                "snapshot1": { "@name": "SNAPSHOT 2", "@valid": true },
                "snapshot2": { "@name": "SNAPSHOT 3", "@valid": true }
            },
            "meta": { "name": name, "application": "ToneStrand" }
        },
        "meta": { "original": 0, "pbn": 0, "premium": 0 },
        "schema": "L6Preset",
        "version": 6
    })
}

/// A small made-up preset to start from or to show when nothing is open.
pub fn sample() -> Value {
    json!({
        "data": {
            "device": 2162694,
            "tone": {
                "dsp0": {
                    "inputA": { "@input": 1, "@model": "HD2_AppDSPFlow1Input", "noiseGate": false, "threshold": -48.0, "decay": 0.5 },
                    "outputA": { "@model": "HD2_AppDSPFlowOutput", "@output": 1, "gain": 0.0, "pan": 0.5 },
                    "split": { "@model": "HD2_AppDSPFlowSplitY", "@position": 3, "@enabled": true, "@no_snapshot_bypass": false, "BalanceA": 0.0, "BalanceB": 0.0, "bypass": false },
                    "join": { "@model": "HD2_AppDSPFlowJoin", "@position": 4, "@enabled": true, "@no_snapshot_bypass": false, "A Level": 0.0, "A Pan": 0.5, "B Level": 0.0, "B Pan": 0.5, "B Polarity": false, "Level": 0.0 },
                    "block0": { "@model": "HD2_CompressorDeluxeComp", "@enabled": true, "@path": 0, "@position": 0, "@stereo": false, "@type": 0, "@no_snapshot_bypass": false, "@bypassvolume": 1,
                                "Threshold": -22.0, "Ratio": 2, "Attack": 0.038, "Release": 0.2, "Mix": 1.0, "Level": 1.5, "Knee": 6.0 },
                    "block1": { "@model": "HD2_DistScream808", "@enabled": true, "@path": 0, "@position": 1, "@stereo": false, "@type": 0, "@no_snapshot_bypass": false, "@bypassvolume": 1,
                                "Gain": 0.52, "Tone": 0.65, "Level": 0.67 },
                    "block2": { "@model": "HD2_AmpUSDeluxeNrm", "@enabled": true, "@cab": "cab0", "@path": 0, "@position": 2, "@stereo": false, "@type": 1, "@no_snapshot_bypass": false, "@bypassvolume": 1,
                                "Drive": 0.45, "Bass": 0.5, "Mid": 0.6, "Treble": 0.55, "Presence": 0.0, "ChVol": 0.7, "Master": 1.0, "Sag": 0.5, "Hum": 0.5, "Ripple": 0.5, "Bias": 0.6, "BiasX": 0.5 },
                    "cab0": { "@model": "HD2_Cab1x12USDeluxe", "@enabled": true, "@mic": 6, "Distance": 2.0, "LowCut": 80.0, "HighCut": 8000.0, "EarlyReflections": 0.0, "Level": 0.0 },
                    "block3": { "@model": "HD2_ChorusPlastiChorus", "@enabled": true, "@path": 1, "@position": 3, "@stereo": false, "@type": 0, "@no_snapshot_bypass": false, "@bypassvolume": 1,
                                "Rate": 0.35, "Depth": 0.47, "Mode": false, "Tone": 0.75, "Mix": 0.35, "Level": 0.0, "Headroom": 0.0, "Spread": 1.0, "SyncSelect1": 6, "TempoSync1": false },
                    "block4": { "@model": "HD2_DelaySimpleDelay", "@enabled": true, "@path": 0, "@position": 4, "@stereo": false, "@type": 0, "@trails": true, "@no_snapshot_bypass": false, "@bypassvolume": 1,
                                "Time": 0.38, "Feedback": 0.3, "Mix": 0.25, "Level": 0.0, "SyncSelect1": 6, "TempoSync1": false },
                    "block5": { "@model": "HD2_ReverbPlate", "@enabled": true, "@path": 0, "@position": 5, "@stereo": false, "@type": 0, "@trails": false, "@no_snapshot_bypass": false, "@bypassvolume": 1,
                                "Decay": 0.5, "Predelay": 0.015, "LowCut": 90.0, "HighCut": 5600.0, "Mix": 0.3, "Level": 0.0 }
                },
                "global": { "@tempo": 120.0, "@topology0": "SABJ", "@current_snapshot": 0 },
                "snapshot0": { "@name": "CLEAN", "@valid": true },
                "snapshot1": { "@name": "CRUNCH", "@valid": true },
                "snapshot2": { "@name": "LEAD", "@valid": true }
            },
            "meta": { "name": "Sample Tone", "application": "ToneStrand" }
        },
        "meta": { "original": 0, "pbn": 0, "premium": 0 },
        "schema": "L6Preset",
        "version": 6
    })
}

// Used only by the tests (the editor moves blocks and splits through other helpers).

/// Move a block to another position on its path, swapping with whatever is there.
#[cfg(test)]
pub fn move_block(doc: &mut Value, b: &HlxBlock, to: i64) {
    move_to(doc, b, b.path, to);
}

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

/// Read a .hlx file's text as JSON, tolerating the byte-order mark some editors add.
pub fn parse_text(text: &str) -> Result<Value, String> {
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())
}

#[cfg(test)]
mod lane_tests {
    use super::*;

    /// The issue #3 shape: a Helix LT, path 1 into path 2, path 2 split with lane B to its own output.
    fn two_outputs() -> Value {
        let mut doc = sample();
        doc["data"]["device"] = json!(2162692);
        doc["data"]["tone"]["dsp0"]["outputB"] = json!({ "@model": "HD2_AppDSPFlowOutput", "@output": 1, "gain": 0.0, "pan": 0.8 });
        doc["data"]["tone"]["global"]["@topology0"] = json!("SAB");
        doc
    }

    #[test]
    fn a_merged_split_merges() {
        // The sample: "SABJ", a join, no outputB (merged files keep it at 0 when they have one).
        let mut doc = sample();
        assert!(split_active(&doc, "dsp0") && lanes_merge(&doc, "dsp0"));
        doc["data"]["tone"]["dsp0"]["outputB"] = json!({ "@output": 0 });
        assert!(lanes_merge(&doc, "dsp0"));
        // No topology at all: still merged while the join is there.
        doc["data"]["tone"]["global"].as_object_mut().unwrap().remove("@topology0");
        assert!(lanes_merge(&doc, "dsp0"));
    }

    #[test]
    fn a_split_without_a_merge_ends_in_two_outputs() {
        let doc = two_outputs();
        assert!(!lanes_merge(&doc, "dsp0"));
        assert_eq!(output_route(&doc, "dsp0", true), Some(1));
        assert_eq!(output_route(&doc, "dsp0", false), Some(1));
        // Each signal alone is enough: the topology without a join...
        let mut d = sample();
        d["data"]["tone"]["global"]["@topology0"] = json!("SAB");
        assert!(!lanes_merge(&d, "dsp0"));
        // ...as in issue #3's preset, where HX Edit keeps an enabled join at the end and outputB routed.
        let mut d = sample();
        d["data"]["tone"]["global"]["@topology0"] = json!("SAB");
        d["data"]["tone"]["dsp0"]["join"] = json!({ "@model": "HD2_AppDSPFlowJoin", "@enabled": true, "@position": 8 });
        d["data"]["tone"]["dsp0"]["outputB"] = json!({ "@output": 1, "pan": 1.0 });
        assert!(!lanes_merge(&d, "dsp0"));
        // Opening the file (ensure_split, as the editor does) keeps it unmerged.
        let mut opened = d.clone();
        opened["data"]["tone"]["dsp0"]["block9"] =
            json!({ "@model": "HD2_DelaySimpleDelay", "@path": 1, "@position": 7, "@enabled": true });
        ensure_split(&mut opened, "dsp0", &|_| Vec::new());
        assert_eq!(opened["data"]["tone"]["global"]["@topology0"], json!("SAB"));
        assert!(!lanes_merge(&opened, "dsp0"));
        // "SABJ" merges even with an outputB left routed.
        let mut d = sample();
        d["data"]["tone"]["global"]["@topology0"] = json!("SABJ");
        d["data"]["tone"]["dsp0"]["outputB"] = json!({ "@output": 1 });
        assert!(lanes_merge(&d, "dsp0"));
        // Without a topology: a routed outputB...
        let mut d = sample();
        d["data"]["tone"]["global"].as_object_mut().unwrap().remove("@topology0");
        d["data"]["tone"]["dsp0"]["outputB"] = json!({ "@output": 1 });
        assert!(!lanes_merge(&d, "dsp0"));
        // ...or no join section at all (lane B's output then routed to None is still its own OUT).
        let mut d = sample();
        d["data"]["tone"]["global"].as_object_mut().unwrap().remove("@topology0");
        d["data"]["tone"]["dsp0"].as_object_mut().unwrap().remove("join");
        assert!(!lanes_merge(&d, "dsp0"));
    }

    /// A Stomp preset as HX Edit and Helix Native write it: `main` positions on the top lane, `lower` on the
    /// bottom one, the split and merge at `at`.
    fn stomp(main: &[i64], lower: &[i64], at: (i64, i64), topology: &str) -> Value {
        let mut doc = blank("t");
        doc["data"]["tone"]["global"]["@topology0"] = json!(topology);
        let dsp = &mut doc["data"]["tone"]["dsp0"];
        dsp["split"] = json!({ "@model": "HD2_AppDSPFlowSplitY", "@position": at.0 });
        dsp["join"] = json!({ "@model": "HD2_AppDSPFlowJoin", "@position": at.1 });
        let all = main.iter().map(|p| (0, *p)).chain(lower.iter().map(|p| (1, *p)));
        for (i, (path, position)) in all.enumerate() {
            dsp[format!("block{i}")] = json!({ "@model": "HD2_DistScream808", "@path": path, "@position": position });
        }
        doc
    }

    fn places(doc: &Value) -> Vec<(i64, i64)> {
        let mut v: Vec<(i64, i64)> = blocks(doc).iter().filter(|b| b.key.starts_with("block")).map(|b| (b.path, b.position)).collect();
        v.sort_unstable();
        v
    }

    #[test]
    fn opening_a_single_path_stomp_preset_moves_nothing() {
        // The unused split and merge sit at 0 and 8.
        for main in [&[1, 2, 3, 5, 6, 7][..], &[0, 1, 2, 3, 4, 5, 6, 7][..]] {
            let mut doc = stomp(main, &[], (0, 8), "A");
            let before = doc.clone();
            ensure_split(&mut doc, "dsp0", &|_| Vec::new());
            fit_lanes(&mut doc, "dsp0", 8);
            assert_eq!(doc, before);
        }
    }

    #[test]
    fn opening_a_parallel_stomp_preset_keeps_every_block_and_the_merge_where_they_are() {
        for (lower, at) in [(3, (3, 4)), (4, (4, 5))] {
            let main: Vec<i64> = (0..8).filter(|p| *p != lower).collect();
            let mut doc = stomp(&main, &[lower], at, "SABJ");
            let before = places(&doc);
            ensure_split(&mut doc, "dsp0", &|_| Vec::new());
            fit_lanes(&mut doc, "dsp0", 8);
            assert_eq!(places(&doc), before);
            assert_eq!(split_of(&doc, "dsp0").map(|s| (s.1, s.2)), Some(at));
        }
    }
}

#[cfg(test)]
mod parallel_tests {
    use super::*;

    /// An HX Stomp path with lane A on the columns set in `mask`, `lower` blocks on lane B from the split.
    fn layout(mask: u32, lower: i64, sp: i64, jp: i64) -> Value {
        let mut dsp = Map::new();
        for c in (0..8).filter(|c| mask & (1 << c) != 0) {
            dsp.insert(format!("block{c}"), json!({"@model": "HD2_X", "@path": 0, "@position": c}));
        }
        for i in 0..lower {
            dsp.insert(format!("block{}", 8 + i), json!({"@model": "HD2_X", "@path": 1, "@position": sp + i}));
        }
        dsp.insert("split".into(), json!({"@model": SPLITS[0].0, "@position": sp}));
        dsp.insert("join".into(), json!({"@model": JOIN_MODEL, "@position": jp}));
        json!({"data": {"device": 2162694, "tone": {"dsp0": dsp, "global": {"@topology0": "SABJ"}}}})
    }

    /// Every layout that fits the unit's eight blocks.
    fn layouts() -> impl Iterator<Item = (Value, String)> {
        (0u32..256).flat_map(|mask| {
            (0..8i64).flat_map(move |sp| {
                (sp..=8).flat_map(move |jp| {
                    (1..=3i64)
                        .filter(move |n| sp + n <= 8 && i64::from(mask.count_ones()) + n <= 8)
                        .map(move |n| (layout(mask, n, sp, jp), format!("mask {mask:08b} lower {n} split {sp} merge {jp}")))
                })
            })
        })
    }

    fn lane(doc: &Value, path: i64) -> Vec<HlxBlock> {
        let mut v: Vec<HlxBlock> = blocks(doc).into_iter().filter(|b| b.path == path).collect();
        v.sort_by_key(|b| b.position);
        v
    }

    fn keys(doc: &Value, path: i64) -> Vec<String> {
        lane(doc, path).into_iter().map(|b| b.key).collect()
    }

    /// Lane A in order, each block with the side it is on: before the split, beside lane B, after the merge.
    fn sides(doc: &Value) -> Vec<(String, u8)> {
        let (_, sp, jp) = split_of(doc, "dsp0").unwrap();
        lane(doc, 0).into_iter().map(|b| (b.key, if b.position < sp { 0 } else { u8::from(b.position >= jp) + 1 })).collect()
    }

    fn sound(doc: &Value, what: &str) {
        let mut seen = std::collections::HashSet::new();
        for b in blocks(doc) {
            assert!((0..8).contains(&b.position), "{what}: {} at column {}", b.key, b.position);
            assert!(seen.insert((b.path, b.position)), "{what}: two blocks on lane {} column {}", b.path, b.position);
        }
    }

    #[test]
    fn opening_never_moves_a_block_the_split_or_the_merge() {
        for (mut doc, what) in layouts() {
            let before: Vec<(i64, i64, String)> = blocks(&doc).into_iter().map(|b| (b.path, b.position, b.key)).collect();
            let at = split_of(&doc, "dsp0");
            ensure_split(&mut doc, "dsp0", &|_| Vec::new());
            fit_lanes(&mut doc, "dsp0", 8);
            let after: Vec<(i64, i64, String)> = blocks(&doc).into_iter().map(|b| (b.path, b.position, b.key)).collect();
            assert_eq!((before, at), (after, split_of(&doc, "dsp0")), "{what}");
        }
    }

    #[test]
    fn widening_the_lower_lane_never_changes_what_runs_beside_it() {
        let mut grew = 0;
        for (doc, what) in layouts() {
            let mut wider = doc.clone();
            match extend_lower(&mut wider, "dsp0", 8) {
                Some(col) => {
                    grew += 1;
                    sound(&wider, &what);
                    assert_eq!(sides(&wider), sides(&doc), "{what}");
                    assert_eq!(keys(&wider, 1), keys(&doc, 1), "{what}");
                    assert!(lane(&wider, 1).iter().all(|b| b.position < col as i64), "{what}: the new place is taken");
                }
                None => assert_eq!(wider, doc, "{what}: refused, so nothing changes"),
            }
        }
        assert!(grew > 1000);
    }

    #[test]
    fn dropping_a_block_on_the_end_of_the_lower_lane_moves_only_that_block() {
        for (doc, what) in layouts() {
            for b in lane(&doc, 0) {
                let mut moved = doc.clone();
                if !move_to_extend_lower(&mut moved, &b, 8) {
                    assert_eq!(moved, doc, "{what}");
                    continue;
                }
                sound(&moved, &what);
                let others: Vec<(String, u8)> = sides(&doc).into_iter().filter(|(k, _)| *k != b.key).collect();
                assert_eq!(sides(&moved), others, "{what}, moving {}", b.key);
                let mut lower = keys(&doc, 1);
                lower.push(b.key.clone());
                assert_eq!(keys(&moved, 1), lower, "{what}, moving {}", b.key);
            }
        }
    }

    #[test]
    fn removing_the_split_puts_the_lower_lane_in_series_at_the_merge() {
        for (doc, what) in layouts() {
            let mut one = doc.clone();
            assert!(remove_split(&mut one, "dsp0", 8), "{what}");
            sound(&one, &what);
            let (before_merge, after): (Vec<_>, Vec<_>) = sides(&doc).into_iter().partition(|(_, side)| *side < 2);
            let mut order: Vec<String> = before_merge.into_iter().map(|x| x.0).collect();
            order.extend(keys(&doc, 1));
            order.extend(after.into_iter().map(|x| x.0));
            assert_eq!(keys(&one, 0), order, "{what}");
            assert!(split_of(&one, "dsp0").is_none());
        }
    }

    #[test]
    fn closing_columns_keeps_order_and_sides() {
        for (doc, what) in layouts() {
            if lane(&doc, 0).len() > 7 {
                continue;
            }
            let mut short = doc.clone();
            close_columns(&mut short, "dsp0", 7);
            assert!(lane(&short, 0).iter().all(|b| b.position < 7), "{what}");
            assert_eq!(sides(&short), sides(&doc), "{what}");
        }
    }

    #[test]
    fn a_lower_lane_before_the_split_slides_right_and_the_split_stays() {
        let mut doc = layout(0b1110_0111, 1, 4, 6);
        doc["data"]["tone"]["dsp0"]["block8"]["@position"] = json!(1);
        let before = sides(&doc);
        fit_lanes(&mut doc, "dsp0", 8);
        assert_eq!(split_of(&doc, "dsp0").map(|s| (s.1, s.2)), Some((4, 6)));
        assert_eq!(lane(&doc, 1)[0].position, 4);
        assert_eq!(sides(&doc), before);
    }

    #[test]
    fn a_split_can_go_before_the_last_column() {
        let mut doc = layout(0b0111_1111, 0, 0, 8);
        doc["data"]["tone"]["dsp0"].as_object_mut().unwrap().remove("split");
        doc["data"]["tone"]["global"]["@topology0"] = json!("A");
        add_split_at(&mut doc, "dsp0", Some(7), &|_| Vec::new());
        assert_eq!(split_of(&doc, "dsp0").map(|s| (s.1, s.2)), Some((7, 8)));
        assert_eq!(lower_slots_of(&doc, "dsp0"), 1);
    }
}

#[cfg(test)]
mod restore_tests {
    use super::*;

    #[test]
    fn a_removed_block_leaves_nothing_for_the_next_one_to_inherit() {
        let mut doc = json!({"data": {"tone": {
            "dsp0": {"block0": {"@model": "A", "@cab": "cab0", "Drive": 0.7}, "cab0": {"@model": "C"}, "block1": {"@model": "B"}},
            "controller": {"dsp0": {"block0": {"Drive": {"@controller": 9}}, "cab0": {"Level": {"@controller": 10}}, "block1": {"Mix": {"@controller": 9}}}},
            "footswitch": {"dsp0": {"block0": {"@fs_index": 1}, "block1": {"@fs_index": 2}}},
            "snapshot0": {"blocks": {"dsp0": {"block0": false, "block1": true}}, "controllers": {"dsp0": {"block0": {"Drive": {"@value": 0.2}}}}},
        }}});
        let b = blocks(&doc).into_iter().find(|b| b.key == "block0").unwrap();
        remove_block(&mut doc, &b);
        let tone = &doc["data"]["tone"];
        assert!(tone["dsp0"].get("block0").is_none() && tone["dsp0"].get("cab0").is_none());
        assert!(tone["controller"]["dsp0"].get("block0").is_none() && tone["controller"]["dsp0"].get("cab0").is_none());
        assert!(tone["footswitch"]["dsp0"].get("block0").is_none());
        assert!(tone["snapshot0"]["blocks"]["dsp0"].get("block0").is_none());
        assert!(tone["snapshot0"]["controllers"]["dsp0"].get("block0").is_none());
        // The other block keeps its own.
        assert!(tone["controller"]["dsp0"].get("block1").is_some() && tone["footswitch"]["dsp0"].get("block1").is_some());
        assert_eq!(tone["snapshot0"]["blocks"]["dsp0"]["block1"], json!(true));
    }

    #[test]
    fn a_replaced_block_comes_back_with_its_cab_controllers_and_snapshots() {
        let from = json!({"data": {"tone": {
            "dsp0": {"block0": {"@model": "A", "@cab": "cab0", "Drive": 0.7}, "cab0": {"@model": "C"}, "block1": {"@model": "B"}},
            "controller": {"dsp0": {"block0": {"Drive": {"@controller": 9}}}},
            "footswitch": {"dsp0": {"block0": {"@fs_index": 1}}},
            "snapshot0": {"blocks": {"dsp0": {"block0": false}}, "controllers": {"dsp0": {"block0": {"Drive": {"@value": 0.2}}}}},
        }}});
        let mut doc = from.clone();
        let new = NewModel { model: "Z", stereo: false, params: &[], cab: None };
        place_model(&mut doc, "dsp0", 0, 0, Some("block0"), &new);
        drop_knob_controllers(&mut doc, "dsp0", "block0");
        assert!(doc.pointer("/data/tone/controller/dsp0/block0").is_none());
        assert!(doc.pointer("/data/tone/dsp0/cab0").is_none());
        // Something else edited meanwhile stays.
        doc["data"]["tone"]["dsp0"]["block1"]["@model"] = json!("B2");
        assert!(restore_block(&mut doc, &from, "dsp0", "block0"));
        let mut expected = from.clone();
        expected["data"]["tone"]["dsp0"]["block1"]["@model"] = json!("B2");
        assert_eq!(doc, expected);
    }
}

#[cfg(test)]
mod narrowing_tests {
    use super::*;

    fn nm() -> NewModel<'static> {
        NewModel { model: "HD2_DelaySimpleDelay", stereo: false, params: &[], cab: None }
    }

    #[test]
    fn closing_columns_keeps_lane_b_at_or_after_the_split() {
        let mut doc = blank_for("t", 2162689);
        add_split_at(&mut doc, "dsp0", Some(4), &|_| Vec::new());
        set_split_position(&mut doc, "dsp0", true, 8);
        for p in [5, 7] {
            place_model(&mut doc, "dsp0", 0, p, None, &nm());
        }
        for p in [4, 7] {
            place_model(&mut doc, "dsp0", 1, p, None, &nm());
        }
        assert!(close_columns(&mut doc, "dsp0", 5) > 0);
        let (_, sp, _) = split_of(&doc, "dsp0").unwrap();
        let all = blocks(&doc);
        assert_eq!(all.len(), 4);
        for b in &all {
            assert!(b.position < 5, "{b:?} is past the unit's last place");
            if b.path == 1 {
                assert!(b.position >= sp, "lane B block at {} is left of the split at {sp}", b.position);
            }
        }
    }

    #[test]
    fn a_split_beyond_the_unit_does_not_panic() {
        let mut doc = blank_for("t", 2162689);
        add_split_at(&mut doc, "dsp0", Some(6), &|_| Vec::new());
        set_split_position(&mut doc, "dsp0", true, 7);
        // The unit has fewer places than the split's position.
        move_split_or_join(&mut doc, "dsp0", true, 3, 4);
        move_split_or_join(&mut doc, "dsp0", false, 2, 4);
        fit_lanes(&mut doc, "dsp0", 4);
    }
}
