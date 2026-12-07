//! New blank documents, and fitting a preset to a unit's paths and columns.

use serde_json::{json, Value};

use super::{block_mut, blocks, set_split_position, split_of, HlxBlock};

/// Fit both lanes into the first `positions` columns, for a unit with fewer than the preset used. An empty column is
/// closed up and everything after it slides one back, so the order and what runs beside what stay the same.
/// Returns how many columns were closed.
pub fn close_columns(doc: &mut Value, dsp: &str, positions: i64) -> usize {
    let mut closed = 0;
    for lane in [0, 1] {
        loop {
            let on: Vec<HlxBlock> =
                blocks(doc).into_iter().filter(|b| b.dsp == dsp && b.path == lane && b.key.starts_with("block")).collect();
            let Some(last) = on.iter().map(|b| b.position).max().filter(|p| *p >= positions) else { break };
            // Lane B never crosses the split: its columns start where the split is.
            let floor = if lane == 1 { split_of(doc, dsp).map_or(0, |(_, sp, _)| sp) } else { 0 };
            let Some(gap) = (floor..last).rev().find(|c| !on.iter().any(|b| b.position == *c)) else { break };
            for b in on.iter().filter(|b| b.position > gap) {
                if let Some(obj) = block_mut(doc, b) {
                    obj.insert("@position".into(), json!(b.position - 1));
                }
            }
            if lane == 0 {
                if let Some((_, sp, jp)) = split_of(doc, dsp) {
                    for (merge, at) in [(false, sp), (true, jp)] {
                        if at > gap {
                            set_split_position(doc, dsp, merge, at - 1);
                        }
                    }
                    // A gap before the split pulls the split left: lane B goes with it, so it stays beside the same blocks.
                    let lower: Vec<HlxBlock> = blocks(doc)
                        .into_iter()
                        .filter(|b| b.dsp == dsp && b.path == 1 && b.key.starts_with("block") && gap < sp && b.position > gap)
                        .collect();
                    for b in lower {
                        if let Some(obj) = block_mut(doc, &b) {
                            obj.insert("@position".into(), json!(b.position - 1));
                        }
                    }
                }
            }
            closed += 1;
        }
    }
    closed
}

/// Give a preset as many paths as its unit has: an empty Path 2 (input and
/// output only) is added for Helix units when the file has only one.
/// Returns true when something was added.
pub fn ensure_paths(doc: &mut Value, paths: usize) -> bool {
    // An HX Stomp file keeps an empty `dsp1`: that is still a path without input and output.
    let has_io = doc.pointer("/data/tone/dsp1/inputA").is_some() && doc.pointer("/data/tone/dsp1/outputA").is_some();
    if paths < 2 || has_io {
        return false;
    }
    // A file that keeps a second input and output per path (inputB, outputB) gets them here too, unrouted.
    let lane_b = |name: &str, route: &str, doc: &Value| -> Option<Value> {
        let mut v = doc.pointer(&format!("/data/tone/dsp0/{name}"))?.clone();
        v.as_object_mut()?.insert(route.into(), json!(0));
        Some(v)
    };
    let (in_b, out_b) = (lane_b("inputB", "@input", doc), lane_b("outputB", "@output", doc));
    let Some(tone) = doc.pointer_mut("/data/tone").and_then(Value::as_object_mut) else { return false };
    let mut dsp1 = json!({
        "inputA": { "@input": 0, "@model": "HD2_AppDSPFlow2Input", "noiseGate": false, "threshold": -48.0, "decay": 0.1 },
        "outputA": { "@model": "HD2_AppDSPFlowOutput", "@output": 1, "gain": 0.0, "pan": 0.5 }
    });
    if let Some(o) = dsp1.as_object_mut() {
        if let Some(v) = in_b {
            o.insert("inputB".into(), v);
        }
        if let Some(v) = out_b {
            o.insert("outputB".into(), v);
        }
    }
    // Keep whatever else the file already holds for that path.
    if let Some(Value::Object(old)) = tone.get("dsp1").cloned() {
        if let (Some(new), true) = (dsp1.as_object_mut(), !old.is_empty()) {
            for (k, v) in old {
                new.insert(k, v);
            }
        }
    }
    tone.insert("dsp1".into(), dsp1);
    if let Some(g) = tone.get_mut("global").and_then(Value::as_object_mut) {
        g.entry("@topology1").or_insert(json!("A"));
    }
    true
}

