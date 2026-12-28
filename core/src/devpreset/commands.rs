//! The Command Center: the pedal's command slots, their per-snapshot values and their .hlx import.

use super::*;

impl DevicePreset {
    // ------------------------------------------------------------ Command Center ---

    /// How many Command Center slots the document has (13 on an HX Stomp: Instant 1-6, FS 1-5,
    /// EXP 1, EXP 2), or 0 when it has none.
    pub fn command_count(&self) -> usize {
        self.tone.at(&[key::COMMANDS, 0]).and_then(Value::as_array).map_or(0, |a| a.len())
    }

    /// How many Command Center footswitches the document has (slots 6 on): the slot count less the six instants
    /// and the two pedals; a Helix has 12, with an EXP toe switch, three pedals and the Variax two after them.
    pub fn command_fs_count(&self) -> usize {
        match self.command_count() {
            0 => 0,
            24 => 12,
            n => n.saturating_sub(8),
        }
    }

    /// The command in a slot as (command id, its six arguments), or None when the slot is empty.
    /// The ids are the ones `.hlx` files use (14 HX Preset, 15 HX Snapshot, 18 MIDI CC ...).
    pub fn command(&self, slot: usize) -> Option<(i64, Vec<i64>)> {
        let row = self.tone.at(&[key::COMMANDS, 1])?.as_array()?.get(slot)?.as_array()?;
        // The type is in the list of ids; a row only repeats it for HX Preset (the pedal's own output
        // starts every other row with 0).
        let listed = self.tone.at(&[key::COMMANDS, 0]).and_then(Value::as_array).and_then(|a| a.get(slot)).and_then(Value::as_i64);
        let id = match listed {
            Some(id) if id > 0 => id,
            _ => row.first()?.as_i64()?,
        };
        if id <= 0 {
            return None;
        }
        Some((id, row.iter().skip(1).map(|v| v.as_i64().unwrap_or(0)).collect()))
    }

    /// The per-snapshot command records of one snapshot as (slot or padding number, flag, seven values).
    pub(super) fn snapshot_command_rows(snap: &Value) -> Vec<(i64, bool, Vec<i64>)> {
        let Some(rows) = snap.get(1).and_then(Value::as_array) else { return Vec::new() };
        rows.iter()
            .map(|r| {
                let a = r.as_array().map(Vec::as_slice).unwrap_or(&[]);
                let head = a.first().and_then(Value::as_i64).unwrap_or(0);
                let on = matches!(a.get(1), Some(Value::Bool(true)));
                let vals =
                    a.get(2).and_then(Value::as_array).map(|v| v.iter().map(|x| x.as_i64().unwrap_or(0)).collect()).unwrap_or_default();
                (head, on, vals)
            })
            .collect()
    }

