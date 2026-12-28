//! The preset document the pedal stores and sends: the text `l6-helix`, a
//! table of byte offsets, then the tone as one MessagePack map.

use crate::catalog::Catalog;
use crate::msgpack::{Decoder, Value};

mod commands;
mod controllers;
mod from_hlx;
mod snapshots;
#[cfg(test)]
pub(crate) mod tests;

pub use controllers::Ctl;

pub const MAGIC: &str = "l6-helix";

/// Keys inside the tone.
pub mod key {
    pub const PATH0: i64 = 0;
    pub const SLOTS: i64 = 22;
    pub const KIND: i64 = 19;
    pub const BODY: i64 = 20;
    pub const MODEL_REF: i64 = 24;
    pub const MODEL: i64 = 25;
    pub const PAIRED_MODEL: i64 = 26;
    pub const PAIRED_VALUES: i64 = 12;
    pub const INLINE_MODEL: i64 = 8;
    pub const ENABLED: i64 = 10;
    pub const VALUES: i64 = 11;
    pub const IO_VALUES: i64 = 7;
    pub const SPLIT_BODY: i64 = 15;
    pub const JOIN_BODY: i64 = 17;
    pub const ARRAY_VALUES: i64 = 4;
    pub const SETTINGS: i64 = 5;
    pub const TEMPO: i64 = 16;
    pub const SNAPSHOT_SECTION: i64 = 10;
    pub const SNAPSHOTS: i64 = 10;
    pub const SNAPSHOT_NAME: i64 = 4;
    /// Command Center: `{0: [command id per slot], 1: [[id, arg1..arg6] per slot]}`.
    pub const COMMANDS: i64 = 2;
    /// Preset settings (`tone[5]`): guitar input impedance (0 Auto, 1 10k, 2 22k, 3 32k, 4 70k, 5 90k, 6 136k,
    /// 7 230k, 8 1M) and guitar pad (0 Global, 1 Off, 2 On).
    pub const GUITAR_IN_Z: i64 = 30;
    pub const GUITAR_PAD: i64 = 134;
}

/// Which top-level tone keys the offset table points at, in table order.
/// The tone key after the snapshot section that the offset table's end leaves out when it is present.
const KEY_AFTER_SNAPSHOTS: i64 = 12;

/// The footswitch LED colours the pedal uses, as (lit, dim) pairs. The `.hlx` has the lit one; the pedal stores the dim one for a
/// switch that is off. Both directions of the conversion read this one table.
pub(crate) const LED_PAIRS: [(i64, i64); 10] = [
    (0xd0af00, 525824),
    (0xff0003, 786434),
    (3277055, 196619),
    (458496, 67840),
    (13055, 1037),
    (0xff2d00, 1049600),
    (8716032, 527360),
    (65408, 3334),
    (7077838, 462860),
    (0xff0028, 720903),
];

const TABLE_ORDER: [i64; 9] = [0, 1, 3, 4, 2, 5, 6, 7, 10];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Input,
    Output,
    Split,
    Join,
    Block,
    Empty,
    Other(i64),
}

impl Kind {
    pub fn from_wire(n: i64) -> Kind {
        match n {
            0 => Kind::Input,
            1 => Kind::Output,
            2 => Kind::Split,
            3 => Kind::Join,
            6 | 7 => Kind::Block,
            8 => Kind::Empty,
            n => Kind::Other(n),
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            Kind::Input => "Input",
            Kind::Output => "Output",
            Kind::Split => "Split",
            Kind::Join => "Merge",
            Kind::Block => "Block",
            Kind::Empty => "Empty",
            Kind::Other(_) => "Other",
        }
    }
}

/// Where one slot lives and what it holds, for drawing and editing.
#[derive(Clone, Debug)]
pub struct SlotView {
    /// Index in `DevicePreset::slots()`.
    pub global: usize,
    /// Path key in the tone (0 or 1) and position within that path's slots.
    pub path: i64,
    pub position: usize,
    pub kind: Kind,
    pub model: Option<i64>,
    pub paired: Option<i64>,
    pub enabled: Option<bool>,
    pub values: Vec<Value>,
}

impl SlotView {
    /// The slot address the pedal's wire protocol uses: `20 * path + position`.
    pub fn wire_block(&self) -> i64 {
        20 * self.path + self.position as i64
    }
}

#[derive(Clone)]
pub struct DevicePreset {
    /// The mark as it arrived (the pedal writes it with a trailing zero byte).
    magic: Value,
    table_fmt: u8,
    table: Vec<u8>,
    pub tone: Value,
    /// Anything after the tone (none seen so far). Kept and written back so a document
    /// read and saved unchanged stays byte for byte the same.
    rest: Vec<Value>,
}

impl DevicePreset {
    pub fn parse(blob: &[u8]) -> Result<DevicePreset, String> {
        let values = Decoder::decode_all(blob).map_err(|e| format!("not a preset document: {e}"))?;
        let mut it = values.into_iter();
        let magic = it.next().unwrap_or(Value::Nil);
        if magic.as_str().map(|s| s.trim_end_matches('\0')) != Some(MAGIC) {
            return Err("not a preset document (no l6-helix mark)".into());
        }
        let (table, table_fmt) = match it.next() {
            Some(Value::Bin(b, f)) => (b, f),
            Some(Value::Str(s, f)) => (s.into_bytes(), f),
            _ => return Err("the preset's offset table is missing".into()),
        };
        let tone = it.next().ok_or("the preset has no tone")?;
        let rest: Vec<Value> = it.collect();
        Ok(DevicePreset { magic, table_fmt, table, tone, rest })
    }

    /// Serialise, rebuilding the offset table so it matches the new lengths. When the table
    /// can't be rebuilt the stored one is kept (right for a document saved unchanged); use
    /// [`DevicePreset::encode_checked`] for anything that goes to the pedal.
    pub fn encode(&self) -> Vec<u8> {
        if let Some(fixed) = self.with_consistent_table() {
            return fixed.encode();
        }
        let table = self.computed_table().unwrap_or_else(|| self.table.clone());
        self.encode_with(table)
    }

