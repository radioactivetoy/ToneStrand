//! Controller assignments, footswitch assignments and the knob values snapshots keep for them.

use super::*;

/// One controller assignment of a pedal preset (tone key 4), with the values each
/// snapshot keeps for it (each snapshot's field 2).
#[derive(Clone, Debug)]
pub struct Ctl {
    /// Controller number (EXP 1 = 1, footswitches from `fs_first`, snapshots, MIDI CC...).
    pub controller: i64,
    /// 0 a knob, 1 a global setting, 2 a block's on/off (only knobs are edited here).
    pub kind: i64,
    /// The slot's wire number (`20 * path + slot`).
    pub wire: i64,
    /// Which knob, in the pedal's order; and whether it's the paired cab's.
    pub index: usize,
    pub cab: bool,
    pub min: Value,
    pub max: Value,
    pub cc: i64,
    pub snapshot_disable: bool,
    /// The record as read, so fields this app doesn't edit stay as they were.
    pub(super) raw: Value,
    /// Per snapshot: (footswitch on, value), when stored.
    pub snaps: Vec<Option<(bool, Value)>>,
}

impl Ctl {
    /// A new knob assignment with no range, CC or snapshot values yet; set those next.
    pub fn knob(controller: i64, wire: i64, index: usize) -> Ctl {
        Ctl {
            controller,
            kind: 0,
            wire,
            index,
            cab: false,
            min: Value::Nil,
            max: Value::Nil,
            cc: 0,
            snapshot_disable: false,
            raw: Value::Nil,
            snaps: Vec::new(),
        }
    }
}

/// A knob under snapshot control: (wire, knob, cab) and its value in every snapshot (`None` where none is stored).
pub type SnapshotKnob = ((i64, usize, bool), Vec<Option<Value>>);

/// How many knob assignments a preset holds (each snapshot has this many value records).
const MAX_ASSIGNMENTS: usize = 64;

/// The field of the snapshot section that says how many assignments the controller table holds.
const SNAPSHOT_ASSIGNMENTS: i64 = 8;

/// A footswitch record while sorting: (primary flag, kind order, ordinal) and the record.
pub(super) type FootswitchEntry = ((i64, i64, i64), Vec<(i64, Value)>);

impl DevicePreset {
    /// Put a knob (not the paired cab's) on snapshots, every snapshot keeping the value it has now, so a change
    /// made next belongs to the current one alone. False when there is nothing to do: one snapshot only, the
    /// knob is on a controller already, or the preset has no room for another assignment.
    pub fn put_on_snapshots(&mut self, wire: i64, index: usize, min: Value, max: Value) -> bool {
        let snapshots = self.snapshot_names().len();
        let mut list = self.controllers();
        let taken = list.iter().any(|c| c.kind == 0 && c.wire == wire && c.index == index && !c.cab);
        let Some(now) = self.knob_value(wire, index, false) else { return false };
        if snapshots < 2 || taken || list.len() >= MAX_ASSIGNMENTS {
            return false;
        }
        let fam = crate::snapshots::family_of_device(self.guess_device());
        let mut new = Ctl::knob(fam.snapshots_ctrl, wire, index);
        (new.min, new.max, new.cc, new.snaps) = (min, max, 4, vec![Some((false, now)); snapshots]);
        // The pedal's order: by controller, then slot, then knob.
        let at = list.iter().position(|c| (c.controller, c.wire, c.index) > (new.controller, wire, index)).unwrap_or(list.len());
        list.insert(at, new);
        self.set_controllers(&list);
        true
    }

    /// The knobs that have their own value in each snapshot: (wire, knob, cab) and the value in every snapshot
    /// (`None` where none is stored).
    pub fn snapshot_controlled(&self) -> Vec<SnapshotKnob> {
        let fam = crate::snapshots::family_of_device(self.guess_device());
        self.controllers()
            .into_iter()
            .filter(|c| c.kind == 0 && c.controller == fam.snapshots_ctrl)
            .map(|c| ((c.wire, c.index, c.cab), c.snaps.iter().map(|x| x.as_ref().map(|(_, v)| v.clone())).collect()))
            .collect()
    }

    /// How many controller assignments the preset holds, and how many it can hold (snapshot control, footswitches
    /// and expression pedals all count).
    pub fn assignment_room(&self) -> (usize, usize) {
        (self.controllers().len(), MAX_ASSIGNMENTS)
    }

