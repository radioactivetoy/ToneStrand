use super::*;

fn nm() -> NewModel<'static> {
    NewModel { model: "HD2_DelaySimpleDelay", stereo: false, params: &[], cab: None }
}

#[test]
fn closing_columns_keeps_lane_b_at_or_after_the_split() {
    let mut doc = blank_for("t", 2162689);
    add_split_at(&mut doc, "dsp0", Some(4), &|_| Vec::new());
    set_split_position(&mut doc, "dsp0", true, 8);
    for p in [5, 7] {
        place_model(&mut doc, "dsp0", 0, p, None, &nm());
    }
    for p in [4, 7] {
        place_model(&mut doc, "dsp0", 1, p, None, &nm());
    }
    assert!(close_columns(&mut doc, "dsp0", 5) > 0);
    let (_, sp, _) = split_of(&doc, "dsp0").unwrap();
    let all = blocks(&doc);
    assert_eq!(all.len(), 4);
    for b in &all {
        assert!(b.position < 5, "{b:?} is past the unit's last place");
        if b.path == 1 {
            assert!(b.position >= sp, "lane B block at {} is left of the split at {sp}", b.position);
        }
    }
}

#[test]
fn a_split_beyond_the_unit_does_not_panic() {
    let mut doc = blank_for("t", 2162689);
    add_split_at(&mut doc, "dsp0", Some(6), &|_| Vec::new());
    set_split_position(&mut doc, "dsp0", true, 7);
    // The unit has fewer places than the split's position.
    move_split_or_join(&mut doc, "dsp0", true, 3, 4);
    move_split_or_join(&mut doc, "dsp0", false, 2, 4);
    fit_lanes(&mut doc, "dsp0", 4);
}