    /// The document as it is, with whatever is out of order in it (what a pedal could hold; tests only).
    #[cfg(test)]
    pub(crate) fn encode_as_is(&self) -> Vec<u8> {
        self.encode_with(self.computed_table().unwrap_or_else(|| self.table.clone()))
    }

    /// Serialise for the pedal: refuses rather than send an offset table that may no
    /// longer match the document.
    pub fn encode_checked(&self) -> Result<Vec<u8>, String> {
        if let Some(fixed) = self.with_consistent_table() {
            return fixed.encode_checked();
        }
        if !self.rest.is_empty() {
            return Err(format!("the document has {} unknown part(s) after the tone; it was not sent", self.rest.len()));
        }
        let table = self.computed_table().ok_or("the document's offset table can't be rebuilt (a section is missing); it was not sent")?;
        Ok(self.encode_with(table))
    }

    /// The same document (as `encode()` would tell, without encoding anything).
    pub fn same_as(&self, other: &DevicePreset) -> bool {
        self.magic.same_as(&other.magic)
            && self.table_fmt == other.table_fmt
            && self.table == other.table
            && self.tone.same_as(&other.tone)
            && self.rest.len() == other.rest.len()
            && self.rest.iter().zip(&other.rest).all(|(a, b)| a.same_as(b))
    }

    fn encode_with(&self, table: Vec<u8>) -> Vec<u8> {
        let mut out = self.magic.encode();
        out.extend(Value::Bin(table, self.table_fmt).encode());
        out.extend(self.tone.encode());
        for v in &self.rest {
            out.extend(v.encode());
        }
        out
    }

    fn computed_table(&self) -> Option<Vec<u8>> {
        // Where trailing parts would sit in the table is unknown: don't guess.
        if !self.rest.is_empty() {
            return None;
        }
        let magic_len = self.magic.encode().len();
        let table_len = (1 + TABLE_ORDER.len() + 2) * 4;
        let table_hdr = Value::Bin(vec![0; table_len], self.table_fmt).encode().len() - table_len;
        let tone_at = magic_len + table_hdr + table_len;
        let tone = self.tone.encode();
        let mut total = tone_at + tone.len();

        let Value::Map(pairs, _) = &self.tone else { return None };
        // Where each top-level key starts: walk the encoded map entry by entry.
        let header = tone.len() - {
            let mut body = Vec::new();
            for (k, v) in pairs {
                body.extend(k.encode());
                body.extend(v.encode());
            }
            body.len()
        };
        let mut at = header;
        let mut key_at = std::collections::HashMap::new();
        for (k, v) in pairs {
            if let Some(n) = k.as_i64() {
                key_at.insert(n, tone_at + at);
            }
            at += k.encode().len() + v.encode().len();
        }
        // The pedal's own copies state the end of the document as where key 12 starts (key 12 is a list of 128
        // text entries after the snapshot section, one per user IR slot as far as is known); without key 12 the end
        // is the end of the document. Checked on 1,920 backups read from a pedal: 782 with key 12, 1,138 without.
        if let Some(at12) = key_at.get(&KEY_AFTER_SNAPSHOTS) {
            total = *at12;
        }
        let mut out = Vec::with_capacity(table_len);
        out.extend_from_slice(&(tone_at as u32).to_le_bytes());
        for k in TABLE_ORDER {
            out.extend_from_slice(&(*key_at.get(&k)? as u32).to_le_bytes());
        }
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        Some(out)
    }

    /// The offset table's second last word as stored: the end of the document as the file says it (tests only).
    #[cfg(test)]
    pub(crate) fn layout_stored_total(&self) -> Option<u32> {
        let n = self.table.len() / 4;
        let at = n.checked_sub(2)? * 4;
        self.table.get(at..at + 4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
    }

    /// What the stored end of the document says about key 12 (tests only): a short class for counting, and the shape of key 12.
    #[cfg(test)]
    pub(crate) fn layout_key12(&self) -> (String, String) {
        let magic_len = self.magic.encode().len();
        let table_len = self.table.len();
        let table_hdr = Value::Bin(vec![0; table_len], self.table_fmt).encode().len() - table_len;
        let tone_at = magic_len + table_hdr + table_len;
        let tone = self.tone.encode();
        let Value::Map(pairs, _) = &self.tone else { return ("tone is not a map".into(), String::new()) };
        let body: usize = pairs.iter().map(|(k, v)| k.encode().len() + v.encode().len()).sum();
        let mut at = tone_at + tone.len() - body;
        let end = tone_at + tone.len();
        let total = self.layout_stored_total().unwrap_or(0) as usize;
        let mut k12 = None;
        let mut order = Vec::new();
        for (k, v) in pairs {
            let len = k.encode().len() + v.encode().len();
            order.push(format!("{:?}", k.as_i64()));
            if k.as_i64() == Some(12) {
                k12 = Some((at, v));
            }
            at += len;
        }
        let total_is = if total == end {
            "stored end = document end"
        } else if Some(total) == k12.map(|x| x.0) {
            "stored end = start of key 12"
        } else {
            "stored end elsewhere"
        };
        match k12 {
            None => (format!("no key 12; {total_is}"), format!("keys in order {}", order.join(","))),
            Some((_, v)) => {
                let shape = match v {
                    Value::Array(a, _) => format!(
                        "array of {}; first 3: {}",
                        a.len(),
                        a.iter().take(3).map(|x| format!("{x:?}")).collect::<Vec<_>>().join(" | ")
                    ),
                    other => format!("{other:?}"),
                };
                (format!("key 12 present; {total_is}"), format!("keys in order {}; key 12 = {shape}", order.join(",")))
            }
        }
    }

    /// Where everything sits, for the report on real presets (tests only): the offset table as stored and as it would
    /// be written, and each top-level tone key's start and length in the document.
    #[cfg(test)]
    pub(crate) fn layout_report(&self) -> String {
        let words =
            |b: &[u8]| -> Vec<u32> { b.chunks(4).filter(|c| c.len() == 4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect() };
        let ours = self.computed_table().map(|t| words(&t));
        let magic_len = self.magic.encode().len();
        let table_len = self.table.len();
        let table_hdr = Value::Bin(vec![0; table_len], self.table_fmt).encode().len() - table_len;
        let tone_at = magic_len + table_hdr + table_len;
        let tone = self.tone.encode();
        let mut keys = Vec::new();
        if let Value::Map(pairs, _) = &self.tone {
            let body: usize = pairs.iter().map(|(k, v)| k.encode().len() + v.encode().len()).sum();
            let mut at = tone_at + tone.len() - body;
            for (k, v) in pairs {
                let len = k.encode().len() + v.encode().len();
                keys.push(format!("key {:?} at {at} ({len} bytes)", k.as_i64()));
                at += len;
            }
        }
        format!(
            "    table as stored: {:?}\n    table as written: {ours:?}\n    document: magic {magic_len} + table header {table_hdr} + table {table_len} bytes, tone from {tone_at}, {} bytes, ends at {}\n    {}",
            words(&self.table),
            tone.len(),
            tone_at + tone.len(),
            keys.join("; ")
        )
    }

    pub fn tempo(&self) -> Option<f64> {
        self.tone.at(&[key::SETTINGS, key::TEMPO])?.as_f64()
    }

    pub fn set_tempo(&mut self, bpm: f64) {
        let bpm = bpm.clamp(20.0, 250.0);
        if let Some(v) = self.tone.at_mut(&[key::SETTINGS, key::TEMPO]) {
            *v = tempo_like(v, bpm);
        }
        let cur = self.tone.at(&[key::SNAPSHOT_SECTION, 6]).and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
        if let Some(Value::Array(snaps, _)) = self.tone.at_mut(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS]) {
            if let Some(v) = snaps.get_mut(cur).and_then(|s| s.get_mut(5)) {
                *v = tempo_like(v, bpm);
            }
        }
    }

    /// The snapshot the preset is on (from 0).
    pub fn current_snapshot(&self) -> usize {
        self.tone.at(&[key::SNAPSHOT_SECTION, 6]).and_then(Value::as_i64).unwrap_or(0).max(0) as usize
    }

    /// Snapshot names, in order.
    pub fn snapshot_names(&self) -> Vec<String> {
        self.tone
            .at(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS])
            .and_then(Value::as_array)
            .map(|a| a.iter().map(|s| crate::session::clean(s.get(key::SNAPSHOT_NAME).and_then(Value::as_str).unwrap_or(""))).collect())
            .unwrap_or_default()
    }

