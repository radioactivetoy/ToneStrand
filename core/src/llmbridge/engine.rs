//! Checking and applying an LLM's edit.
//!
//! `plan` reads an `Edit` (a list of steps) against a copy of the preset, step by step, and either refuses it with a
//! plain reason (nothing is changed) or returns a `Plan`: the concrete `Change`s, a diff in words, the reasons the
//! person's click is needed, and the inverse changes that undo it. `apply` runs the changes on the real preset and
//! returns the commands the pedal needs when the preset is live. The app always re-plans just before applying.

use serde_json::{json, Value as Json};

use crate::catalog::{format_value, Catalog, Param, DSP_BUDGET};
use crate::device::Cmd;
use crate::devpreset::{block_slot, Ctl, DevicePreset, Kind, SlotView};
use crate::msgpack::Value;
use crate::snapshots::family_of_device;

use super::knowledge::{param_json, resolve_model};
use super::levels::leading_number;
use super::limits::{judge, judge_measured, judge_raise_db, level_like, Measured, Verdict};
use super::protocol::{BlockSpec, Op, Source};

pub struct Ctx<'a> {
    pub cat: &'a Catalog,
    /// The unit number (see `snapshots::UNITS`).
    pub unit: i64,
    /// The preset is the pedal's loaded preset: changes also go to the pedal.
    pub live: bool,
    /// What the pedal last measured for the preset this edit is about (live edits only; `None`: nothing recent).
    /// It only ever adds asks, on top of the caps.
    pub measured: Option<Measured>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Place {
        path: i64,
        position: usize,
        model: i64,
        cab: Option<i64>,
        replacing: bool,
    },
    Clear {
        path: i64,
        position: usize,
    },
    Param {
        path: i64,
        position: usize,
        cab: bool,
        index: usize,
        to: f64,
    },
    Enable {
        path: i64,
        position: usize,
        on: bool,
    },
    Swap {
        path: i64,
        a: usize,
        b: usize,
    },
    Footswitch {
        path: i64,
        position: usize,
        fs: Option<usize>,
    },
    SnapName {
        index: usize,
        name: String,
    },
    Tempo {
        bpm: f64,
    },
    SnapOn {
        snapshot: usize,
        path: i64,
        position: usize,
        on: bool,
    },
    SnapParam {
        snapshot: usize,
        path: i64,
        position: usize,
        cab: bool,
        index: usize,
        to: f64,
    },
    /// A knob on an expression pedal: controller number (the pedal's number from 1), range ends.
    AssignExp {
        path: i64,
        position: usize,
        cab: bool,
        index: usize,
        exp: i64,
        min: f64,
        max: f64,
    },
    UnassignExp {
        path: i64,
        position: usize,
        cab: bool,
        index: usize,
    },
    /// A knob on a MIDI CC: the CC number and the range ends (only made by undoing an `UnassignCc`).
    AssignCc {
        path: i64,
        position: usize,
        cab: bool,
        index: usize,
        cc: i64,
        min: Value,
        max: Value,
    },
    UnassignCc {
        path: i64,
        position: usize,
        cab: bool,
        index: usize,
    },
    /// A block's on/off on a MIDI CC (`None`: off any CC).
    BlockCc {
        path: i64,
        position: usize,
        cc: Option<i64>,
    },
    /// An Input block's source (route number).
    InputSource {
        path: i64,
        position: usize,
        to: i64,
    },
}

#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub summary: String,
    pub changes: Vec<Change>,
    /// The diff in words, one line per change.
    pub lines: Vec<String>,
    /// Why the person's click is needed (empty: nothing in this edit has to be approved).
    pub approvals: Vec<String>,
    /// Things worth saying that are not errors (DSP close to full, assignments lost...).
    pub notes: Vec<String>,
    pub sources: Vec<Source>,
    /// Changes that undo this plan, in the order to apply them.
    pub inverse: Vec<Change>,
    /// How many dB this plan raises the level knobs by (live edits; knobs that read in dB only).
    pub raised_db: f64,
}

pub(super) fn wire(path: i64, position: usize) -> i64 {
    20 * path + position as i64
}

fn to_value(old: &Value, num: f64) -> Value {
    match old {
        Value::Bool(_) => Value::Bool(num != 0.0),
        Value::Int(..) => Value::int(num.round() as i64),
        Value::F64(_) => Value::F64(num),
        _ => Value::F32(num as f32),
    }
}

fn slot_of(preset: &DevicePreset, path: i64, position: usize) -> Option<SlotView> {
    preset.slots().into_iter().find(|s| s.path == path && s.position == position)
}

pub(super) fn values_of(preset: &DevicePreset, s: &SlotView, cab: bool) -> Vec<Value> {
    if cab {
        preset.paired_values(s.path, s.position)
    } else {
        s.values.clone()
    }
}

fn param_meta(cat: &Catalog, model: i64, index: usize) -> Option<Param> {
    let id = cat.wire_params(model).get(index)?.clone();
    cat.info(model)?.params.iter().find(|p| p.id == id).cloned()
}

/// The knob of `model` called `key` (its name or id, any case): its index in the pedal's order and its description.
pub(super) fn find_param(cat: &Catalog, model: i64, key: &str) -> Result<(usize, Param), String> {
    let want = key.trim().to_lowercase();
    let ids = cat.wire_params(model);
    let infos = cat.info(model).map(|i| i.params.clone()).unwrap_or_default();
    for (i, id) in ids.iter().enumerate() {
        if let Some(p) = infos.iter().find(|p| &p.id == id) {
            if p.name.to_lowercase() == want || p.id.to_lowercase() == want {
                return Ok((i, p.clone()));
            }
        }
    }
    let names: Vec<String> = ids.iter().filter_map(|id| infos.iter().find(|p| &p.id == id).map(|p| p.name.clone())).collect();
    Err(format!("{} has no knob '{key}'; its knobs are: {}", cat.model_name(model), names.join(", ")))
}

pub(super) fn shown(p: &Param, v: f64) -> String {
    format_value(Some(p), v)
}

// ---------------------------------------------------------------------------------------------------------------------
// Applying one change.

impl Change {
    /// The same change for the slot at `position` (the path is kept).
    fn at(self, position: usize) -> Change {
        match self {
            Change::Param { path, cab, index, to, .. } => Change::Param { path, position, cab, index, to },
            Change::Enable { path, on, .. } => Change::Enable { path, position, on },
            Change::Footswitch { path, fs, .. } => Change::Footswitch { path, position, fs },
            other => other,
        }
    }
}

/// Run one change on the preset. Returns the changes that undo it (read before it is applied) and, for a live preset,
/// pushes the pedal's commands.
pub fn apply_change(preset: &mut DevicePreset, ctx: &Ctx, change: &Change, cmds: &mut Vec<Cmd>) -> Result<Vec<Change>, String> {
    let cat = ctx.cat;
    match change {
        Change::Place { path, position, model, cab, replacing } => {
            let old = slot_of(preset, *path, *position).ok_or("that slot does not exist")?;
            let w = wire(*path, *position);
            let mut inverse = Vec::new();
            match (old.kind, old.model) {
                (Kind::Block, Some(m)) => {
                    inverse.push(Change::Place { path: *path, position: *position, model: m, cab: old.paired, replacing: true });
                    inverse.extend(restore_values(preset, &old));
                }
                _ => inverse.push(Change::Clear { path: *path, position: *position }),
            }
            if ctx.live {
                let old_looper = old.model.is_some_and(|m| cat.kind_code(m) == 22);
                let new_looper = cat.kind_code(*model) == 22;
                let same_pairing = old.paired.is_some() == cab.is_some();
                cmds.push(if *replacing && same_pairing && !old_looper && !new_looper {
                    Cmd::SetModel { block: w, model: *model, paired: *cab }
                } else if *replacing {
                    Cmd::ReplaceBlock { block: w, slot: block_slot(cat, *model, *cab, true, false) }
                } else {
                    Cmd::AddBlock { block: w, body: block_slot(cat, *model, *cab, true, false) }
                });
            }
            if *replacing && old.model.is_some_and(|m| m != *model) {
                preset.drop_knob_controllers(w);
            }
            preset.place_model(cat, *path, *position, *model, *cab);
            Ok(inverse)
        }
        Change::Clear { path, position } => {
            let old = slot_of(preset, *path, *position).ok_or("that slot does not exist")?;
            let mut inverse = Vec::new();
            if let (Kind::Block, Some(m)) = (old.kind, old.model) {
                inverse.push(Change::Place { path: *path, position: *position, model: m, cab: old.paired, replacing: false });
                inverse.extend(restore_values(preset, &old));
            }
            if ctx.live {
                cmds.push(Cmd::ClearBlock { block: wire(*path, *position) });
            }
            preset.clear_slot(*path, *position);
            Ok(inverse)
        }
        Change::Param { path, position, cab, index, to } => {
            let s = slot_of(preset, *path, *position).ok_or("that slot does not exist")?;
            let vals = values_of(preset, &s, *cab);
            let old = vals.get(*index).ok_or("that knob does not exist")?.clone();
            let new = to_value(&old, *to);
            if *cab {
                preset.set_paired_value(*path, *position, *index, new.clone());
            } else {
                preset.set_value(*path, *position, *index, new.clone());
            }
            if ctx.live {
                cmds.push(Cmd::SetParam { block: wire(*path, *position), path: i64::from(*cab), index: *index as i64, value: new });
            }
            Ok(old
                .as_f64()
                .map(|v| Change::Param { path: *path, position: *position, cab: *cab, index: *index, to: v })
                .into_iter()
                .collect())
        }
        Change::AssignExp { path, position, cab, index, exp, min, max } => {
            let s = slot_of(preset, *path, *position).ok_or("that slot does not exist")?;
            let w = wire(*path, *position);
            let fam = family_of_device(preset.guess_device());
            if *exp < 1 || *exp > fam.exp_count {
                return Err(format!("this unit has {} expression pedal inputs (1 to {})", fam.exp_count, fam.exp_count));
            }
            let mut list = preset.controllers();
            if list.iter().any(|c| c.kind == 0 && c.wire == w && c.index == *index && c.cab == *cab) {
                return Err("that knob is already controlled (an expression pedal, snapshots, a footswitch or MIDI): remove that first, or leave it".into());
            }
            let (used, most) = preset.assignment_room();
            if used >= most {
                return Err(format!("the preset already holds {used} of {most} controller assignments"));
            }
            let old = values_of(preset, &s, *cab).get(*index).cloned().ok_or("that knob does not exist")?;
            let mut c = Ctl::knob(*exp, w, *index);
            c.cab = *cab;
            (c.min, c.max, c.cc, c.snaps) = (to_value(&old, *min), to_value(&old, *max), 4, vec![None; preset.snapshot_names().len()]);
            // The pedal's order: by controller, then slot, then knob (an expression pedal sorts before snapshot control).
            let at = list.iter().position(|x| (x.controller, x.wire, x.index) > (c.controller, c.wire, c.index)).unwrap_or(list.len());
            list.insert(at, c);
            preset.set_controllers(&list);
            if ctx.live {
                cmds.push(Cmd::AssignExpression {
                    block: w,
                    cab: *cab,
                    index: *index as i64,
                    controller: *exp,
                    min: to_value(&old, *min),
                    max: to_value(&old, *max),
                });
            }
            Ok(vec![Change::UnassignExp { path: *path, position: *position, cab: *cab, index: *index }])
        }
        Change::UnassignExp { path, position, cab, index } => {
            let w = wire(*path, *position);
            let fam = family_of_device(preset.guess_device());
            let mut list = preset.controllers();
            let Some(at) = list.iter().position(|c| c.kind == 0 && c.wire == w && c.index == *index && c.cab == *cab) else {
                return Err("that knob has no controller".into());
            };
            let old = list[at].clone();
            if old.controller < 1 || old.controller > fam.exp_count {
                return Err(
                    "that knob is on snapshots, a footswitch or MIDI, not an expression pedal: the assistant leaves those alone".into()
                );
            }
            list.remove(at);
            preset.set_controllers(&list);
            if ctx.live {
                cmds.push(Cmd::UnassignController { block: w, cab: *cab, index: *index as i64 });
            }
            Ok(vec![Change::AssignExp {
                path: *path,
                position: *position,
                cab: *cab,
                index: *index,
                exp: old.controller,
                min: old.min.as_f64().unwrap_or(0.0),
                max: old.max.as_f64().unwrap_or(1.0),
            }])
        }
        Change::UnassignCc { path, position, cab, index } => {
            let w = wire(*path, *position);
            let fam = family_of_device(preset.guess_device());
            let mut list = preset.controllers();
            let Some(at) = list.iter().position(|c| c.kind == 0 && c.wire == w && c.index == *index && c.cab == *cab) else {
                return Err("that knob has no controller".into());
            };
            let old = list[at].clone();
            if old.controller != fam.midi_ctrl {
                return Err("that knob is not on a MIDI CC: the assistant leaves other assignments alone".into());
            }
            list.remove(at);
            preset.set_controllers(&list);
            if ctx.live {
                cmds.push(Cmd::UnassignController { block: w, cab: *cab, index: *index as i64 });
            }
            Ok(vec![Change::AssignCc {
                path: *path,
                position: *position,
                cab: *cab,
                index: *index,
                cc: old.cc,
                min: old.min,
                max: old.max,
            }])
        }
        Change::AssignCc { path, position, cab, index, cc, min, max } => {
            let w = wire(*path, *position);
            let fam = family_of_device(preset.guess_device());
            let mut list = preset.controllers();
            let there = list.iter().position(|c| c.kind == 0 && c.wire == w && c.index == *index && c.cab == *cab);
            if let Some(at) = there {
                // Already on a MIDI CC: its number and ends are changed in place. Any other controller is never replaced.
                let old = list[at].clone();
                if old.controller != fam.midi_ctrl {
                    return Err(
                        "that knob is already on an expression pedal, a footswitch or snapshots: remove that first, or leave it".into()
                    );
                }
                list[at].cc = *cc;
                list[at].min = min.clone();
                list[at].max = max.clone();
                preset.set_controllers(&list);
                if ctx.live {
                    cmds.push(Cmd::AssignKnobCc {
                        block: w,
                        cab: *cab,
                        index: *index as i64,
                        controller: fam.midi_ctrl,
                        cc: *cc,
                        min: min.clone(),
                        max: max.clone(),
                    });
                }
                return Ok(vec![Change::AssignCc {
                    path: *path,
                    position: *position,
                    cab: *cab,
                    index: *index,
                    cc: old.cc,
                    min: old.min,
                    max: old.max,
                }]);
            }
            let (used, most) = preset.assignment_room();
            if used >= most {
                return Err(format!("the preset already holds {used} of {most} controller assignments"));
            }
            let mut c = Ctl::knob(fam.midi_ctrl, w, *index);
            c.cab = *cab;
            (c.min, c.max, c.cc, c.snaps) = (min.clone(), max.clone(), *cc, vec![None; preset.snapshot_names().len()]);
            let at = list.iter().position(|x| (x.controller, x.wire, x.index) > (c.controller, c.wire, c.index)).unwrap_or(list.len());
            list.insert(at, c);
            preset.set_controllers(&list);
            if ctx.live {
                cmds.push(Cmd::AssignKnobCc {
                    block: w,
                    cab: *cab,
                    index: *index as i64,
                    controller: fam.midi_ctrl,
                    cc: *cc,
                    min: min.clone(),
                    max: max.clone(),
                });
            }
            Ok(vec![Change::UnassignCc { path: *path, position: *position, cab: *cab, index: *index }])
        }
        Change::InputSource { path, position, to } => {
            let old = preset.io_route(*path, *position).ok_or("that Input block has no source setting")?;
            preset.set_io_route(*path, *position, *to);
            if ctx.live {
                cmds.push(Cmd::SetRoute { block: wire(*path, *position), input: true, value: *to });
            }
            Ok(vec![Change::InputSource { path: *path, position: *position, to: old }])
        }
        Change::Enable { path, position, on } => {
            let s = slot_of(preset, *path, *position).ok_or("that slot does not exist")?;
            preset.set_enabled(*path, *position, *on);
            if ctx.live {
                cmds.push(Cmd::SetEnabled { block: wire(*path, *position), enabled: *on });
            }
            Ok(vec![Change::Enable { path: *path, position: *position, on: s.enabled.unwrap_or(true) }])
        }
        Change::Swap { path, a, b } => {
            if ctx.live {
                cmds.extend(swap_commands(preset, *path, *a, *b)?);
            }
            preset.swap_slots(*path, *a, *b);
            Ok(vec![Change::Swap { path: *path, a: *a, b: *b }])
        }
        Change::Footswitch { path, position, fs } => {
            let w = wire(*path, *position);
            let s = slot_of(preset, *path, *position).ok_or("that slot does not exist")?;
            let old = preset.block_footswitch(w);
            let label = s.model.map(|m| cat.model_name(m)).unwrap_or_default();
            preset.set_block_footswitch(w, *fs, &label, s.enabled.unwrap_or(true));
            if ctx.live {
                if let Some(o) = old {
                    cmds.push(Cmd::UnassignFootswitch { block: w, fs: o as i64 });
                }
                if let Some(n) = fs {
                    cmds.push(Cmd::AssignFootswitch { block: w, fs: *n as i64 });
                }
            }
            Ok(vec![Change::Footswitch { path: *path, position: *position, fs: old }])
        }
        Change::BlockCc { path, position, cc } => {
            let w = wire(*path, *position);
            slot_of(preset, *path, *position).ok_or("that slot does not exist")?;
            let old = preset.block_cc(w);
            if !preset.set_block_cc(w, *cc) {
                return Err("this preset has no room for another assignment (or its document has no table of them)".into());
            }
            if ctx.live {
                cmds.push(Cmd::SetBlockCc { block: w, cc: *cc });
            }
            Ok(vec![Change::BlockCc { path: *path, position: *position, cc: old }])
        }
        Change::SnapName { index, name } => {
            let old = preset.snapshot_names().get(*index).cloned().unwrap_or_default();
            preset.set_snapshot_name(*index, name);
            if ctx.live {
                cmds.push(Cmd::RenameSnapshot { index: *index as i64, name: name.clone() });
            }
            Ok(vec![Change::SnapName { index: *index, name: old }])
        }
        Change::Tempo { bpm } => {
            if ctx.live {
                return Err("the tempo can only be changed in a draft".into());
            }
            let old = preset.tempo().unwrap_or(DEFAULT_TEMPO);
            preset.set_tempo(*bpm);
            Ok(vec![Change::Tempo { bpm: old }])
        }
        Change::SnapOn { snapshot, path, position, on } => {
            let w = wire(*path, *position);
            if ctx.live && *snapshot != preset.current_snapshot() {
                return Err("only the snapshot that is switched on can be changed on the pedal".into());
            }
            let was = preset.snapshot_enabled(*snapshot, w.max(0) as usize);
            preset.set_snapshot_enabled(*snapshot, w.max(0) as usize, *on);
            if ctx.live {
                // The pedal keeps the block's on/off per snapshot: the switched-on snapshot takes this one.
                preset.set_enabled(*path, *position, *on);
                cmds.push(Cmd::SetEnabled { block: w, enabled: *on });
            }
            Ok(was.map(|on| Change::SnapOn { snapshot: *snapshot, path: *path, position: *position, on }).into_iter().collect())
        }
        Change::SnapParam { snapshot, path, position, cab, index, to } => {
            let w = wire(*path, *position);
            let s = slot_of(preset, *path, *position).ok_or("that slot does not exist")?;
            if ctx.live {
                // The knob already has its own value per snapshot (checked when planning): the pedal stores a change
                // into the snapshot that is switched on.
                if *snapshot != preset.current_snapshot() {
                    return Err("only the snapshot that is switched on can be changed on the pedal".into());
                }
                if *cab || !preset.snapshot_controlled().iter().any(|(k, _)| *k == (w, *index, false)) {
                    return Err("this knob has the same value in every snapshot".into());
                }
                let old = values_of(preset, &s, false).get(*index).cloned().ok_or("that knob does not exist")?;
                let new = to_value(&old, *to);
                preset.set_value(*path, *position, *index, new.clone());
                cmds.push(Cmd::SetParam { block: w, path: 0, index: *index as i64, value: new });
                return Ok(old
                    .as_f64()
                    .map(|v| Change::SnapParam { snapshot: *snapshot, path: *path, position: *position, cab: false, index: *index, to: v })
                    .into_iter()
                    .collect());
            }
            if *cab {
                return Err("a cab's knob cannot have its own value per snapshot; use the amp or another block's knob".into());
            }
            if preset.snapshot_names().len() < 2 {
                return Err("this preset has only one snapshot".into());
            }
            let keep = preset.current_snapshot();
            if !preset.show_snapshot(*snapshot) {
                return Err(format!("snapshot {} does not exist", snapshot + 1));
            }
            let old = values_of(preset, &s, *cab).get(*index).cloned().ok_or("that knob does not exist")?;
            let v = to_value(&old, *to);
            let (min, max) = (old.clone(), old.clone());
            let already = preset.snapshot_controlled().iter().any(|(k, _)| *k == (w, *index, false));
            if !preset.put_on_snapshots(w, *index, min, max) && !already {
                let (used, max) = preset.assignment_room();
                preset.show_snapshot(keep);
                return Err(format!(
                    "this knob cannot get its own value per snapshot: it is already driven by another controller, or the preset holds {used} of {max} controller assignments (snapshot control, footswitches and expression pedals all count)"
                ));
            }
            if *cab {
                preset.set_paired_value(*path, *position, *index, v);
            } else {
                preset.set_value(*path, *position, *index, v);
            }
            preset.show_snapshot(keep);
            Ok(Vec::new())
        }
    }
}