    /// A knob a controller drives also has a value in each snapshot: keep the current one's up to date, so
    /// switching away and back shows what was set.
    pub(super) fn keep_in_snapshot(&mut self, path: i64, position: usize, cab: bool, index: usize, value: &Value) {
        let wire = 20 * path + position as i64;
        let orders: Vec<i64> = self
            .controllers_raw()
            .filter_map(|e| {
                let inner = e.get(1)?;
                let target = inner.get(6)?;
                let int = |v: Option<&Value>| v.and_then(Value::as_i64);
                let ours = int(inner.get(4)) == Some(0)
                    && int(inner.get(5)) == Some(wire)
                    && int(target.get(29)) == Some(index as i64)
                    && (int(target.get(28)).unwrap_or(0) != 0) == cab
                    && !matches!(target.get(41), Some(Value::Bool(true)));
                int(e.get(0)).filter(|_| ours)
            })
            .collect();
        if orders.is_empty() {
            return;
        }
        let cur = self.current_snapshot();
        let Some(Value::Array(snaps, _)) = self.tone.at_mut(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS]) else { return };
        let Some(Value::Array(records, _)) = snaps.get_mut(cur).and_then(|s| s.get_mut(2)) else { return };
        for rec in records.iter_mut() {
            let Value::Array(items, _) = rec else { continue };
            if !items.get(1).and_then(Value::as_i64).is_some_and(|t| orders.contains(&t)) {
                continue;
            }
            if let Some(v) = items.get_mut(2).filter(|v| **v != Value::Nil) {
                *v = super::like(v, value.clone());
            }
        }
    }

    /// Keep the snapshot section's count of assignments true to the table. The pedal goes by the number: with a
    /// wrong one it refuses every snapshot change.
    pub(super) fn count_assignments(&mut self) {
        let n = self.controllers_raw().count() as i64;
        if let Some(v) = self.tone.at_mut(&[key::SNAPSHOT_SECTION, SNAPSHOT_ASSIGNMENTS]) {
            *v = Value::int(n);
        }
    }

    /// The snapshot section's count of controller records and the real number of records, when they differ.
    pub fn assignment_count_mismatch(&self) -> Option<(i64, usize)> {
        let said = self.tone.at(&[key::SNAPSHOT_SECTION, SNAPSHOT_ASSIGNMENTS]).and_then(Value::as_i64)?;
        let real = self.controllers_raw().count();
        (said != real as i64).then_some((said, real))
    }

    /// What is wrong in how the controller table and the snapshots' stored values refer to each other (empty when it is
    /// in order). The records' numbers are only ids: gaps are normal (the pedal gives a new record the lowest free one,
    /// and closes the entries up when one is taken off), and the table does not list the records in the entries' order.
    /// What the pedal needs: the snapshot section counts the records; in every snapshot the entries come first, one
    /// for each of the records that has values (no more, none twice, none for a number the table does not have), and
    /// after them only empty ones (number 13 or 64). The pedal recalls as many entries as the count says and they have
    /// to be the records': a number it cannot match leaves later knobs on the values of the first snapshot, and a
    /// count that is too high makes it refuse every snapshot change.
    pub fn controller_table_problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let Some(table) = self.tone.get(4).and_then(Value::as_array) else { return problems };
        // (record number, whether it has values in the snapshots: a block's on/off has none)
        let records: Vec<(i64, bool)> = table
            .iter()
            .filter_map(Value::as_array)
            .flatten()
            .filter_map(|e| Some((e.get(0).and_then(Value::as_i64)?, e.get(1)?.get(4).and_then(Value::as_i64) != Some(2))))
            .collect();
        let mut ids: Vec<i64> = records.iter().map(|r| r.0).collect();
        ids.sort_unstable();
        if ids.windows(2).any(|w| w[0] == w[1]) {
            problems.push("two records have the same number".to_owned());
        }
        if let Some((said, real)) = self.assignment_count_mismatch() {
            problems.push(format!("the snapshot section counts {said} records but the table holds {real}"));
        }
        let Some(Value::Array(snaps, _)) = self.tone.at(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS]) else { return problems };
        let is_empty_mark = |t: i64| matches!(t, 13 | 64) && !ids.contains(&t);
        for (n, snap) in snaps.iter().enumerate() {
            let entries: Vec<i64> = snap
                .get(2)
                .and_then(Value::as_array)
                .map(|a| a.iter().map(|r| r.as_array().and_then(|r| r.get(1)).and_then(Value::as_i64).unwrap_or(64)).collect())
                .unwrap_or_default();
            let used: Vec<i64> = entries.iter().copied().take_while(|t| !is_empty_mark(*t)).collect();
            let after: Vec<i64> = entries.iter().copied().skip(used.len()).filter(|t| !is_empty_mark(*t)).collect();
            let strays: Vec<i64> = used.iter().copied().filter(|t| !ids.contains(t)).collect();
            let mut missing: Vec<i64> = records.iter().filter(|r| r.1 && !used.contains(&r.0)).map(|r| r.0).collect();
            missing.sort_unstable();
            let mut twice: Vec<i64> = used.iter().copied().filter(|t| used.iter().filter(|u| *u == t).count() > 1).collect();
            twice.sort_unstable();
            twice.dedup();
            if !strays.is_empty() {
                problems.push(format!("snapshot {} holds entries for record numbers {strays:?}, which the table does not have", n + 1));
            }
            if !missing.is_empty() {
                problems.push(format!("snapshot {} has no entry for record(s) {missing:?}", n + 1));
            }
            if !twice.is_empty() {
                problems.push(format!("snapshot {} has two entries for record(s) {twice:?}", n + 1));
            }
            if !after.is_empty() {
                problems.push(format!("snapshot {} has entries {after:?} after the empty ones", n + 1));
            }
        }
        problems
    }

    /// The same preset with the table numbered 0, 1, 2, ..., the snapshots' entries laid out by those numbers (values
    /// found by the number they were stored under, entries of numbers the table does not have dropped) and the true
    /// count: `None` when nothing is wrong, so a preset in order (gaps in the numbers included) is never touched.
    pub fn with_consistent_table(&self) -> Option<DevicePreset> {
        if self.controller_table_problems().is_empty() {
            return None;
        }
        let mut fixed = self.clone();
        let list = fixed.controllers();
        fixed.set_controllers(&list);
        Some(fixed)
    }

    /// The records of the controller table (tone key 4).
    fn controllers_raw(&self) -> impl Iterator<Item = &Value> {
        self.tone.get(4).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_array).flatten()
    }
}