    pub fn set_snapshot_name(&mut self, index: usize, name: &str) {
        let clean: String = name.chars().filter(|c| (' '..='~').contains(c)).take(10).collect();
        if let Some(Value::Array(a, _)) = self.tone.at_mut(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS]) {
            if let Some(snap) = a.get_mut(index) {
                if let Some(Value::Str(s, _)) = snap.get_mut(key::SNAPSHOT_NAME) {
                    *s = format!("{clean}\0");
                }
                if let Some(Value::Bool(custom)) = snap.get_mut(14) {
                    *custom = true;
                }
            }
        }
    }

    /// Every slot of every path.
    pub fn slots(&self) -> Vec<SlotView> {
        let mut out = Vec::new();
        let mut path = key::PATH0;
        while let Some(Value::Array(items, _)) = self.tone.at(&[path, key::SLOTS]) {
            for (position, raw) in items.iter().enumerate() {
                let mut s = read_slot(raw, path, position);
                s.global = out.len();
                out.push(s);
            }
            path += 1;
            if path > 3 {
                break;
            }
        }
        out
    }

    /// The slot with this number in `slots()` (`SlotView::global`), read without reading the others.
    pub fn slot_at(&self, global: usize) -> Option<SlotView> {
        let mut before = 0;
        let mut path = key::PATH0;
        while let Some(Value::Array(items, _)) = self.tone.at(&[path, key::SLOTS]) {
            if global < before + items.len() {
                let position = global - before;
                let mut s = read_slot(&items[position], path, position);
                s.global = global;
                return Some(s);
            }
            before += items.len();
            path += 1;
            if path > 3 {
                break;
            }
        }
        None
    }

    fn body_mut(&mut self, path: i64, position: usize) -> Option<&mut Value> {
        let Value::Array(items, _) = self.tone.at_mut(&[path, key::SLOTS])? else { return None };
        let raw = items.get_mut(position)?;
        let kind = Kind::from_wire(raw.get(key::KIND).and_then(Value::as_i64).unwrap_or(-1));
        let body = raw.get_mut(key::BODY)?;
        let nested = match kind {
            Kind::Split => Some(key::SPLIT_BODY),
            Kind::Join => Some(key::JOIN_BODY),
            _ => None,
        };
        match nested {
            Some(k) if body.get(k).is_some() => body.get_mut(k),
            _ => Some(body),
        }
    }

    fn slot_mut(&mut self, path: i64, position: usize) -> Option<&mut Value> {
        let Value::Array(items, _) = self.tone.at_mut(&[path, key::SLOTS])? else { return None };
        items.get_mut(position)
    }

    /// Put a model (and optionally its cab) into a slot, with default knob values.
    pub fn place_model(&mut self, cat: &Catalog, path: i64, position: usize, model: i64, cab: Option<i64>) {
        let slot_val = block_slot(cat, model, cab, true, true);
        if let Some(slot) = self.slot_mut(path, position) {
            *slot = slot_val;
        }
        self.set_snapshot_bypass_all(path, position, true);
        self.sync_split_active(path);
    }

    /// What a live "add block" (op 39) needs to put this slot's effect back: `{19: kind, 20: body}` with the model,
    /// kind and on/off only, the shape `block_slot(.., with_values: false)` builds. None when the slot holds no effect.
    pub fn live_add_slot(&self, path: i64, position: usize) -> Option<Value> {
        let Value::Array(items, _) = self.tone.at(&[path, key::SLOTS])? else { return None };
        let raw = items.get(position)?;
        let kind = raw.get(key::KIND).and_then(Value::as_i64)?;
        let keep: &[i64] = match kind {
            6 => &[key::MODEL_REF, 9, key::ENABLED],
            7 => &[key::INLINE_MODEL, 9, key::ENABLED],
            _ => return None,
        };
        let body = raw.get(key::BODY)?;
        let fields: Vec<(i64, Value)> = keep.iter().filter_map(|k| body.get(*k).map(|v| (*k, v.clone()))).collect();
        if fields.len() != keep.len() {
            return None;
        }
        Some(Value::map(vec![(key::KIND, Value::int(kind)), (key::BODY, Value::map(fields))]))
    }

    /// Change the second model of a paired block (an amp's cab, or a dual cab's second cab),
    /// keeping the first model and its knobs; the new cab starts at its default knobs.
    pub fn set_paired_model(&mut self, cat: &Catalog, path: i64, position: usize, cab: i64) {
        let Some(body) = self.body_mut(path, position) else { return };
        let first = body.get(key::MODEL_REF).and_then(|r| r.get(key::MODEL)).and_then(Value::as_i64);
        let Some(first) = first else { return };
        if let Some(r) = body.get_mut(key::MODEL_REF) {
            if let Some(v) = r.get_mut(23) {
                *v = Value::Bool(true);
            }
            if let Some(v) = r.get_mut(key::PAIRED_MODEL) {
                *v = Value::int(cab);
            }
        }
        if let Some(v) = body.get_mut(9) {
            *v = Value::int(cat.paired_kind(first, cab));
        }
        if let Some(v) = body.get_mut(key::PAIRED_VALUES) {
            *v = values_container(cat, cab);
        }
    }

    /// Where an input takes its sound from (key 5) or an output sends it (key 6).
    pub fn io_route(&self, path: i64, position: usize) -> Option<i64> {
        let Value::Array(items, _) = self.tone.at(&[path, key::SLOTS])? else { return None };
        let raw = items.get(position)?;
        let body = raw.get(key::BODY)?;
        body.get(5).or_else(|| body.get(6)).and_then(Value::as_i64)
    }

    pub fn set_io_route(&mut self, path: i64, position: usize, value: i64) {
        if let Some(body) = self.body_mut(path, position) {
            for k in [5, 6] {
                if let Some(Value::Int(v, _)) = body.get_mut(k) {
                    *v = value;
                    return;
                }
            }
        }
    }

    /// Where a split or merge slot attaches: the main-lane slot it sits before (key 13).
    pub fn attach(&self, path: i64, position: usize) -> Option<i64> {
        let Value::Array(items, _) = self.tone.at(&[path, key::SLOTS])? else { return None };
        let raw = items.get(position)?;
        let kind = Kind::from_wire(raw.get(key::KIND).and_then(Value::as_i64).unwrap_or(-1));
        let body = raw.get(key::BODY)?;
        let inner = match kind {
            Kind::Split => body.get(key::SPLIT_BODY).unwrap_or(body),
            Kind::Join => body.get(key::JOIN_BODY).unwrap_or(body),
            _ => return None,
        };
        inner.get(13).and_then(Value::as_i64)
    }

    pub fn set_attach(&mut self, path: i64, position: usize, value: i64) {
        // The same place attach() reads: a split's or merge's own record inside the body.
        let kind = {
            let Some(Value::Array(items, _)) = self.tone.at(&[path, key::SLOTS]) else { return };
            items.get(position).map(|raw| Kind::from_wire(raw.get(key::KIND).and_then(Value::as_i64).unwrap_or(-1)))
        };
        let inner_key = match kind {
            Some(Kind::Split) => Some(key::SPLIT_BODY),
            Some(Kind::Join) => Some(key::JOIN_BODY),
            _ => None,
        };
        if let Some(body) = self.body_mut(path, position) {
            let has_inner = inner_key.is_some_and(|k| body.get(k).is_some());
            let target = if has_inner { inner_key.and_then(|k| body.get_mut(k)) } else { Some(body) };
            if let Some(Value::Int(v, _)) = target.and_then(|b| b.get_mut(13)) {
                *v = value;
            }
        }
        if let Some(Value::Bool(active)) = self.slot_mut(path, position).and_then(|s| s.get_mut(key::BODY)).and_then(|b| b.get_mut(18)) {
            *active = true;
        }
    }

    /// Change what a split or merge slot is (a split's type). Another model starts with its own default
    /// knobs; the same model keeps the values it has.
    pub fn set_routing_model(&mut self, cat: &Catalog, path: i64, position: usize, model: i64) {
        let Some(body) = self.body_mut(path, position) else { return };
        if body.get(key::INLINE_MODEL).and_then(Value::as_i64) == Some(model) {
            return;
        }
        let Some(slot) = body.get_mut(key::INLINE_MODEL) else { return };
        *slot = Value::int(model);
        if let Some(values) = body.get_mut(key::IO_VALUES) {
            *values = values_container(cat, model);
        }
    }

    /// Empty a slot.
    pub fn clear_slot(&mut self, path: i64, position: usize) {
        if let Some(slot) = self.slot_mut(path, position) {
            *slot = Value::map(vec![(key::KIND, Value::int(8)), (key::BODY, Value::Nil)]);
        }
        self.set_snapshot_bypass_all(path, position, true);
        // What was assigned to the slot goes with the effect: the next effect put here must not inherit it.
        let wire = 20 * path + position as i64;
        self.drop_knob_controllers(wire);
        self.set_block_footswitch(wire, None, "", false);
        self.sync_split_active(path);
    }

    /// Controllers and footswitches name their slot by wire number: after two slots trade places, trade the numbers.
    fn exchange_wires(&mut self, a: i64, b: i64) {
        let swap = |w: i64| {
            if w == a {
                b
            } else if w == b {
                a
            } else {
                w
            }
        };
        let mut list = self.controllers();
        if list.iter().any(|c| c.wire == a || c.wire == b) {
            for c in &mut list {
                c.wire = swap(c.wire);
                if let Some(w) = c.raw.get_mut(5) {
                    *w = Value::int(c.wire);
                }
            }
            self.set_controllers(&list);
        }
        if let Some(Value::Array(table, _)) = self.tone.at_mut(&[3, 8]) {
            for sw in table.iter_mut() {
                if let Value::Array(recs, _) = sw {
                    for r in recs.iter_mut() {
                        if let Some(w) = r.get_mut(11).and_then(|i| i.get_mut(8)) {
                            if let Some(n) = w.as_i64() {
                                *w = Value::int(swap(n));
                            }
                        }
                    }
                }
            }
        }
    }

    /// Exchange two slots of a path (moving a block along the chain).
    pub fn swap_slots(&mut self, path: i64, a: usize, b: usize) {
        // Whether the move reaches the lower lane (between the split and merge slots).
        let lower = match self.tone.at(&[path, key::SLOTS]) {
            Some(Value::Array(items, _)) => {
                let find =
                    |k: Kind| items.iter().position(|r| Kind::from_wire(r.get(key::KIND).and_then(Value::as_i64).unwrap_or(-1)) == k);
                find(Kind::Split).zip(find(Kind::Join)).is_some_and(|(s, j)| [a, b].iter().any(|x| *x > s && *x < j))
            }
            _ => false,
        };
        if let Some(Value::Array(items, _)) = self.tone.at_mut(&[path, key::SLOTS]) {
            if a < items.len() && b < items.len() {
                items.swap(a, b);
            }
        }
        let wa = (20 * path + a as i64).max(0) as usize;
        let wb = (20 * path + b as i64).max(0) as usize;
        if let Some(Value::Array(snaps, _)) = self.tone.at_mut(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS]) {
            for snap in snaps {
                if let Some(Value::Array(table, _)) = snap.get_mut(3) {
                    if wa < table.len() && wb < table.len() {
                        table.swap(wa, wb);
                    }
                }
            }
        }
        self.exchange_wires(wa as i64, wb as i64);
        self.sync_split_active(path);
        // A split is on while its lower lane holds something.
        if lower {
            self.sync_split_active(path);
        }
    }

    pub fn set_enabled(&mut self, path: i64, position: usize, on: bool) {
        if let Some(Value::Bool(b)) = self.body_mut(path, position).and_then(|b| b.get_mut(key::ENABLED)) {
            *b = on;
        }
        let cur = self.tone.at(&[key::SNAPSHOT_SECTION, 6]).and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
        let wire = (20 * path + position as i64).max(0) as usize;
        if let Some(Value::Array(snaps, _)) = self.tone.at_mut(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS]) {
            if let Some(Value::Array(entry, _)) =
                snaps.get_mut(cur).and_then(|s| s.get_mut(3)).and_then(Value::as_array_mut).and_then(|t| t.get_mut(wire))
            {
                if let Some(Value::Bool(b)) = entry.get_mut(1) {
                    *b = on;
                }
            }
        }
    }

    /// How many slots each path has: the shape that tells which unit a document is for.
    pub fn layout(&self) -> Vec<usize> {
        (0..8).map_while(|d| self.tone.at(&[key::PATH0 + d, key::SLOTS]).and_then(Value::as_array).map(|a| a.len())).collect()
    }

    /// A whole-number setting of the preset (`tone[5]`), if the document has it.
    pub fn setting_int(&self, field: i64) -> Option<i64> {
        self.tone.at(&[key::SETTINGS, field])?.as_i64()
    }

    /// Change a whole-number setting the document already has. False when it doesn't have it.
    pub fn set_setting_int(&mut self, field: i64, value: i64) -> bool {
        match self.tone.at_mut(&[key::SETTINGS, field]) {
            Some(v @ Value::Int(..)) => {
                *v = Value::int(value);
                true
            }
            _ => false,
        }
    }

    /// Lane B's own Output block, kept inside the merge slot: body key 16, shaped like an Output
    /// slot's body (route at key 6, knob values at key 7). Its route, when the path has a merge slot.
    /// (Likewise the split slot carries lane B's own input at body key 14, route at key 5.)
    pub fn lane_b_output(&self, path: i64) -> Option<i64> {
        let Value::Array(items, _) = self.tone.at(&[path, key::SLOTS])? else { return None };
        let raw = items.iter().find(|r| Kind::from_wire(r.get(key::KIND).and_then(Value::as_i64).unwrap_or(-1)) == Kind::Join)?;
        raw.get(key::BODY)?.get(16)?.get(6).and_then(Value::as_i64)
    }

    /// Lane B's output knobs (gain, pan), kept next to its route in the merge slot (body key 16, values at key 7).
    pub fn lane_b_values(&self, path: i64) -> Vec<Value> {
        let Some(Value::Array(items, _)) = self.tone.at(&[path, key::SLOTS]) else { return Vec::new() };
        let join = items.iter().find(|r| Kind::from_wire(r.get(key::KIND).and_then(Value::as_i64).unwrap_or(-1)) == Kind::Join);
        join.and_then(|r| r.get(key::BODY)).and_then(|b| b.get(16)).and_then(|r| r.get(key::IO_VALUES)).map(read_values).unwrap_or_default()
    }

    pub fn set_lane_b_value(&mut self, path: i64, index: usize, value: Value) {
        let Some(Value::Array(items, _)) = self.tone.at_mut(&[path, key::SLOTS]) else { return };
        let Some(raw) = items.iter_mut().find(|r| Kind::from_wire(r.get(key::KIND).and_then(Value::as_i64).unwrap_or(-1)) == Kind::Join)
        else {
            return;
        };
        let arr = raw
            .get_mut(key::BODY)
            .and_then(|b| b.get_mut(16))
            .and_then(|r| r.get_mut(key::IO_VALUES))
            .and_then(|a| a.get_mut(key::ARRAY_VALUES));
        if let Some(Value::Array(vals, _)) = arr {
            if let Some(slot) = vals.get_mut(index) {
                *slot = value;
            }
        }
    }

    /// Route lane B's own output somewhere else (the same numbers as an Output block's route).
    /// Does nothing when the path has no merge slot, or its lane-B output record isn't there.
    pub fn set_lane_b_output(&mut self, path: i64, value: i64) {
        let Some(Value::Array(items, _)) = self.tone.at_mut(&[path, key::SLOTS]) else { return };
        let Some(raw) = items.iter_mut().find(|r| Kind::from_wire(r.get(key::KIND).and_then(Value::as_i64).unwrap_or(-1)) == Kind::Join)
        else {
            return;
        };
        if let Some(Value::Int(v, _)) = raw.get_mut(key::BODY).and_then(|b| b.get_mut(16)).and_then(|r| r.get_mut(6)) {
            *v = value;
        }
    }

    /// Whether a split path's two lanes merge again, or each lane ends in its own Output block.
    ///
    /// Routing rules (Line 6's manuals; issue #3): a split that is not merged always ends in two
    /// Output blocks, lane A's (the Output slot) and lane B's (inside the merge slot, see
    /// `lane_b_output`), each with its own route. So "no merge" and "lane B has its own output" are
    /// one case.
    ///
    /// Known (every pedal document seen, HX Stomp and Helix Floor, all merged): the merge slot's
    /// lane-B output is routed to 0 (None) with no knob values, and the merge attaches at or before
    /// the Output slot. Assumed (no unmerged document seen yet): dragging the merge past the end
    /// routes lane B's output somewhere (Multi by default) or attaches the merge past the Output slot.
    /// A path with no merge slot at all is not merged.
    pub fn lanes_merge(&self, path: i64) -> bool {
        let Some(Value::Array(items, _)) = self.tone.at(&[path, key::SLOTS]) else { return true };
        let kind_of = |r: &Value| Kind::from_wire(r.get(key::KIND).and_then(Value::as_i64).unwrap_or(-1));
        let Some(join) = items.iter().position(|r| kind_of(r) == Kind::Join) else { return false };
        if self.lane_b_output(path).is_some_and(|r| r != 0) {
            return false;
        }
        let out = items.iter().position(|r| kind_of(r) == Kind::Output);
        !matches!((self.attach(path, join), out), (Some(a), Some(o)) if a > o as i64)
    }

    /// Whether a path is split (the split's own "active" flag, set when it's placed).
    pub fn split_active(&self, path: i64) -> bool {
        let Some(Value::Array(items, _)) = self.tone.at(&[path, key::SLOTS]) else { return false };
        items
            .iter()
            .find(|r| Kind::from_wire(r.get(key::KIND).and_then(Value::as_i64).unwrap_or(-1)) == Kind::Split)
            .and_then(|r| r.get(key::BODY))
            .and_then(|b| b.get(18))
            .is_some_and(|v| matches!(v, Value::Bool(true)))
    }

    fn sync_split_active(&mut self, path: i64) {
        let Some(Value::Array(items, _)) = self.tone.at_mut(&[path, key::SLOTS]) else { return };
        let split_pos = items.iter().position(|r| Kind::from_wire(r.get(key::KIND).and_then(Value::as_i64).unwrap_or(-1)) == Kind::Split);
        let join_pos = items.iter().position(|r| Kind::from_wire(r.get(key::KIND).and_then(Value::as_i64).unwrap_or(-1)) == Kind::Join);
        let (Some(sp), Some(jp)) = (split_pos, join_pos) else { return };
        if sp >= jp {
            return;
        }
        let lower_has_block =
            items[sp + 1..jp].iter().any(|r| Kind::from_wire(r.get(key::KIND).and_then(Value::as_i64).unwrap_or(-1)) != Kind::Empty);
        for idx in [sp, jp] {
            if let Some(Value::Bool(active)) = items.get_mut(idx).and_then(|s| s.get_mut(key::BODY)).and_then(|b| b.get_mut(18)) {
                *active = lower_has_block;
            }
        }
    }

    /// Replace one parameter value, keeping its type. The one value after the listed parameters (a delay's Trails, a single
    /// cab's Mic) is added when the document lacks it: see `put_value`.
    pub fn set_value(&mut self, path: i64, position: usize, index: usize, value: Value) {
        self.keep_in_snapshot(path, position, false, index, &value);
        let Some(body) = self.body_mut(path, position) else { return };
        let has_values = body.get(key::VALUES).is_some();
        let arr = if has_values { body.get_mut(key::VALUES) } else { body.get_mut(key::IO_VALUES) };
        if let Some(container) = arr {
            put_value(container, index, value);
        }
    }

    /// The knobs of the cab paired with a block (amp + cab).
    pub fn paired_values(&self, path: i64, position: usize) -> Vec<Value> {
        let Some(Value::Array(items, _)) = self.tone.at(&[path, key::SLOTS]) else { return Vec::new() };
        items.get(position).and_then(|raw| raw.get(key::BODY)).and_then(|b| b.get(key::PAIRED_VALUES)).map(read_values).unwrap_or_default()
    }

    pub fn set_paired_value(&mut self, path: i64, position: usize, index: usize, value: Value) {
        self.keep_in_snapshot(path, position, true, index, &value);
        let Some(body) = self.body_mut(path, position) else { return };
        if let Some(container) = body.get_mut(key::PAIRED_VALUES) {
            put_value(container, index, value);
        }
    }
}

