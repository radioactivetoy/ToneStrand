//! Snapshots: a block's on/off per snapshot, copying one, and showing one offline.

use super::*;

impl DevicePreset {
    /// A block's on/off in one snapshot (snapshot entry 3, indexed by the slot's wire number).
    pub fn set_snapshot_enabled(&mut self, snapshot: usize, wire: usize, on: bool) {
        if let Some(Value::Array(snaps, _)) = self.tone.at_mut(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS]) {
            if let Some(Value::Array(entry, _)) =
                snaps.get_mut(snapshot).and_then(|s| s.get_mut(3)).and_then(Value::as_array_mut).and_then(|t| t.get_mut(wire))
            {
                if let Some(Value::Bool(b)) = entry.get_mut(1) {
                    *b = on;
                }
            }
        }
    }

    /// Make snapshot `to` hold the same knob values and on/offs as snapshot `from` (its name stays).
    pub fn copy_snapshot_states(&mut self, from: usize, to: usize) -> bool {
        let Some(Value::Array(snaps, _)) = self.tone.at_mut(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS]) else { return false };
        if from == to || from >= snaps.len() || to >= snaps.len() {
            return false;
        }
        let Value::Array(src_items, _) = &snaps[from] else { return false };
        let src: Vec<(usize, Value)> = [2usize, 3].into_iter().filter_map(|f| src_items.get(f).cloned().map(|v| (f, v))).collect();
        let Value::Array(dst, _) = &mut snaps[to] else { return false };
        for (f, v) in src {
            if f < dst.len() {
                dst[f] = v;
            }
        }
        true
    }

    /// Knobs on snapshots whose value in the knob is not the one stored for the snapshot the preset is on:
    /// (wire, knob, cab, value in the knob, value stored for the current snapshot). The pedal's own saves keep the two
    /// equal; a preset with a difference plays the knob's value until another snapshot is picked, and the stored one
    /// after.
    pub fn snapshot_value_mismatches(&self) -> Vec<(i64, usize, bool, Value, Value)> {
        let cur = self.current_snapshot();
        let fam = crate::snapshots::family_of_device(self.guess_device());
        self.controllers()
            .into_iter()
            .filter(|c| c.kind == 0 && c.controller == fam.snapshots_ctrl)
            .filter_map(|c| {
                let (_, stored) = c.snaps.get(cur).cloned().flatten()?;
                let now = self.knob_value(c.wire, c.index, c.cab)?;
                let differs = match (now.as_f64(), stored.as_f64()) {
                    (Some(a), Some(b)) => (a - b).abs() > 1e-4 * (1.0 + a.abs().max(b.abs())),
                    _ => stored != Value::Nil && now != stored,
                };
                differs.then_some((c.wire, c.index, c.cab, now, stored))
            })
            .collect()
    }

    /// Show another snapshot of a document that is not on the pedal: its blocks' on/off, the values of knobs
    /// on snapshots and footswitches, and its own Command Center values. Knobs on an expression pedal or MIDI
    /// follow the controller, so they stay. The tempo stays too.
    pub fn show_snapshot(&mut self, index: usize) -> bool {
        if index >= self.snapshot_names().len() {
            return false;
        }
        let Some(cur) = self.tone.at_mut(&[key::SNAPSHOT_SECTION, 6]) else { return false };
        *cur = Value::int(index as i64);
        let slots = self.slots();
        for s in &slots {
            // A merge's entry is unused (it is always on).
            if !matches!(s.kind, Kind::Block | Kind::Split) {
                continue;
            }
            let wire = (20 * s.path + s.position as i64).max(0) as usize;
            if let Some(on) = self.snapshot_enabled(index, wire) {
                self.set_enabled(s.path, s.position, on);
            }
        }
        let fam = crate::snapshots::family_of_device(self.guess_device());
        for c in self.controllers() {
            let recalled = c.controller == fam.snapshots_ctrl || (fam.fs_first..fam.fs_first + fam.fs_count).contains(&c.controller);
            let trails = matches!(c.raw.get(6).and_then(|t| t.get(41)), Some(Value::Bool(true)));
            if c.kind != 0 || trails || !recalled {
                continue;
            }
            let Some((_, value)) = c.snaps.get(index).cloned().flatten() else { continue };
            let Some(s) = slots.iter().find(|s| 20 * s.path + s.position as i64 == c.wire) else { continue };
            if value == Value::Nil {
                continue;
            }
            if c.cab {
                self.set_paired_value(s.path, s.position, c.index, value);
            } else {
                self.set_value(s.path, s.position, c.index, value);
            }
        }
        for slot in 0..self.command_count() {
            if let Some(args) = self.snapshot_command_args(index, slot) {
                self.set_command_values(index, slot, &args);
            }
        }
        true
    }

    /// A block's on/off in one snapshot, if stored.
    pub fn snapshot_enabled(&self, snapshot: usize, wire: usize) -> Option<bool> {
        let snaps = self.tone.at(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS])?.as_array()?;
        let entry = snaps.get(snapshot)?.get(3)?.as_array()?.get(wire)?.as_array()?;
        match entry.get(1)? {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub(super) fn set_snapshot_bypass_all(&mut self, path: i64, position: usize, on: bool) {
        let wire = (20 * path + position as i64).max(0) as usize;
        if let Some(Value::Array(snaps, _)) = self.tone.at_mut(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS]) {
            for snap in snaps {
                if let Some(Value::Array(entry, _)) = snap.get_mut(3).and_then(Value::as_array_mut).and_then(|t| t.get_mut(wire)) {
                    if let Some(Value::Bool(b)) = entry.get_mut(1) {
                        *b = on;
                    }
                }
            }
        }
    }
}
