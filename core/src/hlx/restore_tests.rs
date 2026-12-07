use super::*;

#[test]
fn a_removed_block_leaves_nothing_for_the_next_one_to_inherit() {
    let mut doc = json!({"data": {"tone": {
        "dsp0": {"block0": {"@model": "A", "@cab": "cab0", "Drive": 0.7}, "cab0": {"@model": "C"}, "block1": {"@model": "B"}},
        "controller": {"dsp0": {"block0": {"Drive": {"@controller": 9}}, "cab0": {"Level": {"@controller": 10}}, "block1": {"Mix": {"@controller": 9}}}},
        "footswitch": {"dsp0": {"block0": {"@fs_index": 1}, "block1": {"@fs_index": 2}}},
        "snapshot0": {"blocks": {"dsp0": {"block0": false, "block1": true}}, "controllers": {"dsp0": {"block0": {"Drive": {"@value": 0.2}}}}},
    }}});
    let b = blocks(&doc).into_iter().find(|b| b.key == "block0").unwrap();
    remove_block(&mut doc, &b);
    let tone = &doc["data"]["tone"];
    assert!(tone["dsp0"].get("block0").is_none() && tone["dsp0"].get("cab0").is_none());
    assert!(tone["controller"]["dsp0"].get("block0").is_none() && tone["controller"]["dsp0"].get("cab0").is_none());
    assert!(tone["footswitch"]["dsp0"].get("block0").is_none());
    assert!(tone["snapshot0"]["blocks"]["dsp0"].get("block0").is_none());
    assert!(tone["snapshot0"]["controllers"]["dsp0"].get("block0").is_none());
    // The other block keeps its own.
    assert!(tone["controller"]["dsp0"].get("block1").is_some() && tone["footswitch"]["dsp0"].get("block1").is_some());
    assert_eq!(tone["snapshot0"]["blocks"]["dsp0"]["block1"], json!(true));
}

#[test]
fn a_replaced_block_comes_back_with_its_cab_controllers_and_snapshots() {
    let from = json!({"data": {"tone": {
        "dsp0": {"block0": {"@model": "A", "@cab": "cab0", "Drive": 0.7}, "cab0": {"@model": "C"}, "block1": {"@model": "B"}},
        "controller": {"dsp0": {"block0": {"Drive": {"@controller": 9}}}},
        "footswitch": {"dsp0": {"block0": {"@fs_index": 1}}},
        "snapshot0": {"blocks": {"dsp0": {"block0": false}}, "controllers": {"dsp0": {"block0": {"Drive": {"@value": 0.2}}}}},
    }}});
    let mut doc = from.clone();
    let new = NewModel { model: "Z", stereo: false, params: &[], cab: None };
    place_model(&mut doc, "dsp0", 0, 0, Some("block0"), &new);
    drop_knob_controllers(&mut doc, "dsp0", "block0");
    assert!(doc.pointer("/data/tone/controller/dsp0/block0").is_none());
    assert!(doc.pointer("/data/tone/dsp0/cab0").is_none());
    // Something else edited meanwhile stays.
    doc["data"]["tone"]["dsp0"]["block1"]["@model"] = json!("B2");
    assert!(restore_block(&mut doc, &from, "dsp0", "block0"));
    let mut expected = from.clone();
    expected["data"]["tone"]["dsp0"]["block1"]["@model"] = json!("B2");
    assert_eq!(doc, expected);
}