/// Set value `index` of a values container (`{2: count, 3: parameters, 4: [values]}`), keeping the old value's type. The value
/// just after the listed parameters (a delay's or reverb's Trails, a single cab's Mic) is only in the document once it has been
/// set: the pedal then stores it as one more value and counts it in field 2, not in field 3 (seen in its own saves, e.g. a
/// Plateaux with Trails on: `{2: 12, 3: 11, 4: [... 11 values, true]}`). So it is added the same way when it is missing;
/// any index past that is left alone.
fn put_value(container: &mut Value, index: usize, value: Value) {
    let params = container.get(3).and_then(Value::as_i64);
    let Some(Value::Array(items, _)) = container.get_mut(key::ARRAY_VALUES) else { return };
    if let Some(slot) = items.get_mut(index) {
        *slot = like(slot, value);
        return;
    }
    if index != items.len() || params != Some(index as i64) {
        return;
    }
    items.push(value);
    let total = items.len() as i64;
    if let Some(v) = container.get_mut(2) {
        *v = like(v, Value::int(total));
    }
}

/// `new` stored in the type `old` has: a whole number stays whole (rounded), a 32-bit float stays 32-bit, a 64-bit float stays
/// 64-bit (the encoding never changes under the pedal's offset table; AGENTS rule 2). Anything else is replaced as it comes.
pub(crate) fn like(old: &Value, new: Value) -> Value {
    let Some(n) = new.as_f64() else { return new };
    match old {
        Value::Int(_, f) => Value::Int(n.round() as i64, *f),
        Value::F32(_) => Value::F32(n as f32),
        Value::F64(_) => Value::F64(n),
        _ => new,
    }
}

