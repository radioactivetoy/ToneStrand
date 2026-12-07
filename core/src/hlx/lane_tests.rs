use super::*;

/// The issue #3 shape: a Helix LT, path 1 into path 2, path 2 split with lane B to its own output.
fn two_outputs() -> Value {
    let mut doc = sample();
    doc["data"]["device"] = json!(2162692);
    doc["data"]["tone"]["dsp0"]["outputB"] = json!({ "@model": "HD2_AppDSPFlowOutput", "@output": 1, "gain": 0.0, "pan": 0.8 });
    doc["data"]["tone"]["global"]["@topology0"] = json!("SAB");
    doc
}

#[test]
fn a_merged_split_merges() {
    // The sample: "SABJ", a join, no outputB (merged files keep it at 0 when they have one).
    let mut doc = sample();
    assert!(split_active(&doc, "dsp0") && lanes_merge(&doc, "dsp0"));
    doc["data"]["tone"]["dsp0"]["outputB"] = json!({ "@output": 0 });
    assert!(lanes_merge(&doc, "dsp0"));
    // No topology at all: still merged while the join is there.
    doc["data"]["tone"]["global"].as_object_mut().unwrap().remove("@topology0");
    assert!(lanes_merge(&doc, "dsp0"));
}

#[test]
fn a_split_without_a_merge_ends_in_two_outputs() {
    let doc = two_outputs();
    assert!(!lanes_merge(&doc, "dsp0"));
    assert_eq!(output_route(&doc, "dsp0", true), Some(1));
    assert_eq!(output_route(&doc, "dsp0", false), Some(1));
    // Each signal alone is enough: the topology without a join...
    let mut d = sample();
    d["data"]["tone"]["global"]["@topology0"] = json!("SAB");
    assert!(!lanes_merge(&d, "dsp0"));
    // ...as in issue #3's preset, where HX Edit keeps an enabled join at the end and outputB routed.
    let mut d = sample();
    d["data"]["tone"]["global"]["@topology0"] = json!("SAB");
    d["data"]["tone"]["dsp0"]["join"] = json!({ "@model": "HD2_AppDSPFlowJoin", "@enabled": true, "@position": 8 });
    d["data"]["tone"]["dsp0"]["outputB"] = json!({ "@output": 1, "pan": 1.0 });
    assert!(!lanes_merge(&d, "dsp0"));
    // Opening the file (ensure_split, as the editor does) keeps it unmerged.
    let mut opened = d.clone();
    opened["data"]["tone"]["dsp0"]["block9"] = json!({ "@model": "HD2_DelaySimpleDelay", "@path": 1, "@position": 7, "@enabled": true });
    ensure_split(&mut opened, "dsp0", &|_| Vec::new());
    assert_eq!(opened["data"]["tone"]["global"]["@topology0"], json!("SAB"));
    assert!(!lanes_merge(&opened, "dsp0"));
    // "SABJ" merges even with an outputB left routed.
    let mut d = sample();
    d["data"]["tone"]["global"]["@topology0"] = json!("SABJ");
    d["data"]["tone"]["dsp0"]["outputB"] = json!({ "@output": 1 });
    assert!(lanes_merge(&d, "dsp0"));
    // Without a topology: a routed outputB...
    let mut d = sample();
    d["data"]["tone"]["global"].as_object_mut().unwrap().remove("@topology0");
    d["data"]["tone"]["dsp0"]["outputB"] = json!({ "@output": 1 });
    assert!(!lanes_merge(&d, "dsp0"));
    // ...or no join section at all (lane B's output then routed to None is still its own OUT).
    let mut d = sample();
    d["data"]["tone"]["global"].as_object_mut().unwrap().remove("@topology0");
    d["data"]["tone"]["dsp0"].as_object_mut().unwrap().remove("join");
    assert!(!lanes_merge(&d, "dsp0"));
}

/// A Stomp preset as HX Edit and Helix Native write it: `main` positions on the top lane, `lower` on the
/// bottom one, the split and merge at `at`.
fn stomp(main: &[i64], lower: &[i64], at: (i64, i64), topology: &str) -> Value {
    let mut doc = blank("t");
    doc["data"]["tone"]["global"]["@topology0"] = json!(topology);
    let dsp = &mut doc["data"]["tone"]["dsp0"];
    dsp["split"] = json!({ "@model": "HD2_AppDSPFlowSplitY", "@position": at.0 });
    dsp["join"] = json!({ "@model": "HD2_AppDSPFlowJoin", "@position": at.1 });
    let all = main.iter().map(|p| (0, *p)).chain(lower.iter().map(|p| (1, *p)));
    for (i, (path, position)) in all.enumerate() {
        dsp[format!("block{i}")] = json!({ "@model": "HD2_DistScream808", "@path": path, "@position": position });
    }
    doc
}

fn places(doc: &Value) -> Vec<(i64, i64)> {
    let mut v: Vec<(i64, i64)> = blocks(doc).iter().filter(|b| b.key.starts_with("block")).map(|b| (b.path, b.position)).collect();
    v.sort_unstable();
    v
}

#[test]
fn opening_a_single_path_stomp_preset_moves_nothing() {
    // The unused split and merge sit at 0 and 8.
    for main in [&[1, 2, 3, 5, 6, 7][..], &[0, 1, 2, 3, 4, 5, 6, 7][..]] {
        let mut doc = stomp(main, &[], (0, 8), "A");
        let before = doc.clone();
        ensure_split(&mut doc, "dsp0", &|_| Vec::new());
        fit_lanes(&mut doc, "dsp0", 8);
        assert_eq!(doc, before);
    }
}

#[test]
fn opening_a_parallel_stomp_preset_keeps_every_block_and_the_merge_where_they_are() {
    for (lower, at) in [(3, (3, 4)), (4, (4, 5))] {
        let main: Vec<i64> = (0..8).filter(|p| *p != lower).collect();
        let mut doc = stomp(&main, &[lower], at, "SABJ");
        let before = places(&doc);
        ensure_split(&mut doc, "dsp0", &|_| Vec::new());
        fit_lanes(&mut doc, "dsp0", 8);
        assert_eq!(places(&doc), before);
        assert_eq!(split_of(&doc, "dsp0").map(|s| (s.1, s.2)), Some(at));
    }
}
