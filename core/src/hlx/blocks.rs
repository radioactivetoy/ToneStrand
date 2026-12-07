//! Adding, replacing, moving, removing and restoring blocks.

use serde_json::{json, Map, Value};

use super::{block_mut, blocks, default_json, set_lower_slots, split_of, HlxBlock, ParamValue, POSITIONS};

// -------------------------------------------------------- editing the chain ---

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

// Used only by the tests (the editor moves blocks and splits through other helpers).

/// Move a block to another position on its path, swapping with whatever is there.
#[cfg(test)]
pub fn move_block(doc: &mut Value, b: &HlxBlock, to: i64) {
    move_to(doc, b, b.path, to);
}