/// A tempo in the type the slot already has; a slot that holds no number gets a 32-bit float.
fn tempo_like(old: &Value, bpm: f64) -> Value {
    match old {
        Value::Int(..) | Value::F32(_) | Value::F64(_) => like(old, Value::F64(bpm)),
        _ => Value::F32(bpm as f32),
    }
}

/// A model's knob values as the pedal stores them: `{2: count, 3: count, 4: [values]}`.
/// Decimals are 32-bit floats, whole numbers are integers, switches are true/false.
pub fn values_container(cat: &Catalog, model: i64) -> Value {
    let values: Vec<Value> = cat
        .default_values(model)
        .into_iter()
        .map(|(_, vt, d)| match vt {
            2 => Value::Bool(d == 1.0),
            0 => Value::int(d.round() as i64),
            _ => Value::F32(d as f32),
        })
        .collect();
    let n = values.len() as i64;
    Value::map(vec![(2, Value::int(n)), (3, Value::int(n)), (4, Value::Array(values, crate::msgpack::AUTO))])
}

/// A full slot map (`{19: kind, 20: body}`) for placing or live-adding a model.
/// Looper blocks (`kind_code == 22`) use outer kind `7` (`{8: model, 9: 22, 10: enabled, 7: values}`);
/// all other blocks use outer kind `6`.
pub fn block_slot(cat: &Catalog, model: i64, cab: Option<i64>, enabled: bool, with_values: bool) -> Value {
    if cab.is_none() && cat.kind_code(model) == 22 {
        let mut fields = vec![(key::INLINE_MODEL, Value::int(model)), (9, Value::int(22)), (key::ENABLED, Value::Bool(enabled))];
        if with_values {
            fields.push((key::IO_VALUES, values_container(cat, model)));
        }
        return Value::map(vec![(key::KIND, Value::int(7)), (key::BODY, Value::map(fields))]);
    }
    Value::map(vec![(key::KIND, Value::int(6)), (key::BODY, block_body(cat, model, cab, enabled, with_values))])
}