/// The slots of a path between its Input and Output blocks (all of them when it has neither, as in tests), in order.
fn main_lane(preset: &DevicePreset, path: i64) -> Vec<SlotView> {
    let slots: Vec<SlotView> = preset.slots().into_iter().filter(|s| s.path == path).collect();
    let input = slots.iter().find(|s| s.kind == Kind::Input).map(|s| s.position);
    let output = slots.iter().find(|s| s.kind == Kind::Output).map(|s| s.position);
    slots
        .into_iter()
        .filter(|s| match (input, output) {
            (Some(a), Some(b)) => s.position > a && s.position < b,
            _ => true,
        })
        .collect()
}

const FULL_CHAIN_OFFER: &str = "every slot on the path is full, so the effects cannot slide without an empty place, and nothing was changed. Do not remove an effect. ASK the player whether you may take this effect out and put it back in its new place with the same knobs, on/off and footswitch (it is silent for a moment); if they agree, send the same move again with shift=true and reinsert=true.";

const FULL_CHAIN: &str = "every slot on the path is full, and ToneStrand moves an effect only through an empty place (the pedal can overwrite an effect it moves onto), so nothing was changed. Tell the player plainly that one slot has to be freed first (an effect of their choice removed, or the move done by hand on the pedal). Do not remove an effect yourself to make this work.";

/// The commands that exchange two places on the pedal: the same ones the editor window sends when you drag one effect onto
/// another (`device::swap_commands`), so the assistant can do exactly what you can.
fn swap_commands(preset: &DevicePreset, path: i64, a: usize, b: usize) -> Result<Vec<Cmd>, String> {
    crate::device::swap_commands(preset, path, a, b).map_err(|e| {
        if e == crate::device::NO_SPARE_PLACE {
            FULL_CHAIN.to_owned()
        } else {
            e.to_owned()
        }
    })
}

/// Changes that put a slot's knob values (and on/off) back as they are now.
fn restore_values(preset: &DevicePreset, old: &SlotView) -> Vec<Change> {
    let mut out = Vec::new();
    for (i, v) in old.values.iter().enumerate() {
        if let Some(n) = v.as_f64() {
            out.push(Change::Param { path: old.path, position: old.position, cab: false, index: i, to: n });
        }
    }
    for (i, v) in preset.paired_values(old.path, old.position).iter().enumerate() {
        if let Some(n) = v.as_f64() {
            out.push(Change::Param { path: old.path, position: old.position, cab: true, index: i, to: n });
        }
    }
    if old.enabled == Some(false) {
        out.push(Change::Enable { path: old.path, position: old.position, on: false });
    }
    out
}

/// Run a plan's changes on the real preset (the app re-plans first). Returns the pedal commands (for a live preset) and
/// the changes that undo it.
pub fn apply(plan: &Plan, preset: &mut DevicePreset, ctx: &Ctx) -> Result<(Vec<Cmd>, Vec<Change>), String> {
    let mut cmds = Vec::new();
    let mut inverse: Vec<Vec<Change>> = Vec::new();
    for c in &plan.changes {
        inverse.push(apply_change(preset, ctx, c, &mut cmds)?);
    }
    Ok((cmds, inverse.into_iter().rev().flatten().collect()))
}

/// Run a list of changes (an undo, or putting an edit back) and return the commands.
pub fn run(changes: &[Change], preset: &mut DevicePreset, ctx: &Ctx) -> Result<Vec<Cmd>, String> {
    let mut cmds = Vec::new();
    for c in changes {
        apply_change(preset, ctx, c, &mut cmds)?;
    }
    Ok(cmds)
}

// ---------------------------------------------------------------------------------------------------------------------
// Planning.

struct Builder<'a, 'b> {
    ctx: &'a Ctx<'b>,
    sim: DevicePreset,
    plan: Plan,
    inverse: Vec<Vec<Change>>,
    /// How many dB the level knobs of this edit are raised by together (knobs that read in dB only).
    raised_db: f64,
}

impl Builder<'_, '_> {
    fn push(&mut self, c: Change, line: String) -> Result<(), String> {
        let sim_ctx = Ctx { cat: self.ctx.cat, unit: self.ctx.unit, live: false, measured: None };
        // Per-snapshot changes are refused only on the live preset, which the sim is not.
        if self.ctx.live {
            match &c {
                Change::Tempo { .. } => return Err("the tempo can only be changed in a draft".into()),
                Change::SnapOn { snapshot, .. } | Change::SnapParam { snapshot, .. } if *snapshot != self.sim.current_snapshot() => {
                    return Err(format!(
                        "on the pedal's loaded preset only the snapshot that is switched on can be changed (snapshot {} now): switch with select_snapshot first, or make a draft to change any snapshot",
                        self.sim.current_snapshot() + 1
                    ));
                }
                Change::SnapParam { path, position, cab, index, .. }
                    if *cab || !self.sim.snapshot_controlled().iter().any(|(k, _)| *k == (wire(*path, *position), *index, false)) =>
                {
                    return Err("this knob has the same value in every snapshot (or is a cab's knob): a draft can give it its own value per snapshot".into());
                }
                _ => {}
            }
        }
        let inv = apply_change(&mut self.sim, &sim_ctx, &c, &mut Vec::new())?;
        self.inverse.push(inv);
        self.plan.changes.push(c);
        if !line.is_empty() {
            self.plan.lines.push(line);
        }
        Ok(())
    }

    fn slot(&self, global: usize) -> Result<SlotView, String> {
        self.sim.slot_at(global).ok_or_else(|| format!("there is no slot {global}; use the slot numbers from get_loaded_preset"))
    }

    fn block(&self, global: usize) -> Result<(SlotView, i64), String> {
        let s = self.slot(global)?;
        match (s.kind, s.model) {
            (Kind::Block, Some(m)) => Ok((s, m)),
            _ => Err(format!("slot {global} holds no effect")),
        }
    }

    fn label(&self, model: i64) -> String {
        self.ctx.cat.model_name(model)
    }

    /// A path's Input block: its source by name and its noise gate (the same commands as the editor's Input panel).
    fn input(&mut self, e: &super::protocol::InputEdit) -> Result<(), String> {
        let path = e.path.saturating_sub(1) as i64;
        let s = self
            .sim
            .slots()
            .into_iter()
            .find(|s| s.kind == Kind::Input && s.path == path)
            .ok_or_else(|| format!("path {} has no Input block", e.path))?;
        let fam = family_of_device(self.ctx.unit);
        if let Some(want) = &e.source {
            let names = crate::routes::route_names(fam, true, path > 0);
            let lower = want.trim().to_lowercase();
            let exact: Vec<_> = names.iter().filter(|(_, n)| n.to_lowercase() == lower).collect();
            let near: Vec<_> = names.iter().filter(|(_, n)| n.to_lowercase().contains(&lower)).collect();
            let (to, name) = match (exact.as_slice(), near.as_slice()) {
                ([one], _) | ([], [one]) => (one.0, one.1),
                _ => {
                    let all: Vec<&str> = names.iter().map(|(_, n)| *n).collect();
                    return Err(format!("'{want}' is not one source of this unit's Input block; its sources are: {}", all.join(", ")));
                }
            };
            let old = self.sim.io_route(s.path, s.position);
            let was = old.and_then(|v| crate::routes::route_name(fam, true, v)).map_or_else(|| "another source".to_owned(), str::to_owned);
            if old != Some(to) {
                self.push(
                    Change::InputSource { path: s.path, position: s.position, to },
                    format!("Input (path {}): source {was} -> {name}", e.path),
                )?;
            }
            if !crate::routes::carries_guitar(fam, name) {
                self.plan.notes.push(format!(
                    "With the Input source on {name} the guitar is silent: only what comes in on {name} is heard. Put it back to {} when the measurement is done.",
                    if was == name { "the player's guitar input" } else { was.as_str() }
                ));
            }
        }
        // The gate: knob 0 on/off, 1 threshold (dB), 2 decay (seconds).
        let mut gate = |index: usize, to: f64, what: String| -> Result<(), String> {
            let old = s.values.get(index).ok_or("that Input block has no noise gate settings")?;
            let same = match old {
                Value::Bool(b) => (f64::from(u8::from(*b)) - to).abs() < 1e-9,
                v => v.as_f64().is_some_and(|x| (x - to).abs() < 1e-6),
            };
            if same {
                return Ok(());
            }
            self.push(
                Change::Param { path: s.path, position: s.position, cab: false, index, to },
                format!("Input (path {}): {what}", e.path),
            )
        };
        if let Some(on) = e.noise_gate {
            gate(0, f64::from(u8::from(on)), format!("noise gate {}", if on { "on" } else { "off" }))?;
        }
        if let Some(t) = e.threshold_db {
            let t = t.clamp(-96.0, 0.0);
            gate(1, t, format!("gate threshold {t:.0} dB"))?;
        }
        if let Some(d) = e.decay_ms {
            let d = d.clamp(1.0, 1000.0);
            gate(2, d / 1000.0, format!("gate decay {d:.0} ms"))?;
        }
        Ok(())
    }

    /// One knob change, judged: the approval reason (if any) is recorded.
    fn set_knob(&mut self, s: &SlotView, model: i64, cab: bool, key: &str, to: f64, snapshot: Option<usize>) -> Result<(), String> {
        let (index, meta) = find_param(self.ctx.cat, model, key)?;
        let to = clean_value(&meta, to, key)?;
        let vals = values_of(&self.sim, s, cab);
        let old = vals.get(index).and_then(Value::as_f64).ok_or_else(|| format!("{} knob '{key}' can't be set", self.label(model)))?;
        let mut verdict = judge(&meta, old, to);
        if self.ctx.live {
            // Live edits make sound now: what was measured (and how big a jump is) adds to the caps above.
            if verdict == Verdict::Apply {
                verdict = judge_measured(&meta, old, to, self.ctx.measured.as_ref());
            }
            if to > old && level_like(&meta) {
                if let (Some(a), Some(b)) = (leading_number(&shown(&meta, old)), leading_number(&shown(&meta, to))) {
                    if shown(&meta, to).contains("dB") && b > a {
                        self.raised_db += b - a;
                    }
                }
            }
        }
        if let Verdict::NeedsApproval(why) = verdict {
            self.plan.approvals.push(format!("{}: {why}", self.label(model)));
        }
        let line = format!(
            "{}{}: {} {} -> {}",
            self.label(model),
            snapshot.map(|n| format!(" (snapshot {})", n + 1)).unwrap_or_default(),
            meta.name,
            shown(&meta, old),
            shown(&meta, to)
        );
        let shared_note = if snapshot.is_none() && !cab && self.sim.snapshot_names().len() > 1 {
            let w = wire(s.path, s.position);
            let ctl = self.sim.snapshot_controlled();
            if ctl.iter().any(|(k, _)| *k == (w, index, false)) {
                Some(format!(" (this knob has its own value per snapshot: only snapshot {} changes)", self.sim.current_snapshot() + 1))
            } else {
                Some(
                    " (shared: this changes the knob in EVERY snapshot; to change one snapshot only, use snapshot_set in a draft)"
                        .to_owned(),
                )
            }
        } else {
            None
        };
        let line = format!("{line}{}", shared_note.unwrap_or_default());
        let c = match snapshot {
            Some(n) => Change::SnapParam { snapshot: n, path: s.path, position: s.position, cab, index, to },
            None => Change::Param { path: s.path, position: s.position, cab, index, to },
        };
        self.push(c, line)
    }

    /// A block's effect, cab, knobs and extras, into `slot` (an empty slot for an add, the old effect's for a replace).
    fn put(&mut self, spec: &BlockSpec, target: SlotView, replacing: bool) -> Result<usize, String> {
        let cat = self.ctx.cat;
        // A cab is a block of its own on the HX Stomp, and search_effects lists it with the other effects.
        let model = resolve_model(cat, self.ctx.unit, &spec.model, false)
            .or_else(|e| resolve_model(cat, self.ctx.unit, &spec.model, true).map_err(|_| e))?;
        let cab = match (&spec.cab, spec.with_cab) {
            (Some(c), _) => Some(resolve_model(cat, self.ctx.unit, c, true)?),
            (None, true) => {
                Some(cat.paired_cab(model).ok_or_else(|| format!("{} has no matching cab; name one with 'cab'", self.label(model)))?)
            }
            (None, false) => None,
        };
        let line = if replacing {
            let old = target.model.map(|m| self.label(m)).unwrap_or_default();
            format!(
                "Replace {old} with {}{} (slot {})",
                self.label(model),
                cab.map(|c| format!(" + {}", self.label(c))).unwrap_or_default(),
                target.global
            )
        } else {
            format!(
                "Add {}{} in slot {}",
                self.label(model),
                cab.map(|c| format!(" + {}", self.label(c))).unwrap_or_default(),
                target.global
            )
        };
        if replacing {
            self.plan.notes.push("The old effect's knob assignments (footswitch knobs, expression, snapshots) are lost.".into());
        }
        self.push(Change::Place { path: target.path, position: target.position, model, cab, replacing }, line)?;
        let s = self.slot(target.global)?;
        for (key, v) in &spec.params {
            let (is_cab, name) = match key.strip_prefix("cab.") {
                Some(n) => (true, n),
                None => (false, key.as_str()),
            };
            let m = if is_cab {
                s.paired.ok_or_else(|| format!("{} has no cab, so 'cab.{name}' can't be set", self.label(model)))?
            } else {
                model
            };
            self.set_knob(&s, m, is_cab, name, *v, None)?;
        }
        self.extras(spec, &s, model)?;
        Ok(target.global)
    }

