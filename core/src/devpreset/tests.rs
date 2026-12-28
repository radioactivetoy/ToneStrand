use super::*;

/// A tiny made-up document: an unchanged round trip must be byte-exact and
/// the offset table must point at each key.
#[test]
fn rebuilds_its_offset_table() {
    let mut pairs = Vec::new();
    for k in [0i64, 1, 2, 3, 4, 5, 6, 7, 10] {
        pairs.push((Value::int(k), Value::map(vec![(1, Value::int(k))])));
    }
    let doc = DevicePreset {
        magic: Value::str("l6-helix\0"),
        table_fmt: 0xc4,
        table: Vec::new(),
        tone: Value::Map(pairs, 0x80),
        rest: Vec::new(),
    };
    let blob = doc.encode();
    let back = DevicePreset::parse(&blob).unwrap();
    assert_eq!(back.encode(), blob);
    assert_eq!(back.encode_checked().unwrap(), blob);
    let t = &back.table;
    let tone_at = u32::from_le_bytes([t[0], t[1], t[2], t[3]]) as usize;
    assert_eq!(blob[tone_at], 0x89);
    let k0 = u32::from_le_bytes([t[4], t[5], t[6], t[7]]) as usize;
    assert_eq!(blob[k0], 0x00);
}

fn tiny(keys: &[i64]) -> DevicePreset {
    let pairs = keys.iter().map(|k| (Value::int(*k), Value::map(vec![(1, Value::int(*k))]))).collect();
    DevicePreset { magic: Value::str("l6-helix\0"), table_fmt: 0xc4, table: vec![0; 48], tone: Value::Map(pairs, 0x80), rest: Vec::new() }
}

/// A section the offset table points at is missing: the stale table must never go to the pedal.
#[test]
fn refuses_to_send_a_stale_offset_table() {
    let doc = tiny(&[0, 1, 2]);
    assert!(doc.computed_table().is_none());
    assert!(doc.encode_checked().is_err());
}

/// Values after the tone are kept on a round trip, and such a document isn't sent.
#[test]
fn keeps_trailing_values() {
    let doc = tiny(&[0, 1, 2, 3, 4, 5, 6, 7, 10]);
    let mut blob = doc.encode();
    blob.extend(Value::int(42).encode());
    let back = DevicePreset::parse(&blob).unwrap();
    assert_eq!(back.encode(), blob);
    assert!(back.encode_checked().is_err());
}

#[test]
fn wire_block_addresses_second_path_from_twenty() {
    let s0 =
        SlotView { global: 3, path: 0, position: 3, kind: Kind::Block, model: None, paired: None, enabled: Some(true), values: Vec::new() };
    let s1 = SlotView {
        global: 15,
        path: 1,
        position: 1,
        kind: Kind::Block,
        model: None,
        paired: None,
        enabled: Some(true),
        values: Vec::new(),
    };
    assert_eq!(s0.wire_block(), 3);
    assert_eq!(s1.wire_block(), 21);
    assert_eq!(Kind::from_wire(7), Kind::Block);
}

#[cfg(test)]
mod fixture_tests {
    use super::*;

    /// With HX_FIXTURE pointing at a preset document captured from a pedal,
    /// reading and writing it back unchanged must give the same bytes.
    #[test]
    fn real_document_round_trips() {
        let Ok(path) = std::env::var("HX_FIXTURE") else { return };
        let blob = std::fs::read(path).unwrap();
        let doc = DevicePreset::parse(&blob).unwrap_or_else(|e| panic!("parse: {e}"));
        assert!(!doc.slots().is_empty());
        assert_eq!(doc.encode(), blob, "round trip changed the bytes");
    }
}

#[cfg(test)]
mod editing_tests {
    use super::*;

    /// Offline chain editing on a real pedal document: add, move, remove.
    #[test]
    fn add_move_remove_offline() {
        let (Ok(path), Some(dir)) = (std::env::var("HX_FIXTURE"), crate::catalog::find_dir(None)) else { return };
        let cat = crate::catalog::Catalog::load(&dir).unwrap();
        let mut doc = DevicePreset::parse(&std::fs::read(path).unwrap()).unwrap();
        let empty = doc.slots().into_iter().find(|s| s.kind == Kind::Empty && s.path == 0).unwrap();
        let scream = cat.number_of_symbol("HD2_DistScream808Mono").unwrap();
        doc.place_model(&cat, 0, empty.position, scream, None);
        let back = DevicePreset::parse(&doc.encode()).unwrap();
        let s = back.slots().into_iter().find(|s| s.position == empty.position && s.path == 0).unwrap();
        assert_eq!(s.kind, Kind::Block);
        assert_eq!(s.model, Some(scream));
        assert_eq!(s.values.len(), 3, "Scream 808 has three knobs");
        let mut back = back;
        back.swap_slots(0, empty.position, empty.position + 1);
        assert_eq!(back.slots()[empty.global + 1].model, Some(scream));
        back.clear_slot(0, empty.position + 1);
        let again = DevicePreset::parse(&back.encode()).unwrap();
        assert_eq!(again.slots()[empty.global + 1].kind, Kind::Empty);
    }

    #[test]
    fn hlx_add_move_remove() {
        let Some(dir) = crate::catalog::find_dir(None) else { return };
        let cat = crate::catalog::Catalog::load(&dir).unwrap();
        let mut doc = crate::hlx::blank("t");
        let n = cat.number_of_symbol("HD2_DistScream808Mono").unwrap();
        let (m, st) = cat.hlx_model(n).unwrap();
        crate::hlx::place_model(
            &mut doc,
            "dsp0",
            0,
            2,
            None,
            &crate::hlx::NewModel { model: &m, stereo: st, params: &cat.default_values(n), cab: None },
        )
        .unwrap();
        let b = crate::hlx::blocks(&doc).into_iter().next().unwrap();
        assert_eq!(b.model, "HD2_DistScream808");
        assert_eq!(b.position, 2);
        crate::hlx::move_block(&mut doc, &b, 3);
        let b = crate::hlx::blocks(&doc).into_iter().next().unwrap();
        assert_eq!(b.position, 3);
        crate::hlx::remove_block(&mut doc, &b);
        assert!(crate::hlx::blocks(&doc).is_empty());
    }
}

#[cfg(test)]
mod live_slot_tests {
    use super::*;

    /// A split slot as the pedal keeps it: its own record (field 15) names the model and holds the knobs.
    #[test]
    fn a_splits_type_changes_in_its_own_record() {
        let cat = crate::catalog::Catalog::load(&crate::catalog::test_support::mini_hx_edit_dir()).unwrap();
        let amp = cat.number_of_symbol("TS_TestAmp").unwrap();
        let record = Value::map(vec![
            (key::INLINE_MODEL, Value::int(amp + 1000)),
            (13, Value::int(4)),
            (key::IO_VALUES, Value::map(vec![(2, Value::int(0)), (3, Value::int(0)), (4, Value::Array(Vec::new(), 0x90))])),
        ]);
        let split = Value::map(vec![(key::KIND, Value::int(2)), (key::BODY, Value::map(vec![(key::SPLIT_BODY, record)]))]);
        let mut doc = DevicePreset::path_for_tests(vec![split]);
        doc.set_routing_model(&cat, 0, 0, amp);
        let slot = &doc.slots()[0];
        assert_eq!(slot.model, Some(amp));
        assert_eq!(slot.values.len(), cat.default_values(amp).len(), "the new model's knobs");
        assert_eq!(doc.attach(0, 0), Some(4), "where it sits is kept");
    }

    #[test]
    fn a_slots_effect_comes_back_in_the_shape_a_live_add_sends() {
        let cat = crate::catalog::Catalog::load(&crate::catalog::test_support::mini_hx_edit_dir()).unwrap();
        let amp = cat.number_of_symbol("TS_TestAmp").unwrap();
        let empty = Value::map(vec![(key::KIND, Value::int(8)), (key::BODY, Value::Nil)]);
        let doc = DevicePreset::path_for_tests(vec![block_slot(&cat, amp, None, false, true), empty]);
        let back = doc.live_add_slot(0, 0).expect("an effect");
        let sent = block_slot(&cat, amp, None, false, false);
        assert_eq!(back.encode(), sent.encode(), "model, kind and on/off; no knob values");
        assert!(doc.live_add_slot(0, 1).is_none(), "an empty place has nothing to put back");
        assert!(doc.live_add_slot(0, 5).is_none(), "no such place");
    }
}

#[cfg(test)]
mod command_tests {
    use super::*;

    /// A tiny document with a Command Center of 13 empty slots, as the HX Stomp keeps it.
    fn with_commands() -> DevicePreset {
        let zeros = || Value::Array((0..7).map(|_| Value::int(0)).collect(), crate::msgpack::AUTO);
        let cc = Value::map(vec![
            (0, Value::Array((0..13).map(|_| Value::int(0)).collect(), crate::msgpack::AUTO)),
            (1, Value::Array((0..13).map(|_| zeros()).collect(), crate::msgpack::AUTO)),
        ]);
        let mut pairs: Vec<(Value, Value)> =
            [0i64, 1, 3, 4, 5, 6, 7, 10].iter().map(|k| (Value::int(*k), Value::map(vec![(1, Value::int(*k))]))).collect();
        pairs.insert(4, (Value::int(2), cc));
        DevicePreset {
            magic: Value::str("l6-helix\0"),
            table_fmt: 0xc4,
            table: vec![0; 48],
            tone: Value::Map(pairs, 0x80),
            rest: Vec::new(),
        }
    }

    #[test]
    fn a_command_is_set_read_and_survives_a_round_trip() {
        let mut d = with_commands();
        assert_eq!(d.command_count(), 13);
        assert_eq!(d.command(6), None);
        // FS 1 (slot 6): HX Preset, preset value 39.
        assert!(d.set_command(6, 14, &[39]));
        // FS 2 (slot 7): HX Snapshot, Press/Release, press = snapshot 3 (value 5).
        assert!(d.set_command(7, 15, &[0, 5, 0]));
        assert_eq!(d.command(6), Some((14, vec![39, 0, 0, 0, 0, 0])));
        assert_eq!(d.command(7), Some((15, vec![0, 5, 0, 0, 0, 0])));
        let back = DevicePreset::parse(&d.encode()).unwrap();
        assert_eq!(back.command(6), Some((14, vec![39, 0, 0, 0, 0, 0])));
        assert_eq!(back.command(7), Some((15, vec![0, 5, 0, 0, 0, 0])));
        // Emptying a slot clears its arguments too.
        assert!(d.set_command(6, 0, &[39]));
        assert_eq!(d.command(6), None);
        assert!(!d.set_command(13, 14, &[]), "there is no slot 13");
    }

    /// A document with the footswitch table's records for five Command Center switches.
    fn with_switches() -> DevicePreset {
        let mut d = with_commands();
        let rec = || {
            Value::Array(
                vec![Value::map(vec![
                    (10, Value::int(7)),
                    (
                        11,
                        Value::map(vec![(0, Value::int(3)), (5, Value::str("CC Value")), (6, Value::int(462860)), (7, Value::Bool(false))]),
                    ),
                    (12, Value::Bool(true)),
                ])],
                crate::msgpack::AUTO,
            )
        };
        let table = Value::map(vec![(7, Value::int(2)), (8, Value::Array((0..5).map(|_| rec()).collect(), crate::msgpack::AUTO))]);
        if let Value::Map(pairs, _) = &mut d.tone {
            for (k, v) in pairs.iter_mut() {
                if k.as_i64() == Some(3) {
                    *v = table.clone();
                }
            }
        }
        d
    }

