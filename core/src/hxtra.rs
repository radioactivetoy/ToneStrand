//! HXtra's snapshots 4-6 on the HX Stomp ("bank B"), read only.
//!
//! HXtra (<https://github.com/wisemandenny/hxtra>) is a community firmware for the HX Stomp. It keeps
//! snapshots 4-6 outside the preset's normal snapshot list (the stock parser has no bound on that
//! list, so more than three entries would overrun its memory on a Stomp: never add any there).
//! They go in one extra top-level tone key, `0x64`, appended after the stock keys: a bin16 holding
//! `"HX6B"`, version 1, 3 spare bytes, then three raw 0x260-byte snapshot records.
//!
//! The record layout comes from HXtra's research notes (`docs/research/m4/snapshots.md`), not from
//! a file made on an HXtra pedal. Nothing here writes: the key is kept as it is by
//! [`DevicePreset`] (a document read and saved unchanged keeps it byte for byte).

use crate::devpreset::DevicePreset;
use crate::msgpack::Value;

/// The top-level tone key HXtra appends.
pub const KEY: i64 = 0x64;
pub const MAGIC: &[u8; 4] = b"HX6B";
pub const VERSION: u8 = 1;
/// One snapshot record, as in the pedal's snapshot manager.
pub const RECORD_LEN: usize = 0x260;
/// The mark, the version and 3 spare bytes.
pub const HEADER_LEN: usize = 8;
/// The whole value: the header and three records (0x728 bytes).
pub const BLOB_LEN: usize = HEADER_LEN + 3 * RECORD_LEN;

/// Block on/off bytes at the start of a record.
pub const BLOCK_STATES: usize = 20;
/// 0 until the snapshot holds a sound.
const VALID_AT: usize = 0x24b;
/// Not documented: read as a little-endian f32 and shown only when it is a plausible BPM.
const TEMPO_AT: usize = 0x250;
/// The name text, NUL-terminated or 11 bytes (default `SNAPSHOT n`). HXtra's notes also name
/// `+0x24c` for a renamed snapshot; that byte seems to be a "renamed" flag, so it isn't read.
const NAME_AT: usize = 0x255;
const NAME_LEN: usize = 11;

/// One of snapshots 4-6.
#[derive(Clone, Debug, PartialEq)]
pub struct HxtraSnapshot {
    pub name: String,
    /// The snapshot holds a sound (HXtra fills an unused one from the current sound when it is first picked).
    pub valid: bool,
    pub tempo: Option<f32>,
    /// The record's first 20 bytes, one per block.
    pub block_states: [u8; BLOCK_STATES],
    /// The whole record, kept for later stages.
    pub raw: Vec<u8>,
}