impl DevicePreset {
    /// Every controller assignment, in the pedal's own order.
    pub fn controllers(&self) -> Vec<Ctl> {
        let mut out: Vec<(i64, Ctl)> = Vec::new();
        let Some(table) = self.tone.get(4).and_then(Value::as_array) else { return Vec::new() };
        let snap_records: Vec<Vec<Value>> = self
            .tone
            .at(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS])
            .and_then(Value::as_array)
            .map(|s| s.iter().map(|x| x.get(2).and_then(Value::as_array).cloned().unwrap_or_default()).collect())
            .unwrap_or_default();
        for row in table.iter().filter_map(Value::as_array) {
            for e in row {
                let (Some(t), Some(inner)) = (e.get(0).and_then(Value::as_i64), e.get(1)) else { continue };
                let target = inner.get(6);
                let snaps = snap_records
                    .iter()
                    .map(|recs| {
                        recs.iter()
                            .filter_map(Value::as_array)
                            .find(|r| r.get(1).and_then(Value::as_i64) == Some(t))
                            .map(|r| (matches!(r.first(), Some(Value::Bool(true))), r.get(2).cloned().unwrap_or(Value::Nil)))
                    })
                    .collect();
                out.push((
                    t,
                    Ctl {
                        controller: inner.get(0).and_then(Value::as_i64).unwrap_or(0),
                        kind: inner.get(4).and_then(Value::as_i64).unwrap_or(0),
                        wire: inner.get(5).and_then(Value::as_i64).unwrap_or(0),
                        index: target.and_then(|x| x.get(29)).and_then(Value::as_i64).unwrap_or(0).max(0) as usize,
                        cab: target.and_then(|x| x.get(28)).and_then(Value::as_i64).unwrap_or(0) != 0,
                        min: inner.get(2).cloned().unwrap_or(Value::Nil),
                        max: inner.get(3).cloned().unwrap_or(Value::Nil),
                        cc: inner.get(1).and_then(Value::as_i64).unwrap_or(4),
                        snapshot_disable: matches!(inner.get(13), Some(Value::Bool(true))),
                        raw: inner.clone(),
                        snaps,
                    },
                ));
            }
        }
        out.sort_by_key(|(t, _)| *t);
        out.into_iter().map(|(_, c)| c).collect()
    }

    /// Write the controller list back: the table (tone key 4) and each snapshot's values,
    /// renumbering the assignments in list order.
    pub fn set_controllers(&mut self, list: &[Ctl]) {
        let Some(len) = self.tone.get(4).and_then(Value::as_array).map(|a| a.len()) else { return };
        let fmt = match self.tone.get(4) {
            Some(Value::Array(_, f)) => *f,
            _ => crate::msgpack::AUTO,
        };
        let mut table: Vec<Value> = vec![Value::Nil; len];
        for (t, c) in list.iter().enumerate() {
            let Some(row) = table.get_mut(c.controller.max(0) as usize) else { continue };
            let mut inner = match &c.raw {
                Value::Map(..) => c.raw.clone(),
                _ => Value::map(vec![
                    (0, Value::int(c.controller)),
                    (1, Value::int(c.cc)),
                    (2, c.min.clone()),
                    (3, c.max.clone()),
                    (4, Value::int(0)),
                    (5, Value::int(c.wire)),
                    (6, Value::map(vec![(28, Value::int(c.cab as i64)), (29, Value::int(c.index as i64)), (41, Value::Bool(false))])),
                    (7, Value::int(0)),
                    (13, Value::Bool(c.snapshot_disable)),
                ]),
            };
            for (k, v) in [
                (0, Value::int(c.controller)),
                (1, Value::int(c.cc)),
                (2, c.min.clone()),
                (3, c.max.clone()),
                (13, Value::Bool(c.snapshot_disable)),
            ] {
                if let Some(slot) = inner.get_mut(k) {
                    *slot = v;
                }
            }
            let rec = Value::map(vec![(0, Value::int(t as i64)), (1, inner)]);
            match row {
                Value::Array(items, _) => items.push(rec),
                _ => *row = Value::Array(vec![rec], crate::msgpack::AUTO),
            }
        }
        if let Some(slot) = self.tone.get_mut(4) {
            *slot = Value::Array(table, fmt);
        }
        self.count_assignments();
        if let Some(Value::Array(snaps, _)) = self.tone.at_mut(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS]) {
            for (s, snap) in snaps.iter_mut().enumerate() {
                let Some(Value::Array(old, f2)) = snap.get(2).cloned() else { continue };
                let blank = || Value::Array(vec![Value::Bool(false), Value::int(64), Value::Nil], crate::msgpack::AUTO);
                let mut recs: Vec<Value> = (0..old.len().max(64)).map(|_| blank()).collect();
                let mut p = 0;
                for (t, c) in list.iter().enumerate() {
                    if c.kind == 2 || p >= recs.len() {
                        continue;
                    }
                    let (on, v) = c.snaps.get(s).cloned().flatten().unwrap_or((false, Value::Nil));
                    recs[p] = Value::Array(vec![Value::Bool(on), Value::int(t as i64), v], crate::msgpack::AUTO);
                    p += 1;
                }
                if let Some(slot) = snap.get_mut(2) {
                    *slot = Value::Array(recs, f2);
                }
            }
        }
    }

    /// Take a slot's knobs off their controllers and footswitches (its on/off assignment stays). For a slot
    /// that gets another effect: the old one's knob numbers mean nothing there.
    pub fn drop_knob_controllers(&mut self, wire: i64) {
        let list = self.controllers();
        let kept: Vec<Ctl> = list.iter().filter(|c| !(c.kind == 0 && c.wire == wire)).cloned().collect();
        if kept.len() != list.len() {
            self.set_controllers(&kept);
        }
        let is_knob = |r: &Value| {
            r.get(11).is_some_and(|i| i.get(0).and_then(Value::as_i64) == Some(2) && i.get(8).and_then(Value::as_i64) == Some(wire))
        };
        if let Some(Value::Array(table, _)) = self.tone.at_mut(&[3, 8]) {
            for sw in table.iter_mut() {
                if let Value::Array(recs, _) = sw {
                    if recs.iter().any(is_knob) {
                        recs.retain(|r| !is_knob(r));
                        if recs.is_empty() {
                            *sw = Value::Nil;
                        }
                    }
                }
            }
        }
    }

    /// Put one slot back as it is in `from`, an earlier copy of this preset: the effect with its knobs, its
    /// on/off in each snapshot, its knobs' controllers with their snapshot values, and its footswitches.
    /// Everything else stays as it is now. False when either copy has no such slot.
    pub fn restore_block(&mut self, from: &DevicePreset, path: i64, position: usize) -> bool {
        let wire = 20 * path + position as i64;
        let Some(old) = from.tone.at(&[path, key::SLOTS]).and_then(Value::as_array).and_then(|a| a.get(position)).cloned() else {
            return false;
        };
        let Some(slot) = self.slot_mut(path, position) else { return false };
        *slot = old;
        for s in 0..self.snapshot_names().len() {
            if let Some(on) = from.snapshot_enabled(s, wire.max(0) as usize) {
                self.set_snapshot_enabled(s, wire.max(0) as usize, on);
            }
        }
        let theirs = |c: &Ctl| c.kind != 1 && c.wire == wire;
        let now = self.controllers();
        let then: Vec<Ctl> = from.controllers().into_iter().filter(|c| theirs(c)).collect();
        if now.iter().any(theirs) || !then.is_empty() {
            let mut list: Vec<Ctl> = now.into_iter().filter(|c| !theirs(c)).collect();
            for c in then {
                let order = (c.controller, c.wire, c.index);
                let at = list.iter().position(|x| (x.controller, x.wire, x.index) > order).unwrap_or(list.len());
                list.insert(at, c);
            }
            self.set_controllers(&list);
        }
        let ours = |r: &Value| r.get(11).and_then(|i| i.get(8)).and_then(Value::as_i64) == Some(wire);
        let old_switches = from.tone.at(&[3, 8]).and_then(Value::as_array).cloned().unwrap_or_default();
        if let Some(Value::Array(table, _)) = self.tone.at_mut(&[3, 8]) {
            for (n, sw) in table.iter_mut().enumerate() {
                let had: Vec<Value> =
                    old_switches.get(n).and_then(Value::as_array).into_iter().flatten().filter(|r| ours(r)).cloned().collect();
                let has: Vec<Value> = sw.as_array().into_iter().flatten().filter(|r| ours(r)).cloned().collect();
                if had == has {
                    continue;
                }
                let mut recs: Vec<Value> = sw.as_array().into_iter().flatten().filter(|r| !ours(r)).cloned().collect();
                recs.extend(had);
                *sw = match (&*sw, recs.is_empty()) {
                    (_, true) => Value::Nil,
                    (Value::Array(_, f), false) => Value::Array(recs, *f),
                    _ => Value::Array(recs, crate::msgpack::AUTO),
                };
            }
        }
        self.sync_split_active(path);
        true
    }

    /// The MIDI CC (0 to 127) that switches a slot on and off, if any.
    pub fn block_cc(&self, wire: i64) -> Option<i64> {
        let midi = crate::snapshots::family_of_device(self.guess_device()).midi_ctrl;
        self.controllers().into_iter().find(|c| c.kind == 2 && c.wire == wire && c.controller == midi).map(|c| c.cc)
    }

    /// Put a block's on/off on a MIDI CC (`Some(cc)`), or take it off (`None`); any other on/off-by-CC assignment of the block
    /// goes. The record is the pedal's own (seen in its saves: `{0: MIDI controller, 1: cc, 2: nil, 3: nil, 4: 2, 5: wire, 9: 5,
    /// 10: 300, 11: false, 12: 0}`; what fields 9 to 12 mean is not known, they are written as the pedal writes them), in the
    /// pedal's order (by controller, then slot). False when the document has no table of assignments or no room for one more.
    ///
    /// Taken from Brock Henry's `set_block_cc` in https://github.com/entropical/ToneStrand (commit 5b8c11a, GPL-3.0).
    pub fn set_block_cc(&mut self, wire: i64, cc: Option<i64>) -> bool {
        let midi = crate::snapshots::family_of_device(self.guess_device()).midi_ctrl;
        if self.tone.get(4).and_then(Value::as_array).is_none_or(|t| t.len() <= midi.max(0) as usize) {
            return false;
        }
        let mut list: Vec<Ctl> =
            self.controllers().into_iter().filter(|c| !(c.kind == 2 && c.wire == wire && c.controller == midi)).collect();
        if let Some(cc) = cc {
            if list.len() >= MAX_ASSIGNMENTS {
                return false;
            }
            let raw = Value::map(vec![
                (0, Value::int(midi)),
                (1, Value::int(cc)),
                (2, Value::Nil),
                (3, Value::Nil),
                (4, Value::int(2)),
                (5, Value::int(wire)),
                (9, Value::int(5)),
                (10, Value::int(300)),
                (11, Value::Bool(false)),
                (12, Value::int(0)),
            ]);
            let new = Ctl {
                controller: midi,
                kind: 2,
                wire,
                index: 0,
                cab: false,
                min: Value::Nil,
                max: Value::Nil,
                cc,
                snapshot_disable: false,
                raw,
                snaps: Vec::new(),
            };
            let at = list.iter().position(|c| (c.controller, c.wire) > (midi, wire)).unwrap_or(list.len());
            list.insert(at, new);
        }
        self.set_controllers(&list);
        true
    }

    /// The footswitch (1-based) that switches a slot on and off, if any (tone key 3).
    pub fn block_footswitch(&self, wire: i64) -> Option<usize> {
        let table = self.tone.at(&[3, 8])?.as_array()?;
        table
            .iter()
            .position(|sw| {
                sw.as_array().is_some_and(|recs| {
                    recs.iter().any(|r| {
                        r.get(11)
                            .is_some_and(|i| i.get(0).and_then(Value::as_i64) == Some(1) && i.get(8).and_then(Value::as_i64) == Some(wire))
                    })
                })
            })
            .map(|i| i + 1)
    }

    /// Put a slot's on/off on a footswitch (1-based), or take it off (None).
    pub fn set_block_footswitch(&mut self, wire: i64, fs: Option<usize>, label: &str, enabled: bool) {
        let Some(Value::Array(table, _)) = self.tone.at_mut(&[3, 8]) else { return };
        let is_this = |r: &Value| {
            r.get(11).is_some_and(|i| i.get(0).and_then(Value::as_i64) == Some(1) && i.get(8).and_then(Value::as_i64) == Some(wire))
        };
        // The record it had, so a move to another footswitch keeps its LED colour, label and momentary flag.
        let mut old: Option<Value> = None;
        for sw in table.iter_mut() {
            if let Value::Array(recs, _) = sw {
                if old.is_none() {
                    old = recs.iter().find(|r| is_this(r)).cloned();
                }
                recs.retain(|r| !is_this(r));
                if recs.is_empty() {
                    *sw = Value::Nil;
                }
            }
        }
        if let Some(n) = fs.filter(|n| *n >= 1 && *n <= table.len()) {
            let label: String = label.chars().filter(|c| (' '..='~').contains(c)).take(16).collect();
            let rec = if let Some(mut rec) = old {
                if let Some(inner) = rec.get_mut(11) {
                    if let Some(v) = inner.get_mut(7) {
                        *v = Value::Bool(enabled);
                    }
                }
                rec
            } else {
                Value::map(vec![
                    (10, Value::int(0)),
                    (
                        11,
                        Value::map(vec![
                            (0, Value::int(1)),
                            (5, Value::str(&format!("{label}\0"))),
                            (6, Value::int(0)),
                            (7, Value::Bool(enabled)),
                            (8, Value::int(wire)),
                            (2, Value::int(0)),
                        ]),
                    ),
                    (12, Value::Bool(false)),
                    (13, Value::Bool(false)),
                    (14, Value::str("\0")),
                    (15, Value::Bool(false)),
                    (16, Value::int(0)),
                ])
            };
            let sw = &mut table[n - 1];
            match sw {
                Value::Array(recs, _) => recs.push(rec),
                _ => *sw = Value::Array(vec![rec], crate::msgpack::AUTO),
            }
        }
        // Keep each switch's records numbered in order (field 10).
        for sw in table.iter_mut() {
            if let Value::Array(recs, _) = sw {
                for (i, r) in recs.iter_mut().enumerate() {
                    if let Some(v) = r.get_mut(10) {
                        *v = Value::int(i as i64);
                    }
                }
            }
        }
    }

    /// The live value of a knob of a slot (for a new snapshot assignment).
    pub fn knob_value(&self, wire: i64, index: usize, cab: bool) -> Option<Value> {
        let s = self.slots().into_iter().find(|s| s.wire_block() == wire)?;
        if cab {
            self.paired_values(s.path, s.position).get(index).cloned()
        } else {
            s.values.get(index).cloned()
        }
    }
}