    /// `HX_FIXTURE` is a pedal document, `HLX_FIXTURE` the Stomp preset "Wish acoustic" exported by another
    /// editor: its Command Center goes to the pedal document, with the wait held to 20 and the snapshots'
    /// own values.
    #[test]
    fn a_hlx_command_center_goes_to_the_pedal_document() {
        let (Ok(tpl), Ok(file), Some(dir)) = (std::env::var("HX_FIXTURE"), std::env::var("HLX_FIXTURE"), crate::catalog::find_dir(None))
        else {
            return;
        };
        let cat = crate::catalog::Catalog::load(&dir).unwrap();
        let template = DevicePreset::parse(&std::fs::read(tpl).unwrap()).unwrap();
        let json = crate::hlx::parse_text(&std::fs::read_to_string(file).unwrap()).unwrap();
        if json.pointer("/data/tone/commandInst1/@command").and_then(serde_json::Value::as_i64) != Some(18) {
            return;
        }
        let (out, notes) = DevicePreset::from_hlx(&template, &json, &cat).unwrap();
        assert_eq!(out.command(0), Some((18, vec![5, 55, 66, 20, 0, 0])), "wait held to 20");
        assert!(notes.iter().any(|n| n.contains("limit of 20")), "{notes:?}");
        assert_eq!(out.command(1), Some((19, vec![5, 7, 9, 11, 0, 0])));
        assert_eq!(out.command(2), Some((20, vec![2, 0, 0, 0, 0, 0])));
        assert_eq!(out.command(3), Some((13, vec![1, 3, 1, 3, 20, 0])));
        assert_eq!(out.command(4), Some((17, vec![4, 0, 0, 0, 0, 0])));
        assert_eq!(out.command(6), Some((2, vec![1, 0, 0, 0, 1, 0])), "FS 1: CC Toggle, momentary");
        assert_eq!(out.command_momentary(6), Some(true));
        assert_eq!(out.command(7), Some((2, vec![3, 22, 33, 11, 0, 33])), "FS 2: CC Toggle, latching");
        assert_eq!(out.command_momentary(7), Some(false));
        assert_eq!(out.command(8), Some((5, vec![4, 4, 22, 0, 0, 0])));
        assert_eq!(out.command(9), Some((15, vec![0, 4, 0, 0, 0, 0])));
        assert_eq!(out.command(10), Some((15, vec![1, 4, 5, 0, 0, 0])));
        assert_eq!(out.command(11), Some((3, vec![5, 23, 11, 99, 0, 0])));
        assert_eq!(out.command(12), None, "the file has no EXP 2");
        let back = DevicePreset::parse(&out.encode()).unwrap();
        assert_eq!(back.command(7), out.command(7));
        // Snapshot 1 keeps the file's own values for Instant 1.
        let rows = back.tone.at(&[10, 10]).and_then(Value::as_array).unwrap();
        let snap0 = DevicePreset::snapshot_command_rows(&rows[0]);
        assert_eq!(snap0[0], (0, false, vec![0, 5, 55, 66, 20, 0, 0]));
    }
    /// The pedal's own rows (captured from an HX Stomp): the id is in the list, rows start with 0 except
    /// HX Preset's, and a CC Toggle's fifth argument is its Momentary flag.
    #[test]
    fn rows_follow_the_pedals_own_layout_and_momentary_is_kept_in_two_places() {
        let mut d = with_switches();
        assert!(d.set_command(0, 18, &[5, 55, 66, 20]));
        assert!(d.set_command(6, 14, &[1]));
        let rows = d.tone.at(&[2, 1]).and_then(Value::as_array).unwrap();
        let first = |i: usize| rows[i].as_array().unwrap()[0].as_i64().unwrap();
        assert_eq!((first(0), first(6)), (0, 14), "only HX Preset repeats its id");
        assert_eq!(d.command(0), Some((18, vec![5, 55, 66, 20, 0, 0])));
        // A row the pedal wrote (id only in the list) is read too.
        assert_eq!(d.command(6), Some((14, vec![1, 0, 0, 0, 0, 0])));

        // A CC Toggle on FS 2 (slot 7): the switch is named and starts latching.
        assert!(d.set_command(7, 2, &[3, 22, 33, 11]));
        assert_eq!(d.command_momentary(7), Some(false));
        assert_eq!(d.command(7), Some((2, vec![3, 22, 33, 11, 0, 33])));
        let name = d.tone.at(&[3, 8]).and_then(Value::as_array).unwrap()[1].as_array().unwrap()[0].get(11).unwrap().get(5).unwrap();
        assert_eq!(name.as_str().map(|s| s.trim_end_matches('\0')), Some("CC Toggle"));
        // Momentary on: the flag and the fifth argument change, the current state goes back to 0.
        assert!(d.set_command_momentary(7, true));
        assert_eq!(d.command_momentary(7), Some(true));
        assert_eq!(d.command(7), Some((2, vec![3, 22, 33, 11, 1, 0])));
        // Editing a field keeps the flag.
        assert!(d.set_command(7, 2, &[4, 22, 33, 11]));
        assert_eq!(d.command(7), Some((2, vec![4, 22, 33, 11, 1, 0])));
        let back = DevicePreset::parse(&d.encode()).unwrap();
        assert_eq!(back.command_momentary(7), Some(true));
        assert_eq!(back.command(7), d.command(7));
        // A Hotkey on FS 3 (slot 8) starts momentary, with the flag in its fifth argument and its own name.
        assert!(d.set_command(8, 12, &[3, 1, 4, 5]));
        assert_eq!(d.command_momentary(8), Some(true));
        assert_eq!(d.command(8), Some((12, vec![3, 1, 4, 5, 1, 0])));
        let name = d.tone.at(&[3, 8]).and_then(Value::as_array).unwrap()[2].as_array().unwrap()[0].get(11).unwrap().get(5).unwrap();
        assert_eq!(name.as_str().map(|s| s.trim_end_matches('\0')), Some("Hotkey"));
        // A slot that isn't a footswitch has no flag.
        assert_eq!(d.command_momentary(0), None);
        assert!(!d.set_command_momentary(0, true));
    }

    /// The presets read from a real HX Stomp: "Shine on 2" has HX Preset on FS 1 and FS 2.
    /// `HX_COMMANDS_FIXTURE` is such a pedal document.
    #[test]
    fn a_real_presets_commands_are_read() {
        let Ok(path) = std::env::var("HX_COMMANDS_FIXTURE") else { return };
        let d = DevicePreset::parse(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(d.command_count(), 13);
        assert_eq!(d.command(6), Some((14, vec![1, 0, 0, 0, 0, 0])), "FS 1: previous preset");
        assert_eq!(d.command(7), Some((14, vec![0, 0, 0, 0, 0, 0])), "FS 2: next preset");
        assert_eq!(d.command(0), None);
        // Editing one slot and re-encoding keeps the rest: the other command, the blocks, the names.
        let mut e = d.clone();
        assert!(e.set_command(6, 15, &[0, 4, 0]));
        let back = DevicePreset::parse(&e.encode()).unwrap();
        assert_eq!(back.command(6), Some((15, vec![0, 4, 0, 0, 0, 0])));
        assert_eq!(back.command(7), d.command(7));
        assert_eq!(back.snapshot_names(), d.snapshot_names());
        assert_eq!(
            back.slots().iter().map(|s| (s.kind, s.model)).collect::<Vec<_>>(),
            d.slots().iter().map(|s| (s.kind, s.model)).collect::<Vec<_>>()
        );
    }
}

#[cfg(test)]
mod setting_tests {
    use super::*;

    /// `HX_FIXTURE` is a pedal document, `HLX_FIXTURE` a .hlx: the file's guitar impedance and pad go to the
    /// pedal document's settings (fields 30 and 134), and a file without them leaves the template's.
    #[test]
    fn guitar_impedance_and_pad_are_carried_from_a_hlx() {
        let (Ok(tpl), Ok(file), Some(dir)) = (std::env::var("HX_FIXTURE"), std::env::var("HLX_FIXTURE"), crate::catalog::find_dir(None))
        else {
            return;
        };
        let cat = crate::catalog::Catalog::load(&dir).unwrap();
        let template = DevicePreset::parse(&std::fs::read(tpl).unwrap()).unwrap();
        let mut json = crate::hlx::parse_text(&std::fs::read_to_string(file).unwrap()).unwrap();
        json["data"]["tone"]["global"]["@guitarinputZ"] = serde_json::json!(8);
        json["data"]["tone"]["global"]["@guitarpad"] = serde_json::json!(2);
        let (out, notes) = DevicePreset::from_hlx(&template, &json, &cat).unwrap();
        assert_eq!((out.setting_int(key::GUITAR_IN_Z), out.setting_int(key::GUITAR_PAD)), (Some(8), Some(2)));
        assert!(!notes.iter().any(|n| n.contains("guitar")), "{notes:?}");
        let back = DevicePreset::parse(&out.encode()).unwrap();
        assert_eq!((back.setting_int(key::GUITAR_IN_Z), back.setting_int(key::GUITAR_PAD)), (Some(8), Some(2)));
    }
}

#[cfg(test)]
mod snapshot_command_tests {
    use super::*;

    fn row(head: i64, vals: &[i64]) -> Value {
        Value::Array(
            vec![Value::int(head), Value::Bool(false), Value::Array(vals.iter().map(|v| Value::int(*v)).collect(), crate::msgpack::AUTO)],
            crate::msgpack::AUTO,
        )
    }

    /// A document with 13 empty Command Center slots and three snapshots, each with 13 unused records.
    fn doc() -> DevicePreset {
        let zeros = || Value::Array((0..7).map(|_| Value::int(0)).collect(), crate::msgpack::AUTO);
        let cc = Value::map(vec![
            (0, Value::Array((0..13).map(|_| Value::int(0)).collect(), crate::msgpack::AUTO)),
            (1, Value::Array((0..13).map(|_| zeros()).collect(), crate::msgpack::AUTO)),
        ]);
        // A snapshot is a map: 0 valid, 1 the command records.
        let snap = || {
            Value::map(vec![(0, Value::Bool(true)), (1, Value::Array((0..13).map(|_| row(13, &[0; 7])).collect(), crate::msgpack::AUTO))])
        };
        let snaps = Value::map(vec![(10, Value::Array((0..3).map(|_| snap()).collect(), crate::msgpack::AUTO))]);
        let mut pairs: Vec<(Value, Value)> =
            [0i64, 1, 3, 4, 5, 6, 7].iter().map(|k| (Value::int(*k), Value::map(vec![(1, Value::int(*k))]))).collect();
        pairs.insert(4, (Value::int(2), cc));
        pairs.push((Value::int(10), snaps));
        DevicePreset {
            magic: Value::str("l6-helix\0"),
            table_fmt: 0xc4,
            table: vec![0; 48],
            tone: Value::Map(pairs, 0x80),
            rest: Vec::new(),
        }
    }

    fn rows(d: &DevicePreset, snap: usize) -> Vec<(i64, Vec<i64>)> {
        let s = d.tone.at(&[10, 10]).and_then(Value::as_array).unwrap();
        DevicePreset::snapshot_command_rows(&s[snap]).into_iter().map(|(h, _, v)| (h, v)).collect()
    }