/// The body of an effect slot, built the way the pedal expects it:
/// model reference (key 24), kind (9), on/off (10), knobs (11) and the cab's knobs (12).
/// `with_values` false leaves the knobs out, which is how a live "add block" is sent.
pub fn block_body(cat: &Catalog, model: i64, cab: Option<i64>, enabled: bool, with_values: bool) -> Value {
    let kind = match cab {
        Some(c) => cat.paired_kind(model, c),
        None => cat.kind_code(model),
    };
    let reference = Value::map(vec![
        (23, Value::Bool(cab.is_some())),
        (key::MODEL, Value::int(model)),
        (key::PAIRED_MODEL, Value::int(cab.unwrap_or(-1))),
    ]);
    let mut fields = vec![(key::MODEL_REF, reference), (9, Value::int(kind)), (key::ENABLED, Value::Bool(enabled))];
    if with_values {
        fields.push((key::VALUES, values_container(cat, model)));
        let cab_values = match cab {
            Some(c) => values_container(cat, c),
            None => Value::map(vec![(2, Value::int(0)), (3, Value::int(0)), (4, Value::Array(Vec::new(), crate::msgpack::AUTO))]),
        };
        fields.push((key::PAIRED_VALUES, cab_values));
    }
    Value::map(fields)
}

fn read_values(array: &Value) -> Vec<Value> {
    array.get(key::ARRAY_VALUES).and_then(Value::as_array).cloned().unwrap_or_default()
}