/// A new, empty preset for a unit: input and output on each of its paths,
/// and as many snapshots as the unit has.
pub fn blank_for(name: &str, device: i64) -> Value {
    let fam = crate::snapshots::family_of_device(device);
    let mut doc = blank(name);
    if let Some(d) = doc.pointer_mut("/data").and_then(Value::as_object_mut) {
        d.insert("device".into(), json!(device));
    }
    let tone = doc.pointer_mut("/data/tone").and_then(Value::as_object_mut).expect("blank has a tone");
    if fam.paths > 1 {
        tone.insert(
            "dsp1".into(),
            json!({
                "inputA": { "@input": 0, "@model": "HD2_AppDSPFlow2Input", "noiseGate": false, "threshold": -48.0, "decay": 0.1 },
                "outputA": { "@model": "HD2_AppDSPFlowOutput", "@output": 1, "gain": 0.0, "pan": 0.5 }
            }),
        );
        if let Some(g) = tone.get_mut("global").and_then(Value::as_object_mut) {
            g.insert("@topology1".into(), json!("A"));
        }
    }
    // A new preset starts with one snapshot; "+ Snapshot" adds more.
    for i in 0..fam.snapshot_count.max(3) {
        let valid = i == 0;
        tone.insert(format!("snapshot{i}"), json!({ "@name": format!("SNAPSHOT {}", i + 1), "@valid": valid }));
    }
    doc
}

/// A new, empty preset for the HX Stomp: input and output only.
pub fn blank(name: &str) -> Value {
    json!({
        "data": {
            "device": 2162694,
            "tone": {
                // As HX Edit writes an HX Stomp preset: its own I/O models, a second input and the send output, an empty dsp1.
                "dsp0": {
                    "inputA": { "@input": 1, "@model": "HelixStomp_AppDSPFlowInput", "noiseGate": false, "threshold": -48.0, "decay": 0.5 },
                    "inputB": { "@input": 0, "@model": "HelixStomp_AppDSPFlowInput", "noiseGate": false, "threshold": -48.0, "decay": 0.5 },
                    "outputA": { "@output": 1, "@model": "HelixStomp_AppDSPFlowOutputMain", "gain": 0.0, "pan": 0.5 },
                    "outputB": { "@output": 0, "@model": "HelixStomp_AppDSPFlowOutputSend", "Type": true, "gain": 0.0, "pan": 0.5 }
                },
                "dsp1": {},
                "global": { "@model": "@global_params", "@tempo": 120.0, "@topology0": "A", "@topology1": "A", "@current_snapshot": 0 },
                "snapshot0": { "@name": "SNAPSHOT 1", "@valid": true },
                "snapshot1": { "@name": "SNAPSHOT 2", "@valid": true },
                "snapshot2": { "@name": "SNAPSHOT 3", "@valid": true }
            },
            "meta": { "name": name, "application": "ToneStrand" }
        },
        "meta": { "original": 0, "pbn": 0, "premium": 0 },
        "schema": "L6Preset",
        "version": 6
    })
}

