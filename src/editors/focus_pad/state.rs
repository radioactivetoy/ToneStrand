//! What a pad remembers (puck, Revert, history), its ids, and what the knob grid learns from it.

use std::collections::BTreeMap;

use eframe::egui;
use tonestrand_core::focus::{FocusModel, Located, GHOST_MAX_ERROR};

use crate::devpreset::SlotView;
use crate::msgpack::Value;

use super::values::{same, same_vals, Vals};

/// One knob of the grid: its value index, whether Focus moves it, and whether it differs from before the first pad gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::editors) struct KnobSlot {
    pub index: usize,
    pub moved: bool,
    pub changed: bool,
}

/// The knobs in the order to show them: the ones Focus moves first, then the rest, each in its normal order. With no `focus`
/// indices (Knobs mode) every knob counts as moved and the order is the normal one. `changed` is set for a knob whose current
/// value differs from the one in `originals` (none before the first gesture and after Revert).
pub(in crate::editors) fn knob_order(n: usize, focus: &[usize], originals: &[(usize, Value)], current: &[Value]) -> Vec<KnobSlot> {
    let slot = |index: usize, moved: bool| KnobSlot {
        index,
        moved,
        changed: originals.iter().any(|(i, v)| *i == index && current.get(index).is_some_and(|c| !same(c, v))),
    };
    if focus.is_empty() {
        return (0..n).map(|i| slot(i, true)).collect();
    }
    let first = (0..n).filter(|i| focus.contains(i)).map(|i| slot(i, true));
    let rest = (0..n).filter(|i| !focus.contains(i)).map(|i| slot(i, false));
    first.chain(rest).collect()
}

/// A pad's memory (puck, Revert, Undo) belongs to one snapshot, so it never writes one snapshot's values into another.
/// It belongs to one document too (`doc`), so two tabs with the same effect in the same place never share it.
pub(in crate::editors) fn pad_id(doc: u64, s: &SlotView, symbol: &str, snapshot: usize) -> egui::Id {
    egui::Id::unique(("focus-pad", doc, s.path, s.position, symbol, snapshot))
}

/// The same for a .hlx file's block.
pub(in crate::editors) fn hlx_pad_id(doc: u64, file_name: &str, dsp: &str, key: &str, symbol: &str, snapshot: usize) -> egui::Id {
    egui::Id::unique(("focus-pad-hlx", doc, file_name, dsp, key, symbol, snapshot))
}

/// What the knob grid beside the pad needs: the knobs the pad moves and the values before its first gesture.
pub(in crate::editors) fn knobs_for(ctx: &egui::Context, id: egui::Id, model: &FocusModel) -> super::super::FocusKnobs {
    let st: PadState = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    super::super::FocusKnobs { moved: model.params.iter().map(|p| p.index).collect(), originals: st.originals }
}

/// One undoable step: the values of all Focus parameters before and after one gesture (a drag, a click, Centre, Revert).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Step {
    pub(super) before: Vals,
    pub(super) after: Vals,
}

/// The pad's own undo and redo (the live preset has none of its own), per block per session.
#[derive(Clone, Debug, Default)]
pub(super) struct History {
    pub(super) undo: Vec<Step>,
    pub(super) redo: Vec<Step>,
}

/// The most steps kept.
const HISTORY_MAX: usize = 100;

impl History {
    /// A finished gesture. A gesture that changed nothing is not a step; a new step drops what could be redone.
    pub(super) fn push(&mut self, step: Step) -> bool {
        if same_vals(&step.before, &step.after) {
            return false;
        }
        self.undo.push(step);
        if self.undo.len() > HISTORY_MAX {
            self.undo.remove(0);
        }
        self.redo.clear();
        true
    }

    /// The values to go back to, and the step moves to the redo side.
    pub(super) fn undo(&mut self) -> Option<Vals> {
        let step = self.undo.pop()?;
        let before = step.before.clone();
        self.redo.push(step);
        Some(before)
    }

    pub(super) fn redo(&mut self) -> Option<Vals> {
        let step = self.redo.pop()?;
        let after = step.after.clone();
        self.undo.push(step);
        Some(after)
    }
}

/// What one block's pad remembers (in egui's temporary memory).
#[derive(Clone, Default)]
pub(super) struct PadState {
    /// The last known place of the puck (the preferred spot when the values are located again, so it does not jump).
    pub(super) pos: Option<(f64, f64)>,
    /// True while the values are exactly what the last gesture wrote: the solid puck. A knob turned since, a reload or an undo from
    /// outside makes it a ghost or nothing (see [`shown`]).
    pub(super) solid: bool,
    /// Where the current values sit on the pad, when they were last looked at.
    pub(super) located: Option<Located>,
    /// The values `located` was computed from, to find out when they change (as numbers: cheap to compare).
    pub(super) seen: Vec<(usize, f64)>,
    /// The block's values at the model's parameters before the first gesture of the session, for Revert.
    pub(super) originals: Vals,
    pub(super) history: History,
    /// The values when the current drag began.
    pub(super) drag_before: Option<Vals>,
    /// Values not yet sent to the pedal (newest per parameter).
    pub(super) pending: BTreeMap<usize, Value>,
    pub(super) last_flush: Option<f64>,
    /// The last value sent to the pedal for each parameter in this gesture, to skip changes too small to matter.
    pub(super) last_sent: BTreeMap<usize, Value>,
    /// Knobs just put on snapshots, for the pedal to be told before their new values.
    pub(super) assign: Vec<i64>,
    pub(super) started: bool,
}

/// What the pad shows for the puck.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Shown {
    /// A gesture put the values here: the solid puck.
    Solid(f64, f64),
    /// The values (set elsewhere, or saved from the pad) match a point of the pad: an outlined ring.
    Ghost(f64, f64),
    /// Set by hand: no puck; the closest point is only used to name the closest tone.
    Hand(f64, f64),
    Nothing,
}

/// What to show for the state of a pad (a pure rule, tested).
pub(super) fn shown(solid: bool, pos: Option<(f64, f64)>, located: Option<Located>) -> Shown {
    match (solid, pos, located) {
        (true, Some((x, y)), _) => Shown::Solid(x, y),
        (_, _, Some(l)) if l.error <= GHOST_MAX_ERROR => Shown::Ghost(l.x, l.y),
        (_, _, Some(l)) => Shown::Hand(l.x, l.y),
        _ => Shown::Nothing,
    }
}