    fn extras(&mut self, spec: &BlockSpec, s: &SlotView, model: i64) -> Result<(), String> {
        if let Some(fs) = spec.footswitch {
            self.footswitch(s.global, Some(fs))?;
        }
        if let Some(list) = &spec.snapshot_on {
            let n = self.sim.snapshot_names().len();
            for (i, on) in list.iter().enumerate().take(n) {
                self.push(
                    Change::SnapOn { snapshot: i, path: s.path, position: s.position, on: *on },
                    format!("{}: {} in snapshot {}", self.label(model), if *on { "on" } else { "off" }, i + 1),
                )?;
            }
        }
        for (snap, key, v) in &spec.snapshot_params {
            let idx = snap
                .checked_sub(1)
                .filter(|i| *i < self.sim.snapshot_names().len())
                .ok_or_else(|| format!("snapshot {snap} does not exist"))?;
            self.set_knob(s, model, false, key, *v, Some(idx))?;
        }
        Ok(())
    }

    fn footswitch(&mut self, global: usize, fs: Option<usize>) -> Result<(), String> {
        let (s, model) = self.block(global)?;
        let count = family_of_device(self.ctx.unit).fs_count.max(0) as usize;
        if let Some(n) = fs {
            if n == 0 || n > count {
                return Err(format!("this unit has footswitches 1 to {count}, not {n}"));
            }
        }
        let line = match fs {
            Some(n) => format!("{}: footswitch {n} turns it on and off", self.label(model)),
            None => format!("{}: no footswitch", self.label(model)),
        };
        self.push(Change::Footswitch { path: s.path, position: s.position, fs }, line)
    }

    fn on_off_cc(&mut self, global: usize, cc: Option<u8>) -> Result<(), String> {
        let (s, model) = self.block(global)?;
        let old = self.sim.block_cc(wire(s.path, s.position));
        let line = match cc {
            Some(n) => {
                if old == Some(i64::from(n)) {
                    return Err(format!("{} is already on and off from MIDI CC {n}", self.label(model)));
                }
                let (used, most) = self.sim.assignment_room();
                if old.is_none() && used >= most {
                    return Err(format!("the preset already holds {used} of {most} controller assignments"));
                }
                format!("{}: MIDI CC {n} turns it on and off", self.label(model))
            }
            None => {
                if old.is_none() {
                    return Err(format!("{} is not on and off from a MIDI CC", self.label(model)));
                }
                format!("{}: no MIDI CC for on and off", self.label(model))
            }
        };
        self.push(Change::BlockCc { path: s.path, position: s.position, cc: cc.map(i64::from) }, line)
    }

    fn op(&mut self, op: &Op) -> Result<(), String> {
        match op {
            Op::OnOffCc { slot, cc } => self.on_off_cc(*slot, *cc)?,
            Op::Add { spec, slot } => {
                let target = match slot {
                    Some(g) => {
                        let s = self.slot(*g)?;
                        match s.kind {
                            Kind::Empty => s,
                            Kind::Block => {
                                self.make_room(&s)?;
                                self.slot(*g)?
                            }
                            _ => return Err(format!("slot {g} cannot hold an effect")),
                        }
                    }
                    None => self.first_free()?,
                };
                self.put(spec, target, false)?;
            }
            Op::Replace { slot, spec } => {
                let (s, _) = self.block(*slot)?;
                self.put(spec, s, true)?;
            }
            Op::Remove { slot } => {
                let (s, m) = self.block(*slot)?;
                self.push(Change::Clear { path: s.path, position: s.position }, format!("Remove {}", self.label(m)))?;
            }
            Op::Set { slot, param, value, cab } => {
                let (s, m) = self.block(*slot)?;
                let target = if *cab { s.paired.ok_or_else(|| format!("slot {slot} has no cab"))? } else { m };
                self.set_knob(&s, target, *cab, param, *value, None)?;
            }
            Op::Bypass { slot, enabled } => {
                let (s, m) = self.block(*slot)?;
                self.push(
                    Change::Enable { path: s.path, position: s.position, on: *enabled },
                    format!("{}: {}", self.label(m), if *enabled { "on" } else { "off" }),
                )?;
            }
            Op::Move { slot, to, shift, reinsert } => {
                let (a, m) = self.block(*slot)?;
                let b = self.slot(*to)?;
                if a.path != b.path || !matches!(b.kind, Kind::Block | Kind::Empty) {
                    return Err("a block can only swap places with another block or an empty slot on the same path".into());
                }
                if *shift && b.kind == Kind::Block && a.position != b.position {
                    return self.shift_block(&a, &b, m, *reinsert);
                }
                // On the pedal two effects trade through a spare empty place. In a draft nothing is sent, so a full path
                // swaps just as the editor window does when you drag one effect onto another in a tab that is not live.
                if self.ctx.live {
                    swap_commands(&self.sim, a.path, a.position, b.position)?;
                }
                let other = if b.kind == Kind::Block { b.model.map(|x| self.label(x)).unwrap_or_default() } else { "an empty slot".into() };
                self.push(Change::Swap { path: a.path, a: a.position, b: b.position }, format!("Swap {} with {other}", self.label(m)))?;
            }
            Op::Footswitch { slot, fs } => self.footswitch(*slot, *fs)?,
            Op::AssignExp { slot, param, cab, exp, min, max } => {
                let (s, m) = self.block(*slot)?;
                let target = if *cab { s.paired.ok_or_else(|| format!("slot {slot} has no cab"))? } else { m };
                let (index, meta) = find_param(self.ctx.cat, target, param)?;
                let (lo, hi) = (clean_value(&meta, min.unwrap_or(meta.min), param)?, clean_value(&meta, max.unwrap_or(meta.max), param)?);
                let now = values_of(&self.sim, &s, *cab)
                    .get(index)
                    .and_then(Value::as_f64)
                    .ok_or_else(|| format!("knob '{param}' can't be controlled"))?;
                // The pedal can sweep the knob to either end: a level-like end past its cap asks, as a raise would.
                for end in [lo, hi] {
                    if let Verdict::NeedsApproval(why) = judge(&meta, now, end) {
                        self.plan.approvals.push(format!("{} on an expression pedal: {why}", self.label(target)));
                        break;
                    }
                }
                let line = format!(
                    "{}: {} on expression pedal {exp}, {} to {}",
                    self.label(target),
                    meta.name,
                    shown(&meta, lo),
                    shown(&meta, hi)
                );
                self.push(
                    Change::AssignExp { path: s.path, position: s.position, cab: *cab, index, exp: i64::from(*exp), min: lo, max: hi },
                    line,
                )?;
            }
            Op::UnassignExp { slot, param, cab } => {
                let (s, m) = self.block(*slot)?;
                let target = if *cab { s.paired.ok_or_else(|| format!("slot {slot} has no cab"))? } else { m };
                let (index, meta) = find_param(self.ctx.cat, target, param)?;
                self.push(
                    Change::UnassignExp { path: s.path, position: s.position, cab: *cab, index },
                    format!("{}: {} off its expression pedal", self.label(target), meta.name),
                )?;
            }
            Op::AssignCc { slot, param, cab, cc, min, max } => {
                let (s, m) = self.block(*slot)?;
                let target = if *cab { s.paired.ok_or_else(|| format!("slot {slot} has no cab"))? } else { m };
                let (index, meta) = find_param(self.ctx.cat, target, param)?;
                let (lo, hi) = (clean_value(&meta, min.unwrap_or(meta.min), param)?, clean_value(&meta, max.unwrap_or(meta.max), param)?);
                let old = values_of(&self.sim, &s, *cab)
                    .get(index)
                    .cloned()
                    .filter(|v| v.as_f64().is_some())
                    .ok_or_else(|| format!("knob '{param}' can't be controlled"))?;
                let now = old.as_f64().unwrap_or(0.0);
                // The CC can sweep the knob to either end: a level-like end past its cap asks, as a raise would.
                for end in [lo, hi] {
                    if let Verdict::NeedsApproval(why) = judge(&meta, now, end) {
                        self.plan.approvals.push(format!("{} on a MIDI CC: {why}", self.label(target)));
                        break;
                    }
                }
                let line = format!("{}: {} on MIDI CC {cc}, {} to {}", self.label(target), meta.name, shown(&meta, lo), shown(&meta, hi));
                self.push(
                    Change::AssignCc {
                        path: s.path,
                        position: s.position,
                        cab: *cab,
                        index,
                        cc: i64::from(*cc),
                        min: to_value(&old, lo),
                        max: to_value(&old, hi),
                    },
                    line,
                )?;
            }
            Op::UnassignCc { slot, param, cab } => {
                let (s, m) = self.block(*slot)?;
                let target = if *cab { s.paired.ok_or_else(|| format!("slot {slot} has no cab"))? } else { m };
                let (index, meta) = find_param(self.ctx.cat, target, param)?;
                self.push(
                    Change::UnassignCc { path: s.path, position: s.position, cab: *cab, index },
                    format!("{}: {} off its MIDI CC", self.label(target), meta.name),
                )?;
            }
            Op::Input(e) => self.input(e)?,
            Op::Tempo { bpm } => {
                let bpm = bpm.clamp(20.0, 250.0);
                self.push(Change::Tempo { bpm }, format!("Tempo {bpm:.0} BPM"))?;
            }
            Op::RenameSnapshot { snapshot, name } => {
                let idx = snapshot
                    .checked_sub(1)
                    .filter(|i| *i < self.sim.snapshot_names().len())
                    .ok_or_else(|| format!("snapshot {snapshot} does not exist"))?;
                let clean: String = name.chars().filter(|c| (' '..='~').contains(c)).take(10).collect();
                if clean.trim().is_empty() {
                    return Err("a snapshot name needs plain letters or digits (up to 10)".into());
                }
                self.push(Change::SnapName { index: idx, name: clean.clone() }, format!("Name snapshot {snapshot} \"{clean}\""))?;
            }
            Op::SnapshotOn { snapshot, slot, enabled } => {
                let (s, m) = self.block(*slot)?;
                let idx = snapshot
                    .checked_sub(1)
                    .filter(|i| *i < self.sim.snapshot_names().len())
                    .ok_or_else(|| format!("snapshot {snapshot} does not exist"))?;
                self.push(
                    Change::SnapOn { snapshot: idx, path: s.path, position: s.position, on: *enabled },
                    format!("{}: {} in snapshot {snapshot}", self.label(m), if *enabled { "on" } else { "off" }),
                )?;
            }
            Op::SnapshotSet { snapshot, slot, param, value, cab } => {
                let (s, m) = self.block(*slot)?;
                let idx = snapshot
                    .checked_sub(1)
                    .filter(|i| *i < self.sim.snapshot_names().len())
                    .ok_or_else(|| format!("snapshot {snapshot} does not exist"))?;
                let target = if *cab { s.paired.ok_or_else(|| format!("slot {slot} has no cab"))? } else { m };
                self.set_knob(&s, target, *cab, param, *value, Some(idx))?;
            }
        }
        Ok(())
    }

    /// The first empty slot of path 0's main lane after the last effect (else the first empty one). The lower lane (the
    /// slots after the split) is only used when a slot there is named.
    /// Opens the place of an effect for a new one by moving the effects from there on one place later, into the next empty
    /// place (or earlier, when nothing is free after it). Nothing is replaced or removed.
    fn make_room(&mut self, at: &SlotView) -> Result<(), String> {
        let lane = main_lane(&self.sim, at.path);
        let i = lane.iter().position(|s| s.position == at.position).ok_or("that slot is not on the main lane")?;
        let run = |range: &mut dyn Iterator<Item = usize>| -> Option<usize> {
            for k in range {
                match lane[k].kind {
                    Kind::Block => {}
                    Kind::Empty => return Some(k),
                    _ => return None,
                }
            }
            None
        };
        let after = run(&mut (i + 1..lane.len()));
        let before = run(&mut (0..i).rev());
        let mut moved = Vec::new();
        if let Some(f) = after {
            for k in (i..f).rev() {
                moved.push(lane[k].model.map(|m| self.label(m)).unwrap_or_default());
                self.push(Change::Swap { path: at.path, a: lane[k].position, b: lane[k + 1].position }, String::new())?;
            }
            moved.reverse();
        } else if let Some(f) = before {
            for k in f + 1..=i {
                moved.push(lane[k].model.map(|m| self.label(m)).unwrap_or_default());
                self.push(Change::Swap { path: at.path, a: lane[k].position, b: lane[k - 1].position }, String::new())?;
            }
        } else {
            return Err(format!(
                "slot {} holds an effect and there is no empty place beside it to make room; remove an effect first, or use 'replace' to swap the effect in that slot for the new one",
                at.global
            ));
        }
        let dir = if after.is_some() { "later" } else { "earlier" };
        self.plan.lines.push(format!("Move {} one place {dir} to make room in slot {} (nothing is removed)", moved.join(", "), at.global));
        Ok(())
    }

    /// Puts the effect `a` at the place of `b` and slides the effects between one place along, one neighbour trade at a time
    /// (each goes through a spare empty place, see `swap_commands`). Nothing is replaced or removed.
    fn shift_block(&mut self, a: &SlotView, b: &SlotView, model: i64, reinsert: bool) -> Result<(), String> {
        let lane = main_lane(&self.sim, a.path);
        let (Some(i), Some(j)) = (lane.iter().position(|s| s.position == a.position), lane.iter().position(|s| s.position == b.position))
        else {
            return Err("both slots must be on the path's main lane".into());
        };
        let (lo, hi) = (i.min(j), i.max(j));
        if lane[lo..=hi].iter().any(|s| !matches!(s.kind, Kind::Block | Kind::Empty)) {
            return Err("a split or merge sits between the two slots; the effects cannot slide past it".into());
        }
        // Only the pedal needs an empty place to slide through; a draft just reorders.
        let full = self.ctx.live && lane.iter().all(|s| s.kind != Kind::Empty);
        if full && !reinsert {
            return Err(FULL_CHAIN_OFFER.into());
        }
        let kept = if full { Some(self.take_out(a)?) } else { None };
        let mut slid = Vec::new();
        let ks: Vec<usize> = if j < i { (j..i).rev().collect() } else { (i..j).collect() };
        for k in ks {
            let neighbour = if j < i { &lane[k] } else { &lane[k + 1] };
            if let Some(m) = neighbour.model.filter(|_| neighbour.kind == Kind::Block) {
                slid.push(self.label(m));
            }
            self.push(Change::Swap { path: a.path, a: lane[k].position, b: lane[k + 1].position }, String::new())?;
        }
        let dir = if j < i { "later" } else { "earlier" };
        if let Some(kept) = kept {
            let (cab, restore) = (a.paired, kept);
            self.push(Change::Place { path: a.path, position: b.position, model, cab, replacing: false }, String::new())?;
            for c in restore {
                self.push(c.at(b.position), String::new())?;
            }
            self.plan.lines.push(format!(
                "Take out {0} and put it back in slot {1} with the same knobs, on/off and footswitch, sliding {2} one place {dir} ({0} is silent for a moment; nothing else is removed)",
                self.label(model),
                b.global,
                slid.join(", ")
            ));
        } else {
            self.plan.lines.push(format!(
                "Move {} to slot {} and slide {} one place {dir} (nothing is removed)",
                self.label(model),
                b.global,
                slid.join(", ")
            ));
        }
        Ok(())
    }

    /// Takes an effect out of the preset for putting back, and returns the changes that restore its knobs, on/off and
    /// footswitch (at the position the first of them names). Refused when it holds settings that belong to its place.
    fn take_out(&mut self, a: &SlotView) -> Result<Vec<Change>, String> {
        let w = wire(a.path, a.position);
        let name = a.model.map(|m| self.label(m)).unwrap_or_default();
        let tied: Vec<Ctl> = self.sim.controllers().into_iter().filter(|c| c.wire == w && c.kind == 0).collect();
        let states: Vec<Option<bool>> =
            (0..self.sim.snapshot_names().len()).map(|s| self.sim.snapshot_enabled(s, w.max(0) as usize)).collect();
        let differs = states.windows(2).any(|p| p[0] != p[1]);
        if !tied.is_empty() || differs {
            return Err(format!(
                "{name} has {} that belong to its place and cannot be put back by ToneStrand, so it would lose them if taken out. Nothing was changed. Tell the player exactly that; they can move it by hand on the pedal, or you can leave the order as it is.",
                if tied.is_empty() { "different on/off states in the snapshots" } else { "knobs controlled by snapshots or an expression pedal" }
            ));
        }
        let mut back = restore_values(&self.sim, a);
        if let Some(fs) = self.sim.block_footswitch(w) {
            back.push(Change::Footswitch { path: a.path, position: a.position, fs: Some(fs) });
        }
        self.push(Change::Clear { path: a.path, position: a.position }, String::new())?;
        Ok(back)
    }