    #[test]
    fn snapshot_commands_get_one_record_per_snapshot_in_slot_order_with_padding() {
        let mut d = doc();
        assert!(d.set_command(7, 15, &[0, 4, 0]));
        for n in 0..3 {
            let r = rows(&d, n);
            assert_eq!(r.len(), 13);
            assert_eq!(r[0], (7, vec![0, 0, 4, 0, 0, 0, 0]));
            assert!(r[1..].iter().all(|(h, v)| *h == 13 && v.iter().all(|x| *x == 0)), "padding after the record");
        }
        // A second command sorts before it; the first keeps its values.
        assert!(d.set_command(6, 15, &[0, 3, 0]));
        let r = rows(&d, 0);
        assert_eq!((r[0].0, r[1].0), (6, 7));
        assert_eq!(r[0].1, vec![0, 0, 3, 0, 0, 0, 0]);
    }

    #[test]
    fn a_snapshots_own_value_survives_changes_to_other_slots_and_resets_with_its_own() {
        let mut d = doc();
        d.set_command(6, 15, &[0, 3, 0]);
        d.set_command(7, 15, &[0, 4, 0]);
        // Snapshot 2 presses snapshot 3 on slot 7 instead of the base 4.
        if let Some(Value::Array(rows, _)) =
            d.tone.at_mut(&[10, 10]).and_then(Value::as_array_mut).and_then(|a| a.get_mut(1)).and_then(|s| s.get_mut(1))
        {
            rows[1] = row(7, &[0, 0, 5, 0, 0, 0, 0]);
        }
        // Changing slot 6 leaves slot 7's own value alone.
        d.set_command(6, 15, &[0, 2, 0]);
        assert_eq!(rows(&d, 1)[0], (6, vec![0, 0, 2, 0, 0, 0, 0]));
        assert_eq!(rows(&d, 1)[1], (7, vec![0, 0, 5, 0, 0, 0, 0]));
        // Changing slot 7 itself starts it again from its base.
        d.set_command(7, 15, &[0, 4, 0]);
        assert_eq!(rows(&d, 1)[1], (7, vec![0, 0, 4, 0, 0, 0, 0]));
    }

    #[test]
    fn a_value_set_in_one_snapshot_leaves_the_others_and_the_type_alone() {
        let mut d = doc();
        d.set_command(7, 15, &[0, 4, 0]);
        let current = d.current_snapshot();
        let other = if current == 1 { 2 } else { 1 };
        assert!(d.set_command_values(other, 7, &[0, 5, 0]));
        assert_eq!(d.snapshot_command_args(other, 7), Some(vec![0, 5, 0, 0, 0, 0]));
        assert_eq!(d.snapshot_command_args(current, 7), Some(vec![0, 4, 0, 0, 0, 0]));
        assert_eq!(d.command(7), Some((15, vec![0, 4, 0, 0, 0, 0])), "the row follows the selected snapshot only");
        // In the selected snapshot the row changes too.
        assert!(d.set_command_values(current, 7, &[0, 3, 0]));
        assert_eq!(d.command(7), Some((15, vec![0, 3, 0, 0, 0, 0])));
        assert_eq!(d.snapshot_command_args(other, 7), Some(vec![0, 5, 0, 0, 0, 0]));
        // HX Preset has one value for all.
        d.set_command(6, 14, &[2]);
        assert!(d.set_command_values(other, 6, &[7]));
        assert_eq!(d.command(6), Some((14, vec![7, 0, 0, 0, 0, 0])));
        assert_eq!(d.snapshot_command_args(other, 6), None);
        assert!(!d.set_command_values(other, 0, &[1]), "no command in slot 0");
    }
    #[test]
    fn hx_preset_has_no_record_and_clearing_a_command_removes_its_record() {
        let mut d = doc();
        d.set_command(6, 14, &[5]);
        assert!(rows(&d, 0).iter().all(|(h, _)| *h == 13), "an HX Preset command has no per-snapshot record");
        d.set_command(7, 15, &[0, 4, 0]);
        d.set_command(6, 15, &[0, 3, 0]);
        assert_eq!(rows(&d, 2).iter().filter(|(h, _)| *h != 13).count(), 2);
        d.set_command(6, 0, &[]);
        assert_eq!(rows(&d, 2).iter().filter(|(h, _)| *h != 13).count(), 1);
        // From a snapshot command to HX Preset, the record goes.
        d.set_command(7, 14, &[0]);
        assert_eq!(rows(&d, 2).iter().filter(|(h, _)| *h != 13).count(), 0);
    }

    /// Every real preset: showing each snapshot and coming back leaves the document as it was.
    #[test]
    fn showing_snapshots_and_coming_back_changes_nothing_in_real_presets() {
        let Ok(dir) = std::env::var("HX_PRESETS_DIR") else { return };
        let mut differs = Vec::new();
        let mut switched = 0;
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let path = e.path();
            if path.extension().and_then(|x| x.to_str()) != Some("hxpreset") {
                continue;
            }
            let mut d = DevicePreset::parse(&std::fs::read(&path).unwrap()).unwrap();
            let home = d.current_snapshot();
            // Once to settle: a stored command row may differ from the snapshot's own.
            assert!(d.show_snapshot(home));
            let before = d.encode();
            for i in (0..d.snapshot_names().len()).filter(|i| *i != home) {
                assert!(d.show_snapshot(i));
                switched += 1;
            }
            assert!(d.show_snapshot(home));
            if d.encode() != before {
                differs.push(path.display().to_string());
            }
        }
        println!("switched {switched} times");
        // A knob on snapshots: what is set on screen is still there after looking at another snapshot,
        // and the other snapshot keeps its own value.
        let mut kept = 0;
        for e in std::fs::read_dir(std::env::var("HX_PRESETS_DIR").unwrap()).unwrap().flatten() {
            let Ok(bytes) = std::fs::read(e.path()) else { continue };
            let Ok(mut d) = DevicePreset::parse(&bytes) else { continue };
            let fam = crate::snapshots::family_of_device(d.guess_device());
            let home = d.current_snapshot();
            let other = usize::from(home == 0);
            let slots = d.slots();
            for c in d.controllers().into_iter().filter(|c| c.controller == fam.snapshots_ctrl && c.kind == 0 && !c.cab) {
                let Some(s) = slots.iter().find(|s| 20 * s.path + s.position as i64 == c.wire) else { continue };
                if !matches!(s.values.get(c.index), Some(Value::F32(_))) {
                    continue;
                }
                let value = |d: &DevicePreset| d.slots()[s.global].values[c.index].clone();
                d.show_snapshot(other);
                let theirs = value(&d);
                d.show_snapshot(home);
                d.set_value(s.path, s.position, c.index, Value::F32(0.123));
                d.show_snapshot(other);
                assert_eq!(value(&d), theirs);
                d.show_snapshot(home);
                assert_eq!(value(&d), Value::F32(0.123));
                kept += 1;
            }
        }
        println!("kept {kept} edited knobs");
        assert!(kept > 0);
        // Putting a free knob on snapshots: the others keep its old value, and the other assignments stay.
        let mut added = 0;
        for e in std::fs::read_dir(std::env::var("HX_PRESETS_DIR").unwrap()).unwrap().flatten() {
            let Ok(bytes) = std::fs::read(e.path()) else { continue };
            let Ok(mut d) = DevicePreset::parse(&bytes) else { continue };
            let home = d.current_snapshot();
            let other = usize::from(home == 0);
            d.show_snapshot(home);
            let before = d.controllers();
            let free = d.slots().into_iter().find_map(|s| {
                let wire = 20 * s.path + s.position as i64;
                (s.kind == Kind::Block && matches!(s.values.first(), Some(Value::F32(_))))
                    .then_some((s, wire))
                    .filter(|(_, w)| !before.iter().any(|c| c.wire == *w && c.index == 0))
            });
            let Some((s, wire)) = free else { continue };
            let old = s.values[0].clone();
            assert!(d.put_on_snapshots(wire, 0, Value::F32(0.0), Value::F32(1.0)));
            assert!(!d.put_on_snapshots(wire, 0, Value::F32(0.0), Value::F32(1.0)), "once is enough");
            d.set_value(s.path, s.position, 0, Value::F32(0.321));
            let mut d = DevicePreset::parse(&d.encode_checked().unwrap()).unwrap();
            let value = |d: &DevicePreset| d.slots()[s.global].values[0].clone();
            d.show_snapshot(other);
            assert_eq!(value(&d), old);
            d.show_snapshot(home);
            assert_eq!(value(&d), Value::F32(0.321));
            let rest: Vec<_> = d.controllers().into_iter().filter(|c| !(c.wire == wire && c.index == 0 && c.kind == 0)).collect();
            assert_eq!(rest.len(), before.len());
            for (a, b) in rest.iter().zip(&before) {
                assert_eq!((a.controller, a.wire, a.index, &a.snaps), (b.controller, b.wire, b.index, &b.snaps));
            }
            added += 1;
        }
        println!("added {added} assignments");
        assert!(added > 0);
        assert!(differs.is_empty(), "{differs:#?}");
    }

