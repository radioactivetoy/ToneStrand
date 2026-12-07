//! What a pad steers: the `PadTarget` trait and a block of a pedal preset.

use tonestrand_core::focus::FocusValue;

use crate::device::Cmd;
use crate::devpreset::{DevicePreset, SlotView};
use crate::msgpack::Value;

use super::values::to_value;

/// The block a pad steers: a pedal preset's or an .hlx file's. Values are indexed as the pedal indexes a block's parameters.
pub(in crate::editors) trait PadTarget {
    fn values(&self) -> Vec<Value>;
    fn set(&mut self, index: usize, value: Value);
    /// The command that sends this value to the pedal (none for a file).
    fn command(&self, index: usize, value: Value) -> Option<Cmd>;
    /// Called before the pad changes a knob: put it on snapshots, so the change is the current snapshot's
    /// alone. True when it was newly put there. (An .hlx file does this after the change, in its editor.)
    fn put_on_snapshots(&mut self, _index: usize, _min: f64, _max: f64) -> bool {
        false
    }
    /// The command that does the same on the pedal.
    fn snapshots_command(&self, _indices: Vec<i64>) -> Option<Cmd> {
        None
    }
}

/// A block of a pedal preset.
pub(in crate::editors) struct DeviceTarget<'a> {
    pub preset: &'a mut DevicePreset,
    pub slot: &'a SlotView,
}

impl PadTarget for DeviceTarget<'_> {
    fn values(&self) -> Vec<Value> {
        self.preset.slot_at(self.slot.global).map(|x| x.values).unwrap_or_else(|| self.slot.values.clone())
    }

    fn set(&mut self, index: usize, value: Value) {
        self.preset.set_value(self.slot.path, self.slot.position, index, value);
    }

    fn command(&self, index: usize, value: Value) -> Option<Cmd> {
        Some(Cmd::SetParam { block: self.slot.wire_block(), path: 0, index: index as i64, value })
    }

    fn put_on_snapshots(&mut self, index: usize, min: f64, max: f64) -> bool {
        let Some(old) = self.values().get(index).cloned() else { return false };
        let bound = |x: f64| to_value(&old, FocusValue::Float(x));
        self.preset.put_on_snapshots(self.slot.wire_block(), index, bound(min), bound(max))
    }

    fn snapshots_command(&self, indices: Vec<i64>) -> Option<Cmd> {
        let controller = crate::snapshots::family_of_device(self.preset.guess_device()).snapshots_ctrl;
        Some(Cmd::SnapshotKnobs { block: self.slot.wire_block(), controller, indices })
    }
}
