use super::*;

/// An HX Stomp path with lane A on the columns set in `mask`, `lower` blocks on lane B from the split.
fn layout(mask: u32, lower: i64, sp: i64, jp: i64) -> Value {
    let mut dsp = Map::new();
    for c in (0..8).filter(|c| mask & (1 << c) != 0) {
        dsp.insert(format!("block{c}"), json!({"@model": "HD2_X", "@path": 0, "@position": c}));
    }
    for i in 0..lower {
        dsp.insert(format!("block{}", 8 + i), json!({"@model": "HD2_X", "@path": 1, "@position": sp + i}));
    }
    dsp.insert("split".into(), json!({"@model": SPLITS[0].0, "@position": sp}));
    dsp.insert("join".into(), json!({"@model": JOIN_MODEL, "@position": jp}));
    json!({"data": {"device": 2162694, "tone": {"dsp0": dsp, "global": {"@topology0": "SABJ"}}}})
}

/// Every layout that fits the unit's eight blocks.
fn layouts() -> impl Iterator<Item = (Value, String)> {
    (0u32..256).flat_map(|mask| {
        (0..8i64).flat_map(move |sp| {
            (sp..=8).flat_map(move |jp| {
                (1..=3i64)
                    .filter(move |n| sp + n <= 8 && i64::from(mask.count_ones()) + n <= 8)
                    .map(move |n| (layout(mask, n, sp, jp), format!("mask {mask:08b} lower {n} split {sp} merge {jp}")))
            })
        })
    })
}

fn lane(doc: &Value, path: i64) -> Vec<HlxBlock> {
    let mut v: Vec<HlxBlock> = blocks(doc).into_iter().filter(|b| b.path == path).collect();
    v.sort_by_key(|b| b.position);
    v
}

fn keys(doc: &Value, path: i64) -> Vec<String> {
    lane(doc, path).into_iter().map(|b| b.key).collect()
}

/// Lane A in order, each block with the side it is on: before the split, beside lane B, after the merge.
fn sides(doc: &Value) -> Vec<(String, u8)> {
    let (_, sp, jp) = split_of(doc, "dsp0").unwrap();
    lane(doc, 0).into_iter().map(|b| (b.key, if b.position < sp { 0 } else { u8::from(b.position >= jp) + 1 })).collect()
}

fn sound(doc: &Value, what: &str) {
    let mut seen = std::collections::HashSet::new();
    for b in blocks(doc) {
        assert!((0..8).contains(&b.position), "{what}: {} at column {}", b.key, b.position);
        assert!(seen.insert((b.path, b.position)), "{what}: two blocks on lane {} column {}", b.path, b.position);
    }
}

#[test]
fn opening_never_moves_a_block_the_split_or_the_merge() {
    for (mut doc, what) in layouts() {
        let before: Vec<(i64, i64, String)> = blocks(&doc).into_iter().map(|b| (b.path, b.position, b.key)).collect();
        let at = split_of(&doc, "dsp0");
        ensure_split(&mut doc, "dsp0", &|_| Vec::new());
        fit_lanes(&mut doc, "dsp0", 8);
        let after: Vec<(i64, i64, String)> = blocks(&doc).into_iter().map(|b| (b.path, b.position, b.key)).collect();
        assert_eq!((before, at), (after, split_of(&doc, "dsp0")), "{what}");
    }
}

#[test]
fn widening_the_lower_lane_never_changes_what_runs_beside_it() {
    let mut grew = 0;
    for (doc, what) in layouts() {
        let mut wider = doc.clone();
        match extend_lower(&mut wider, "dsp0", 8) {
            Some(col) => {
                grew += 1;
                sound(&wider, &what);
                assert_eq!(sides(&wider), sides(&doc), "{what}");
                assert_eq!(keys(&wider, 1), keys(&doc, 1), "{what}");
                assert!(lane(&wider, 1).iter().all(|b| b.position < col as i64), "{what}: the new place is taken");
            }
            None => assert_eq!(wider, doc, "{what}: refused, so nothing changes"),
        }
    }
    assert!(grew > 1000);
}

#[test]
fn dropping_a_block_on_the_end_of_the_lower_lane_moves_only_that_block() {
    for (doc, what) in layouts() {
        for b in lane(&doc, 0) {
            let mut moved = doc.clone();
            if !move_to_extend_lower(&mut moved, &b, 8) {
                assert_eq!(moved, doc, "{what}");
                continue;
            }
            sound(&moved, &what);
            let others: Vec<(String, u8)> = sides(&doc).into_iter().filter(|(k, _)| *k != b.key).collect();
            assert_eq!(sides(&moved), others, "{what}, moving {}", b.key);
            let mut lower = keys(&doc, 1);
            lower.push(b.key.clone());
            assert_eq!(keys(&moved, 1), lower, "{what}, moving {}", b.key);
        }
    }
}

#[test]
fn removing_the_split_puts_the_lower_lane_in_series_at_the_merge() {
    for (doc, what) in layouts() {
        let mut one = doc.clone();
        assert!(remove_split(&mut one, "dsp0", 8), "{what}");
        sound(&one, &what);
        let (before_merge, after): (Vec<_>, Vec<_>) = sides(&doc).into_iter().partition(|(_, side)| *side < 2);
        let mut order: Vec<String> = before_merge.into_iter().map(|x| x.0).collect();
        order.extend(keys(&doc, 1));
        order.extend(after.into_iter().map(|x| x.0));
        assert_eq!(keys(&one, 0), order, "{what}");
        assert!(split_of(&one, "dsp0").is_none());
    }
}

#[test]
fn closing_columns_keeps_order_and_sides() {
    for (doc, what) in layouts() {
        if lane(&doc, 0).len() > 7 {
            continue;
        }
        let mut short = doc.clone();
        close_columns(&mut short, "dsp0", 7);
        assert!(lane(&short, 0).iter().all(|b| b.position < 7), "{what}");
        assert_eq!(sides(&short), sides(&doc), "{what}");
    }
}

#[test]
fn a_lower_lane_before_the_split_slides_right_and_the_split_stays() {
    let mut doc = layout(0b1110_0111, 1, 4, 6);
    doc["data"]["tone"]["dsp0"]["block8"]["@position"] = json!(1);
    let before = sides(&doc);
    fit_lanes(&mut doc, "dsp0", 8);
    assert_eq!(split_of(&doc, "dsp0").map(|s| (s.1, s.2)), Some((4, 6)));
    assert_eq!(lane(&doc, 1)[0].position, 4);
    assert_eq!(sides(&doc), before);
}

#[test]
fn a_split_can_go_before_the_last_column() {
    let mut doc = layout(0b0111_1111, 0, 0, 8);
    doc["data"]["tone"]["dsp0"].as_object_mut().unwrap().remove("split");
    doc["data"]["tone"]["global"]["@topology0"] = json!("A");
    add_split_at(&mut doc, "dsp0", Some(7), &|_| Vec::new());
    assert_eq!(split_of(&doc, "dsp0").map(|s| (s.1, s.2)), Some((7, 8)));
    assert_eq!(lower_slots_of(&doc, "dsp0"), 1);
}