    /// A block that moves takes its footswitch and knob assignments along; one that is taken out leaves them behind.
    #[test]
    fn moving_or_clearing_a_block_moves_or_drops_what_is_assigned_to_it() {
        let Ok(dir) = std::env::var("HX_PRESETS_DIR") else { return };
        let mut checked = 0;
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let Ok(bytes) = std::fs::read(e.path()) else { continue };
            let Ok(d) = DevicePreset::parse(&bytes) else { continue };
            let slots = d.slots();
            let Some(a) = slots.iter().find(|s| s.kind == Kind::Block && d.block_footswitch(s.wire_block()).is_some()) else { continue };
            let Some(b) = slots.iter().find(|s| s.path == a.path && s.kind != Kind::Block && s.position > 0 && s.position != a.position)
            else {
                continue;
            };
            let (wa, wb) = (a.wire_block(), 20 * a.path + b.position as i64);
            let fs = d.block_footswitch(wa);
            let knobs_a = d.controllers().iter().filter(|c| c.wire == wa).count();
            let mut moved = d.clone();
            moved.swap_slots(a.path, a.position, b.position);
            assert_eq!(moved.block_footswitch(wb), fs, "the footswitch follows the block");
            assert_eq!(moved.block_footswitch(wa), None);
            assert_eq!(moved.controllers().iter().filter(|c| c.wire == wb).count(), knobs_a);
            let mut cleared = d.clone();
            cleared.clear_slot(a.path, a.position);
            assert_eq!(cleared.block_footswitch(wa), None);
            assert!(cleared.controllers().iter().all(|c| c.wire != wa));
            checked += 1;
        }
        println!("moved and cleared in {checked} presets");
    }

    /// Every effect of every real preset: take it out with all that is tied to it, put it back, and it is all there.
    #[test]
    fn a_replaced_block_is_restored_with_everything_tied_to_it_in_real_presets() {
        let Ok(dir) = std::env::var("HX_PRESETS_DIR") else { return };
        let mut restored = 0;
        let mut with_controllers = 0;
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.path().extension().and_then(|x| x.to_str()) != Some("hxpreset") {
                continue;
            }
            let from = DevicePreset::parse(&std::fs::read(e.path()).unwrap()).unwrap();
            for s in from.slots().into_iter().filter(|s| s.kind == Kind::Block) {
                let wire = 20 * s.path + s.position as i64;
                let mut d = from.clone();
                d.clear_slot(s.path, s.position);
                d.drop_knob_controllers(wire);
                d.set_block_footswitch(wire, None, "", false);
                assert!(d.controllers().iter().all(|c| !(c.kind == 0 && c.wire == wire)));
                assert!(d.restore_block(&from, s.path, s.position));
                let d = DevicePreset::parse(&d.encode_checked().unwrap()).unwrap();
                let now = &d.slots()[s.global];
                assert_eq!((now.model, now.paired, now.enabled, &now.values), (s.model, s.paired, s.enabled, &s.values));
                for n in 0..from.snapshot_names().len() {
                    assert_eq!(d.snapshot_enabled(n, wire as usize), from.snapshot_enabled(n, wire as usize));
                }
                let tied = |p: &DevicePreset| {
                    let mut v: Vec<_> = p
                        .controllers()
                        .into_iter()
                        .map(|c| (c.controller, c.wire, c.index, c.cab, c.kind, c.min, c.max, c.snaps))
                        .collect();
                    v.sort_by_key(|c| (c.0, c.1, c.2, c.3, c.4));
                    v
                };
                // (An on/off assignment keeps no snapshot values once rewritten, so those are left out.)
                let knobs = |p: &DevicePreset| tied(p).into_iter().filter(|c| c.4 == 0).collect::<Vec<_>>();
                assert!(knobs(&d) == knobs(&from), "{}", e.path().display());
                assert_eq!(d.block_footswitch(wire), from.block_footswitch(wire));
                restored += 1;
                with_controllers += usize::from(from.controllers().iter().any(|c| c.kind == 0 && c.wire == wire));
            }
        }
        println!("restored {restored} blocks, {with_controllers} with knob controllers");
        assert!(restored > 0 && with_controllers > 0);
    }

    /// Every real preset's records are already what the rules produce: nothing is rewritten.
    /// `HX_PRESETS_DIR` is a folder of pedal documents (`.hxpreset`).
    #[test]
    fn the_rules_reproduce_the_records_of_every_real_preset() {
        let Ok(dir) = std::env::var("HX_PRESETS_DIR") else { return };
        let mut seen = 0;
        let mut with_records = 0;
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let path = e.path();
            if path.extension().and_then(|x| x.to_str()) != Some("hxpreset") {
                continue;
            }
            let mut d = DevicePreset::parse(&std::fs::read(&path).unwrap()).unwrap();
            let before = d.encode();
            d.sync_snapshot_commands(None);
            assert_eq!(d.encode(), before, "{} would be rewritten", path.display());
            seen += 1;
            with_records += (0..3).any(|n| rows(&d, n).iter().any(|(h, _)| *h != 13)) as usize;
        }
        assert!(seen > 0);
        println!("{seen} presets unchanged; {with_records} of them have per-snapshot records");
    }
}

#[cfg(test)]
mod lane_output_tests {
    use super::*;

    fn io(kind: i64, route_key: i64, route: i64) -> Value {
        let values = Value::map(vec![(2, Value::int(0)), (3, Value::int(0)), (4, Value::Array(Vec::new(), crate::msgpack::AUTO))]);
        Value::map(vec![(key::KIND, Value::int(kind)), (key::BODY, Value::map(vec![(route_key, Value::int(route)), (7, values)]))])
    }
    fn empty() -> Value {
        Value::map(vec![(key::KIND, Value::int(8)), (key::BODY, Value::Nil)])
    }
    /// A split or merge slot as a Helix Floor keeps it: lane B's own input (14) or output (16), then
    /// its own record (15 / 17) with the attach point at key 13, and the active flag (18).
    fn marker(merge: bool, attach: i64, lane_b_route: i64) -> Value {
        let values = || Value::map(vec![(2, Value::int(0)), (3, Value::int(0)), (4, Value::Array(Vec::new(), crate::msgpack::AUTO))]);
        let lane_b = Value::map(vec![(if merge { 6 } else { 5 }, Value::int(lane_b_route)), (7, values())]);
        let record = Value::map(vec![
            (8, Value::int(if merge { 151 } else { 257 })),
            (13, Value::int(attach)),
            (10, Value::Bool(true)),
            (7, values()),
        ]);
        let body = Value::map(vec![(if merge { 16 } else { 14 }, lane_b), (if merge { 17 } else { 15 }, record), (18, Value::Bool(true))]);
        Value::map(vec![(key::KIND, Value::int(if merge { 3 } else { 2 })), (key::BODY, body)])
    }
    /// One Helix path of 8 columns: input, 8 places, output (route `out`), split, 8 places, merge.
    fn path(input: i64, out: i64, join_attach: i64, lane_b_out: i64) -> Vec<Value> {
        let mut s = vec![io(0, 5, input)];
        s.extend((0..8).map(|_| empty()));
        s.push(io(1, 6, out));
        s.push(marker(false, 6, 0));
        s.extend((0..8).map(|_| empty()));
        s.push(marker(true, join_attach, lane_b_out));
        s
    }

    #[test]
    fn the_input_source_is_read_from_the_first_paths_input_block() {
        let d = DevicePreset::paths_for_tests(vec![path(6, 1, 9, 0), path(1, 1, 9, 0)]);
        assert_eq!(crate::ears::input::input_source(&d).map(|x| x.1), Some(6));
        assert_eq!(crate::ears::input::input_source(&d).map(|x| x.0), Some(0), "path 0, position 0");
        let d = DevicePreset::paths_for_tests(vec![path(1, 1, 9, 0)]);
        assert_eq!(crate::ears::input::input_source(&d).map(|x| x.1), Some(1));
    }

    #[test]
    fn a_merge_at_or_before_the_output_merges() {
        // As every document seen: lane B's output at None, the merge before a place or the output (9).
        for attach in [7, 9] {
            let d = DevicePreset::paths_for_tests(vec![path(1, 1, attach, 0)]);
            assert!(d.lanes_merge(0));
            assert_eq!(d.lane_b_output(0), Some(0));
        }
    }

    #[test]
    fn a_merge_past_the_end_leaves_two_outputs() {
        // Issue #3, path 2: lane B's output routed to Multi.
        let d = DevicePreset::paths_for_tests(vec![path(1, 2, 9, 0), path(0, 1, 9, 1)]);
        assert!(d.lanes_merge(0));
        assert!(!d.lanes_merge(1));
        assert_eq!(d.lane_b_output(1), Some(1));
        // A merge attached past the Output slot (slot 9) counts too.
        let d = DevicePreset::paths_for_tests(vec![path(1, 1, 10, 0)]);
        assert!(!d.lanes_merge(0));
        // No merge slot at all: not merged.
        let mut p = path(1, 1, 9, 0);
        p.pop();
        let d = DevicePreset::paths_for_tests(vec![p]);
        assert!(!d.lanes_merge(0));
    }

    #[test]
    fn path_1_feeds_path_2_per_output_block() {
        // Path 1's Output slot routed to "Path 2A" (2), path 2's input None (0): the Helix Floor
        // document in the tests keeps exactly this.
        let d = DevicePreset::paths_for_tests(vec![path(1, 2, 9, 0), path(0, 1, 9, 0)]);
        let feeds = |p: i64, lane_b: bool| {
            let route = if lane_b { d.lane_b_output(p) } else { d.io_route(p, 9) };
            route.is_some_and(|r| crate::routes::feeds_second_path(2, p as usize, r))
        };
        assert!(feeds(0, false));
        assert!(!feeds(1, false), "path 2 feeds nothing");
        assert_eq!(d.io_route(1, 0), Some(0));
        // Path 1 split without a merge: lane A into path 2, lane B to Multi.
        let d = DevicePreset::paths_for_tests(vec![path(1, 2, 9, 1), path(0, 1, 9, 0)]);
        assert!(!d.lanes_merge(0));
        assert!(crate::routes::feeds_second_path(2, 0, d.io_route(0, 9).unwrap()));
        assert!(!crate::routes::feeds_second_path(2, 0, d.lane_b_output(0).unwrap()));
        // Lane B's route can be changed (the .hxpreset of issue #3 lets the reporter check the pan).
        let mut d = d;
        d.set_lane_b_output(0, 3);
        assert_eq!(d.lane_b_output(0), Some(3));
        assert_eq!(d.io_route(0, 9), Some(2), "lane A's route is untouched");
        // Its pan and level sit beside the route, pan first (as the output blocks keep them).
        let before = d.lane_b_values(0);
        if before.len() == 2 {
            d.set_lane_b_value(0, 0, Value::F32(0.25));
            assert_eq!(d.lane_b_values(0)[0], Value::F32(0.25));
            assert_eq!(d.lane_b_values(0)[1], before[1]);
        }
    }
}

#[cfg(test)]
mod footswitch_move_tests {
    use super::*;

    fn record(d: &DevicePreset, fs: usize, wire: i64) -> Option<Value> {
        let sw = d.tone.at(&[3, 8])?.as_array()?.get(fs - 1)?.as_array()?;
        sw.iter().find(|r| r.get(11).and_then(|i| i.get(8)).and_then(Value::as_i64) == Some(wire)).cloned()
    }

    /// Moving a block's on/off to another footswitch keeps its LED colour, label and momentary flag.
    #[test]
    fn moving_a_block_to_another_footswitch_keeps_its_look() {
        let sw = || Value::Array(vec![Value::Nil], crate::msgpack::AUTO);
        let table = Value::map(vec![(7, Value::int(2)), (8, Value::Array((0..5).map(|_| sw()).collect(), crate::msgpack::AUTO))]);
        let mut d = tiny(&[0, 1, 2, 3, 4, 5, 6, 7, 10]);
        if let Value::Map(pairs, _) = &mut d.tone {
            for (k, v) in pairs.iter_mut() {
                if k.as_i64() == Some(3) {
                    *v = table.clone();
                }
            }
        }
        if let Some(Value::Array(t, _)) = d.tone.at_mut(&[3, 8]) {
            t.iter_mut().for_each(|s| *s = Value::Nil);
        }
        d.set_block_footswitch(5, Some(2), "Drive", true);
        // The person's own look for it, as the pedal stores it.
        if let Some(Value::Array(t, _)) = d.tone.at_mut(&[3, 8]) {
            if let Value::Array(recs, _) = &mut t[1] {
                if let Some(Value::Map(inner, _)) = recs[0].get_mut(11) {
                    for (k, v) in inner.iter_mut() {
                        if k.as_i64() == Some(6) {
                            *v = Value::int(0xff0003);
                        }
                    }
                }
                for (field, v) in [(12, Value::Bool(true)), (13, Value::Bool(true)), (14, Value::str("Lead\0"))] {
                    if let Value::Map(pairs, _) = &mut recs[0] {
                        pairs.iter_mut().filter(|(k, _)| k.as_i64() == Some(field)).for_each(|(_, x)| *x = v.clone());
                    }
                }
            }
        }
        let before = record(&d, 2, 5).unwrap();
        d.set_block_footswitch(5, Some(4), "Drive", true);
        assert!(record(&d, 2, 5).is_none());
        let after = record(&d, 4, 5).expect("it is on FS 4 now");
        assert_eq!(after, before);
        assert_eq!(after.get(12), Some(&Value::Bool(true)));
        assert_eq!(after.get(11).and_then(|i| i.get(6)).and_then(Value::as_i64), Some(0xff0003));
        // Taking it off and putting it back is a fresh assignment.
        d.set_block_footswitch(5, None, "", true);
        d.set_block_footswitch(5, Some(4), "Drive", true);
        assert_eq!(record(&d, 4, 5).unwrap().get(12), Some(&Value::Bool(false)));
    }
}

