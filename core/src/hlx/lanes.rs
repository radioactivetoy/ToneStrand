//! The two lanes of a split path: how long the lower one is, fitting and widening them.

use serde_json::{json, Value};

use super::{block_mut, blocks, set_split_position, split_active, split_of, HlxBlock};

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