impl HxtraSnapshot {
    /// Whether the block at this wire number (`20 * path + slot`) is on, if the byte reads as 0 or 1.
    ///
    /// Unverified: the bytes are taken to follow the slot's wire number, as snapshot entry 3 does
    /// for snapshots 1-3 (the HX Stomp has one path of 20 slots, and the record has 20 bytes), but
    /// this hasn't been checked against a file from an HXtra pedal.
    pub fn block_on(&self, wire: usize) -> Option<bool> {
        match self.block_states.get(wire)? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    fn read(record: &[u8]) -> Option<HxtraSnapshot> {
        if record.len() != RECORD_LEN {
            return None;
        }
        let mut block_states = [0u8; BLOCK_STATES];
        block_states.copy_from_slice(&record[..BLOCK_STATES]);
        let tempo = f32::from_le_bytes(record[TEMPO_AT..TEMPO_AT + 4].try_into().ok()?);
        let tempo = (tempo.is_finite() && (20.0..=300.0).contains(&tempo)).then_some(tempo);
        let text = &record[NAME_AT..NAME_AT + NAME_LEN];
        let text = &text[..text.iter().position(|b| *b == 0).unwrap_or(text.len())];
        let name: String = text.iter().map(|b| *b as char).filter(|c| (' '..='~').contains(c)).collect();
        Some(HxtraSnapshot { name: name.trim().to_owned(), valid: record[VALID_AT] != 0, tempo, block_states, raw: record.to_vec() })
    }
}

/// Snapshots 4-6 of a preset.
#[derive(Clone, Debug, PartialEq)]
pub struct BankB {
    pub snapshots: [HxtraSnapshot; 3],
}

/// Snapshots 4-6, when the document carries HXtra's key with the mark, version 1 and the exact length.
pub fn bank_b(doc: &DevicePreset) -> Option<BankB> {
    match doc.tone.get(KEY)? {
        // Only real binary values: a string holding the same bytes isn't what HXtra writes.
        Value::Bin(b, 0xc4..=0xc6) => read_blob(b),
        _ => None,
    }
}

/// Whether the document has a readable bank B (for marking presets in lists).
pub fn has_bank_b(doc: &DevicePreset) -> bool {
    bank_b(doc).is_some()
}

/// The key's bytes as snapshots 4-6; anything else (another mark, version or length) is `None`.
pub fn read_blob(blob: &[u8]) -> Option<BankB> {
    if blob.len() != BLOB_LEN || &blob[..4] != MAGIC || blob[4] != VERSION {
        return None;
    }
    let rec = |i: usize| HxtraSnapshot::read(&blob[HEADER_LEN + i * RECORD_LEN..HEADER_LEN + (i + 1) * RECORD_LEN]);
    Some(BankB { snapshots: [rec(0)?, rec(1)?, rec(2)?] })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// One record laid out as HXtra's notes describe it.
    pub(crate) fn record(name: &str, valid: bool, tempo: f32, on: &[usize]) -> Vec<u8> {
        let mut r = vec![0u8; RECORD_LEN];
        for w in on {
            r[*w] = 1;
        }
        r[VALID_AT] = valid as u8;
        r[TEMPO_AT..TEMPO_AT + 4].copy_from_slice(&tempo.to_le_bytes());
        let n = name.as_bytes();
        r[NAME_AT..NAME_AT + n.len().min(NAME_LEN)].copy_from_slice(&n[..n.len().min(NAME_LEN)]);
        r
    }

    /// The whole value of key 0x64 for three records.
    pub(crate) fn blob(records: [Vec<u8>; 3]) -> Vec<u8> {
        let mut b = MAGIC.to_vec();
        b.extend([VERSION, 0, 0, 0]);
        for r in records {
            b.extend(r);
        }
        b
    }

    pub(crate) fn sample_blob() -> Vec<u8> {
        blob([
            record("LEAD", true, 120.0, &[1, 3]),
            record("SNAPSHOT 5", false, f32::NAN, &[]),
            record("AMBIENTWASH", true, 1000.0, &[2, 19]),
        ])
    }

    /// A document that can be sent, with a snapshot names key (12) and HXtra's key after it, as HXtra writes it.
    pub(crate) fn document(value: Value) -> DevicePreset {
        let mut doc = DevicePreset::path_for_tests(Vec::new());
        if let Value::Map(pairs, _) = &mut doc.tone {
            pairs.push((Value::int(12), Value::Array(vec![Value::str("SNAPSHOT 1\0")], 0x90)));
            pairs.push((Value::int(KEY), value));
        }
        DevicePreset::parse(&doc.encode_checked().unwrap()).unwrap()
    }

    #[test]
    fn reads_names_validity_tempo_and_blocks() {
        let bank = read_blob(&sample_blob()).expect("a bank B");
        let [a, b, c] = &bank.snapshots;
        assert_eq!((a.name.as_str(), a.valid, a.tempo), ("LEAD", true, Some(120.0)));
        assert_eq!(a.block_on(1), Some(true));
        assert_eq!(a.block_on(2), Some(false));
        assert_eq!(a.block_on(20), None, "only 20 bytes");
        assert_eq!((b.name.as_str(), b.valid, b.tempo), ("SNAPSHOT 5", false, None));
        assert_eq!(c.name, "AMBIENTWASH", "11 bytes with no NUL");
        assert_eq!(c.tempo, None, "1000 BPM isn't plausible");
        assert_eq!(c.block_on(19), Some(true));
        assert_eq!(c.raw.len(), RECORD_LEN);
        let mut odd = record("X", true, 90.0, &[]);
        odd[0] = 7;
        assert_eq!(HxtraSnapshot::read(&odd).unwrap().block_on(0), None, "a byte other than 0 or 1 is unknown");
    }

    #[test]
    fn found_in_a_document_that_round_trips() {
        let doc = document(Value::Bin(sample_blob(), 0xc5));
        let bank = bank_b(&doc).expect("found under key 0x64");
        assert_eq!(bank.snapshots[0].name, "LEAD");
        // Backups, restores and slot writes go through encode / encode_checked: the key must stay byte for byte.
        let bytes = doc.encode_checked().unwrap();
        assert_eq!(doc.encode(), bytes);
        let back = DevicePreset::parse(&bytes).unwrap();
        assert_eq!(back.encode_checked().unwrap(), bytes);
        assert_eq!(bank_b(&back), Some(bank));
        // The value is written as HXtra writes it: bin16 (0xc5) with its length, right after key 0x64.
        let at = bytes.windows(3).rposition(|w| w == [0x64, 0xc5, 0x07]).expect("key and bin16 header");
        assert_eq!(bytes[at + 3], 0x28);
        assert_eq!(&bytes[at + 4..at + 8], MAGIC);
        assert_eq!(bytes.len(), at + 4 + BLOB_LEN, "the key is the last thing in the document");
        // The tone map's count counts the extra key. HXtra adds one to it at 0x3d, where the tone starts in
        // a pedal's file (its offset table is a str16); this test document's table is a bin8, so the tone starts at 0x3c.
        assert_eq!(bytes[0x3c], 0x80 | 11);
    }

    #[test]
    fn a_document_without_the_key_has_none() {
        assert!(bank_b(&DevicePreset::path_for_tests(Vec::new())).is_none());
    }

    #[test]
    fn refuses_anything_malformed() {
        let good = sample_blob();
        let mut magic = good.clone();
        magic[3] = b'C';
        let mut v2 = good.clone();
        v2[4] = 2;
        let short = good[..BLOB_LEN - 1].to_vec();
        let mut long = good.clone();
        long.push(0);
        for b in [magic, v2, short, long, Vec::new(), b"HX6B".to_vec(), vec![0xff; BLOB_LEN], good[..HEADER_LEN].to_vec()] {
            assert!(read_blob(&b).is_none(), "{} bytes", b.len());
            assert!(bank_b(&document(Value::Bin(b, 0xc5))).is_none());
        }
        // Not binary at all.
        for v in [Value::int(1), Value::str("HX6B"), Value::Nil, Value::Array(vec![], 0x90), Value::map(vec![(1, Value::int(1))])] {
            assert!(bank_b(&document(v)).is_none());
        }
        // Every length up to the real one, none of which may panic.
        for n in 0..=BLOB_LEN + 4 {
            let mut b = good.clone();
            b.resize(n, 0);
            assert_eq!(read_blob(&b).is_some(), n == BLOB_LEN);
        }
    }
}