#[test]
fn a_value_is_stored_in_the_type_the_slot_has() {
    assert_eq!(like(&Value::Int(3, 0xd2), Value::F32(4.6)), Value::Int(5, 0xd2), "whole numbers stay whole and keep their format");
    assert_eq!(like(&Value::F32(0.1), Value::F64(0.5)), Value::F32(0.5));
    assert_eq!(like(&Value::F64(0.1), Value::F32(0.5)), Value::F64(0.5));
    assert_eq!(like(&Value::F32(0.1), Value::int(2)), Value::F32(2.0));
    assert_eq!(like(&Value::Bool(false), Value::Bool(true)), Value::Bool(true), "anything else is replaced as it comes");
    assert_eq!(like(&Value::Nil, Value::F32(0.5)), Value::F32(0.5));
    assert_eq!(like(&Value::F32(0.1), Value::str("x")), Value::str("x"));
}

/// A document with just a tempo and one snapshot, both written in the given type.
fn with_tempo(v: Value) -> DevicePreset {
    let mut d = tiny(&[]);
    d.tone = Value::map(vec![
        (key::SETTINGS, Value::map(vec![(key::TEMPO, v.clone())])),
        (
            key::SNAPSHOT_SECTION,
            Value::map(vec![(6, Value::int(0)), (key::SNAPSHOTS, Value::Array(vec![Value::map(vec![(5, v)])], crate::msgpack::AUTO))]),
        ),
    ]);
    d
}

#[test]
fn setting_the_tempo_keeps_the_type_of_both_places() {
    let snap_tempo =
        |d: &DevicePreset| d.tone.at(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS]).and_then(Value::as_array).unwrap()[0].get(5).cloned();
    let mut d = with_tempo(Value::F64(100.0));
    d.set_tempo(123.4);
    assert_eq!(d.tone.at(&[key::SETTINGS, key::TEMPO]), Some(&Value::F64(123.4)));
    assert_eq!(snap_tempo(&d), Some(Value::F64(123.4)));
    let mut d = with_tempo(Value::F32(100.0));
    d.set_tempo(123.5);
    assert_eq!(d.tone.at(&[key::SETTINGS, key::TEMPO]), Some(&Value::F32(123.5)));
    assert_eq!(snap_tempo(&d), Some(Value::F32(123.5)));
    let mut d = with_tempo(Value::Int(100, 0xd2));
    d.set_tempo(123.4);
    assert_eq!(d.tone.at(&[key::SETTINGS, key::TEMPO]), Some(&Value::Int(123, 0xd2)));
    assert_eq!(snap_tempo(&d), Some(Value::Int(123, 0xd2)));
}

#[test]
fn set_value_keeps_the_type_of_the_slot_it_replaces() {
    let auto = crate::msgpack::AUTO;
    let mut d = tiny(&[]);
    let values = Value::Array(vec![Value::F64(0.1), Value::Int(3, 0xd2), Value::F32(0.2), Value::Bool(false)], auto);
    let body = Value::map(vec![(key::VALUES, Value::map(vec![(key::ARRAY_VALUES, values)]))]);
    let slot = Value::map(vec![(key::KIND, Value::int(6)), (key::BODY, body)]);
    d.tone = Value::map(vec![(0, Value::map(vec![(key::SLOTS, Value::Array(vec![slot], auto))]))]);
    d.set_value(0, 0, 0, Value::F32(0.75));
    d.set_value(0, 0, 1, Value::F32(4.4));
    d.set_value(0, 0, 2, Value::F64(0.5));
    d.set_value(0, 0, 3, Value::Bool(true));
    let got = d.tone.at(&[0, key::SLOTS]).and_then(Value::as_array).unwrap()[0]
        .get(key::BODY)
        .and_then(|b| b.at(&[key::VALUES, key::ARRAY_VALUES]))
        .and_then(Value::as_array)
        .unwrap()
        .clone();
    assert_eq!(got, vec![Value::F64(0.75), Value::Int(4, 0xd2), Value::F32(0.5), Value::Bool(true)]);
}

#[test]
fn a_refused_set_command_changes_nothing() {
    let auto = crate::msgpack::AUTO;
    let row = || Value::Array((0..7).map(|_| Value::int(0)).collect(), auto);
    let zeros = |n: usize| Value::Array((0..n).map(|_| Value::int(0)).collect(), auto);
    // Three rows but only two ids, then three ids but two rows: slot 2 is refused either way, with nothing written.
    for (ids, rows) in [(2, 3), (3, 2)] {
        let mut d = tiny(&[]);
        let cc = Value::map(vec![(0, zeros(ids)), (1, Value::Array((0..rows).map(|_| row()).collect(), auto))]);
        d.tone = Value::map(vec![(key::COMMANDS, cc)]);
        let before = d.tone.clone();
        assert!(!d.set_command(2, 15, &[1, 2, 3]));
        assert_eq!(d.tone, before, "ids {ids}, rows {rows}");
        assert!(d.set_command(1, 15, &[1, 2, 3]), "a slot both tables have is set");
    }
}

/// `slot_at(n)` is `slots()[n]` read alone, across paths, and None past the end.
#[test]
fn slot_at_matches_slots() {
    let slot = |kind: i64| Value::map(vec![(key::KIND, Value::int(kind))]);
    let path = |kinds: &[i64]| Value::map(vec![(key::SLOTS, Value::Array(kinds.iter().map(|k| slot(*k)).collect(), crate::msgpack::AUTO))]);
    let mut doc = tiny(&[]);
    doc.tone = Value::map(vec![(0, path(&[7, 3, 7])), (1, path(&[7, 7]))]);
    let all = doc.slots();
    assert_eq!(all.len(), 5);
    for (i, s) in all.iter().enumerate() {
        let one = doc.slot_at(i).unwrap();
        assert_eq!(format!("{one:?}"), format!("{s:?}"));
    }
    assert!(doc.slot_at(5).is_none());
}

#[cfg(test)]
mod assignment_limit_tests {
    use super::*;

    type Row = (i64, i64, i64, usize, bool, Vec<Option<(bool, Value)>>);

    fn summary(d: &DevicePreset) -> Vec<Row> {
        d.controllers().into_iter().map(|c| (c.controller, c.kind, c.wire, c.index, c.cab, c.snaps)).collect()
    }

    /// The pedal holds 64 assignments: the 65th knob is refused (false, nothing written), the first 64 stay as they were.
    /// Needs a real preset (HX_PRESETS_DIR) with two snapshots, and a free knob.
    #[test]
    fn a_65th_assignment_is_refused_and_the_first_64_stay_intact() {
        let Ok(dir) = std::env::var("HX_PRESETS_DIR") else { return };
        let mut checked = 0;
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.path().extension().and_then(|x| x.to_str()) != Some("hxpreset") {
                continue;
            }
            let Ok(bytes) = std::fs::read(e.path()) else { continue };
            let Ok(mut d) = DevicePreset::parse(&bytes) else { continue };
            if d.snapshot_names().len() < 2 {
                continue;
            }
            let free = d.slots().into_iter().find_map(|s| {
                let wire = 20 * s.path + s.position as i64;
                let taken = d.controllers().iter().any(|c| c.wire == wire && c.index == 0);
                (s.kind == Kind::Block && matches!(s.values.first(), Some(Value::F32(_))) && !taken).then_some(wire)
            });
            let Some(wire) = free else { continue };
            // Fill up to 63 with made-up assignments on slots that do not exist (the first 63 of the list are kept).
            let mut list = d.controllers();
            list.truncate(63);
            let ctrl = crate::snapshots::family_of_device(d.guess_device()).snapshots_ctrl;
            let mut n = 0;
            while list.len() < 63 {
                let mut c = Ctl::knob(ctrl, 900 + n, 0);
                (c.min, c.max, c.cc, c.snaps) =
                    (Value::F32(0.0), Value::F32(1.0), 4, vec![Some((false, Value::F32(0.5))); d.snapshot_names().len()]);
                list.push(c);
                n += 1;
            }
            d.set_controllers(&list);
            assert_eq!(d.controllers().len(), 63, "{}", e.path().display());
            // The 64th fits ...
            assert!(d.put_on_snapshots(wire, 0, Value::F32(0.0), Value::F32(1.0)), "{}", e.path().display());
            assert_eq!(d.controllers().len(), 64);
            let full = DevicePreset::parse(&d.encode_checked().unwrap()).unwrap();
            let (before, bytes_before) = (summary(&full), full.encode());
            // ... the 65th is refused, on any other free knob, and nothing changes.
            let other = full.slots().into_iter().find_map(|s| {
                let w = 20 * s.path + s.position as i64;
                let taken = full.controllers().iter().any(|c| c.wire == w && c.index == 0);
                (s.kind == Kind::Block && matches!(s.values.first(), Some(Value::F32(_))) && !taken).then_some(w)
            });
            let mut full = full;
            if let Some(w) = other {
                assert!(!full.put_on_snapshots(w, 0, Value::F32(0.0), Value::F32(1.0)), "65th must be refused");
                assert_eq!(summary(&full), before, "the first 64 are kept intact");
                assert_eq!(full.encode(), bytes_before, "nothing was written");
            }
            // A knob that is on a controller already is refused as well, and a full list keeps its size.
            assert!(!full.put_on_snapshots(wire, 0, Value::F32(0.0), Value::F32(1.0)));
            assert_eq!(full.controllers().len(), 64);
            checked += 1;
            if checked >= 3 {
                break;
            }
        }
        println!("checked the limit on {checked} presets");
        assert!(checked > 0, "no preset with two snapshots and a free knob");
    }
}

/// An Int, an F32 and an F64 value each keep their type (and the Int its width) through set_value and set_paired_value,
/// and through encode and parse: the stored bytes are the new number in the old encoding.
#[test]
fn int_f32_and_f64_values_keep_variant_and_bytes_through_set_encode_parse() {
    let auto = crate::msgpack::AUTO;
    let list = || Value::Array(vec![Value::Int(3, 0xd2), Value::F32(0.25), Value::F64(0.125)], auto);
    let container = || Value::map(vec![(key::ARRAY_VALUES, list())]);
    let mut d = tiny(&[]);
    let body = Value::map(vec![(key::VALUES, container()), (key::PAIRED_VALUES, container())]);
    let slot = Value::map(vec![(key::KIND, Value::int(6)), (key::BODY, body)]);
    d.tone = Value::map(vec![(0, Value::map(vec![(key::SLOTS, Value::Array(vec![slot], auto))]))]);
    let want = vec![Value::Int(7, 0xd2), Value::F32(0.75), Value::F64(0.375)];
    // The new numbers come in other types than the slots hold.
    for i in 0..3 {
        let new = [Value::F32(6.6), Value::F64(0.75), Value::F32(0.375)][i].clone();
        d.set_value(0, 0, i, new.clone());
        d.set_paired_value(0, 0, i, new);
    }
    let read = |d: &DevicePreset, k: i64| {
        d.tone.at(&[0, key::SLOTS]).and_then(Value::as_array).unwrap()[0]
            .get(key::BODY)
            .and_then(|b| b.at(&[k, key::ARRAY_VALUES]))
            .and_then(Value::as_array)
            .unwrap()
            .clone()
    };
    assert_eq!(read(&d, key::VALUES), want);
    assert_eq!(read(&d, key::PAIRED_VALUES), want);
    let blob = d.encode();
    let back = DevicePreset::parse(&blob).unwrap();
    assert_eq!(read(&back, key::VALUES), want, "variants and widths survive parse");
    assert_eq!(read(&back, key::PAIRED_VALUES), want);
    assert_eq!(back.encode(), blob, "and the bytes");
    // The three encodings, byte for byte: int32 (0xd2), float32 (0xca), float64 (0xcb).
    let mut bytes = vec![0xd2];
    bytes.extend(7i32.to_be_bytes());
    bytes.push(0xca);
    bytes.extend(0.75f32.to_be_bytes());
    bytes.push(0xcb);
    bytes.extend(0.375f64.to_be_bytes());
    assert_eq!(blob.windows(bytes.len()).filter(|w| *w == bytes.as_slice()).count(), 2, "once per list");
}