fn read_slot(raw: &Value, path: i64, position: usize) -> SlotView {
    let kind = Kind::from_wire(raw.get(key::KIND).and_then(Value::as_i64).unwrap_or(-1));
    let Some(body) = raw.get(key::BODY) else {
        return SlotView { global: 0, path, position, kind, model: None, paired: None, enabled: None, values: Vec::new() };
    };
    let body = match kind {
        Kind::Split => body.get(key::SPLIT_BODY).unwrap_or(body),
        Kind::Join => body.get(key::JOIN_BODY).unwrap_or(body),
        _ => body,
    };
    let reference = body.get(key::MODEL_REF);
    let model = reference.and_then(|r| r.get(key::MODEL)).or_else(|| body.get(key::INLINE_MODEL)).and_then(Value::as_i64);
    let paired = reference.and_then(|r| r.get(key::PAIRED_MODEL)).and_then(Value::as_i64).filter(|n| *n >= 0);
    let values = body.get(key::VALUES).or_else(|| body.get(key::IO_VALUES)).map(read_values).unwrap_or_default();
    let enabled = match body.get(key::ENABLED) {
        Some(Value::Bool(b)) => Some(*b),
        _ => None,
    };
    SlotView { global: 0, path, position, kind, model, paired, enabled, values }
}

#[path = "devpreset_to_hlx.rs"]
mod to_hlx;