    fn first_free(&self) -> Result<SlotView, String> {
        let slots: Vec<SlotView> = self.sim.slots().into_iter().filter(|s| s.path == 0).collect();
        let input = slots.iter().find(|s| s.kind == Kind::Input).map(|s| s.position);
        let output = slots.iter().find(|s| s.kind == Kind::Output).map(|s| s.position);
        let main: Vec<&SlotView> = slots
            .iter()
            .filter(|s| match (input, output) {
                (Some(a), Some(b)) => s.position > a && s.position < b,
                _ => true,
            })
            .collect();
        let last = main.iter().filter(|s| s.kind == Kind::Block).map(|s| s.position).max();
        main.iter()
            .find(|s| s.kind == Kind::Empty && last.is_none_or(|l| s.position > l))
            .or_else(|| main.iter().find(|s| s.kind == Kind::Empty))
            .map(|s| (*s).clone())
            .ok_or_else(|| "no empty slot is left on the main lane; remove or replace an effect first".to_owned())
    }

    /// Checks on the whole preset after every step: the unit's limits and the document itself.
    fn finish(mut self) -> Result<Plan, String> {
        self.plan.raised_db = self.raised_db;
        if self.ctx.live {
            if let Verdict::NeedsApproval(why) = judge_raise_db(self.raised_db, self.ctx.measured.as_ref()) {
                self.plan.approvals.push(format!("Loudness: {why}"));
            }
        }
        let cat = self.ctx.cat;
        let fam = family_of_device(self.ctx.unit);
        let slots = self.sim.slots();
        let blocks = slots.iter().filter(|s| s.kind == Kind::Block && s.model.is_some()).count() as i64;
        if blocks > fam.max_blocks {
            return Err(format!("this unit holds at most {} effects and the result would have {blocks}", fam.max_blocks));
        }
        for path in 0..fam.paths as i64 {
            let on_path: Vec<&SlotView> = slots.iter().filter(|s| s.path == path && s.kind == Kind::Block).collect();
            let cost: f64 = on_path.iter().flat_map(|s| s.model.into_iter().chain(s.paired)).map(|m| cat.dsp_cost(m)).sum();
            let pct = cost / DSP_BUDGET * 100.0;
            if pct > 100.0 {
                return Err(format!("path {} would use about {pct:.0}% of its DSP; remove or swap for a lighter effect", path + 1));
            }
            if pct >= 95.0 {
                self.plan
                    .notes
                    .push(format!("Path {} would use about {pct:.0}% of its DSP (an estimate); it may not fit on the pedal.", path + 1));
            }
            let polys = on_path.iter().filter(|s| s.model.is_some_and(|m| cat.is_poly(m))).count();
            if polys > 1 {
                return Err(format!("path {} would have {polys} Poly effects; a path runs at most one", path + 1));
            }
        }
        // An edit that places, removes or moves a block on a split path says where the lanes part and rejoin after it,
        // so the LLM can tell which blocks process which lane (a cab only before the merge does not reach the other lane).
        let touches_layout =
            self.plan.changes.iter().any(|c| matches!(c, Change::Place { .. } | Change::Clear { .. } | Change::Swap { .. }));
        if touches_layout {
            for path in 0..fam.paths as i64 {
                if let Some((summary, j)) = routing(&self.sim, cat, path) {
                    if j["split"] == true {
                        self.plan.notes.push(format!("After this change, {summary}"));
                    }
                }
            }
        }
        self.sim.encode_checked().map_err(|e| format!("the result could not be made into a valid preset: {e}"))?;
        self.plan.inverse = self.inverse.into_iter().rev().flatten().collect();
        Ok(self.plan)
    }
}

fn clean_value(p: &Param, v: f64, key: &str) -> Result<f64, String> {
    if !v.is_finite() {
        return Err(format!("the value for '{key}' is not a number"));
    }
    let eps = (p.max - p.min).abs() * 1e-9 + 1e-12;
    if v < p.min - eps || v > p.max + eps {
        return Err(format!(
            "{} must be between {} and {} (shown {} to {}), not {v}",
            p.name,
            p.min,
            p.max,
            shown(p, p.min),
            shown(p, p.max)
        ));
    }
    let v = v.clamp(p.min, p.max);
    Ok(if p.value_type == 0 || p.value_type == 2 { v.round() } else { v })
}

/// Check an edit against the preset and the unit. Nothing is changed; `Err` carries a reason for the LLM.
pub fn plan(summary: &str, ops: &[Op], sources: &[Source], preset: &DevicePreset, ctx: &Ctx) -> Result<Plan, String> {
    let mut b = Builder {
        ctx,
        sim: preset.clone(),
        plan: Plan { summary: summary.to_owned(), sources: sources.to_vec(), ..Plan::default() },
        inverse: Vec::new(),
        raised_db: 0.0,
    };
    for (i, op) in ops.iter().enumerate() {
        b.op(op).map_err(|e| format!("step {} of {}: {e}. Nothing was changed.", i + 1, ops.len()))?;
    }
    b.finish()
}

/// A whole new preset: `template` (the loaded or an open preset, for its unit and structure) with its effects cleared
/// and the given ones placed in order.
/// The tempo a draft starts with when the call gives none.
pub const DEFAULT_TEMPO: f64 = 120.0;

#[allow(clippy::too_many_arguments)]
pub fn draft(
    name: &str,
    summary: &str,
    blocks: &[BlockSpec],
    snapshot_names: &[String],
    tempo_bpm: Option<f64>,
    sources: &[Source],
    template: &DevicePreset,
    ctx: &Ctx,
) -> Result<(DevicePreset, Plan), String> {
    let mut base = template.clone();
    // The template's tempo is the open preset's, not the song's: replace it, so nothing is inherited unseen.
    let tempo = tempo_bpm.unwrap_or(DEFAULT_TEMPO);
    base.set_tempo(tempo);
    for s in base.slots() {
        if s.kind == Kind::Block {
            base.clear_slot(s.path, s.position);
        }
    }
    // The open preset's Command Center commands are its own (MIDI messages, preset and snapshot jumps): a new preset starts with
    // none, so loading it sends nothing it was not asked to.
    let commands_dropped = base.command_count() > 0 && (0..base.command_count()).any(|i| base.command(i).is_some());
    for slot in 0..base.command_count() {
        base.set_command(slot, 0, &[]);
    }
    let mut ops: Vec<Op> = blocks.iter().map(|spec| Op::Add { spec: spec.clone(), slot: None }).collect();
    for (i, n) in snapshot_names.iter().enumerate().take(base.snapshot_names().len()) {
        ops.push(Op::RenameSnapshot { snapshot: i + 1, name: n.clone() });
    }
    let sim_ctx = Ctx { cat: ctx.cat, unit: ctx.unit, live: false, measured: None };
    let plan = plan(summary, &ops, sources, &base, &sim_ctx).map_err(|e| format!("draft '{name}': {e}"))?;
    let mut out = base;
    apply(&plan, &mut out, &sim_ctx)?;
    // A new preset starts on its first snapshot, whichever one the open preset was on when it was copied.
    out.show_snapshot(0);
    let mut plan = plan;
    plan.lines.push(format!("Tempo {tempo:.0} BPM{}", if tempo_bpm.is_some() { "" } else { " (default: set tempo_bpm to the song's)" }));
    // Everything the template still carries that the call did not set, so the assistant can tell the player.
    let kept: Vec<String> = [
        (snapshot_names.len() < out.snapshot_names().len()).then(|| "the names of the snapshots not renamed".to_owned()),
        Some("input impedance / pad settings".to_owned()),
    ]
    .into_iter()
    .flatten()
    .collect();
    plan.notes.push(format!("Copied from the open preset because the call did not set them: {}.", kept.join(", ")));
    if commands_dropped {
        plan.notes.push("The open preset's Command Center commands were not copied: the new preset has none.".to_owned());
    }
    Ok((out, plan))
}

// ---------------------------------------------------------------------------------------------------------------------
// Where the paths split and rejoin.

/// How a path's signal flows, for the LLM: the order of the blocks and, when the path is split, which blocks are before
/// the split, on the upper and lower lane, and after the merge. `None` for a path with no slots.
///
/// A path's slots are stored as: input, the main lane's slots, the split, the lower lane's slots, the merge, output.
/// The split and the merge each "attach" before one main-lane slot: that is where the lanes part and rejoin.
pub fn routing(preset: &DevicePreset, cat: &Catalog, path: i64) -> Option<(String, Json)> {
    let slots: Vec<SlotView> = preset.slots().into_iter().filter(|s| s.path == path).collect();
    if slots.is_empty() {
        return None;
    }
    let name = |s: &SlotView| -> Option<String> {
        let m = s.model.filter(|_| s.kind == Kind::Block)?;
        let mut n = format!("{} (slot {})", cat.model_name(m), s.global);
        if let Some(c) = s.paired {
            n = format!("{} + {} (slot {})", cat.model_name(m), cat.model_name(c), s.global);
        }
        if s.enabled == Some(false) {
            n.push_str(" [off]");
        }
        Some(n)
    };
    let pos_of = |k: Kind| slots.iter().find(|s| s.kind == k).map(|s| s.position);
    let (input, output, split, join) = (pos_of(Kind::Input), pos_of(Kind::Output), pos_of(Kind::Split), pos_of(Kind::Join));
    let parallel = matches!((split, join), (Some(a), Some(b)) if a < b) && preset.split_active(path);
    let lower: Vec<&SlotView> = match (split, join) {
        (Some(a), Some(b)) if parallel => slots.iter().filter(|s| s.position > a && s.position < b).collect(),
        _ => Vec::new(),
    };
    let main: Vec<&SlotView> = slots
        .iter()
        .filter(|s| {
            let inside = match (input, output) {
                (Some(a), Some(b)) => s.position > a && s.position < b,
                _ => true,
            };
            inside && matches!(s.kind, Kind::Block | Kind::Empty) && !lower.iter().any(|l| l.position == s.position)
        })
        .collect();
    let names = |list: &[&SlotView]| -> Vec<String> { list.iter().filter_map(|s| name(s)).collect() };
    if !parallel {
        let chain = names(&main);
        let summary = format!("Path {}: Input → {}Output", path + 1, chain.iter().map(|n| format!("{n} → ")).collect::<String>());
        return Some((summary.clone(), json!({"path": path + 1, "split": false, "blocks_in_order": chain, "summary": summary})));
    }
    let split_at = split.and_then(|p| preset.attach(path, p)).unwrap_or(0);
    let merges = preset.lanes_merge(path);
    let join_at = join.and_then(|p| preset.attach(path, p)).filter(|_| merges).unwrap_or(i64::MAX);
    let at = |s: &&SlotView| s.position as i64;
    let before: Vec<&SlotView> = main.iter().filter(|s| at(s) < split_at).copied().collect();
    let upper: Vec<&SlotView> = main.iter().filter(|s| at(s) >= split_at && at(s) < join_at).copied().collect();
    let after: Vec<&SlotView> = main.iter().filter(|s| at(s) >= join_at).copied().collect();
    let kind = split
        .and_then(|p| slots.iter().find(|s| s.position == p))
        .and_then(|s| s.model)
        .map(|m| cat.model_name(m))
        .unwrap_or_else(|| "Split".into());
    let join_txt = |v: &[String]| if v.is_empty() { "(nothing)".to_owned() } else { v.join(" → ") };
    let (b, u, l, a) = (names(&before), names(&upper), names(&lower), names(&after));
    let summary = if merges {
        format!(
            "Path {}: Input → {}SPLIT [{kind}] → upper lane: {} | lower lane: {} → MERGE → {}Output. Blocks AFTER the merge process both lanes; blocks on a lane process only that lane.",
            path + 1,
            b.iter().map(|n| format!("{n} → ")).collect::<String>(),
            join_txt(&u),
            join_txt(&l),
            a.iter().map(|n| format!("{n} → ")).collect::<String>(),
        )
    } else {
        format!(
            "Path {}: Input → {}SPLIT [{kind}] → upper lane: {} → Output | lower lane: {} → its own separate output (the lanes do NOT merge, so nothing on one lane is processed by blocks on the other).",
            path + 1,
            b.iter().map(|n| format!("{n} → ")).collect::<String>(),
            join_txt(&u),
            join_txt(&l),
        )
    };
    Some((
        summary.clone(),
        json!({"path": path + 1, "split": true, "split_type": kind, "lanes_merge": merges,
            "before_the_split": b, "upper_lane": u, "lower_lane": l, "after_the_merge": a, "summary": summary}),
    ))
}

// ---------------------------------------------------------------------------------------------------------------------
// Reading.

/// What each expression pedal, footswitch and MIDI controller moves, as the pedal holds it: the source, the knob (or "on and
/// off" for a block) and the range with the end values as shown and as stored (so a range that is not what was asked is
/// visible). Snapshot control is not listed here: each knob already says `per_snapshot` or `shared`.
fn controllers_json(preset: &DevicePreset, cat: &Catalog, fam: crate::snapshots::Family, slots: &[SlotView]) -> Vec<Json> {
    use crate::snapshots::Source;
    preset
        .controllers()
        .into_iter()
        .filter(|c| c.controller != fam.snapshots_ctrl)
        .map(|c| {
            let source = match Source::from_code(c.controller, fam) {
                Some(Source::Midi) => format!("MIDI CC {}", c.cc),
                Some(s) => s.label(),
                None => format!("controller {}", c.controller),
            };
            let mut e = json!({ "source": source });
            let Some(o) = e.as_object_mut() else { return e };
            let slot = slots.iter().find(|s| s.wire_block() == c.wire);
            match (c.kind, slot) {
                (0, Some(s)) => {
                    let model = if c.cab { s.paired } else { s.model };
                    let meta = model.and_then(|m| param_meta(cat, m, c.index));
                    let effect = model.map(|m| cat.model_name(m)).unwrap_or_default();
                    o.insert("slot".into(), json!(s.global));
                    o.insert("effect".into(), json!(if c.cab { format!("{effect} (cab)") } else { effect }));
                    o.insert("knob".into(), json!(meta.as_ref().map_or_else(|| format!("Setting {}", c.index + 1), |p| p.name.clone())));
                    for (name, v) in [("from", &c.min), ("to", &c.max)] {
                        if let Some(x) = v.as_f64() {
                            o.insert(name.into(), json!(meta.as_ref().map_or_else(|| format!("{x}"), |p| shown(p, x))));
                            o.insert(format!("{name}_value"), json!(x));
                        }
                    }
                }
                (2, Some(s)) => {
                    o.insert("slot".into(), json!(s.global));
                    o.insert("effect".into(), json!(s.model.map(|m| cat.model_name(m)).unwrap_or_default()));
                    o.insert("moves".into(), json!("the block's on and off"));
                }
                _ => {
                    o.insert("moves".into(), json!("a setting of the preset itself"));
                }
            }
            e
        })
        .collect()
}