/// The snapshot section says how many knobs are on controllers. A wrong number makes the pedal refuse every
/// snapshot change ("no such block or setting"), so writing the controller list has to write the number too.
#[test]
fn writing_the_controllers_writes_how_many_there_are() {
    let mut d = tiny(&[]);
    d.tone = Value::map(vec![
        (4, Value::Array(vec![Value::Nil; 10], crate::msgpack::AUTO)),
        (
            key::SNAPSHOT_SECTION,
            Value::map(vec![
                (6, Value::int(0)),
                (8, Value::int(7)),
                (key::SNAPSHOTS, Value::Array(vec![Value::map(vec![(5, Value::F32(120.0))])], crate::msgpack::AUTO)),
            ]),
        ),
    ]);
    let count = |d: &DevicePreset| d.tone.at(&[key::SNAPSHOT_SECTION, 8]).and_then(Value::as_i64);
    d.set_controllers(&[Ctl::knob(9, 3, 0), Ctl::knob(9, 3, 5)]);
    assert_eq!(count(&d), Some(2));
    d.set_controllers(&[]);
    assert_eq!(count(&d), Some(0));
}

/// Every .hxpreset under `HX_PRESETS_DIR` (folders included): is it written back byte for byte, and where and how not?
/// Read only. For each file that differs: the first differing byte, whether it lies in the offset table (before the
/// tone) or in the tone, the lengths, whether the decoded values are the same (`same_as`: floats by bits), and the
/// top-level tone keys that differ when they are not. Run with `-- --nocapture`; `HX_REPORT_ALL=1` lists every file.
#[test]
fn real_presets_round_trip_report() {
    let Ok(dir) = std::env::var("HX_PRESETS_DIR") else { return };
    let all = std::env::var("HX_REPORT_ALL").is_ok();
    fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                files(&p, out);
            } else if p.extension().and_then(|x| x.to_str()) == Some("hxpreset") {
                out.push(p);
            }
        }
    }
    let mut paths = Vec::new();
    files(std::path::Path::new(&dir), &mut paths);
    paths.sort();
    let hex = |b: &[u8], at: usize| -> String {
        let from = at.saturating_sub(4);
        b[from..(at + 8).min(b.len())].iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ")
    };
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let mut shown: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let mut key12_seen: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for path in &paths {
        let Ok(bytes) = std::fs::read(path) else { continue };
        let Ok(d) = DevicePreset::parse(&bytes) else {
            *counts.entry("not a preset document".into()).or_default() += 1;
            continue;
        };
        let enc = d.encode();
        let kind;
        let mut detail = String::new();
        {
            let (class, shape) = d.layout_key12();
            let n = key12_seen.entry(class.clone()).or_default();
            if *n < 2 {
                println!("[key 12] {}: {class}; {shape}", path.display());
            }
            *n += 1;
        }
        if enc == bytes {
            kind = "identical".to_owned();
        } else {
            let at = bytes.iter().zip(&enc).position(|(a, b)| a != b).unwrap_or(bytes.len().min(enc.len()));
            let tone_len = d.tone.encode().len();
            let tone_start = enc.len().saturating_sub(tone_len);
            let region = if at < tone_start { "offset table / header" } else { "inside the tone" };
            let same = match DevicePreset::parse(&enc) {
                Ok(back) => {
                    if back.tone.same_as(&d.tone) {
                        "decoded values equal".to_owned()
                    } else {
                        let keys: Vec<String> = match (&d.tone, &back.tone) {
                            (Value::Map(a, _), Value::Map(b, _)) => a
                                .iter()
                                .filter(|(k, v)| !b.iter().any(|(k2, v2)| k.same_as(k2) && v.same_as(v2)))
                                .map(|(k, _)| format!("{:?}", k.as_i64()))
                                .collect(),
                            _ => vec!["?".into()],
                        };
                        format!("VALUES DIFFER in tone keys {keys:?}")
                    }
                }
                Err(e) => format!("the written copy does not parse: {e}"),
            };
            kind = format!(
                "{region}; {same}; length {}",
                if bytes.len() == enc.len() { "same".into() } else { format!("{} -> {}", bytes.len(), enc.len()) }
            );
            let stored_total = d.layout_stored_total().unwrap_or(0) as usize;
            detail = format!(
                "first difference at byte {at}: original [{}] written [{}]\n{}\n    the original's own total {stored_total} points at: [{}] (the written copy has [{}] there)",
                hex(&bytes, at),
                hex(&enc, at),
                d.layout_report(),
                hex(&bytes, stored_total.min(bytes.len().saturating_sub(1))),
                hex(&enc, stored_total.min(enc.len().saturating_sub(1)))
            );
        }
        *counts.entry(kind.clone()).or_default() += 1;
        let n = shown.entry(kind.clone()).or_default();
        if kind != "identical" && (all || *n < 3) {
            println!("{}: {kind}\n    {detail}", path.display());
        }
        *n += 1;
    }
    println!("{} files", paths.len());
    println!("key 12 and the stored end, over all files:");
    for (k, n) in key12_seen {
        println!("{n:6}  {k}");
    }
    for (k, n) in counts {
        println!("{n:6}  {k}");
    }
}

mod key_12 {
    use super::*;

    /// A made-up key 12: 128 text entries of 32 characters and a zero byte, like the lists a pedal keeps.
    fn with_key_12(mut d: DevicePreset) -> DevicePreset {
        let entries = (0..128).map(|i| Value::str(&format!("{:032x}\0", i * 7919 + 1))).collect();
        let Value::Map(pairs, _) = &mut d.tone else { panic!("tone is a map") };
        pairs.push((Value::int(12), Value::Array(entries, crate::msgpack::AUTO)));
        d
    }

    fn words(d: &DevicePreset) -> Vec<u32> {
        d.table.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
    }

    fn start_of_key_12(bytes: &[u8]) -> usize {
        // key 12 is the last key and its value is an array16 of 128 entries: fixint 12, then dc 00 80
        bytes.windows(4).rposition(|w| w == [0x0c, 0xdc, 0x00, 0x80]).expect("key 12 is in the document")
    }

    #[test]
    fn the_table_states_the_end_at_the_start_of_key_12_when_it_is_present() {
        let plain = DevicePreset::paths_for_tests(vec![]);
        let d = with_key_12(plain);
        let bytes = d.encode();
        let back = DevicePreset::parse(&bytes).unwrap();
        let w = words(&back);
        let at = start_of_key_12(&bytes) as u32;
        assert_eq!(w[10], at);
        assert_eq!(w[11], at);
        assert!(at < bytes.len() as u32, "the end leaves key 12 out");
        // what the pedal sent comes back byte for byte, and writing it twice changes nothing
        assert_eq!(back.encode(), bytes);
        assert_eq!(back.encode_checked().unwrap(), bytes);
    }

    #[test]
    fn a_table_as_the_pedal_wrote_it_is_kept_byte_for_byte() {
        let d = with_key_12(DevicePreset::paths_for_tests(vec![]));
        let bytes = d.encode();
        let again = DevicePreset::parse(&bytes).unwrap();
        // the stored table is the one the pedal would state: parsing and writing does not move it
        assert_eq!(again.table, d.computed_table().unwrap());
        assert_eq!(again.encode(), bytes);
    }

    #[test]
    fn without_key_12_the_end_is_the_end_of_the_document() {
        let d = DevicePreset::paths_for_tests(vec![]);
        let bytes = d.encode();
        let w = words(&DevicePreset::parse(&bytes).unwrap());
        assert_eq!(w[10] as usize, bytes.len());
        assert_eq!(w[11] as usize, bytes.len());
    }

    #[test]
    fn editing_a_preset_with_key_12_keeps_key_12_and_the_end_before_it() {
        let mut d = with_key_12(DevicePreset::paths_for_tests(vec![]));
        d.set_tempo(97.0);
        let bytes = d.encode_checked().unwrap();
        let back = DevicePreset::parse(&bytes).unwrap();
        assert!(back.tone.get(12).is_some(), "key 12 is still there");
        assert_eq!(words(&back)[10] as usize, start_of_key_12(&bytes));
    }
}

#[test]
fn a_knob_that_holds_another_snapshots_value_than_the_stored_one_is_found() {
    let cat = crate::catalog::Catalog::load(&crate::catalog::test_support::mini_hx_edit_dir()).unwrap();
    let amp = cat.number_of_symbol("TS_TestAmp").unwrap();
    let mut d = DevicePreset::path_for_tests(vec![block_slot(&cat, amp, None, true, true)]).with_snapshots_for_tests(2);
    assert!(d.put_on_snapshots(0, 1, Value::F32(0.0), Value::F32(1.0)));
    assert!(d.snapshot_value_mismatches().is_empty(), "every snapshot starts with the knob's value");
    // Snapshot 2 stores another value, and the preset is on snapshot 2 while the knob still holds snapshot 1's.
    let mut list = d.controllers();
    let before = list[0].snaps[0].clone().unwrap().1;
    let other = match &before {
        Value::Int(..) => Value::int(before.as_i64().unwrap_or(0) + 1),
        _ => Value::F32(before.as_f64().unwrap_or(0.0) as f32 + 0.4),
    };
    list[0].snaps[1] = Some((false, other));
    d.set_controllers(&list);
    assert!(d.snapshot_value_mismatches().is_empty(), "on snapshot 1 the knob and the stored value agree");
    d.tone_for_tests_set_current_snapshot(1);
    let found = d.snapshot_value_mismatches();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((found[0].0, found[0].1), (0, 1));
    assert_eq!(found[0].3, before);
    // Showing the snapshot makes the knob hold what is stored.
    assert!(d.show_snapshot(1));
    assert!(d.snapshot_value_mismatches().is_empty());
}

/// Every knob of the blocks in a preset, as (wire number, index).
fn test_knobs(d: &DevicePreset) -> Vec<(i64, usize)> {
    d.slots().iter().filter(|s| s.kind == Kind::Block).flat_map(|s| (0..s.values.len()).map(move |i| (s.wire_block(), i))).collect()
}

/// A preset with `n` knobs of its first block on snapshots, over three snapshots.
fn with_knobs_on_snapshots(n: usize) -> DevicePreset {
    let cat = crate::catalog::Catalog::load(&crate::catalog::test_support::mini_hx_edit_dir()).unwrap();
    let amp = cat.number_of_symbol("TS_TestAmp").unwrap();
    let delay = cat.number_of_symbol("TS_TestDelayStereo").unwrap();
    let mut d = DevicePreset::path_for_tests(vec![block_slot(&cat, amp, None, true, true), block_slot(&cat, delay, None, true, true)])
        .with_snapshots_for_tests(3);
    let knobs = test_knobs(&d);
    assert!(knobs.len() >= n, "the test blocks have {} knobs", knobs.len());
    for (wire, i) in knobs.into_iter().take(n) {
        assert!(d.put_on_snapshots(wire, i, Value::F32(0.0), Value::F32(1.0)), "knob {i} of {wire}");
    }
    d
}

