//! The pedal's user IR slots: list, read, import, rename, delete.

use super::*;

impl Session {
    // ------------------------------------------------------------ user IRs ---

    /// The pedal's User IR slots that hold something: (slot from 0, name).
    pub fn list_irs(&mut self) -> Result<Vec<(i64, String)>> {
        self.open_browse();
        let (_, v) = self.request(op::LIST_IRS, Value::map(vec![(key::ARGS, Value::int(2))]))?;
        let mut out: Vec<(i64, String)> = v
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|e| {
                        let slot = e.get(IR_SLOT).and_then(Value::as_i64)?;
                        let name = e.get(key::NAME).and_then(Value::as_str).map(clean).unwrap_or_default();
                        Some((slot, name))
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.sort_by_key(|(s, _)| *s);
        Ok(out)
    }

    /// One User IR's 2,048 samples as the pedal stores them (8,192 bytes, 32-bit float).
    pub fn ir_audio(&mut self, slot: i64) -> Result<Vec<u8>> {
        check_ir_slot(slot)?;
        self.open_browse();
        let _ = self.request(op::IR_INFO, Value::map(vec![(IR_SLOT, Value::int(slot))]));
        let (_, v) = self.request(op::IR_AUDIO, Value::map(vec![(IR_SLOT, Value::int(slot)), (key::ARGS, Value::int(2))]))?;
        let bytes = match &v {
            Value::Bin(b, _) => b.clone(),
            Value::Str(s, _) => s.as_bytes().to_vec(),
            _ => Vec::new(),
        };
        if bytes.len() != IR_AUDIO_BYTES {
            return Err(SessionError::Protocol(format!("the pedal sent no audio for IR slot {}", slot + 1)));
        }
        Ok(bytes)
    }

    /// Put an IR into a User IR slot (replacing what is there).
    pub fn import_ir(&mut self, slot: i64, name: &str, audio: &[u8]) -> Result<()> {
        if audio.len() != IR_AUDIO_BYTES {
            return Err(SessionError::Protocol(format!("an IR is {IR_AUDIO_BYTES} bytes, not {}", audio.len())));
        }
        check_ir_slot(slot)?;
        // The checksum: the sum of the audio's little-endian 32-bit words.
        let sum = audio.as_chunks::<4>().0.iter().fold(0u32, |a, w| a.wrapping_add(u32::from_le_bytes(*w)));
        self.browse_open = false;
        self.open_browse();
        self.begin_write()?;
        if self.wire.slow() {
            let _ = self.settle(Duration::from_millis(400));
        }
        self.request(
            op::IMPORT_IR,
            Value::map(vec![
                (IR_SLOT, Value::int(slot)),
                (113, Value::Int(sum as i64, 0xce)),
                (key::NAME, wire_name(name, IR_NAME_MAX)),
                (114, Value::int(1)),
                (115, Value::int(3)),
                (123, Value::Bool(false)),
                (124, Value::Bool(false)),
                (125, Value::int(0)),
                (key::DOCUMENT, Value::Bin(audio.to_vec(), 0xda)),
            ]),
        )?;
        self.browse_open = false;
        self.after_flash_write();
        Ok(())
    }

    pub fn rename_ir(&mut self, slot: i64, name: &str) -> Result<()> {
        check_ir_slot(slot)?;
        self.open_browse();
        self.request(op::RENAME_IR, Value::map(vec![(IR_SLOT, Value::int(slot)), (key::NAME, wire_name(name, IR_NAME_MAX))]))?;
        self.browse_open = false;
        self.after_flash_write();
        Ok(())
    }

    pub fn delete_ir(&mut self, slot: i64) -> Result<()> {
        check_ir_slot(slot)?;
        self.open_browse();
        self.request(op::DELETE_IR, Value::map(vec![(IR_SLOT, Value::int(slot))]))?;
        self.browse_open = false;
        self.after_flash_write();
        Ok(())
    }
}

/// A User IR slot number (from 0) the pedal has: anything else is refused before a request is made.
fn check_ir_slot(slot: i64) -> Result<()> {
    if (0..IR_SLOTS).contains(&slot) {
        Ok(())
    } else {
        Err(SessionError::Protocol(format!("there is no IR slot {}", slot + 1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_pedals_own_ir_slots_pass() {
        assert!(check_ir_slot(0).is_ok() && check_ir_slot(IR_SLOTS - 1).is_ok());
        assert!(check_ir_slot(-1).is_err() && check_ir_slot(IR_SLOTS).is_err());
    }
}