/// A small made-up preset to start from or to show when nothing is open.
pub fn sample() -> Value {
    json!({
        "data": {
            "device": 2162694,
            "tone": {
                "dsp0": {
                    "inputA": { "@input": 1, "@model": "HD2_AppDSPFlow1Input", "noiseGate": false, "threshold": -48.0, "decay": 0.5 },
                    "outputA": { "@model": "HD2_AppDSPFlowOutput", "@output": 1, "gain": 0.0, "pan": 0.5 },
                    "split": { "@model": "HD2_AppDSPFlowSplitY", "@position": 3, "@enabled": true, "@no_snapshot_bypass": false, "BalanceA": 0.0, "BalanceB": 0.0, "bypass": false },
                    "join": { "@model": "HD2_AppDSPFlowJoin", "@position": 4, "@enabled": true, "@no_snapshot_bypass": false, "A Level": 0.0, "A Pan": 0.5, "B Level": 0.0, "B Pan": 0.5, "B Polarity": false, "Level": 0.0 },
                    "block0": { "@model": "HD2_CompressorDeluxeComp", "@enabled": true, "@path": 0, "@position": 0, "@stereo": false, "@type": 0, "@no_snapshot_bypass": false, "@bypassvolume": 1,
                                "Threshold": -22.0, "Ratio": 2, "Attack": 0.038, "Release": 0.2, "Mix": 1.0, "Level": 1.5, "Knee": 6.0 },
                    "block1": { "@model": "HD2_DistScream808", "@enabled": true, "@path": 0, "@position": 1, "@stereo": false, "@type": 0, "@no_snapshot_bypass": false, "@bypassvolume": 1,
                                "Gain": 0.52, "Tone": 0.65, "Level": 0.67 },
                    "block2": { "@model": "HD2_AmpUSDeluxeNrm", "@enabled": true, "@cab": "cab0", "@path": 0, "@position": 2, "@stereo": false, "@type": 1, "@no_snapshot_bypass": false, "@bypassvolume": 1,
                                "Drive": 0.45, "Bass": 0.5, "Mid": 0.6, "Treble": 0.55, "Presence": 0.0, "ChVol": 0.7, "Master": 1.0, "Sag": 0.5, "Hum": 0.5, "Ripple": 0.5, "Bias": 0.6, "BiasX": 0.5 },
                    "cab0": { "@model": "HD2_Cab1x12USDeluxe", "@enabled": true, "@mic": 6, "Distance": 2.0, "LowCut": 80.0, "HighCut": 8000.0, "EarlyReflections": 0.0, "Level": 0.0 },
                    "block3": { "@model": "HD2_ChorusPlastiChorus", "@enabled": true, "@path": 1, "@position": 3, "@stereo": false, "@type": 0, "@no_snapshot_bypass": false, "@bypassvolume": 1,
                                "Rate": 0.35, "Depth": 0.47, "Mode": false, "Tone": 0.75, "Mix": 0.35, "Level": 0.0, "Headroom": 0.0, "Spread": 1.0, "SyncSelect1": 6, "TempoSync1": false },
                    "block4": { "@model": "HD2_DelaySimpleDelay", "@enabled": true, "@path": 0, "@position": 4, "@stereo": false, "@type": 0, "@trails": true, "@no_snapshot_bypass": false, "@bypassvolume": 1,
                                "Time": 0.38, "Feedback": 0.3, "Mix": 0.25, "Level": 0.0, "SyncSelect1": 6, "TempoSync1": false },
                    "block5": { "@model": "HD2_ReverbPlate", "@enabled": true, "@path": 0, "@position": 5, "@stereo": false, "@type": 0, "@trails": false, "@no_snapshot_bypass": false, "@bypassvolume": 1,
                                "Decay": 0.5, "Predelay": 0.015, "LowCut": 90.0, "HighCut": 5600.0, "Mix": 0.3, "Level": 0.0 }
                },
                "global": { "@tempo": 120.0, "@topology0": "SABJ", "@current_snapshot": 0 },
                "snapshot0": { "@name": "CLEAN", "@valid": true },
                "snapshot1": { "@name": "CRUNCH", "@valid": true },
                "snapshot2": { "@name": "LEAD", "@valid": true }
            },
            "meta": { "name": "Sample Tone", "application": "ToneStrand" }
        },
        "meta": { "original": 0, "pbn": 0, "premium": 0 },
        "schema": "L6Preset",
        "version": 6
    })
}