/// `n` records whose numbers are `ids` (in the table's order) and whose entries in every snapshot are `entries` in this
/// order (13 or 64 for an empty one, the rest empty as `set_controllers` writes it), the count being `count`. Each
/// record keeps the values it had.
fn with_layout(ids: &[i64], entries: &[i64], count: i64) -> DevicePreset {
    let mut d = with_knobs_on_snapshots(ids.len());
    // Through numbers nobody uses, so that two renamings cannot meet.
    for i in 0..ids.len() as i64 {
        d.renumber_for_tests(&[(i, 1000 + i)], &[]);
    }
    for (i, id) in ids.iter().enumerate() {
        d.renumber_for_tests(&[(1000 + i as i64, *id)], &[]);
    }
    if let Some(Value::Array(snaps, _)) = d.tone.at_mut(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS]) {
        for snap in snaps {
            if let Some(Value::Array(recs, f)) = snap.get_mut(2) {
                let have = recs.clone();
                let find = |t: i64| have.iter().find(|r| r.as_array().and_then(|a| a.get(1)).and_then(Value::as_i64) == Some(t)).cloned();
                let mut out: Vec<Value> = entries
                    .iter()
                    .map(|t| match find(*t) {
                        Some(r) if !matches!(t, 13 | 64) => r,
                        _ => Value::Array(vec![Value::Bool(false), Value::int(*t), Value::Nil], crate::msgpack::AUTO),
                    })
                    .collect();
                while out.len() < 64 {
                    out.push(Value::Array(vec![Value::Bool(false), Value::int(64), Value::Nil], crate::msgpack::AUTO));
                }
                *recs = out;
                let _ = f;
            }
        }
    }
    d.tone_for_tests_set_assignment_count(count);
    d
}

/// The layouts the pedal itself was seen to leave on a real preset, one after the other (35B, edit buffer): loaded;
/// a record taken off from the middle; another one off; a new knob put on, which takes the lowest free number and
/// comes first in the table while its entry comes after the others. Scaled down to the test blocks' five knobs.
pub(crate) fn layouts_the_pedal_leaves() -> Vec<(&'static str, DevicePreset)> {
    vec![
        ("loaded", with_layout(&[0, 1, 2, 3, 4], &[0, 1, 2, 3, 4], 5)),
        ("a record from the middle taken off", with_layout(&[0, 1, 3, 4], &[0, 1, 3, 4, 13], 4)),
        ("another one taken off", with_layout(&[0, 1, 4], &[0, 1, 4, 13, 13], 3)),
        ("a new knob put on: first in the table, entry last", with_layout(&[2, 0, 1, 4], &[0, 1, 4, 2, 13], 4)),
    ]
}

/// How the pedal's copy of one preset looked: five knobs on snapshots numbered 0, 1, 2, 5, 6, entries 0 to 6 (3 and 4
/// belong to no record but sit among the first five), and a count of 0.
pub(crate) fn pneuma_like() -> DevicePreset {
    DevicePreset::table_out_of_order_for_tests()
}

#[test]
fn a_table_in_order_has_no_problems_and_is_written_as_it_is() {
    let d = with_knobs_on_snapshots(3);
    assert_eq!(d.controller_table_problems(), Vec::<String>::new());
    assert!(d.with_consistent_table().is_none(), "nothing to change");
}

#[test]
fn the_layouts_the_pedal_leaves_are_healthy_and_written_byte_for_byte_as_they_are() {
    for (what, d) in layouts_the_pedal_leaves() {
        assert_eq!(d.controller_table_problems(), Vec::<String>::new(), "{what}");
        assert!(d.with_consistent_table().is_none(), "{what}: nothing to put in order");
        assert_eq!(d.encode(), d.encode_as_is(), "{what}: written as it is");
        assert_eq!(d.encode_checked().unwrap(), d.encode_as_is(), "{what}: sent as it is");
        // The values are read by number, whatever order they are in.
        assert!(d.controllers().iter().all(|c| c.snaps.iter().all(|x| x.is_some())), "{what}: every record finds its values");
    }
}

#[test]
fn layouts_that_the_pedal_cannot_recall_are_found() {
    let found = |d: DevicePreset| d.controller_table_problems();
    // Pneuma's: entries 3 and 4 belong to no record but sit among the first five; the count is 0.
    let p = found(pneuma_like());
    assert!(p.iter().any(|m| m.contains("which the table does not have")), "{p:?}");
    assert!(p.iter().any(|m| m.contains("counts 0 records")), "{p:?}");
    // The count alone, too low and too high.
    assert!(found(with_layout(&[0, 1, 2], &[0, 1, 2], 0)).iter().any(|m| m.contains("counts 0")));
    assert!(found(with_layout(&[0, 1, 2], &[0, 1, 2], 6)).iter().any(|m| m.contains("counts 6 records but the table holds 3")));
    // An entry missing, one twice, an empty one in the middle.
    assert!(found(with_layout(&[0, 1, 2], &[0, 1, 13], 3)).iter().any(|m| m.contains("no entry for record(s) [2]")));
    assert!(found(with_layout(&[0, 1, 2], &[0, 1, 1, 2], 3)).iter().any(|m| m.contains("two entries for record(s) [1]")));
    assert!(found(with_layout(&[0, 1, 2], &[0, 13, 1, 2], 3))
        .iter()
        .any(|m| m.contains("no entry for record(s)") || m.contains("after the empty ones")));
}

#[test]
fn a_table_that_cannot_be_recalled_is_rebuilt_keeping_every_value_and_written_rebuilt() {
    let d = pneuma_like();
    let before: Vec<_> = d.controllers().iter().map(|c| c.snaps.clone()).collect();
    let fixed = d.with_consistent_table().expect("something is wrong");
    assert_eq!(fixed.controller_table_problems(), Vec::<String>::new());
    assert_eq!(fixed.controllers().iter().map(|c| c.snaps.clone()).collect::<Vec<_>>(), before, "no snapshot value is lost or moved");
    assert_eq!(fixed.assignment_count_mismatch(), None);
    // Written, it is the rebuilt one; the preset in memory is left alone.
    let written = DevicePreset::parse(&d.encode_checked().unwrap()).unwrap();
    assert_eq!(written.controller_table_problems(), Vec::<String>::new());
    assert!(!d.controller_table_problems().is_empty());
}

#[test]
fn a_wrong_count_alone_is_found_too() {
    let mut d = with_knobs_on_snapshots(2);
    d.tone_for_tests_set_assignment_count(0);
    assert_eq!(d.assignment_count_mismatch(), Some((0, 2)));
    assert_eq!(d.controller_table_problems().len(), 1);
    assert_eq!(DevicePreset::parse(&d.encode()).unwrap().assignment_count_mismatch(), None);
}

/// What ToneStrand's own writers do to the table never leaves it in a layout the pedal cannot recall: putting knobs
/// on snapshots, taking a block's knobs off, emptying a slot, trading two blocks, writing the list back in another
/// order, and changing a table the pedal left with gaps.
#[test]
fn what_the_writers_do_to_the_table_keeps_it_healthy() {
    let mut d = with_knobs_on_snapshots(3);
    assert_eq!(d.controller_table_problems(), Vec::<String>::new());
    let knobs = test_knobs(&d);
    d.drop_knob_controllers(knobs[0].0);
    assert_eq!(d.controller_table_problems(), Vec::<String>::new(), "knobs of a block taken off");
    let put = knobs.iter().rev().filter(|k| d.put_on_snapshots(k.0, k.1, Value::F32(0.0), Value::F32(1.0))).count();
    assert!(put >= 2, "knobs went back on snapshots ({put})");
    assert_eq!(d.controller_table_problems(), Vec::<String>::new(), "put on again");
    d.swap_slots(0, 0, 1);
    assert_eq!(d.controller_table_problems(), Vec::<String>::new(), "two blocks traded");
    let mut list = d.controllers();
    list.reverse();
    d.set_controllers(&list);
    assert_eq!(d.controller_table_problems(), Vec::<String>::new(), "written back in another order");
    d.clear_slot(0, 1);
    assert_eq!(d.controller_table_problems(), Vec::<String>::new(), "a slot emptied");
    d.clear_slot(0, 0);
    assert_eq!(d.controller_table_problems(), Vec::<String>::new());
    assert_eq!(d.controllers().len(), 0);
    // A table the pedal left with gaps, the empty ones marked 13: our edits keep every value and leave it healthy.
    for (what, mut d) in layouts_the_pedal_leaves() {
        let values: Vec<_> = d.controllers().iter().map(|c| c.snaps.clone()).collect();
        let list = d.controllers();
        d.set_controllers(&list);
        assert_eq!(d.controller_table_problems(), Vec::<String>::new(), "{what}: written back by ToneStrand");
        assert_eq!(d.controllers().iter().map(|c| c.snaps.clone()).collect::<Vec<_>>(), values, "{what}: values kept");
        let wire = d.controllers()[0].wire;
        d.drop_knob_controllers(wire);
        assert_eq!(d.controller_table_problems(), Vec::<String>::new(), "{what}: a block's knobs taken off");
    }
}

/// Every real preset (`HX_PRESETS_DIR`): which ones the pedal cannot recall (printed), and how many of the others are
/// not written back byte for byte. Run with `-- --nocapture`.
#[test]
fn real_presets_with_a_table_the_pedal_cannot_recall_are_listed() {
    let Ok(dir) = std::env::var("HX_PRESETS_DIR") else { return };
    let (mut checked, mut bad, mut moved) = (0, 0, Vec::new());
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let path = e.path();
        if path.extension().and_then(|x| x.to_str()) != Some("hxpreset") {
            continue;
        }
        let bytes = std::fs::read(&path).unwrap();
        let Ok(d) = DevicePreset::parse(&bytes) else { continue };
        checked += 1;
        let problems = d.controller_table_problems();
        if problems.is_empty() {
            if d.encode() != bytes {
                moved.push(path.display().to_string());
            }
        } else {
            bad += 1;
            println!("{}: {}", path.display(), problems.join("; "));
        }
    }
    println!("{checked} presets, {bad} with a table the pedal cannot recall, {} in order but not written back byte for byte", moved.len());
    for m in moved.iter().take(10) {
        println!("  written differently: {m}");
    }
}

mod trails_tests {
    use super::*;
    use crate::catalog::test_support::mini_hx_edit_dir;
    use crate::catalog::Catalog;

    const STOMP: i64 = 2162944;

    fn cat() -> Catalog {
        Catalog::load(&mini_hx_edit_dir()).unwrap()
    }

    /// A pedal path of four columns (twelve places) with a delay in the first and an amp with its cab in the second.
    fn preset(cat: &Catalog) -> DevicePreset {
        let amp = cat.number_of_symbol("TS_TestAmp").unwrap();
        let cab = cat.number_of_symbol("TS_TestCab").unwrap();
        let delay = cat.number_of_symbol("TS_TestDelayStereo").unwrap();
        let mut slots: Vec<Value> = (0..12).map(|_| block_slot(cat, amp, None, true, true)).collect();
        let mut p = DevicePreset::path_for_tests(slots.clone());
        for i in 0..12 {
            p.clear_slot(0, i);
        }
        slots.clear();
        p.place_model(cat, 0, 1, delay, None);
        p.place_model(cat, 0, 2, amp, Some(cab));
        p
    }