    /// Keep every snapshot's command records in step with the commands, as the pedal does: one record
    /// `[slot, false, [0, arg1 .. arg6]]` per slot in use, in slot order, except HX Preset (14), which has
    /// none, then padding `[slot count, false, zeros]` up to the number of records the document has.
    /// A slot whose command is `changed` starts from its base arguments; the others keep the values the
    /// snapshot has for them. Nothing is touched when the records are already right.
    pub fn sync_snapshot_commands(&mut self, changed: Option<usize>) {
        let count = self.command_count();
        if count == 0 {
            return;
        }
        let used: Vec<(usize, Vec<i64>)> =
            (0..count).filter_map(|s| self.command(s).filter(|(id, _)| *id != 14).map(|(_, args)| (s, args))).collect();
        let snaps: Vec<Value> =
            self.tone.at(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS]).and_then(Value::as_array).cloned().unwrap_or_default();
        for (n, snap) in snaps.iter().enumerate() {
            let have = Self::snapshot_command_rows(snap);
            if have.is_empty() {
                continue;
            }
            let existing = |slot: usize| have.iter().find(|(h, _, _)| *h == slot as i64);
            let mut want: Vec<(i64, bool, Vec<i64>)> = Vec::new();
            for (slot, args) in &used {
                let kept = if changed == Some(*slot) { None } else { existing(*slot) };
                want.push(match kept {
                    Some(r) => r.clone(),
                    None => {
                        let mut vals = vec![0];
                        vals.extend((0..6).map(|i| args.get(i).copied().unwrap_or(0)));
                        (*slot as i64, false, vals)
                    }
                });
            }
            while want.len() < have.len() {
                want.push((count as i64, false, vec![0; 7]));
            }
            want.truncate(have.len().max(used.len()));
            if want == have {
                continue;
            }
            let ints = |v: &[i64]| Value::Array(v.iter().map(|x| Value::int(*x)).collect(), crate::msgpack::AUTO);
            let rows: Vec<Value> = want
                .iter()
                .map(|(h, on, vals)| Value::Array(vec![Value::int(*h), Value::Bool(*on), ints(vals)], crate::msgpack::AUTO))
                .collect();
            // A snapshot is a map; its field 1 holds the command records.
            let target = self
                .tone
                .at_mut(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS])
                .and_then(|v| v.as_array_mut())
                .and_then(|a| a.get_mut(n))
                .and_then(|s| s.get_mut(1));
            if let Some(Value::Array(old, _)) = target {
                *old = rows;
            }
        }
    }

    /// Put a command in a slot (id 0 empties it). The arguments follow the command's fields in the
    /// order `.hlx` files list them; missing ones are 0. False when the slot doesn't exist.
    pub fn set_command(&mut self, slot: usize, id: i64, args: &[i64]) -> bool {
        let id = id.max(0);
        // Everything is checked before anything is written: a refusal changes nothing.
        let has_id_cell = matches!(self.tone.at(&[key::COMMANDS, 0]), Some(Value::Array(ids, _)) if slot < ids.len());
        let has_row =
            matches!(self.tone.at(&[key::COMMANDS, 1]), Some(Value::Array(rows, _)) if matches!(rows.get(slot), Some(Value::Array(..))));
        if !has_id_cell || !has_row {
            return false;
        }
        let old_id = self.command(slot).map_or(0, |c| c.0);
        // The pedal's own rows start with 0, except HX Preset's, which start with its id.
        let mut row = vec![Value::int(if id == 14 { 14 } else { 0 })];
        row.extend((0..6).map(|i| Value::int(if id == 0 { 0 } else { args.get(i).copied().unwrap_or(0) })));
        if id == 2 || id == 12 {
            // CC Toggle and Hotkey keep their Momentary flag in the fifth argument (the flag itself sits in the
            // footswitch table) and a latching CC Toggle its current state, the Dim value at first, in the
            // sixth. A new CC Toggle starts latching, a new Hotkey momentary.
            if old_id != id {
                self.set_command_momentary(slot, id == 12);
            }
            let momentary = self.command_momentary(slot).unwrap_or(id == 12);
            row[5] = Value::int(momentary as i64);
            row[6] = Value::int(if momentary || id == 12 { 0 } else { args.get(2).copied().unwrap_or(0) });
        }
        if let Some(Value::Array(ids, _)) = self.tone.at_mut(&[key::COMMANDS, 0]) {
            ids[slot] = Value::int(id);
        }
        if let Some(Value::Array(rows, _)) = self.tone.at_mut(&[key::COMMANDS, 1]) {
            if let Some(Value::Array(items, _)) = rows.get_mut(slot) {
                *items = row;
            }
        }
        if id == 0 {
            self.remove_cc_record(slot);
        } else {
            self.set_command_label(slot, id, id != old_id);
        }
        // The snapshots keep their own copy of what each command does: bring them in step.
        self.sync_snapshot_commands(Some(slot));
        true
    }

    /// The footswitch table's Command Center record of a footswitch (slots 6 to 10 on an HX Stomp): the one
    /// whose kind (field 11, entry 0) is 3. A switch can also carry block on/off records. With `create`, a
    /// missing record is made with that name.
    fn fs_record_mut(&mut self, slot: usize, create: Option<&str>) -> Option<&mut Value> {
        let i = slot.checked_sub(6).filter(|i| *i < self.command_fs_count())?;
        let Some(Value::Array(table, _)) = self.tone.at_mut(&[3, 8]) else { return None };
        let sw = table.get_mut(i)?;
        let is_cc = |r: &Value| r.get(11).and_then(|k| k.get(0)).and_then(Value::as_i64) == Some(3);
        if !matches!(sw, Value::Array(recs, _) if recs.iter().any(is_cc)) {
            let label = create?;
            let rec = Value::map(vec![
                (10, Value::int(0)),
                (
                    11,
                    Value::map(vec![
                        (0, Value::int(3)),
                        (5, Value::str(&format!("{label}\0"))),
                        (6, Value::int(462860)),
                        (7, Value::Bool(false)),
                    ]),
                ),
                (12, Value::Bool(false)),
                (13, Value::Bool(false)),
                (14, Value::str("\0")),
                (15, Value::Bool(false)),
                (16, Value::int(0)),
            ]);
            match sw {
                Value::Array(recs, _) => recs.push(rec),
                _ => *sw = Value::Array(vec![rec], crate::msgpack::AUTO),
            }
        }
        match sw {
            Value::Array(recs, _) => recs.iter_mut().find(|r| is_cc(r)),
            _ => None,
        }
    }

    /// Take a footswitch's Command Center record away (its command was removed).
    fn remove_cc_record(&mut self, slot: usize) {
        let Some(i) = slot.checked_sub(6).filter(|i| *i < self.command_fs_count()) else { return };
        let Some(Value::Array(table, _)) = self.tone.at_mut(&[3, 8]) else { return };
        let Some(sw) = table.get_mut(i) else { return };
        if let Value::Array(recs, _) = sw {
            recs.retain(|r| r.get(11).and_then(|k| k.get(0)).and_then(Value::as_i64) != Some(3));
            if recs.is_empty() {
                *sw = Value::Nil;
            }
        }
    }

    /// Whether a Command Center footswitch is momentary (the footswitch table's flag; the other editor's
    /// "Momentary" switch, off = latching). None for a slot that isn't a footswitch or has no record.
    pub fn command_momentary(&self, slot: usize) -> Option<bool> {
        let i = slot.checked_sub(6).filter(|i| *i < self.command_fs_count())?;
        let sw = self.tone.at(&[3, 8])?.as_array()?.get(i)?.as_array()?;
        let rec = sw.iter().find(|r| r.get(11).and_then(|k| k.get(0)).and_then(Value::as_i64) == Some(3))?;
        match rec.get(12)? {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Set the Momentary flag of a Command Center footswitch. A CC Toggle or Hotkey also keeps it in its
    /// fifth argument. False when the slot isn't a footswitch.
    pub fn set_command_momentary(&mut self, slot: usize, momentary: bool) -> bool {
        let Some(rec) = self.fs_record_mut(slot, Some("Command")) else { return false };
        let Some(flag) = rec.get_mut(12) else { return false };
        *flag = Value::Bool(momentary);
        if self.command(slot).is_some_and(|c| c.0 == 2 || c.0 == 12) {
            let (id, dim) = self.command(slot).map(|c| (c.0, c.1.get(2).copied().unwrap_or(0))).unwrap_or((0, 0));
            if let Some(Value::Array(rows, _)) = self.tone.at_mut(&[key::COMMANDS, 1]) {
                if let Some(Value::Array(row, _)) = rows.get_mut(slot) {
                    if row.len() > 6 {
                        row[5] = Value::int(momentary as i64);
                        row[6] = Value::int(if momentary || id == 12 { 0 } else { dim });
                    }
                }
            }
            self.sync_snapshot_commands(Some(slot));
        }
        true
    }

    /// A footswitch with a command has a record in the footswitch table, named after the command type. When
    /// the type is new the pedal also picks whether the switch is momentary. Seen on an HX Stomp: CC Value,
    /// CC Toggle, Note, MMC, Hotkey, Preset, Snapshot; the names and defaults of Bank/Program and HX
    /// Looper are guesses.
    fn set_command_label(&mut self, slot: usize, id: i64, new_type: bool) {
        let (label, momentary) = match id {
            1 => ("CC Value", true),
            2 => ("CC Toggle", false),
            4 => ("Bank/Program", true),
            5 => ("Note", false),
            6 => ("MMC", true),
            12 => ("Hotkey", true),
            14 => ("Preset", false),
            15 => ("Snapshot", true),
            16 => ("Looper", true),
            _ => return,
        };
        let Some(rec) = self.fs_record_mut(slot, Some(label)) else { return };
        if new_type {
            if let Some(Value::Str(s, _)) = rec.get_mut(11).and_then(|i| i.get_mut(5)) {
                *s = format!("{label}\0");
            }
            if let Some(flag) = rec.get_mut(12) {
                *flag = Value::Bool(momentary);
            }
        }
    }

    /// A command's values in one snapshot (its six arguments), or None when that snapshot has no record for
    /// the slot (no command, or HX Preset, which is the same everywhere).
    pub fn snapshot_command_args(&self, snapshot: usize, slot: usize) -> Option<Vec<i64>> {
        let snap = self.tone.at(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS])?.as_array()?.get(snapshot)?;
        Self::snapshot_command_rows(snap)
            .into_iter()
            .find(|(h, _, _)| *h == slot as i64)
            .map(|(_, _, v)| v.into_iter().skip(1).take(6).collect())
    }

    /// Change a command's values in one snapshot, as the pedal does when a value is set while that snapshot is
    /// selected: the snapshot's record changes, and the command's own row too when it is the snapshot the
    /// pedal has selected. HX Preset has one set of values for all, kept in its row.
    pub fn set_command_values(&mut self, snapshot: usize, slot: usize, args: &[i64]) -> bool {
        let Some((id, _)) = self.command(slot) else { return false };
        if id == 14 {
            return self.set_command(slot, id, args);
        }
        if !self.set_snapshot_command(snapshot, slot, args) {
            return false;
        }
        if snapshot == self.current_snapshot() {
            if let Some(Value::Array(rows, _)) = self.tone.at_mut(&[key::COMMANDS, 1]) {
                if let Some(Value::Array(row, _)) = rows.get_mut(slot) {
                    for (i, a) in args.iter().take(6).enumerate() {
                        if let Some(v) = row.get_mut(i + 1) {
                            *v = Value::int(*a);
                        }
                    }
                }
            }
        }
        true
    }

    /// Change a snapshot's own values for a command: the first arguments of its record (the rest, such as a
    /// CC Toggle's state, stay). False when the slot has no record (no command, or HX Preset).
    pub fn set_snapshot_command(&mut self, snapshot: usize, slot: usize, args: &[i64]) -> bool {
        self.sync_snapshot_commands(None);
        let Some(Value::Array(rows, _)) = self
            .tone
            .at_mut(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS])
            .and_then(|v| v.as_array_mut())
            .and_then(|a| a.get_mut(snapshot))
            .and_then(|s| s.get_mut(1))
        else {
            return false;
        };
        for row in rows.iter_mut() {
            let Value::Array(parts, _) = row else { continue };
            if parts.first().and_then(Value::as_i64) != Some(slot as i64) {
                continue;
            }
            let Some(Value::Array(vals, _)) = parts.get_mut(2) else { return false };
            for (i, a) in args.iter().take(6).enumerate() {
                if let Some(v) = vals.get_mut(i + 1) {
                    *v = Value::int(*a);
                }
            }
            return true;
        }
        false
    }

    /// The Command Center of a `.hlx` (`commandInst1`, `commandFS2`, ... and each snapshot's own copy) into
    /// this document: every slot is cleared first, then the file's commands are set in the pedal's argument
    /// order, with the wait held to the pedal's limit (`WAIT_MAX`), the Momentary flags and the snapshots' own values.
    pub(super) fn apply_hlx_commands(&mut self, doc: &serde_json::Value, notes: &mut Vec<String>) {
        use crate::cmdslots::{device_slots, hlx_arg_keys_for};
        let Some(tone) = doc.pointer("/data/tone").and_then(serde_json::Value::as_object) else { return };
        let in_file = tone.keys().any(|k| k.starts_with("command"));
        // The document's own unit, not the one the app is set up for (a preset from another unit may be imported).
        let unit = self.guess_device();
        let slots = device_slots(crate::snapshots::family_of_device(unit));
        let slot_of = |k: &str| slots.iter().position(|s| s.key == k);
        if self.command_count() != slots.len() {
            if in_file {
                notes.push(format!(
                    "This pedal's Command Center has {} slots, not the {} expected for its unit; it isn't carried over from the .hlx.",
                    self.command_count(),
                    slots.len()
                ));
            }
            return;
        }
        if in_file && !crate::cmdslots::layout_verified(crate::snapshots::family_of_device(unit)) {
            notes.push("This unit's Command Center layout comes from the documentation and hasn't been checked on a pedal.".into());
        }
        for slot in 0..slots.len() {
            self.set_command(slot, 0, &[]);
        }
        let number = |v: Option<&serde_json::Value>| v.and_then(serde_json::Value::as_i64);
        let clamp = |key: &str, v: i64| if key == "@waittime" { v.clamp(0, crate::cmdslots::WAIT_MAX) } else { v };
        for (k, cmd) in tone.iter().filter(|(k, _)| k.starts_with("command")) {
            let Some(slot) = slot_of(k) else {
                notes.push(format!("{k} has no place on this pedal; left out."));
                continue;
            };
            let id = number(cmd.get("@command")).unwrap_or(0);
            if id == 0 {
                continue;
            }
            let keys = hlx_arg_keys_for(unit, slots[slot].kind, id);
            if keys.is_empty() {
                notes.push(format!("{k}: command {id} isn't one this pedal's {} takes; left out.", slots[slot].title));
                continue;
            }
            let args: Vec<i64> = keys.iter().map(|key| clamp(key, number(cmd.get(*key)).unwrap_or(0))).collect();
            if keys.contains(&"@waittime")
                && keys.iter().zip(&args).any(|(key, a)| *key == "@waittime" && Some(*a) != number(cmd.get(*key)))
            {
                notes.push(format!("{}'s wait was held to the pedal's limit of 20.", slots[slot].title));
            }
            self.set_command(slot, id, &args);
            if let Some(m) = cmd.get("@fs_momentary").and_then(serde_json::Value::as_bool) {
                if matches!(id, 2 | 12) {
                    self.set_command_momentary(slot, m);
                } else if let Some(rec) = self.fs_record_mut(slot, None) {
                    if let Some(flag) = rec.get_mut(12) {
                        *flag = Value::Bool(m);
                    }
                }
            }
        }
        // Each snapshot's own values.
        for n in 0..self.snapshot_names().len() {
            let Some(own) = doc.pointer(&format!("/data/tone/snapshot{n}/commands")).and_then(serde_json::Value::as_object) else {
                continue;
            };
            for (k, cmd) in own {
                let Some(slot) = slot_of(k) else { continue };
                let Some((id, base)) = self.command(slot) else { continue };
                if id == 14 {
                    continue;
                }
                let keys = hlx_arg_keys_for(unit, slots[slot].kind, id);
                let args: Vec<i64> = keys
                    .iter()
                    .enumerate()
                    .map(|(i, key)| clamp(key, number(cmd.get(*key)).unwrap_or(base.get(i).copied().unwrap_or(0))))
                    .collect();
                self.set_snapshot_command(n, slot, &args);
            }
        }
    }
}