/// The preset as the LLM sees it: names, knob values and ranges, never paths or notes.
pub fn preset_json(preset: &DevicePreset, ctx: &Ctx, name: &str, live: bool) -> Json {
    let cat = ctx.cat;
    let fam = family_of_device(ctx.unit);
    let unit_name = crate::snapshots::UNITS.iter().find(|(n, _)| *n == ctx.unit).map_or("unit", |(_, n)| *n);
    let snaps = preset.snapshot_names().len();
    let controlled = preset.snapshot_controlled();
    let (assign_used, room_max) = preset.assignment_room();
    let all_controllers = preset.controllers();
    let knobs = |model: i64, vals: &[Value], wire_no: i64, cab: bool| -> Vec<Json> {
        cat.wire_params(model)
            .iter()
            .enumerate()
            .filter_map(|(i, _)| {
                let p = param_meta(cat, model, i)?;
                let v = vals.get(i)?.as_f64()?;
                let mut e = param_json(&p, i);
                e["value"] = json!(v);
                e["shown"] = json!(shown(&p, v));
                if snaps > 1 {
                    match controlled.iter().find(|(k, _)| *k == (wire_no, i, cab)) {
                        Some((_, per)) => {
                            let list: Vec<Json> = per
                                .iter()
                                .enumerate()
                                .filter_map(|(n, x)| {
                                    let x = x.as_ref()?.as_f64()?;
                                    Some(json!({"snapshot": n + 1, "value": x, "shown": shown(&p, x)}))
                                })
                                .collect();
                            e["per_snapshot"] = json!(list);
                        }
                        None => e["shared"] = json!(true),
                    }
                }
                // A knob on an expression pedal: which pedal and between which values (heel to toe).
                if let Some(c) = all_controllers.iter().find(|c| {
                    c.kind == 0 && c.wire == wire_no && c.index == i && c.cab == cab && (1..=fam.exp_count).contains(&c.controller)
                }) {
                    if let (Some(lo), Some(hi)) = (c.min.as_f64(), c.max.as_f64()) {
                        e["expression_pedal"] =
                            json!({"pedal": c.controller, "heel": lo, "heel_shown": shown(&p, lo), "toe": hi, "toe_shown": shown(&p, hi)});
                    }
                }
                // The ranges repeat in every knob: keep the list light by dropping the three example texts.
                for k in ["shown_at_min", "shown_at_max", "shown_at_default", "id", "index", "kind"] {
                    e.as_object_mut().map(|o| o.remove(k));
                }
                Some(e)
            })
            .collect()
    };
    let mut slots = Vec::new();
    let mut dsp = vec![0.0; fam.paths.max(1)];
    for s in preset.slots() {
        match (s.kind, s.model) {
            (Kind::Block, Some(m)) => {
                let mut e = json!({"slot": s.global, "path": s.path + 1, "effect": cat.model_name(m), "category": cat.category_name(m),
                    "on": s.enabled.unwrap_or(true), "knobs": knobs(m, &s.values, 20 * s.path + s.position as i64, false)});
                if let Some(r) = crate::realnames::real(&cat.model_name(m)) {
                    e["real_gear"] = json!(r);
                }
                if let Some(fs) = preset.block_footswitch(s.wire_block()) {
                    e["footswitch"] = json!(fs);
                }
                // On or off in each snapshot, when the snapshots differ ("on" is the state of the snapshot being shown).
                if snaps > 1 {
                    let states: Vec<Option<bool>> =
                        (0..snaps).map(|n| preset.snapshot_enabled(n, s.wire_block().max(0) as usize)).collect();
                    if states.iter().flatten().collect::<std::collections::HashSet<_>>().len() > 1 {
                        e["on_in_snapshots"] =
                            json!(states.iter().enumerate().map(|(n, on)| json!({"snapshot": n + 1, "on": on})).collect::<Vec<_>>());
                    }
                }
                if let Some(c) = s.paired {
                    e["cab"] = json!({"effect": cat.model_name(c), "knobs": knobs(c, &preset.paired_values(s.path, s.position), 20 * s.path + s.position as i64, true)});
                }
                let cost = cat.dsp_cost(m) + s.paired.map_or(0.0, |c| cat.dsp_cost(c));
                if let Some(d) = dsp.get_mut(s.path.max(0) as usize) {
                    *d += cost;
                }
                slots.push(e);
            }
            (Kind::Empty, _) => slots.push(json!({"slot": s.global, "path": s.path + 1, "empty": true})),
            (k, _) => slots.push(json!({"slot": s.global, "path": s.path + 1, "kind": k.label()})),
        }
    }
    let inputs: Vec<Json> = preset
        .slots()
        .iter()
        .filter(|s| s.kind == Kind::Input)
        .map(|s| {
            let route = preset.io_route(s.path, s.position);
            let name = route.and_then(|v| crate::routes::route_name(fam, true, v));
            let gate = |i: usize| s.values.get(i);
            json!({"path": s.path + 1, "source": name.map_or_else(|| route.map_or("unknown".to_owned(), |v| format!("Other ({v})")), str::to_owned),
                "allowed_sources": crate::routes::route_names(fam, true, s.path > 0).iter().map(|(_, n)| *n).collect::<Vec<_>>(),
                "guitar_audible": name.is_some_and(|n| crate::routes::carries_guitar(fam, n)),
                "noise_gate": {"on": gate(0).map(|v| match v { Value::Bool(b) => *b, o => o.as_f64().is_some_and(|x| x != 0.0) }),
                    "threshold_db": gate(1).and_then(Value::as_f64), "decay_ms": gate(2).and_then(Value::as_f64).map(|d| (d * 10000.0).round() / 10.0)}})
        })
        .collect();
    let paths: Vec<Json> = (0..fam.paths as i64).filter_map(|p| routing(preset, cat, p).map(|(_, j)| j)).collect();
    let snaps: Vec<Json> = preset.snapshot_names().iter().enumerate().map(|(i, n)| json!({"snapshot": i + 1, "name": n})).collect();
    let used = preset.slots().iter().filter(|s| s.kind == Kind::Block && s.model.is_some()).count();
    json!({
        "preset_name": name, "unit": unit_name, "editing_the_pedal_live": live,
        "slots": slots, "signal_flow_per_path": paths, "inputs": inputs, "inputs_note": "Each path's Input block. Change the source or the noise gate with set_input (or an edit_preset 'input' step). You do not need to change it for a test signal: listen_to_pedal how=test_signal switches the Input block itself on the HX Stomp and puts it back.", "snapshots": snaps, "current_snapshot": preset.current_snapshot() + 1, "controller_assignments": {"used": assign_used, "max": room_max, "note": "snapshot control, footswitch and expression assignments all count; a knob needs one to get its own value per snapshot"},
        "controllers": controllers_json(preset, cat, fam, &preset.slots()), "controllers_note": "Each expression pedal, footswitch or MIDI CC and what it moves, with the range it sweeps (from = heel or off, to = toe or on, shown and as stored). Knobs on snapshots are not listed: their own entry says per_snapshot.", "tempo_bpm": preset.tempo(),
        "unit_limits": super::knowledge::unit_json(ctx.unit),
        "effects_used": used, "effects_max": fam.max_blocks, "footswitches": fam.fs_count,
        "dsp_percent_per_path_estimate": dsp.iter().map(|c| (c / DSP_BUDGET * 1000.0).round() / 10.0).collect::<Vec<f64>>(),
        "notes": "signal_flow_per_path shows, for each path, the order of the blocks and where a split parts the lanes and the merge rejoins them: a block only processes the lanes it sits on or after the merge. Slot numbers are used by edit_preset. A knob with per_snapshot has its own value in each snapshot; a knob marked shared has one value for ALL snapshots, so changing it changes every snapshot. Values are in each knob's own range (min to max). Snapshots count from 1.",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::test_support::mini_hx_edit_dir;

    const STOMP: i64 = 2162944; // the unit the mini catalog's Test Delay is limited to

    fn cat() -> Catalog {
        Catalog::load(&mini_hx_edit_dir()).unwrap()
    }

    /// An amp in slot 0 and empty slots after it.
    fn preset(cat: &Catalog, empties: usize) -> DevicePreset {
        let amp = cat.number_of_symbol("TS_TestAmp").unwrap();
        let mut slots = vec![block_slot(cat, amp, None, true, true)];
        slots.extend((0..empties).map(|_| block_slot(cat, amp, None, true, true)));
        let mut p = DevicePreset::path_for_tests(slots);
        for i in 1..=empties {
            p.clear_slot(0, i);
        }
        p
    }

    fn ctx(cat: &Catalog, live: bool) -> Ctx<'_> {
        Ctx { cat, unit: STOMP, live, measured: None }
    }

    fn add(model: &str, params: &[(&str, f64)]) -> Op {
        Op::Add {
            spec: BlockSpec {
                model: model.into(),
                params: params.iter().map(|(k, v)| ((*k).into(), *v)).collect(),
                ..BlockSpec::default()
            },
            slot: None,
        }
    }

    #[test]
    fn an_add_goes_to_the_first_free_slot_with_its_knobs_and_applies() {
        let c = cat();
        let mut p = preset(&c, 3);
        let plan = plan("reverb", &[add("Test Delay", &[("Mix", 0.2)])], &[], &p, &ctx(&c, false)).unwrap();
        assert!(plan.lines[0].starts_with("Add Test Delay"), "{:?}", plan.lines);
        assert!(plan.approvals.is_empty());
        apply(&plan, &mut p, &ctx(&c, false)).unwrap();
        let s = p.slot_at(1).unwrap();
        assert_eq!(s.model, c.number_of_symbol("TS_TestDelayStereo"));
        assert!((s.values[1].as_f64().unwrap() - 0.2).abs() < 1e-6);
    }

    #[test]
    fn a_raise_over_the_cap_needs_the_persons_approval_but_a_lowering_does_not() {
        let c = cat();
        let p = preset(&c, 1);
        let up = plan("", &[Op::Set { slot: 0, param: "Drive".into(), value: 0.95, cab: false }], &[], &p, &ctx(&c, false)).unwrap();
        assert_eq!(up.approvals.len(), 1, "{:?}", up.approvals);
        let down = plan("", &[Op::Set { slot: 0, param: "drive".into(), value: 0.1, cab: false }], &[], &p, &ctx(&c, false)).unwrap();
        assert!(down.approvals.is_empty());
    }

    #[test]
    fn out_of_range_and_unknown_knobs_are_refused_with_the_reason() {
        let c = cat();
        let p = preset(&c, 1);
        let e = plan("", &[Op::Set { slot: 0, param: "Drive".into(), value: 7.0, cab: false }], &[], &p, &ctx(&c, false)).unwrap_err();
        assert!(e.contains("between") && e.contains("Nothing was changed"), "{e}");
        let e = plan("", &[Op::Set { slot: 0, param: "Warp".into(), value: 0.5, cab: false }], &[], &p, &ctx(&c, false)).unwrap_err();
        assert!(e.contains("Drive"), "{e}");
    }

    #[test]
    fn one_bad_step_refuses_the_whole_edit() {
        let c = cat();
        let p = preset(&c, 2);
        let ops = [add("Test Delay", &[]), Op::Remove { slot: 9 }];
        let e = plan("", &ops, &[], &p, &ctx(&c, false)).unwrap_err();
        assert!(e.starts_with("step 2 of 2"), "{e}");
    }

    /// A pedal whose "move block" moves into the place and REPLACES what is there (the worst case the engine must not
    /// depend on). Places hold a model number; `ADDED` stands for a block just added.
    const ADDED: i64 = -999;

    fn pedal_of(p: &DevicePreset) -> Vec<Option<i64>> {
        p.slots().iter().map(|s| (s.kind == Kind::Block).then(|| s.model.unwrap_or(ADDED))).collect()
    }

    fn run_on_pedal(pedal: &mut [Option<i64>], cmds: &[Cmd]) {
        for c in cmds {
            match c {
                Cmd::MoveBlock { from, to } => {
                    let m = pedal[*from as usize].take();
                    assert!(m.is_some(), "moved an empty place");
                    pedal[*to as usize] = m;
                }
                Cmd::AddBlock { block, .. } => {
                    assert!(pedal[*block as usize].is_none(), "added onto an effect");
                    pedal[*block as usize] = Some(ADDED);
                }
                _ => {}
            }
        }
    }

    fn assert_pedal_matches(pedal: &[Option<i64>], sim: &DevicePreset) {
        for (i, s) in sim.slots().iter().enumerate() {
            match (pedal[i], s.kind == Kind::Block) {
                (None, false) => {}
                (Some(m), true) => assert!(m == ADDED || Some(m) == s.model, "slot {i}: pedal {m}, preset {:?}", s.model),
                (p, b) => panic!("slot {i}: pedal {p:?} but the preset says block={b}"),
            }
        }
    }

    /// Slot 0 amp, slot 1 delay, slots 2..: empty.
    fn two_blocks(c: &Catalog, empties: usize) -> DevicePreset {
        let mut p = preset(c, empties + 1);
        let delay = c.number_of_symbol("TS_TestDelayStereo").unwrap();
        p.place_model(c, 0, 1, delay, None);
        p
    }

    #[test]
    fn two_effects_trade_places_without_a_move_onto_an_effect() {
        let c = cat();
        let mut p = two_blocks(&c, 2);
        let plan = plan("", &[Op::Move { slot: 0, to: 1, shift: false, reinsert: false }], &[], &p, &ctx(&c, true)).unwrap();
        let mut pedal = pedal_of(&p);
        let (cmds, _) = apply(&plan, &mut p, &ctx(&c, true)).unwrap();
        assert_eq!(cmds.len(), 3);
        run_on_pedal(&mut pedal, &cmds);
        assert_pedal_matches(&pedal, &p);
        assert_eq!(p.slot_at(0).unwrap().model, c.number_of_symbol("TS_TestDelayStereo"));
    }

    #[test]
    fn trading_two_effects_with_no_empty_place_is_refused_not_overwritten() {
        let c = cat();
        let p = two_blocks(&c, 0);
        let e = plan("", &[Op::Move { slot: 0, to: 1, shift: false, reinsert: false }], &[], &p, &ctx(&c, true)).unwrap_err();
        assert!(e.contains("every slot on the path is full"), "{e}");
    }

    #[test]
    fn moving_an_effect_to_an_empty_place_is_one_move() {
        let c = cat();
        let mut p = two_blocks(&c, 2);
        let plan = plan("", &[Op::Move { slot: 1, to: 3, shift: false, reinsert: false }], &[], &p, &ctx(&c, true)).unwrap();
        let mut pedal = pedal_of(&p);
        let (cmds, _) = apply(&plan, &mut p, &ctx(&c, true)).unwrap();
        assert_eq!(cmds.len(), 1);
        run_on_pedal(&mut pedal, &cmds);
        assert_pedal_matches(&pedal, &p);
    }

    #[test]
    fn shifting_an_effect_forward_slides_the_others_and_keeps_every_one() {
        let c = cat();
        let delay = c.number_of_symbol("TS_TestDelayStereo").unwrap();
        let mut p = preset(&c, 3); // amp, empty x3
        p.place_model(&c, 0, 1, delay, None);
        p.place_model(&c, 0, 2, delay, None);
        let ops = [Op::Move { slot: 2, to: 0, shift: true, reinsert: false }];
        let plan = plan("", &ops, &[], &p, &ctx(&c, true)).unwrap();
        assert!(plan.lines.iter().any(|l| l.contains("slide") && l.contains("nothing is removed")), "{:?}", plan.lines);
        let mut pedal = pedal_of(&p);
        let (cmds, _) = apply(&plan, &mut p, &ctx(&c, true)).unwrap();
        run_on_pedal(&mut pedal, &cmds);
        assert_pedal_matches(&pedal, &p);
        let models: Vec<_> = p.slots().iter().filter(|s| s.kind == Kind::Block).map(|s| s.model.unwrap()).collect();
        assert_eq!(models, vec![delay, c.number_of_symbol("TS_TestAmp").unwrap(), delay]);
    }

    #[test]
    fn in_a_full_chain_an_agreed_reinsert_keeps_the_knobs_and_the_off_state() {
        let c = cat();
        let delay = c.number_of_symbol("TS_TestDelayStereo").unwrap();
        let amp = c.number_of_symbol("TS_TestAmp").unwrap();
        let mut p = preset(&c, 2);
        p.place_model(&c, 0, 1, amp, None);
        p.place_model(&c, 0, 2, delay, None);
        let set = [Op::Set { slot: 2, param: "Mix".into(), value: 0.3, cab: false }, Op::Bypass { slot: 2, enabled: false }];
        let first = plan("", &set, &[], &p, &ctx(&c, false)).unwrap();
        apply(&first, &mut p, &ctx(&c, false)).unwrap();
        let mix = |p: &DevicePreset, at: usize| p.slot_at(at).unwrap().values[1].as_f64().unwrap();
        let full = Op::Move { slot: 2, to: 0, shift: true, reinsert: false };
        assert!(plan("", &[full], &[], &p, &ctx(&c, true)).is_err());
        let ops = [Op::Move { slot: 2, to: 0, shift: true, reinsert: true }];
        let plan = plan("", &ops, &[], &p, &ctx(&c, true)).unwrap();
        assert!(plan.lines.iter().any(|l| l.contains("Take out") && l.contains("same knobs")), "{:?}", plan.lines);
        let mut pedal = pedal_of(&p);
        let (cmds, _) = apply(&plan, &mut p, &ctx(&c, true)).unwrap();
        run_on_pedal(&mut pedal, &cmds);
        assert_pedal_matches(&pedal, &p);
        assert_eq!(pedal.iter().flatten().count(), 3, "nothing is lost");
        let back = p.slot_at(0).unwrap();
        assert_eq!(back.model, Some(delay));
        assert_eq!(back.enabled, Some(false));
        assert!((mix(&p, 0) - 0.3).abs() < 1e-6);
        assert_eq!(p.slot_at(1).unwrap().model, Some(amp));
    }

    #[test]
    fn shifting_in_a_full_chain_is_refused_with_what_to_tell_the_player() {
        let c = cat();
        let delay = c.number_of_symbol("TS_TestDelayStereo").unwrap();
        let mut p = preset(&c, 2);
        p.place_model(&c, 0, 1, delay, None);
        p.place_model(&c, 0, 2, delay, None);
        let e = plan("", &[Op::Move { slot: 2, to: 0, shift: true, reinsert: false }], &[], &p, &ctx(&c, true)).unwrap_err();
        assert!(e.contains("every slot on the path is full") && e.contains("ASK the player") && e.contains("reinsert=true"), "{e}");
    }

    #[test]
    fn adding_into_an_occupied_slot_makes_room_and_removes_nothing() {
        let c = cat();
        let mut p = two_blocks(&c, 2);
        let amp = c.number_of_symbol("TS_TestAmp");
        let delay = c.number_of_symbol("TS_TestDelayStereo");
        let add_at_1 = Op::Add { spec: BlockSpec { model: "Test Delay".into(), ..BlockSpec::default() }, slot: Some(1) };
        let plan = plan("", &[add_at_1], &[], &p, &ctx(&c, true)).unwrap();
        assert!(plan.lines.iter().any(|l| l.contains("one place later") && l.contains("nothing is removed")), "{:?}", plan.lines);
        let mut pedal = pedal_of(&p);
        let (cmds, _) = apply(&plan, &mut p, &ctx(&c, true)).unwrap();
        run_on_pedal(&mut pedal, &cmds);
        assert_pedal_matches(&pedal, &p);
        let models: Vec<_> = p.slots().iter().filter(|s| s.kind == Kind::Block).map(|s| s.model).collect();
        assert_eq!(models, vec![amp, delay, delay], "the old delay moved along; nothing is lost");
        assert_eq!(pedal.iter().flatten().count(), 3);
    }

    #[test]
    fn adding_into_an_occupied_slot_with_nothing_free_after_it_moves_earlier_ones() {
        let c = cat();
        let mut p = preset(&c, 1);
        let delay = c.number_of_symbol("TS_TestDelayStereo").unwrap();
        p.place_model(&c, 0, 1, delay, None); // amp, delay: the lane is full
        let add_at_1 = Op::Add { spec: BlockSpec { model: "Test Delay".into(), ..BlockSpec::default() }, slot: Some(1) };
        let e = plan("", std::slice::from_ref(&add_at_1), &[], &p, &ctx(&c, true)).unwrap_err();
        assert!(e.contains("no empty place"), "{e}");
        let mut q = preset(&c, 2);
        q.place_model(&c, 0, 2, delay, None); // amp, empty, delay: free before slot 2
        let at_2 = Op::Add { spec: BlockSpec { model: "Test Delay".into(), ..BlockSpec::default() }, slot: Some(2) };
        let plan = plan("", &[at_2], &[], &q, &ctx(&c, true)).unwrap();
        let mut pedal = pedal_of(&q);
        let (cmds, _) = apply(&plan, &mut q, &ctx(&c, true)).unwrap();
        run_on_pedal(&mut pedal, &cmds);
        assert_pedal_matches(&pedal, &q);
        assert_eq!(pedal.iter().flatten().count(), 3);
    }

    #[test]
    fn the_inverse_puts_the_preset_back_byte_for_byte() {
        let c = cat();
        let mut p = preset(&c, 3);
        let before = p.encode();
        let ops = [
            add("Test Delay", &[("Mix", 0.4)]),
            Op::Set { slot: 0, param: "Drive".into(), value: 0.2, cab: false },
            Op::Bypass { slot: 0, enabled: false },
        ];
        let plan = plan("", &ops, &[], &p, &ctx(&c, false)).unwrap();
        apply(&plan, &mut p, &ctx(&c, false)).unwrap();
        assert_ne!(p.encode(), before);
        run(&plan.inverse, &mut p, &ctx(&c, false)).unwrap();
        assert_eq!(p.encode(), before);
    }

    #[test]
    fn removing_a_block_can_be_undone() {
        let c = cat();
        let mut p = preset(&c, 1);
        let before = p.encode();
        let plan = plan("", &[Op::Remove { slot: 0 }], &[], &p, &ctx(&c, false)).unwrap();
        apply(&plan, &mut p, &ctx(&c, false)).unwrap();
        assert!(p.slot_at(0).unwrap().model.is_none());
        run(&plan.inverse, &mut p, &ctx(&c, false)).unwrap();
        assert_eq!(p.encode(), before);
    }

    #[test]
    fn a_live_preset_gets_the_pedals_commands_in_order() {
        let c = cat();
        let mut p = preset(&c, 2);
        let plan = plan("", &[add("Test Delay", &[("Mix", 0.3)])], &[], &p, &ctx(&c, true)).unwrap();
        let (cmds, _) = apply(&plan, &mut p, &ctx(&c, true)).unwrap();
        assert!(matches!(cmds[0], Cmd::AddBlock { block: 1, .. }));
        assert!(matches!(cmds[1], Cmd::SetParam { block: 1, index: 1, .. }));
        assert_eq!(cmds.len(), 2);
    }

    #[test]
    fn the_planning_copy_never_touches_the_real_preset() {
        let c = cat();
        let p = preset(&c, 2);
        let before = p.encode();
        let _ = plan("", &[add("Test Delay", &[])], &[], &p, &ctx(&c, true)).unwrap();
        assert_eq!(p.encode(), before);
    }

    #[test]
    fn a_path_over_its_dsp_is_refused() {
        let c = cat();
        let p = preset(&c, 4);
        let ops = [add("Test Delay", &[]), add("Test Delay", &[]), add("Test Delay", &[])];
        let e = plan("", &ops, &[], &p, &ctx(&c, false)).unwrap_err();
        assert!(e.contains("DSP"), "{e}");
    }

    #[test]
    fn the_assistant_is_told_the_unit_and_its_limits() {
        let c = cat();
        let p = preset(&c, 1);
        let j = preset_json(&p, &ctx(&c, false), "Mine", false);
        assert!(j["unit_limits"]["max_effects_in_total"].as_i64().unwrap() > 0, "{j}");
        let stomp = super::super::knowledge::unit_json(2162694);
        let floor = super::super::knowledge::unit_json(2162689);
        assert_eq!(stomp["name"], "HX Stomp");
        assert!(floor["max_effects_in_total"].as_i64() > stomp["max_effects_in_total"].as_i64());
        assert!(stomp["notes"].as_str().unwrap().contains("HX Stomp"));
    }

    #[test]
    fn the_tempo_can_be_changed_in_a_draft_and_undone_but_not_live() {
        let c = cat();
        let p = preset(&c, 1);
        let plan_d = plan("", &[Op::Tempo { bpm: 84.0 }], &[], &p, &ctx(&c, false)).unwrap();
        let mut q = p.clone();
        apply(&plan_d, &mut q, &ctx(&c, false)).unwrap();
        if p.tempo().is_some() {
            assert_eq!(q.tempo(), Some(84.0));
            let mut back = q.clone();
            run(&plan_d.inverse, &mut back, &ctx(&c, false)).unwrap();
            assert_eq!(back.tempo(), p.tempo());
        }
        let e = plan("", &[Op::Tempo { bpm: 84.0 }], &[], &p, &ctx(&c, true)).unwrap_err();
        assert!(e.contains("draft"), "{e}");
    }

    #[test]
    fn a_shared_knob_is_marked_and_an_edit_of_it_says_it_changes_every_snapshot() {
        let c = cat();
        let mut p = preset(&c, 1).with_snapshots_for_tests(3);
        if p.snapshot_names().len() < 2 {
            panic!("the test preset has only {} snapshots", p.snapshot_names().len());
        }
        let j = preset_json(&p, &ctx(&c, false), "Mine", false);
        let knobs = j["slots"][0]["knobs"].as_array().unwrap();
        assert!(knobs.iter().all(|k| k["shared"] == true && k.get("per_snapshot").is_none()), "{knobs:?}");
        let set = Op::Set { slot: 0, param: "Drive".into(), value: 0.3, cab: false };
        let pl = plan("", std::slice::from_ref(&set), &[], &p, &ctx(&c, false)).unwrap();
        assert!(pl.lines[0].contains("EVERY snapshot"), "{:?}", pl.lines);
        // In a draft the knob can get its own value in a snapshot: then it is listed per snapshot.
        let snap = Op::SnapshotSet { snapshot: 2, slot: 0, param: "Drive".into(), value: 0.6, cab: false };
        let pl = plan("", &[snap], &[], &p, &ctx(&c, false)).unwrap();
        apply(&pl, &mut p, &ctx(&c, false)).unwrap();
        let j = preset_json(&p, &ctx(&c, false), "Mine", false);
        let drive = j["slots"][0]["knobs"].as_array().unwrap().iter().find(|k| k["name"] == "Drive").unwrap().clone();
        let per = drive["per_snapshot"].as_array().unwrap();
        assert!(per.len() >= 2 && drive.get("shared").is_none(), "{drive}");
        assert!((per[1]["value"].as_f64().unwrap() - 0.6).abs() < 1e-6, "{drive}");
        assert!((per[0]["value"].as_f64().unwrap() - per[0]["value"].as_f64().unwrap()).abs() < 1e-9);
        assert!(j["controller_assignments"]["used"].as_i64().unwrap() >= 1, "{j}");
        // A later plain edit of it says only the current snapshot changes.
        let pl = plan("", &[set], &[], &p, &ctx(&c, false)).unwrap();
        assert!(pl.lines[0].contains("only snapshot"), "{:?}", pl.lines);
        // A cab's knob cannot be snapshot controlled.
        let bad = Op::SnapshotSet { snapshot: 2, slot: 0, param: "Drive".into(), value: 0.6, cab: true };
        assert!(plan("", &[bad], &[], &p, &ctx(&c, false)).is_err());
    }

    #[test]
    fn levelling_gives_the_move_for_each_snapshot_and_learns_the_knobs_effect_from_earlier_tries() {
        use super::super::levels::{plan as level_plan, Levels, Take};
        let c = cat();
        let p = preset(&c, 1).with_snapshots_for_tests(3);
        let take = |snapshot, loudness, earlier: Vec<(f64, f64)>| Take { snapshot, loudness, earlier };
        let mut args = Levels {
            slot: 0,
            param: "Drive".into(),
            takes: vec![take(1, -25.0, vec![]), take(2, -23.0, vec![]), take(3, -25.3, vec![])],
            reference: Some(1),
            offsets: vec![(2, 2.0)],
            tolerance_db: 0.5,
        };
        let j = level_plan(&p, &ctx(&c, false), &args).unwrap();
        let rows = j["snapshots"].as_array().unwrap();
        assert!(rows[0]["status"].as_str().unwrap().contains("reference"), "{j}");
        assert!(rows[1]["status"].as_str().unwrap().contains("within"), "{j}"); // already 2 dB above
        assert_eq!(rows[2]["change_needed_db"].as_f64().unwrap(), 0.3, "{j}");
        assert!(rows[2]["status"].as_str().unwrap().contains("within"), "{j}");
        assert_eq!(j["all_within_tolerance"], true);
        // Snapshot 3 is 4 dB low and the knob's effect is not known: a small probe step up, never past the range.
        args.takes[2].loudness = -29.0;
        let j = level_plan(&p, &ctx(&c, false), &args).unwrap();
        let r = &j["snapshots"][2];
        assert!(r["next_value"].as_f64().unwrap() > r["knob_now"].as_f64().unwrap(), "{j}");
        assert!(r["worked_out"].as_str().unwrap().contains("not known"), "{j}");
        assert!(j["how_to_apply"].as_str().unwrap().contains("shared"), "{j}");
        // With an earlier try (value 0.2 gave -31), the real slope is used: +2 dB from 0.2 to the current value.
        let now = r["knob_now"].as_f64().unwrap();
        args.takes[2].earlier = vec![(now - 0.1, -31.0)];
        let j = level_plan(&p, &ctx(&c, false), &args).unwrap();
        let r = &j["snapshots"][2];
        assert!(r["worked_out"].as_str().unwrap().contains("earlier"), "{j}");
        assert!(r["next_value"].as_f64().unwrap() > now, "{j}");
        // A bad request is refused with a reason.
        args.param = "No such knob".into();
        assert!(level_plan(&p, &ctx(&c, false), &args).is_err());
    }

    #[test]
    fn the_checkup_finds_a_block_that_is_never_on_and_reads_clipping_noise_and_the_curve() {
        use super::super::checkup::{check, Checkup, Heard};
        let c = cat();
        let mut p = preset(&c, 1).with_snapshots_for_tests(3);
        let kinds = |j: &Json| j["findings"].as_array().unwrap().iter().map(|f| f["kind"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        let j = check(&p, &ctx(&c, false), &Checkup::default());
        assert!(!kinds(&j).contains(&"never_heard".to_owned()), "{j}");
        p.set_enabled(0, 0, false);
        let j = check(&p, &ctx(&c, false), &Checkup::default());
        assert!(kinds(&j).contains(&"never_heard".to_owned()), "{j}");
        // A curve with a bump at 300 Hz and one at 3 kHz, loud peaks, and a noisy silence.
        let curve: Vec<(f64, f64)> = [
            (100.0, -6.0),
            (200.0, -2.0),
            (250.0, 0.0),
            (315.0, 0.0),
            (400.0, -2.0),
            (500.0, -8.0),
            (1000.0, -8.0),
            (2000.0, -8.0),
            (2500.0, -3.0),
            (3150.0, -3.0),
            (4000.0, -4.0),
            (8000.0, -30.0),
        ]
        .to_vec();
        let heard = Heard { peak_dbfs: Some(-0.2), rms_dbfs: Some(-20.0), clipping: false, curve };
        let j = check(&p, &ctx(&c, false), &Checkup { heard: Some(heard), noise_rms_dbfs: Some(-45.0) });
        let k = kinds(&j);
        for want in ["clipping", "muddy", "harsh", "noise"] {
            assert!(k.contains(&want.to_owned()), "{want} missing: {j}");
        }
        assert!(!k.contains(&"fizzy".to_owned()) && !k.contains(&"boomy".to_owned()), "{j}");
        // A clean recording finds nothing.
        let ok = Heard {
            peak_dbfs: Some(-8.0),
            rms_dbfs: Some(-24.0),
            clipping: false,
            curve: vec![(300.0, -8.0), (1000.0, -8.0), (3000.0, -9.0), (8000.0, -30.0)],
        };
        let mut q = preset(&c, 1);
        q = q.with_snapshots_for_tests(3);
        let j = check(&q, &ctx(&c, false), &Checkup { heard: Some(ok), noise_rms_dbfs: Some(-80.0) });
        assert_eq!(j["nothing_found"], true, "{j}");
    }

    #[test]
    fn a_live_raise_in_db_asks_by_what_was_measured_and_a_big_jump_asks_when_nothing_was_and_drafts_are_not_asked() {
        let c = cat();
        let p = preset(&c, 1);
        let out = |db: f64| Op::Set { slot: 0, param: "Output".into(), value: db, cab: false };
        let live = |m: Option<Measured>| Ctx { cat: &c, unit: STOMP, live: true, measured: m };
        let asks = |ops: &[Op], ctx: &Ctx| plan("", ops, &[], &p, ctx).unwrap().approvals;
        // Nothing measured: 5 dB goes, 7 dB (inside the caps) asks, and it says why.
        assert!(asks(&[out(5.0)], &live(None)).is_empty());
        let a = asks(&[out(7.0)], &live(None));
        assert!(a.iter().any(|l| l.contains("Loudness") && l.contains("nothing recent was measured")), "{a:?}");
        // The same 7 dB on a quiet measurement goes ahead; on a loud one it asks, and so does any other raise.
        let quiet = Measured { lufs: Some(-30.0), peak_dbfs: Some(-20.0), reference_loudest_lufs: -18.0 };
        assert!(asks(&[out(7.0)], &live(Some(quiet))).is_empty());
        let loud = Measured { lufs: Some(-12.0), peak_dbfs: Some(-4.0), reference_loudest_lufs: -18.0 };
        assert!(!asks(&[out(2.0)], &live(Some(loud.clone()))).is_empty());
        // Lowering is free, and the caps still apply on a quiet measurement (a raise past 80% of the range).
        assert!(asks(&[out(-5.0)], &live(Some(loud))).is_empty());
        let quiet = Measured { lufs: Some(-40.0), peak_dbfs: Some(-30.0), reference_loudest_lufs: -18.0 };
        assert!(!asks(&[out(15.0)], &live(Some(quiet.clone()))).is_empty(), "the cap is not loosened");
        // A draft makes no sound: no loudness asks there.
        assert!(asks(&[out(7.0)], &Ctx { cat: &c, unit: STOMP, live: false, measured: None }).is_empty());
        // The plan says how much it raises, for the app to carry.
        let pl = plan("", &[out(7.0)], &[], &p, &live(Some(quiet))).unwrap();
        assert!((pl.raised_db - 7.0).abs() < 1e-6, "{}", pl.raised_db);
    }

    #[test]
    fn the_input_block_is_read_by_name_and_set_by_name_with_the_guitar_silent_warning_and_one_undo() {
        use super::super::protocol::InputEdit;
        const REAL_STOMP: i64 = 2162694;
        let c = cat();
        let amp = c.number_of_symbol("TS_TestAmp").unwrap();
        let p = DevicePreset::path_for_tests(vec![DevicePreset::input_slot_for_tests(1), block_slot(&c, amp, None, true, true)]);
        let ctx_live = Ctx { cat: &c, unit: REAL_STOMP, live: true, measured: None };
        let j = preset_json(&p, &ctx_live, "Mine", true);
        let input = &j["inputs"][0];
        assert_eq!(input["source"], "Main L/R", "{j}");
        assert_eq!(input["guitar_audible"], true);
        assert!(input["allowed_sources"].as_array().unwrap().iter().any(|n| n == "USB 5/6"), "{input}");
        assert_eq!(input["noise_gate"]["on"], false);
        assert_eq!(input["noise_gate"]["threshold_db"], -48.0);
        let edit = |source: Option<&str>, gate: Option<bool>, t: Option<f64>| {
            Op::Input(InputEdit { path: 1, source: source.map(str::to_owned), noise_gate: gate, threshold_db: t, decay_ms: None })
        };
        let pl = plan("", &[edit(Some("usb 5/6"), Some(true), Some(-60.0))], &[], &p, &ctx_live).unwrap();
        assert!(pl.lines.iter().any(|l| l.contains("Main L/R -> USB 5/6")), "{:?}", pl.lines);
        assert!(pl.notes.iter().any(|n| n.contains("silent")), "{:?}", pl.notes);
        assert_eq!(pl.changes.len(), 3, "source, gate on, threshold");
        let mut q = p.clone();
        let (cmds, _) = apply(&pl, &mut q, &ctx_live).unwrap();
        assert!(cmds.iter().any(|c| matches!(c, Cmd::SetRoute { input: true, value: 6, .. })), "the route command");
        assert!(cmds.iter().any(|c| matches!(c, Cmd::SetParam { index: 1, .. })));
        let j = preset_json(&q, &ctx_live, "Mine", true);
        assert_eq!(j["inputs"][0]["source"], "USB 5/6");
        assert_eq!(j["inputs"][0]["guitar_audible"], false);
        assert_eq!(j["inputs"][0]["noise_gate"]["on"], true);
        // One undo step puts it all back.
        run(&pl.inverse, &mut q, &ctx_live).unwrap();
        assert_eq!(q.io_route(0, 0), Some(1));
        let j = preset_json(&q, &ctx_live, "Mine", true);
        assert_eq!(j["inputs"][0]["noise_gate"]["on"], false);
        // The same in a draft, with no pedal command; an unknown source is refused with the list; nothing to change is fine.
        let ctx_draft = Ctx { cat: &c, unit: REAL_STOMP, live: false, measured: None };
        let pl = plan("", &[edit(Some("USB 5/6"), None, None)], &[], &p, &ctx_draft).unwrap();
        assert!(apply(&pl, &mut p.clone(), &ctx_draft).unwrap().0.is_empty());
        let e = plan("", &[edit(Some("Guitar"), None, None)], &[], &p, &ctx_draft).unwrap_err();
        assert!(e.contains("USB 5/6") && e.contains("Main L/R"), "{e}");
        assert!(plan("", &[edit(Some("main l/r"), None, None)], &[], &p, &ctx_draft).unwrap().changes.is_empty());
    }

    #[test]
    fn on_the_live_preset_only_the_switched_on_snapshot_can_be_changed() {
        let c = cat();
        let mut p = preset(&c, 1).with_snapshots_for_tests(3);
        p.show_snapshot(0);
        // Another snapshot than the one that is on: refused with the way forward.
        let e = plan("", &[Op::SnapshotOn { snapshot: 2, slot: 0, enabled: false }], &[], &p, &ctx(&c, true)).unwrap_err();
        assert!(e.contains("select_snapshot"), "{e}");
        // The switched-on one: one SetEnabled for the pedal.
        let on = Op::SnapshotOn { snapshot: 1, slot: 0, enabled: false };
        let pl = plan("", &[on], &[], &p, &ctx(&c, true)).unwrap();
        let (cmds, _) = apply(&pl, &mut p, &ctx(&c, true)).unwrap();
        assert!(matches!(cmds.as_slice(), [Cmd::SetEnabled { enabled: false, .. }]), "no snapshot switching is sent");
        // A knob with one value in every snapshot cannot be given its own on the pedal; the tempo neither.
        let set = Op::SnapshotSet { snapshot: 1, slot: 0, param: "Drive".into(), value: 0.7, cab: false };
        assert!(plan("", &[set], &[], &p, &ctx(&c, true)).unwrap_err().contains("every snapshot"));
        assert!(plan("", &[Op::Tempo { bpm: 90.0 }], &[], &p, &ctx(&c, true)).is_err());
    }

    #[test]
    fn a_knob_with_its_own_value_per_snapshot_changes_in_the_switched_on_snapshot_on_the_pedal() {
        let c = cat();
        let mut p = preset(&c, 1).with_snapshots_for_tests(2);
        let w = 0;
        assert!(p.put_on_snapshots(w, 0, Value::F32(0.0), Value::F32(1.0)), "the knob is on snapshots");
        let set = Op::SnapshotSet { snapshot: 1, slot: 0, param: "Drive".into(), value: 0.9, cab: false };
        let pl = plan("", &[set], &[], &p, &ctx(&c, true)).unwrap();
        let (cmds, undo) = apply(&pl, &mut p, &ctx(&c, true)).unwrap();
        assert!(matches!(cmds.as_slice(), [Cmd::SetParam { index: 0, .. }]), "one knob command, no snapshot switch");
        assert_eq!(p.slot_at(0).unwrap().values[0].as_f64().map(|v| (v * 10.0).round()), Some(9.0));
        for ch in &undo {
            apply_change(&mut p, &ctx(&c, true), ch, &mut Vec::new()).unwrap();
        }
        assert_ne!(p.slot_at(0).unwrap().values[0].as_f64().map(|v| (v * 10.0).round()), Some(9.0));
    }

    #[test]
    fn a_draft_places_the_effects_in_order_and_clears_the_template() {
        let c = cat();
        let p = preset(&c, 3);
        let blocks = [
            BlockSpec { model: "Test Amp".into(), with_cab: true, ..BlockSpec::default() },
            BlockSpec { model: "Test Delay".into(), ..BlockSpec::default() },
        ];
        let (d, plan) = draft("Mine", "", &blocks, &[], Some(84.0), &[], &p, &ctx(&c, false)).unwrap();
        let s = d.slots();
        assert_eq!(s[0].model, c.number_of_symbol("TS_TestAmp"));
        assert!(s[0].paired.is_some(), "the amp comes with its cab");
        assert_eq!(s[1].model, c.number_of_symbol("TS_TestDelayStereo"));
        assert!(plan.lines.len() >= 2);
        assert!(d.encode_checked().is_ok());
        if let Some(t) = d.tempo() {
            assert_eq!(t, 84.0, "the song's tempo, not the template's");
        }
        assert!(plan.notes.iter().any(|n| n.contains("Copied from the open preset")));
    }

    /// A new preset does not inherit the open preset's Command Center commands (they would send MIDI or jump presets when
    /// it is loaded); the open preset itself is untouched.
    #[test]
    fn a_draft_starts_without_the_open_presets_command_center_commands() {
        let c = cat();
        let mut p = preset(&c, 3).with_commands_for_tests(13);
        // The command table as the pedal keeps it: the list of ids and one row of seven numbers per slot.
        let zeros = |n: usize| crate::msgpack::Value::Array((0..n).map(|_| crate::msgpack::Value::int(0)).collect(), crate::msgpack::AUTO);
        let rows = crate::msgpack::Value::Array((0..13).map(|_| zeros(7)).collect(), crate::msgpack::AUTO);
        if let Some(v) = p.tone.at_mut(&[crate::devpreset::key::COMMANDS]) {
            *v = crate::msgpack::Value::map(vec![(0, zeros(13)), (1, rows)]);
        }
        assert_eq!(p.command_count(), 13);
        assert!(p.set_command(0, 18, &[1, 80, 127, 0]));
        assert!(p.command(0).is_some());
        let blocks = [BlockSpec { model: "Test Amp".into(), with_cab: true, ..BlockSpec::default() }];
        let (d, plan) = draft("Mine", "", &blocks, &[], None, &[], &p, &ctx(&c, false)).unwrap();
        assert!((0..d.command_count()).all(|i| d.command(i).is_none()), "no command in the new preset");
        assert!(p.command(0).is_some(), "the open preset keeps its own");
        assert!(plan.notes.iter().any(|n| n.contains("Command Center commands were not copied")), "{:?}", plan.notes);
        assert!(!plan.notes.iter().any(|n| n.contains("Command Center command(s)")));
        assert!(d.encode_checked().is_ok());
    }

    #[test]
    fn a_draft_starts_on_the_first_snapshot_even_when_the_open_preset_was_on_another() {
        let c = cat();
        let mut p = preset(&c, 3).with_snapshots_for_tests(3);
        assert!(p.show_snapshot(2));
        assert_eq!(p.current_snapshot(), 2);
        let blocks = [BlockSpec { model: "Test Amp".into(), ..BlockSpec::default() }];
        let (d, _) = draft("Mine", "", &blocks, &[], None, &[], &p, &ctx(&c, false)).unwrap();
        assert_eq!(d.current_snapshot(), 0, "stored as snapshot 3 it would load on snapshot 3");
    }

    #[test]
    fn the_preset_the_llm_reads_has_names_and_ranges_but_no_paths() {
        let c = cat();
        let p = preset(&c, 1);
        let j = preset_json(&p, &ctx(&c, false), "Mine", false).to_string();
        assert!(j.contains("Test Amp") && j.contains("\"min\""));
        assert!(!j.contains("tonestrand") && !j.contains(":\\\\") && !j.contains("/home"));
    }

    #[test]
    fn effects_the_llm_may_not_place_are_not_offered() {
        let c = cat();
        let e = resolve_model(&c, STOMP, "Test IR", false).unwrap_err();
        assert!(e.contains("no effect named"), "{e}");
    }

    /// One path as the pedal keeps it: input, four main places, output, split, two lower places, merge. The split sits
    /// before main place 2 and the merge before main place 4 (so place 4 is after the merge).
    fn split_preset(c: &Catalog, merge_attach: i64) -> DevicePreset {
        let amp = c.number_of_symbol("TS_TestAmp").unwrap();
        let cab = c.number_of_symbol("TS_TestCab").unwrap();
        let values = || Value::map(vec![(2, Value::int(0)), (3, Value::int(0)), (4, Value::Array(Vec::new(), crate::msgpack::AUTO))]);
        let io = |kind: i64, route_key: i64| {
            Value::map(vec![(19, Value::int(kind)), (20, Value::map(vec![(route_key, Value::int(1)), (7, values())]))])
        };
        let empty = || Value::map(vec![(19, Value::int(8)), (20, Value::Nil)]);
        let marker = |merge: bool, attach: i64| {
            let lane_b = Value::map(vec![(if merge { 6 } else { 5 }, Value::int(0)), (7, values())]);
            let record = Value::map(vec![
                (8, Value::int(if merge { 151 } else { 257 })),
                (13, Value::int(attach)),
                (10, Value::Bool(true)),
                (7, values()),
            ]);
            let body =
                Value::map(vec![(if merge { 16 } else { 14 }, lane_b), (if merge { 17 } else { 15 }, record), (18, Value::Bool(true))]);
            Value::map(vec![(19, Value::int(if merge { 3 } else { 2 })), (20, body)])
        };
        let slots = vec![
            io(0, 5),
            block_slot(c, amp, None, true, true), // position 1: before the split
            block_slot(c, amp, None, true, true), // position 2: upper lane
            empty(),
            block_slot(c, cab, None, true, true), // position 4: after the merge
            io(1, 6),
            marker(false, 2),
            block_slot(c, amp, None, true, true), // position 7: lower lane
            empty(),
            marker(true, merge_attach),
        ];
        DevicePreset::path_for_tests(slots)
    }

    #[test]
    fn the_routing_says_which_blocks_are_before_the_split_on_each_lane_and_after_the_merge() {
        let c = cat();
        let p = split_preset(&c, 4);
        let (summary, j) = routing(&p, &c, 0).unwrap();
        assert_eq!(j["split"], true, "{summary}");
        assert_eq!(j["lanes_merge"], true);
        assert_eq!(j["before_the_split"].as_array().unwrap().len(), 1);
        assert_eq!(j["upper_lane"].as_array().unwrap().len(), 1);
        assert_eq!(j["lower_lane"].as_array().unwrap().len(), 1);
        let after = j["after_the_merge"].as_array().unwrap();
        assert_eq!(after.len(), 1);
        assert!(after[0].as_str().unwrap().starts_with("Test Cab"), "the cab is after the merge: {summary}");
        assert!(summary.contains("MERGE") && summary.contains("lower lane"));
    }

    #[test]
    fn a_merge_after_the_cab_leaves_the_cab_before_the_merge() {
        let c = cat();
        // The merge sits past the last main place: the cab at place 4 is then on the upper lane only.
        let p = split_preset(&c, 5);
        let (_, j) = routing(&p, &c, 0).unwrap();
        assert!(j["after_the_merge"].as_array().unwrap().is_empty());
        let upper: Vec<&str> = j["upper_lane"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
        assert!(upper.iter().any(|n| n.starts_with("Test Cab")), "{upper:?}");
    }

    #[test]
    fn the_preset_the_llm_reads_includes_the_routing() {
        let c = cat();
        let p = split_preset(&c, 4);
        let j = preset_json(&p, &ctx(&c, false), "Mine", false);
        assert_eq!(j["signal_flow_per_path"][0]["split"], true);
        assert!(j["notes"].as_str().unwrap().contains("signal_flow_per_path"));
    }

    #[test]
    fn an_edit_on_a_split_path_reports_where_the_lanes_part_and_rejoin() {
        let c = cat();
        let p = split_preset(&c, 4);
        let ops = [Op::Replace { slot: 2, spec: BlockSpec { model: "Test Amp".into(), ..BlockSpec::default() } }];
        let plan = plan("", &ops, &[], &p, &ctx(&c, false)).unwrap();
        assert!(plan.notes.iter().any(|n| n.starts_with("After this change, Path 1") && n.contains("MERGE")), "{:?}", plan.notes);
    }

    #[test]
    fn a_new_block_goes_on_the_main_lane_not_the_lower_lane() {
        let c = cat();
        let p = split_preset(&c, 4);
        // The only empty main place is position 3; the empty lower-lane place (position 8) is never chosen on its own.
        let plan = plan("", &[add("Test Amp", &[])], &[], &p, &ctx(&c, false)).unwrap();
        assert!(plan.lines[0].ends_with("in slot 3"), "{:?}", plan.lines);
    }

    #[test]
    fn a_path_with_no_split_reads_as_a_plain_chain() {
        let c = cat();
        let p = preset(&c, 2);
        let (summary, j) = routing(&p, &c, 0).unwrap();
        assert_eq!(j["split"], false);
        assert!(summary.starts_with("Path 1: Input → Test Amp"), "{summary}");
    }

    #[test]
    fn a_cab_can_be_added_as_a_block_of_its_own() {
        let c = cat();
        let p = preset(&c, 1);
        let add = Op::Add { spec: BlockSpec { model: "Test Cab".into(), ..BlockSpec::default() }, slot: None };
        let pl = plan("", &[add], &[], &p, &ctx(&c, false)).unwrap();
        assert!(pl.lines.iter().any(|l| l.contains("Test Cab")), "{:?}", pl.lines);
    }

    #[test]
    fn the_read_out_says_which_blocks_are_off_in_which_snapshot() {
        let c = cat();
        let mut p = preset(&c, 1).with_snapshots_for_tests(3);
        // Every snapshot holds a state for each place: [first, on].
        let states = || {
            Value::Array(
                (0..40).map(|_| Value::Array(vec![Value::int(0), Value::Bool(true)], crate::msgpack::AUTO)).collect(),
                crate::msgpack::AUTO,
            )
        };
        if let Some(Value::Array(snaps, _)) = p.tone.at_mut(&[crate::devpreset::key::SNAPSHOT_SECTION, crate::devpreset::key::SNAPSHOTS]) {
            for sn in snaps.iter_mut() {
                if let Value::Map(pairs, _) = sn {
                    pairs.push((Value::int(3), states()));
                }
            }
        }
        let j = preset_json(&p, &ctx(&c, false), "Mine", false);
        assert!(j["slots"][0].get("on_in_snapshots").is_none(), "all alike: nothing to list");
        let wire = p.slots().iter().find(|s| s.kind == Kind::Block).unwrap().wire_block() as usize;
        p.set_snapshot_enabled(1, wire, false);
        let j = preset_json(&p, &ctx(&c, false), "Mine", false);
        let list = j["slots"][0]["on_in_snapshots"].as_array().expect("listed once they differ");
        let on: Vec<Option<bool>> = list.iter().map(|x| x["on"].as_bool()).collect();
        assert_eq!(on, vec![Some(true), Some(false), Some(true)], "{list:?}");
    }

    #[test]
    fn a_knob_on_an_expression_pedal_says_which_pedal_and_the_range() {
        let c = cat();
        let mut p = preset(&c, 1).with_snapshots_for_tests(2);
        let s = p.slots().into_iter().find(|s| s.kind == Kind::Block).unwrap();
        let mut ctl = crate::devpreset::Ctl::knob(1, s.wire_block(), 0);
        ctl.min = Value::F32(0.1);
        ctl.max = Value::F32(0.8);
        p.set_controllers(&[ctl]);
        let j = preset_json(&p, &ctx(&c, false), "Mine", false);
        let k = &j["slots"][0]["knobs"][0];
        assert_eq!(k["expression_pedal"]["pedal"], 1, "{k}");
        let (lo, hi) = (k["expression_pedal"]["heel"].as_f64().unwrap(), k["expression_pedal"]["toe"].as_f64().unwrap());
        assert!((lo - 0.1).abs() < 1e-6 && (hi - 0.8).abs() < 1e-6, "{k}");
        assert!(j["slots"][0]["knobs"][1].get("expression_pedal").is_none());
    }

    fn assign(slot: usize, exp: u8, min: Option<f64>, max: Option<f64>) -> Op {
        Op::AssignExp { slot, param: "Drive".into(), cab: false, exp, min, max }
    }

    #[test]
    fn a_knob_goes_on_an_expression_pedal_and_comes_off_again_with_undo() {
        let c = cat();
        let mut p = preset(&c, 2).with_snapshots_for_tests(2);
        let pl = plan("", &[assign(0, 1, Some(0.1), Some(0.8))], &[], &p, &ctx(&c, false)).unwrap();
        assert!(pl.lines.iter().any(|l| l.contains("expression pedal 1")), "{:?}", pl.lines);
        let (_, undo) = apply(&pl, &mut p, &ctx(&c, false)).unwrap();
        let list = p.controllers();
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].controller, list[0].index, list[0].kind), (1, 0, 0));
        // Next to a snapshot-controlled knob the pedal's order holds: the expression pedal comes first, and the
        // snapshot knob keeps its values.
        let mut q = preset(&c, 2).with_snapshots_for_tests(2);
        let own = q.put_on_snapshots(0, 1, Value::F32(0.0), Value::F32(1.0));
        let own_before = q.snapshot_controlled();
        assert!(own && !own_before.is_empty(), "the toy preset has a knob on snapshots to protect");
        let pl = plan("", &[assign(0, 1, None, None)], &[], &q, &ctx(&c, false)).unwrap();
        apply(&pl, &mut q, &ctx(&c, false)).unwrap();
        assert_eq!(q.snapshot_controlled(), own_before, "snapshot values survive");
        let order: Vec<i64> = q.controllers().iter().map(|x| x.controller).collect();
        assert!(order.windows(2).all(|w| w[0] <= w[1]), "{order:?}");
        // The same knob cannot get a second controller.
        assert!(plan("", &[assign(0, 2, None, None)], &[], &p, &ctx(&c, false)).is_err());
        // Undo takes it off again.
        for ch in &undo {
            apply_change(&mut p, &ctx(&c, false), ch, &mut Vec::new()).unwrap();
        }
        assert!(p.controllers().is_empty());
    }

    #[test]
    fn an_expression_pedal_can_be_taken_off_and_put_back_by_undo() {
        let c = cat();
        let mut p = preset(&c, 2).with_snapshots_for_tests(2);
        let pl = plan("", &[assign(0, 1, Some(0.2), Some(0.7))], &[], &p, &ctx(&c, false)).unwrap();
        apply(&pl, &mut p, &ctx(&c, false)).unwrap();
        let off = Op::UnassignExp { slot: 0, param: "Drive".into(), cab: false };
        let pl = plan("", &[off], &[], &p, &ctx(&c, false)).unwrap();
        let (_, undo) = apply(&pl, &mut p, &ctx(&c, false)).unwrap();
        assert!(p.controllers().is_empty());
        for ch in &undo {
            apply_change(&mut p, &ctx(&c, false), ch, &mut Vec::new()).unwrap();
        }
        let back = p.controllers();
        assert_eq!((back.len(), back[0].controller), (1, 1));
        assert!(
            plan("", &[Op::UnassignExp { slot: 0, param: "Mode".into(), cab: false }], &[], &p, &ctx(&c, false)).is_err(),
            "no controller there"
        );
    }

    #[test]
    fn a_pedal_number_the_unit_does_not_have_is_refused_and_live_sends_the_pedals_own_commands() {
        let c = cat();
        let mut p = preset(&c, 2).with_snapshots_for_tests(2);
        assert!(plan("", &[assign(0, 9, None, None)], &[], &p, &ctx(&c, false)).is_err());
        let pl = plan("", &[assign(0, 1, Some(0.1), Some(0.8))], &[], &p, &ctx(&c, true)).unwrap();
        let (cmds, _) = apply(&pl, &mut p, &ctx(&c, true)).unwrap();
        assert_eq!(cmds.len(), 1, "one command that assigns, sets both ends and checks them");
        let Cmd::AssignExpression { controller, min, max, .. } = &cmds[0] else { panic!("not the expression command") };
        assert_eq!((*controller, min.as_f64(), max.as_f64()), (1, Some(0.1f32 as f64), Some(0.8f32 as f64)));
    }

    #[test]
    fn in_a_draft_a_full_path_can_swap_and_shift_like_the_window_does() {
        let c = cat();
        let p = two_blocks(&c, 0);
        assert_eq!(p.slots().iter().filter(|s| s.kind == Kind::Empty).count(), 0, "no empty place");
        let amp = p.slot_at(0).unwrap().model;
        let swap = Op::Move { slot: 0, to: 1, shift: false, reinsert: false };
        let pl = plan("", &[swap], &[], &p, &ctx(&c, false)).unwrap();
        let mut q = p.clone();
        let (cmds, _) = apply(&pl, &mut q, &ctx(&c, false)).unwrap();
        assert!(cmds.is_empty(), "a draft sends nothing");
        assert_eq!(q.slot_at(1).unwrap().model, amp);
        let shift = Op::Move { slot: 0, to: 1, shift: true, reinsert: false };
        let pl = plan("", &[shift], &[], &p, &ctx(&c, false)).unwrap();
        let mut q = p.clone();
        apply(&pl, &mut q, &ctx(&c, false)).unwrap();
        assert_eq!(q.slot_at(1).unwrap().model, amp);
        // On the pedal it is still refused: the window refuses it too.
        let swap = Op::Move { slot: 0, to: 1, shift: false, reinsert: false };
        assert!(plan("", &[swap], &[], &p, &ctx(&c, true)).is_err());
    }

    fn ctl(code: i64, wire: i64, index: usize, cc: i64, min: f32, max: f32) -> crate::devpreset::Ctl {
        let mut x = crate::devpreset::Ctl::knob(code, wire, index);
        (x.min, x.max, x.cc, x.snaps) = (Value::F32(min), Value::F32(max), cc, vec![None; 2]);
        x
    }

    #[test]
    fn the_preset_the_llm_reads_says_what_each_expression_pedal_footswitch_and_midi_cc_moves() {
        let c = cat();
        let mut p = preset(&c, 2).with_snapshots_for_tests(2);
        let none = preset_json(&p, &ctx(&c, false), "Mine", false);
        assert_eq!(none["controllers"], json!([]), "nothing is assigned yet");
        // An expression pedal with a range, through the same plan the assistant uses.
        let pl = plan("", &[assign(0, 1, Some(0.1), Some(0.8))], &[], &p, &ctx(&c, false)).unwrap();
        apply(&pl, &mut p, &ctx(&c, false)).unwrap();
        let pl = plan("", &[add("Test Amp", &[])], &[], &p, &ctx(&c, false)).unwrap();
        apply(&pl, &mut p, &ctx(&c, false)).unwrap();
        // The controller numbers of the unit the context names (the toy document has no way to say which unit it is).
        let hx_stomp = Ctx { cat: &c, unit: 2162694, live: false, measured: None };
        let fam = family_of_device(hx_stomp.unit);
        // A footswitch on the first amp's Output, a MIDI CC on the second amp's, and a knob on snapshots, which is not listed
        // here (its own entry says per_snapshot).
        let mut list = p.controllers();
        list.push(ctl(fam.snapshots_ctrl, 0, 1, 4, 0.0, 1.0));
        list.push(ctl(fam.fs_first + 2, 0, 2, 4, -5.0, 5.0));
        list.push(ctl(fam.midi_ctrl, 1, 2, 11, -10.0, 10.0));
        list.sort_by_key(|x| (x.controller, x.wire, x.index));
        p.set_controllers(&list);
        let j = preset_json(&p, &hx_stomp, "Mine", false);
        let list = j["controllers"].as_array().unwrap();
        let by = |source: &str| list.iter().find(|e| e["source"] == source).unwrap_or_else(|| panic!("{source} in {list:?}"));
        let exp = by("EXP 1");
        assert_eq!((exp["effect"].as_str(), exp["knob"].as_str(), exp["slot"].as_i64()), (Some("Test Amp"), Some("Drive"), Some(0)));
        assert_eq!((exp["from"].as_str(), exp["to"].as_str()), (Some("10 %"), Some("80 %")), "{exp}");
        assert!((exp["from_value"].as_f64().unwrap() - 0.1).abs() < 1e-6 && (exp["to_value"].as_f64().unwrap() - 0.8).abs() < 1e-6);
        let fs = by("FS 3");
        assert_eq!((fs["knob"].as_str(), fs["from"].as_str(), fs["to"].as_str()), (Some("Output"), Some("-5.0 dB"), Some("5.0 dB")));
        let midi = by("MIDI CC 11");
        assert_eq!(
            (midi["knob"].as_str(), midi["from"].as_str(), midi["to"].as_str()),
            (Some("Output"), Some("-10.0 dB"), Some("10.0 dB"))
        );
        assert_eq!(list.len(), 3, "the snapshot knob is not listed: {list:?}");
    }

    /// The toy document with a table of assignments big enough for any unit.
    fn with_room(mut p: DevicePreset) -> DevicePreset {
        if let Some(t) = p.tone.get_mut(4) {
            *t = Value::Array((0..24).map(|_| Value::Nil).collect(), crate::msgpack::AUTO);
        }
        p
    }

    fn on_off_cc(slot: usize, cc: Option<u8>) -> Op {
        Op::OnOffCc { slot, cc }
    }

    #[test]
    fn a_block_goes_on_a_midi_cc_and_off_again_and_undo_puts_it_back() {
        let c = cat();
        let mut p = with_room(preset(&c, 2).with_snapshots_for_tests(2));
        let pl = plan("", &[on_off_cc(0, Some(102))], &[], &p, &ctx(&c, false)).unwrap();
        assert!(pl.lines.iter().any(|l| l.contains("MIDI CC 102 turns it on and off")), "{:?}", pl.lines);
        assert!(pl.approvals.is_empty(), "the access level asks, not the plan");
        let (_, undo) = apply(&pl, &mut p, &ctx(&c, false)).unwrap();
        assert_eq!(p.block_cc(0), Some(102));
        // Another number replaces it; the same number, or none when it has none, is refused.
        assert!(plan("", &[on_off_cc(0, Some(102))], &[], &p, &ctx(&c, false)).unwrap_err().contains("already"));
        let pl = plan("", &[on_off_cc(0, Some(103))], &[], &p, &ctx(&c, false)).unwrap();
        let (_, undo2) = apply(&pl, &mut p, &ctx(&c, false)).unwrap();
        assert_eq!((p.block_cc(0), p.controllers().len()), (Some(103), 1));
        for ch in &undo2 {
            apply_change(&mut p, &ctx(&c, false), ch, &mut Vec::new()).unwrap();
        }
        assert_eq!(p.block_cc(0), Some(102));
        for ch in &undo {
            apply_change(&mut p, &ctx(&c, false), ch, &mut Vec::new()).unwrap();
        }
        assert_eq!(p.block_cc(0), None);
        assert!(plan("", &[on_off_cc(0, None)], &[], &p, &ctx(&c, false)).unwrap_err().contains("not on and off"));
        // An empty slot has nothing to switch.
        assert!(plan("", &[on_off_cc(2, Some(5))], &[], &p, &ctx(&c, false)).is_err());
    }

    #[test]
    fn a_live_midi_cc_sends_the_one_command_that_rewrites_the_edit_buffer_and_a_draft_sends_nothing() {
        let c = cat();
        let mut p = with_room(preset(&c, 2).with_snapshots_for_tests(2));
        let pl = plan("", &[on_off_cc(0, Some(7))], &[], &p, &ctx(&c, true)).unwrap();
        let (cmds, _) = apply(&pl, &mut p, &ctx(&c, true)).unwrap();
        assert!(matches!(cmds.as_slice(), [Cmd::SetBlockCc { block: 0, cc: Some(7) }]), "{}", cmds.len());
        let mut q = with_room(preset(&c, 2).with_snapshots_for_tests(2));
        let pl = plan("", &[on_off_cc(0, Some(7))], &[], &q, &ctx(&c, false)).unwrap();
        assert!(apply(&pl, &mut q, &ctx(&c, false)).unwrap().0.is_empty());
    }

    fn on_midi(p: &mut DevicePreset, knob: usize, cc: i64) {
        let midi = family_of_device(p.guess_device()).midi_ctrl;
        let s = p.slots().into_iter().find(|s| s.kind == Kind::Block).unwrap();
        let mut ctl = crate::devpreset::Ctl::knob(midi, s.wire_block(), knob);
        (ctl.min, ctl.max, ctl.cc) = (Value::F32(0.32), Value::F32(0.68), cc);
        let mut list = p.controllers();
        list.push(ctl);
        p.set_controllers(&list);
    }

    fn unassign_cc(param: &str) -> Op {
        Op::UnassignCc { slot: 0, param: param.into(), cab: false }
    }

    #[test]
    fn a_knob_on_a_midi_cc_can_be_taken_off_and_undo_puts_it_back_with_its_number_and_range() {
        let c = cat();
        let mut p = with_room(preset(&c, 2).with_snapshots_for_tests(2));
        on_midi(&mut p, 0, 11);
        let pl = plan("", &[unassign_cc("Drive")], &[], &p, &ctx(&c, false)).unwrap();
        assert!(pl.lines.iter().any(|l| l.contains("off its MIDI CC")), "{:?}", pl.lines);
        let (_, undo) = apply(&pl, &mut p, &ctx(&c, false)).unwrap();
        assert!(p.controllers().is_empty());
        for ch in &undo {
            apply_change(&mut p, &ctx(&c, false), ch, &mut Vec::new()).unwrap();
        }
        let back = p.controllers();
        assert_eq!((back.len(), back[0].cc, back[0].index), (1, 11, 0));
        assert_eq!(
            (back[0].min.as_f64().map(|x| (x * 100.0).round()), back[0].max.as_f64().map(|x| (x * 100.0).round())),
            (Some(32.0), Some(68.0))
        );
        // A knob with no controller has nothing to take off.
        assert!(plan("", &[unassign_cc("Mode")], &[], &p, &ctx(&c, false)).is_err());
    }

    #[test]
    fn taking_a_knob_off_a_midi_cc_leaves_expression_pedals_alone_and_live_sends_one_command() {
        let c = cat();
        let mut p = with_room(preset(&c, 2).with_snapshots_for_tests(2));
        let pl = plan("", &[assign(0, 1, None, None)], &[], &p, &ctx(&c, false)).unwrap();
        apply(&pl, &mut p, &ctx(&c, false)).unwrap();
        let e = plan("", &[unassign_cc("Drive")], &[], &p, &ctx(&c, false)).and_then(|pl| apply(&pl, &mut p, &ctx(&c, false)).map(|_| pl));
        assert!(e.is_err(), "an expression assignment is not a MIDI one");
        assert_eq!(p.controllers().len(), 1);
        let mut q = with_room(preset(&c, 2).with_snapshots_for_tests(2));
        on_midi(&mut q, 0, 11);
        let pl = plan("", &[unassign_cc("Drive")], &[], &q, &ctx(&c, true)).unwrap();
        let (cmds, _) = apply(&pl, &mut q, &ctx(&c, true)).unwrap();
        assert!(matches!(cmds.as_slice(), [Cmd::UnassignController { block: 0, index: 0, .. }]), "{}", cmds.len());
    }

    fn assign_cc(cc: u8, min: Option<f64>, max: Option<f64>) -> Op {
        Op::AssignCc { slot: 0, param: "Drive".into(), cab: false, cc, min, max }
    }

    #[test]
    fn a_knob_goes_on_a_midi_cc_its_number_and_range_change_and_undo_puts_back_exactly_what_was_there() {
        let c = cat();
        let mut p = with_room(preset(&c, 2).with_snapshots_for_tests(2));
        let pl = plan("", &[assign_cc(11, Some(0.2), Some(0.7))], &[], &p, &ctx(&c, false)).unwrap();
        assert!(pl.lines.iter().any(|l| l.contains("MIDI CC 11")), "{:?}", pl.lines);
        let (_, undo) = apply(&pl, &mut p, &ctx(&c, false)).unwrap();
        let list = p.controllers();
        assert_eq!((list.len(), list[0].cc, list[0].index), (1, 11, 0));
        // The same knob again: its number and range change in place, still one assignment.
        let pl = plan("", &[assign_cc(12, Some(0.3), Some(0.6))], &[], &p, &ctx(&c, false)).unwrap();
        let (_, undo2) = apply(&pl, &mut p, &ctx(&c, false)).unwrap();
        let now = p.controllers();
        assert_eq!((now.len(), now[0].cc), (1, 12));
        assert_eq!(now[0].min.as_f64().map(|x| (x * 100.0).round()), Some(30.0));
        for ch in &undo2 {
            apply_change(&mut p, &ctx(&c, false), ch, &mut Vec::new()).unwrap();
        }
        let back = p.controllers();
        assert_eq!((back.len(), back[0].cc), (1, 11));
        assert_eq!(
            (back[0].min.as_f64().map(|x| (x * 100.0).round()), back[0].max.as_f64().map(|x| (x * 100.0).round())),
            (Some(20.0), Some(70.0))
        );
        for ch in &undo {
            apply_change(&mut p, &ctx(&c, false), ch, &mut Vec::new()).unwrap();
        }
        assert!(p.controllers().is_empty());
    }

    #[test]
    fn a_knob_on_another_controller_is_refused_not_replaced_and_live_sends_one_checked_command() {
        let c = cat();
        let mut p = with_room(preset(&c, 2).with_snapshots_for_tests(2));
        let pl = plan("", &[assign(0, 1, None, None)], &[], &p, &ctx(&c, false)).unwrap();
        apply(&pl, &mut p, &ctx(&c, false)).unwrap();
        let r =
            plan("", &[assign_cc(11, None, None)], &[], &p, &ctx(&c, false)).and_then(|pl| apply(&pl, &mut p, &ctx(&c, false)).map(|_| ()));
        assert!(r.unwrap_err().contains("expression pedal"), "the reason names the other controller");
        assert_eq!(p.controllers()[0].controller, 1, "the expression assignment is untouched");
        let mut q = with_room(preset(&c, 2).with_snapshots_for_tests(2));
        let pl = plan("", &[assign_cc(11, Some(0.2), Some(0.7))], &[], &q, &ctx(&c, true)).unwrap();
        let (cmds, _) = apply(&pl, &mut q, &ctx(&c, true)).unwrap();
        assert!(matches!(cmds.as_slice(), [Cmd::AssignKnobCc { block: 0, index: 0, cc: 11, .. }]), "{}", cmds.len());
        // Changing only the number sends only the number.
        let pl = plan("", &[assign_cc(12, Some(0.2), Some(0.7))], &[], &q, &ctx(&c, true)).unwrap();
        let (cmds, _) = apply(&pl, &mut q, &ctx(&c, true)).unwrap();
        assert!(matches!(cmds.as_slice(), [Cmd::AssignKnobCc { cc: 12, .. }]), "{}", cmds.len());
    }
}