    /// The pedal stores the value after the listed knobs (a delay's Trails, a cab's Mic) once it has been set: one more value,
    /// counted in field 2 and not in field 3.
    #[test]
    fn a_value_after_the_listed_knobs_is_added_when_it_is_set() {
        let c = cat();
        let mut p = preset(&c);
        assert_eq!(p.slot_at(1).unwrap().values.len(), 2);
        p.set_value(0, 1, 2, Value::Bool(true));
        p.set_paired_value(0, 2, 1, Value::int(7));
        let back = DevicePreset::parse(&p.encode_checked().unwrap()).unwrap();
        let delay = back.slot_at(1).unwrap();
        assert_eq!(delay.values.len(), 3, "Trails added");
        assert_eq!(delay.values[2], Value::Bool(true));
        assert_eq!(back.paired_values(0, 2).get(1).and_then(Value::as_i64), Some(7), "Mic added");
        let container =
            back.tone.at(&[0, key::SLOTS]).and_then(Value::as_array).unwrap()[1].get(key::BODY).and_then(|b| b.get(key::VALUES)).unwrap();
        assert_eq!((container.get(2).and_then(Value::as_i64), container.get(3).and_then(Value::as_i64)), (Some(3), Some(2)));
        // Changing it again replaces it, and a place further on is never made up.
        p.set_value(0, 1, 2, Value::Bool(false));
        p.set_value(0, 1, 5, Value::F32(1.0));
        assert_eq!(p.slot_at(1).unwrap().values, vec![Value::F32(0.5), Value::F32(0.3), Value::Bool(false)]);
    }

    /// A pedal preset with Trails on and a cab with a Mic keeps both in a .hlx, and the .hlx puts them back.
    #[test]
    fn trails_and_a_mic_go_through_hlx_and_back() {
        let c = cat();
        let mut p = preset(&c);
        p.set_value(0, 1, 2, Value::Bool(true));
        p.set_paired_value(0, 2, 1, Value::int(7));
        let (json, notes) = p.to_hlx(&c, STOMP, "t").unwrap();
        let text = json.to_string();
        assert!(text.contains("\"@trails\":true"), "{text} {notes:?}");
        assert!(text.contains("\"@mic\":7"), "{text}");
        let template = preset(&c);
        let (back, _) = DevicePreset::from_hlx(&template, &json, &c).unwrap();
        let delay = back.slots().into_iter().find(|s| s.model == c.number_of_symbol("TS_TestDelayStereo")).unwrap();
        assert_eq!(delay.values.get(2), Some(&Value::Bool(true)), "Trails survives");
        let amp = back.slots().into_iter().find(|s| s.model == c.number_of_symbol("TS_TestAmp")).unwrap();
        assert_eq!(back.paired_values(amp.path, amp.position).get(1).and_then(Value::as_i64), Some(7), "Mic survives");
    }

    /// A .hlx that says nothing about Trails leaves the pedal's value out, as the pedal does until it is set.
    #[test]
    fn a_hlx_without_trails_adds_nothing() {
        let c = cat();
        let p = preset(&c);
        let (mut json, _) = p.to_hlx(&c, STOMP, "t").unwrap();
        for dsp in ["dsp0"] {
            if let Some(blocks) = json.pointer_mut(&format!("/data/tone/{dsp}")).and_then(|v| v.as_object_mut()) {
                for (_, b) in blocks.iter_mut() {
                    if let Some(o) = b.as_object_mut() {
                        o.remove("@trails");
                    }
                }
            }
        }
        let (back, _) = DevicePreset::from_hlx(&preset(&c), &json, &c).unwrap();
        let delay = back.slots().into_iter().find(|s| s.model == c.number_of_symbol("TS_TestDelayStereo")).unwrap();
        assert_eq!(delay.values.len(), 2);
    }
}

mod block_cc_tests {
    use super::*;
    use crate::catalog::test_support::mini_hx_edit_dir;
    use crate::catalog::Catalog;

    /// A one-block preset with two snapshots, a table of assignments big enough for any unit, and a knob on snapshots.
    fn preset() -> DevicePreset {
        let cat = Catalog::load(&mini_hx_edit_dir()).unwrap();
        let amp = cat.number_of_symbol("TS_TestAmp").unwrap();
        let mut p = DevicePreset::path_for_tests(vec![block_slot(&cat, amp, None, true, true)]).with_snapshots_for_tests(2);
        if let Some(t) = p.tone.get_mut(4) {
            *t = Value::Array((0..24).map(|_| Value::Nil).collect(), crate::msgpack::AUTO);
        }
        assert!(p.put_on_snapshots(0, 1, Value::F32(0.0), Value::F32(1.0)));
        p
    }

    #[test]
    fn a_block_goes_on_a_midi_cc_and_off_again_with_everything_else_as_it_was() {
        let mut p = preset();
        let before: Vec<(i64, i64, i64, usize)> = p.controllers().iter().map(|c| (c.controller, c.kind, c.wire, c.index)).collect();
        let snaps = p.snapshot_controlled();
        assert_eq!(p.block_cc(0), None);
        assert!(p.set_block_cc(0, Some(102)));
        let back = DevicePreset::parse(&p.encode_checked().unwrap()).unwrap();
        assert_eq!(back.block_cc(0), Some(102), "survives the pedal's own encoding");
        let rec = back.controllers().into_iter().find(|c| c.kind == 2).unwrap();
        assert_eq!((rec.wire, rec.cc, rec.raw.get(4).and_then(Value::as_i64)), (0, 102, Some(2)));
        assert_eq!(back.snapshot_controlled(), snaps, "the knob's snapshot values are untouched");
        // Another CC replaces it; none takes it off.
        assert!(p.set_block_cc(0, Some(103)));
        assert_eq!((p.block_cc(0), p.controllers().len()), (Some(103), before.len() + 1), "one assignment, not two");
        assert!(p.set_block_cc(0, None));
        assert_eq!(p.block_cc(0), None);
        let after: Vec<(i64, i64, i64, usize)> = p.controllers().iter().map(|c| (c.controller, c.kind, c.wire, c.index)).collect();
        assert_eq!(after, before);
        assert_eq!(p.snapshot_controlled(), snaps);
    }

    #[test]
    fn a_document_with_no_table_of_assignments_is_refused_unchanged() {
        let mut p = DevicePreset::tiny_for_tests();
        let before = p.encode();
        assert!(!p.set_block_cc(0, Some(5)));
        assert_eq!(p.encode(), before);
    }
}

/// What the real-preset tests (`HX_PRESETS_DIR`) check, on a made-up preset, so that it runs everywhere: knobs on
/// snapshots with their own values, a block on a footswitch, a block on a MIDI CC and snapshot on/offs go to a `.hlx`
/// and back.
mod hlx_round_trip_without_real_presets {
    use super::*;
    use crate::catalog::test_support::mini_hx_edit_dir;
    use crate::catalog::Catalog;

    fn made_up() -> (Catalog, DevicePreset) {
        let cat = Catalog::load(&mini_hx_edit_dir()).unwrap();
        let amp = cat.number_of_symbol("TS_TestAmp").unwrap();
        let delay = cat.number_of_symbol("TS_TestDelayStereo").unwrap();
        let empty = || Value::map(vec![(key::KIND, Value::int(8)), (key::BODY, Value::Nil)]);
        let mut slots: Vec<Value> = (0..12).map(|_| empty()).collect();
        slots[1] = block_slot(&cat, delay, None, true, true);
        slots[2] = block_slot(&cat, amp, None, true, true);
        let mut p = DevicePreset::path_for_tests(slots).with_snapshots_for_tests(3);
        if let Some(t) = p.tone.get_mut(4) {
            *t = Value::Array((0..24).map(|_| Value::Nil).collect(), crate::msgpack::AUTO);
        }
        if let Value::Map(pairs, _) = &mut p.tone {
            for (k, v) in pairs.iter_mut() {
                if k.as_i64() == Some(3) {
                    *v = Value::map(vec![(8, Value::Array((0..5).map(|_| Value::Nil).collect(), crate::msgpack::AUTO))]);
                }
            }
        }
        // Each snapshot's own on/off per slot (entry 3, indexed by the slot's wire number).
        if let Some(Value::Array(snaps, _)) = p.tone.at_mut(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS]) {
            for snap in snaps {
                if let Value::Map(pairs, _) = snap {
                    let table = (0..40).map(|_| Value::Array(vec![Value::int(0), Value::Bool(true)], crate::msgpack::AUTO)).collect();
                    pairs.push((Value::int(3), Value::Array(table, crate::msgpack::AUTO)));
                }
            }
        }
        (cat, p)
    }

    #[test]
    fn knobs_on_snapshots_footswitches_and_snapshot_states_survive() {
        let (cat, mut p) = made_up();
        let amp = p.slots().into_iter().find(|s| s.position == 2).unwrap();
        let wire = amp.wire_block();
        assert!(p.put_on_snapshots(wire, 0, Value::F32(0.0), Value::F32(1.0)));
        assert!(p.put_on_snapshots(wire, 1, Value::F32(0.0), Value::F32(1.0)));
        // A different value in each snapshot, and a block that is off in the second one.
        for (n, v) in [0.2f32, 0.5, 0.8].into_iter().enumerate() {
            assert!(p.show_snapshot(n));
            p.set_value(0, 2, 0, Value::F32(v));
        }
        p.set_snapshot_enabled(1, wire as usize, false);
        p.set_block_footswitch(wire, Some(2), "Amp", true);
        assert!(p.show_snapshot(0));
        let before: Vec<_> = p.snapshot_controlled();
        assert_eq!(before.len(), 2);

        let device = p.guess_device();
        let (json, notes) = p.to_hlx(&cat, device, "t").unwrap();
        let (back, back_notes) = DevicePreset::from_hlx(&p, &json, &cat).unwrap();
        let close = |a: &Value, b: &Value| match (a.as_f64(), b.as_f64()) {
            (Some(x), Some(y)) => (x - y).abs() < 1e-4,
            _ => a == b,
        };
        let after = back.snapshot_controlled();
        assert_eq!(before.len(), after.len(), "{notes:?} {back_notes:?}");
        for (a, b) in before.iter().zip(&after) {
            assert_eq!(a.0, b.0);
            assert!(a.1.iter().zip(&b.1).all(|(x, y)| match (x, y) {
                (Some(x), Some(y)) => close(x, y),
                _ => x == y,
            }));
        }
        assert_eq!(back.snapshot_enabled(1, wire as usize), Some(false));
        assert_eq!(back.snapshot_enabled(0, wire as usize), Some(true));
        assert_eq!(back.block_footswitch(wire), Some(2));
        assert!(back.controller_table_problems().is_empty(), "{:?}", back.controller_table_problems());
        assert_eq!(DevicePreset::parse(&back.encode_checked().unwrap()).unwrap().snapshot_controlled().len(), 2);
    }

    #[test]
    fn a_block_on_a_midi_cc_is_reported_when_it_cannot_go_to_a_hlx() {
        let (cat, mut p) = made_up();
        let amp = p.slots().into_iter().find(|s| s.position == 2).unwrap();
        assert!(p.set_block_cc(amp.wire_block(), Some(40)));
        let (_, notes) = p.to_hlx(&cat, p.guess_device(), "t").unwrap();
        assert!(notes.iter().any(|n| n.contains("on/off")), "{notes:?}");
    }
}
