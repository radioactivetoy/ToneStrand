//! Presets and blocks: reading, writing and editing the loaded preset, and its snapshots.

use super::*;

/// Preset slots in a setlist: the most any unit holds (the Helix 128; the HX Stomp 126 of them are used).
pub const PRESET_SLOTS: i64 = 128;

/// A slot number the pedal could have: refused before anything is sent, so a bad index never reaches a write.
fn check_slot(index: i64) -> Result<()> {
    if (0..PRESET_SLOTS).contains(&index) {
        Ok(())
    } else {
        Err(SessionError::Protocol(format!("there is no preset slot {index}; slots go from 0 to {}", PRESET_SLOTS - 1)))
    }
}

impl Session {
    /// (setlist, index, name) of the loaded preset.
    pub fn preset_info(&mut self) -> Result<(i64, i64, String)> {
        let (_, v) = self.request(op::PRESET_INFO, Value::Nil)?;
        Ok((
            v.get(key::SETLIST).and_then(Value::as_i64).unwrap_or(-1),
            v.get(key::PRESET_INDEX).and_then(Value::as_i64).unwrap_or(-1),
            v.get(key::NAME).and_then(Value::as_str).map(clean).unwrap_or_default(),
        ))
    }

    pub(super) fn open_browse(&mut self) {
        if !self.browse_open {
            let _ = self.request(op::BROWSE_OPEN, Value::empty_map());
            let _ = self.request(op::LIST_SETLISTS, Value::Nil);
            self.browse_open = true;
        }
    }