impl DevicePreset {
    /// A tiny made-up document for tests in other modules and crates (the `test-support` feature).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn tiny_for_tests() -> DevicePreset {
        let pairs = [0i64, 1, 2].iter().map(|k| (Value::int(*k), Value::map(vec![(1, Value::int(*k))]))).collect();
        DevicePreset {
            magic: Value::str("l6-helix\0"),
            table_fmt: 0xc4,
            table: Vec::new(),
            tone: Value::Map(pairs, 0x80),
            rest: Vec::new(),
        }
    }

    /// A made-up document whose first path (key 0) holds `slots`, with every section the offset table needs (it can be sent).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn path_for_tests(slots: Vec<Value>) -> DevicePreset {
        DevicePreset::paths_for_tests(vec![slots])
    }

    /// A test document that also has `n` Command Center commands, so that it reads as made for a unit with that layout.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn with_commands_for_tests(mut self, n: usize) -> DevicePreset {
        let items = (0..n).map(|_| Value::map(vec![(0, Value::int(0))])).collect();
        let section = Value::map(vec![(0, Value::Array(items, crate::msgpack::AUTO))]);
        if let Some(v) = self.tone.at_mut(&[key::COMMANDS]) {
            *v = section;
        }
        DevicePreset::parse(&self.encode_checked().expect("a test document that can be sent")).unwrap()
    }

    /// An Input slot as the pedal keeps it: source `route`, noise gate off, threshold -48 dB, decay 0.1 s.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn input_slot_for_tests(route: i64) -> Value {
        let values = vec![Value::Bool(false), Value::F32(-48.0), Value::F32(0.1)];
        let io = Value::map(vec![(2, Value::int(3)), (3, Value::int(3)), (4, Value::Array(values, crate::msgpack::AUTO))]);
        Value::map(vec![(key::KIND, Value::int(0)), (key::BODY, Value::map(vec![(5, Value::int(route)), (key::IO_VALUES, io)]))])
    }

    /// A test document with `n` snapshots and an empty controller table, so knobs can be put on snapshots.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn with_snapshots_for_tests(mut self, n: usize) -> DevicePreset {
        let snap = |i: usize| {
            Value::map(vec![
                (0, Value::Bool(true)),
                (2, Value::Array(Vec::new(), crate::msgpack::AUTO)),
                (key::SNAPSHOT_NAME, Value::str(&format!("Snap {}\0", i + 1))),
            ])
        };
        let section = Value::map(vec![
            (key::SNAPSHOTS, Value::Array((0..n).map(snap).collect(), crate::msgpack::AUTO)),
            (6, Value::int(0)),
            (8, Value::int(0)),
        ]);
        if let Value::Map(pairs, _) = &mut self.tone {
            for (k, v) in pairs.iter_mut() {
                match k.as_i64() {
                    Some(4) => *v = Value::Array((0..16).map(|_| Value::Nil).collect(), crate::msgpack::AUTO),
                    Some(x) if x == key::SNAPSHOT_SECTION => *v = section.clone(),
                    _ => {}
                }
            }
        }
        self
    }

    /// Say the preset is on snapshot `i` without touching any knob (a read of the pedal that was not settled).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn tone_for_tests_set_current_snapshot(&mut self, i: usize) {
        if let Some(v) = self.tone.at_mut(&[key::SNAPSHOT_SECTION, 6]) {
            *v = Value::int(i as i64);
        }
    }

    /// Put a wrong count of controller records in the snapshot section (to test finding and correcting it).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn tone_for_tests_set_assignment_count(&mut self, n: i64) {
        if let Some(v) = self.tone.at_mut(&[key::SNAPSHOT_SECTION, 8]) {
            *v = Value::int(n);
        }
    }

    /// A preset whose table is out of order the way one pedal copy was: records numbered 0, 1, 2, 5, 6 with two entries
    /// nobody owns in every snapshot, and a count of 0.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn table_out_of_order_for_tests() -> DevicePreset {
        let cat = crate::catalog::Catalog::load(&crate::catalog::test_support::mini_hx_edit_dir()).unwrap();
        let amp = cat.number_of_symbol("TS_TestAmp").unwrap();
        let delay = cat.number_of_symbol("TS_TestDelayStereo").unwrap();
        let mut d = DevicePreset::path_for_tests(vec![block_slot(&cat, amp, None, true, true), block_slot(&cat, delay, None, true, true)])
            .with_snapshots_for_tests(3);
        for i in 0..5 {
            let wire = d
                .slots()
                .iter()
                .filter(|s| s.kind == Kind::Block)
                .flat_map(|s| (0..s.values.len()).map(move |k| (s.wire_block(), k)))
                .nth(i);
            let (w, k) = wire.unwrap();
            assert!(d.put_on_snapshots(w, k, Value::F32(0.0), Value::F32(1.0)));
        }
        d.renumber_for_tests(&[(3, 5), (4, 6)], &[3, 4]);
        d.tone_for_tests_set_assignment_count(0);
        d
    }

    /// The document as it is, out of order or not (what a pedal could hold).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn encode_for_tests_as_is(&self) -> Vec<u8> {
        self.encode_with(self.computed_table().unwrap_or_else(|| self.table.clone()))
    }

    #[cfg(any(test, feature = "test-support"))]
    fn renumber_for_tests(&mut self, moves: &[(i64, i64)], leftovers: &[i64]) {
        for (was, t) in moves {
            if let Some(Value::Array(table, _)) = self.tone.get_mut(4) {
                for row in table.iter_mut() {
                    if let Value::Array(recs, _) = row {
                        for r in recs.iter_mut().filter(|r| r.get(0).and_then(Value::as_i64) == Some(*was)) {
                            if let Some(x) = r.get_mut(0) {
                                *x = Value::int(*t);
                            }
                        }
                    }
                }
            }
            if let Some(Value::Array(snaps, _)) = self.tone.at_mut(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS]) {
                for snap in snaps {
                    if let Some(Value::Array(recs, _)) = snap.get_mut(2) {
                        for r in recs.iter_mut() {
                            if let Value::Array(items, _) = r {
                                if items.get(1).and_then(Value::as_i64) == Some(*was) {
                                    items[1] = Value::int(*t);
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some(Value::Array(snaps, _)) = self.tone.at_mut(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS]) {
            for snap in snaps {
                if let Some(Value::Array(recs, _)) = snap.get_mut(2) {
                    let free = recs.iter().position(|r| r.as_array().and_then(|a| a.get(1)).and_then(Value::as_i64) == Some(64));
                    for (k, l) in leftovers.iter().enumerate() {
                        if let Some(p) = free.map(|f| f + k) {
                            recs[p] = Value::Array(vec![Value::Bool(false), Value::int(*l), Value::F32(0.4)], crate::msgpack::AUTO);
                        }
                    }
                }
            }
        }
    }

    /// The same with one path per entry of `paths` (keys 0, 1, ...).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn paths_for_tests(paths: Vec<Vec<Value>>) -> DevicePreset {
        let pairs = TABLE_ORDER
            .iter()
            .map(|k| {
                let path = (*k - key::PATH0) as usize;
                let section = if *k >= key::PATH0 && path < paths.len() {
                    Value::map(vec![(1, Value::int(*k)), (key::SLOTS, Value::Array(paths[path].clone(), crate::msgpack::AUTO))])
                } else {
                    Value::map(vec![(1, Value::int(*k))])
                };
                (Value::int(*k), section)
            })
            .collect();
        let doc = DevicePreset {
            magic: Value::str("l6-helix\0"),
            table_fmt: 0xc4,
            table: vec![0; 48],
            tone: Value::Map(pairs, 0x80),
            rest: Vec::new(),
        };
        DevicePreset::parse(&doc.encode_checked().expect("a test document that can be sent")).unwrap()
    }
}