    pub fn setlists(&mut self) -> Result<Vec<String>> {
        self.browse_open = false;
        let _ = self.request(op::BROWSE_OPEN, Value::empty_map());
        let (_, v) = self.request(op::LIST_SETLISTS, Value::Nil)?;
        self.browse_open = true;
        Ok(v.as_array()
            .map(|a| {
                a.iter()
                    .map(|e| match e {
                        Value::Map(pairs, _) => pairs.first().and_then(|(_, v)| v.as_str()).map(clean).unwrap_or_default(),
                        other => other.as_str().map(clean).unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    pub fn presets(&mut self, setlist: i64) -> Result<Vec<String>> {
        self.open_browse();
        let (_, v) = self.request(op::LIST_PRESETS, Value::map(vec![(key::SETLIST, Value::int(setlist)), (key::ARGS, Value::int(2))]))?;
        let Some(entries) = v.as_array() else {
            return Err(SessionError::Protocol("the preset list was not a list".into()));
        };
        Ok(entries
            .iter()
            .map(|e| match e {
                Value::Map(pairs, _) => {
                    pairs.first().and_then(|(_, v)| v.get(key::NAME)).and_then(Value::as_str).map(clean).unwrap_or_default()
                }
                _ => String::new(),
            })
            .collect())
    }

    /// Load a preset and wait until the pedal reports it as the current one.
    pub fn select_preset(&mut self, setlist: i64, index: i64) -> Result<()> {
        self.request(op::SELECT_PRESET, Value::map(vec![(key::SETLIST, Value::int(setlist)), (key::PRESET_INDEX, Value::int(index))]))?;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            // The notifications that come while waiting stay queued for the next `idle`.
            let _ = self.settle(Duration::from_millis(40));
            if let Ok((current_list, current, _)) = self.preset_info() {
                // Some units report no setlist (-1); otherwise it must match too.
                if current == index && (current_list == setlist || current_list < 0) {
                    return Ok(());
                }
            }
            if Instant::now() >= deadline {
                return Err(SessionError::Protocol(format!(
                    "the pedal did not finish switching to preset {}",
                    slot_label(index.max(0) as usize)
                )));
            }
            let _ = self.settle(Duration::from_millis(150));
        }
    }

    /// The loaded preset's document (the edit buffer).
    pub fn read_current(&mut self) -> Result<Vec<u8>> {
        let (_, v) = self.request(op::READ_PRESET, Value::Nil)?;
        let bytes = v.as_bin().map(|b| b.to_vec()).ok_or_else(|| SessionError::Protocol("the pedal sent no preset document".into()))?;
        crate::devpreset::DevicePreset::parse(&bytes).map_err(SessionError::Protocol)?;
        Ok(bytes)
    }

    /// Any slot's stored document, without loading it. None for an empty slot: the pedal answers with a
    /// zero-length binary, or with Nil for a slot that was cleared (seen on an HX Stomp). Any other kind of
    /// reply is an error, not an empty slot: callers back the slot up before writing, so a reply they can't
    /// understand must stop them.
    pub fn fetch_slot(&mut self, setlist: i64, index: i64) -> Result<Option<Vec<u8>>> {
        let Some(bytes) = self.fetch_slot_raw(setlist, index)? else { return Ok(None) };
        crate::devpreset::DevicePreset::parse(&bytes).map_err(SessionError::Protocol)?;
        Ok(Some(bytes))
    }

    /// A slot's stored bytes as the pedal sends them, not checked as a preset document. Used to keep what a damaged slot
    /// holds (a write that broke off can leave a truncated preset) before it is written over. A reply that is not binary
    /// at all, or a link that fails, is still an error.
    pub fn fetch_slot_raw(&mut self, setlist: i64, index: i64) -> Result<Option<Vec<u8>>> {
        self.open_browse();
        let (_, v) = self.request(
            op::FETCH_PRESET,
            Value::map(vec![(key::SETLIST, Value::int(setlist)), (key::PRESET_INDEX, Value::int(index)), (key::ARGS, Value::int(2))]),
        )?;
        if matches!(v, Value::Nil) {
            return Ok(None);
        }
        let Some(bytes) = v.as_bin() else {
            return Err(SessionError::Protocol(format!(
                "the pedal's answer for slot {} was not a preset document: {}",
                slot_label(index.max(0) as usize),
                format!("{v:?}").chars().take(200).collect::<String>()
            )));
        };
        if bytes.is_empty() {
            return Ok(None);
        }
        Ok(Some(bytes.to_vec()))
    }

    /// Write a document straight into a slot and name it. Returns the bytes sent, to compare
    /// with what reads back.
    pub fn write_slot(&mut self, setlist: i64, index: i64, name: &str, doc: Vec<u8>) -> Result<Vec<u8>> {
        check_slot(index)?;
        let parsed = crate::devpreset::DevicePreset::parse(&doc)
            .map_err(|e| SessionError::Protocol(format!("refusing to write a non-pedal preset document to the unit ({e})")))?;
        let doc = parsed.encode_checked().map_err(SessionError::Protocol)?;
        if doc.len() > u16::MAX as usize {
            return Err(SessionError::Protocol("the preset document is too large for a pedal slot".into()));
        }
        self.browse_open = false;
        self.open_browse();
        self.begin_write()?;
        if self.wire.slow() {
            let _ = self.settle(Duration::from_millis(400));
        }
        self.request(
            op::WRITE_SLOT_NAMED,
            Value::map(vec![
                (key::SETLIST, Value::int(setlist)),
                (key::PRESET_INDEX, Value::int(index)),
                (key::NAME, wire_name(name, PRESET_NAME_MAX)),
                (123, Value::Bool(false)),
                (124, Value::Bool(false)),
                (125, Value::int(0)),
                (key::DOCUMENT, Value::Bin(doc.clone(), 0xda)),
            ]),
        )?;
        self.browse_open = false;
        self.after_flash_write();
        Ok(doc)
    }

    pub fn rename_slot(&mut self, setlist: i64, index: i64, name: &str) -> Result<()> {
        check_slot(index)?;
        self.open_browse();
        self.request(
            op::RENAME_PRESET,
            Value::map(vec![
                (key::SETLIST, Value::int(setlist)),
                (key::PRESET_INDEX, Value::int(index)),
                (key::NAME, wire_name(name, PRESET_NAME_MAX)),
            ]),
        )?;
        self.browse_open = false;
        self.after_flash_write();
        Ok(())
    }

    pub fn clear_slot(&mut self, setlist: i64, index: i64) -> Result<()> {
        check_slot(index)?;
        self.open_browse();
        self.request(op::CLEAR_SLOT, Value::map(vec![(key::SETLIST, Value::int(setlist)), (key::PRESET_INDEX, Value::int(index))]))?;
        self.browse_open = false;
        self.after_flash_write();
        Ok(())
    }

    /// Commit the edit buffer to a slot.
    pub fn save_current(&mut self, setlist: i64, index: i64, name: &str) -> Result<()> {
        check_slot(index)?;
        self.request(
            op::SAVE_PRESET,
            Value::map(vec![
                (key::SETLIST, Value::int(setlist)),
                (key::PRESET_INDEX, Value::int(index)),
                (key::NAME, wire_name(name, PRESET_NAME_MAX)),
            ]),
        )?;
        self.after_flash_write();
        Ok(())
    }

    /// Change one parameter of the loaded preset, live.
    pub fn set_param(&mut self, block: i64, path: i64, index: i64, value: Value) -> Result<()> {
        let value = match value {
            Value::F64(f) => Value::F32(f as f32),
            other => other,
        };
        self.request(
            op::SET_PARAM,
            Value::map(vec![
                (key::BLOCK, Value::int(block)),
                (key::COMMIT, Value::Bool(true)),
                (key::PATH, Value::int(path)),
                (key::PARAM_INDEX, Value::int(index)),
                (key::VALUE, value),
            ]),
        )?;
        Ok(())
    }

    /// Switch one block of the loaded preset on or off, live.
    pub fn set_enabled(&mut self, block: i64, enabled: bool) -> Result<()> {
        self.request(op::SET_ENABLED, Value::map(vec![(key::BLOCK, Value::int(block)), (key::ENABLED, Value::Bool(enabled))]))?;
        Ok(())
    }

    /// Move the pedal's editing cursor to a block; model changes need it there first.
    pub fn select_block(&mut self, block: i64) -> Result<()> {
        self.request(op::SELECT_BLOCK, Value::map(vec![(key::BLOCK, Value::int(block)), (key::PATH, Value::int(0))]))?;
        Ok(())
    }

    /// Put a model (and optionally a paired cab) into a block of the loaded preset.
    pub fn set_model(&mut self, block: i64, model: i64, paired: Option<i64>) -> Result<()> {
        self.select_block(block)?;
        self.request(
            op::SET_MODEL,
            Value::map(vec![
                (key::BLOCK, Value::int(block)),
                (
                    key::OPCODE, // the model descriptor rides on key 100
                    Value::map(vec![(23, Value::Bool(paired.is_some())), (25, Value::int(model)), (26, Value::int(paired.unwrap_or(-1)))]),
                ),
            ]),
        )?;
        Ok(())
    }

    /// Put a new block into an empty slot of the loaded preset (op 39):
    /// `{98: slot, 99: {19: 6|7, 20: block body without knob values}}`.
    pub fn add_block(&mut self, block: i64, slot: Value) -> Result<()> {
        self.request(op::ADD_BLOCK, Value::map(vec![(key::BLOCK, Value::int(block)), (99, slot)]))?;
        Ok(())
    }

    /// Change where an input listens (key 51) or an output sends (key 52), op 42.
    pub fn set_route(&mut self, block: i64, input: bool, value: i64) -> Result<()> {
        let k = if input { 51 } else { 52 };
        self.request(op::SET_ROUTE, Value::map(vec![(key::BLOCK, Value::int(block)), (k, Value::int(value))]))?;
        Ok(())
    }

    /// Move a block from one slot to another (op 43, `{75: from, 76: to}`).
    pub fn move_block(&mut self, from: i64, to: i64) -> Result<()> {
        self.request(op::MOVE_BLOCK, Value::map(vec![(75, Value::int(from)), (76, Value::int(to))]))?;
        Ok(())
    }

    /// Move the split point on a path (op 46, `{98: 20 * path + attach}`).
    pub fn move_split(&mut self, block: i64) -> Result<()> {
        self.request(op::MOVE_SPLIT, Value::map(vec![(key::BLOCK, Value::int(block))]))?;
        Ok(())
    }

    /// Move the merge point on a path (op 47, `{98: 20 * path + attach}`).
    pub fn move_join(&mut self, block: i64) -> Result<()> {
        self.request(op::MOVE_JOIN, Value::map(vec![(key::BLOCK, Value::int(block))]))?;
        Ok(())
    }

    /// Empty a block of the loaded preset.
    pub fn clear_block(&mut self, block: i64) -> Result<()> {
        self.select_block(block)?;
        self.request(op::CLEAR_BLOCK, Value::map(vec![(key::BLOCK, Value::int(block))]))?;
        Ok(())
    }

    pub fn select_snapshot(&mut self, index: i64) -> Result<()> {
        self.request(op::SELECT_SNAPSHOT, Value::map(vec![(key::SNAPSHOT, Value::int(index))]))?;
        Ok(())
    }
    pub fn rename_snapshot(&mut self, index: i64, name: &str) -> Result<()> {
        self.request(
            op::RENAME_SNAPSHOT,
            Value::map(vec![(key::SNAPSHOT, Value::int(index)), (key::NAME, wire_name(name, SNAPSHOT_NAME_MAX))]),
        )?;
        Ok(())
    }

    /// Replace the loaded preset in the pedal's edit buffer with `doc` (op 21). Nothing goes to a slot; the
    /// person saves it on the pedal, or reloads the preset to drop the change.
    pub fn write_edit_buffer(&mut self, doc: Vec<u8>) -> Result<()> {
        let parsed = crate::devpreset::DevicePreset::parse(&doc)
            .map_err(|e| SessionError::Protocol(format!("refusing to write a non-pedal preset document to the unit ({e})")))?;
        let doc = parsed.encode_checked().map_err(SessionError::Protocol)?;
        self.request(op::WRITE_EDIT_BUFFER, Value::map(vec![(key::DOCUMENT, Value::Bin(doc, 0xda))]))?;
        Ok(())
    }

    /// Make snapshot `to` the same as snapshot `from` on the loaded preset: ops 90 and 91 work on the
    /// current snapshot, so the pedal is switched to `from`, copies, switches to `to` and pastes.
    /// The pedal pastes the name too; `keep_name` puts the destination's own name back.
    pub fn copy_snapshot(&mut self, from: i64, to: i64, keep_name: &str) -> Result<()> {
        self.select_snapshot(from)?;
        self.request(op::COPY_SNAPSHOT, Value::map(vec![(key::SNAPSHOT, Value::int(from))]))?;
        self.select_snapshot(to)?;
        self.request(op::PASTE_SNAPSHOT, Value::map(vec![(key::SNAPSHOT, Value::int(to))]))?;
        // An empty name can't be put back: the pedal turns it into "New Preset", so the pasted name stays.
        if keep_name.trim().is_empty() {
            return Ok(());
        }
        self.rename_snapshot(to, keep_name)
    }
}
