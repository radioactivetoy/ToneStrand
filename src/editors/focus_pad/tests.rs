use std::collections::BTreeMap;

use eframe::egui::{Pos2, Rect, Vec2};
use tonestrand_core::focus::{FocusValue, Located, RegionKey, GHOST_MAX_ERROR};

use crate::devpreset::SlotView;
use crate::msgpack::Value;

use super::choices::focus_choice;
use super::geometry::*;
use super::input::{decide, Gesture, Input};
use super::paint::{contain_rect, feather, label_faded, PHOTO_MAX_SCALE};
use super::send::{should_flush, take_flush, worth_sending};
use super::state::{hlx_pad_id, knob_order, pad_id, shown, History, Shown, Step};
use super::values::to_value;

fn pad() -> Rect {
    Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(300.0, 255.0))
}

#[test]
fn position_and_xy_round_trip() {
    let inner = inner_rect(pad(), Look::new(false).inset);
    for (x, y) in [(0.0, 0.0), (-1.0, -1.0), (1.0, 1.0), (0.25, -0.5)] {
        let (rx, ry) = xy_at(inner, pos_of(inner, x, y));
        assert!((rx - x).abs() < 1e-5 && (ry - y).abs() < 1e-5);
    }
    // Y points up, and outside the pad is clamped.
    assert_eq!(xy_at(inner, Pos2::new(-500.0, -500.0)), (-1.0, 1.0));
    assert_eq!(xy_at(inner, Pos2::new(900.0, 900.0)), (1.0, -1.0));
}

#[test]
fn snapping_lands_exactly_on_a_tone() {
    let inner = inner_rect(pad(), Look::new(false).inset);
    let near_corner = pos_of(inner, 1.0, 1.0) + Vec2::new(-6.0, 5.0);
    assert_eq!(snap_to_tone(inner, near_corner, Look::new(false).snap), Some((1.0, 1.0)));
    assert_eq!(snap_to_tone(inner, pos_of(inner, 0.0, 0.0) + Vec2::new(3.0, 3.0), Look::new(false).snap), Some((0.0, 0.0)));
    assert_eq!(snap_to_tone(inner, pos_of(inner, 0.5, 0.5), Look::new(false).snap), None);
}

#[test]
fn non_square_rectangle_maps_both_ways() {
    let inner = inner_rect(pad(), Look::new(false).inset);
    assert!(inner.width() != inner.height());
    for (x, y) in [(0.0, 0.0), (-1.0, 1.0), (1.0, -1.0), (0.3, 0.7)] {
        let (rx, ry) = xy_at(inner, pos_of(inner, x, y));
        assert!((rx - x).abs() < 1e-5 && (ry - y).abs() < 1e-5);
    }
    // The centre is the middle of the rectangle, and the corners are its corners.
    assert_eq!(pos_of(inner, 0.0, 0.0), inner.center());
    assert_eq!(pos_of(inner, -1.0, 1.0), inner.left_top());
    assert_eq!(pos_of(inner, 1.0, -1.0), inner.right_bottom());
}

#[test]
fn snap_radius_is_generous_but_not_endless() {
    let inner = inner_rect(pad(), Look::new(false).inset);
    let corner = pos_of(inner, -1.0, -1.0);
    assert_eq!(snap_to_tone(inner, corner + Vec2::new(Look::new(false).snap - 1.0, 0.0), Look::new(false).snap), Some((-1.0, -1.0)));
    assert_eq!(snap_to_tone(inner, corner + Vec2::new(Look::new(false).snap + 1.0, 0.0), Look::new(false).snap), None);
}

#[test]
fn a_name_fades_only_when_the_puck_is_close() {
    let label = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(80.0, 20.0));
    assert!(label_faded(Some(Pos2::new(50.0, 20.0)), label, Look::new(false).fade));
    assert!(label_faded(Some(Pos2::new(90.0 + Look::new(false).fade - 1.0, 20.0)), label, Look::new(false).fade));
    assert!(!label_faded(Some(Pos2::new(90.0 + Look::new(false).fade + 1.0, 20.0)), label, Look::new(false).fade));
    assert!(!label_faded(None, label, Look::new(false).fade));
}

#[test]
fn the_photo_edge_fades_smoothly_and_symmetrically() {
    assert_eq!(feather(0.0, 20.0), 0.0);
    assert_eq!(feather(20.0, 20.0), 1.0);
    assert_eq!(feather(500.0, 20.0), 1.0);
    assert!((feather(10.0, 20.0) - 0.5).abs() < 1e-6);
    assert!(feather(5.0, 20.0) < feather(10.0, 20.0));
    // Same fade from either side of a 100-wide photo.
    let at = |x: f32| feather(x.min(100.0 - x), 20.0);
    assert!((at(7.0) - at(93.0)).abs() < 1e-6);
}

#[test]
fn contain_shows_the_whole_picture_centred_and_never_enlarged() {
    let rect = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(300.0, 255.0));
    // Bigger than the pad: scaled down to fit, aspect kept, centred.
    let r = contain_rect(Vec2::new(600.0, 200.0), rect);
    assert!((r.width() - 300.0).abs() < 1e-3 && (r.width() / r.height() - 3.0).abs() < 1e-4);
    assert!(r.center().distance(rect.center()) < 1e-4);
    let r = contain_rect(Vec2::new(200.0, 600.0), rect);
    assert!((r.height() - 255.0).abs() < 1e-3 && (r.width() / r.height() - 1.0 / 3.0).abs() < 1e-4);
    // Smaller than the pad: native size, not enlarged.
    let r = contain_rect(Vec2::new(100.0, 80.0), rect);
    assert_eq!(r.size(), Vec2::new(100.0, 80.0) * PHOTO_MAX_SCALE);
    assert!(rect.contains_rect(r));
}

#[test]
fn the_pad_is_bigger_in_a_wide_panel_and_the_panel_grows_to_hold_it() {
    assert_eq!(pad_width(1500.0, false), PAD_MAX_W);
    assert!(pad_width(800.0, false) < PAD_MAX_W && pad_width(800.0, false) >= 220.0);
    let pad = pad_size(1500.0, 1000.0, false);
    assert_eq!(pad.x, PAD_MAX_W);
    assert!(panel_height(pad, false) > super::super::BODY_H + 100.0);
    assert!(panel_height(pad, false) > pad.y);
}

#[test]
fn the_knobs_focus_moves_come_first_in_their_normal_order() {
    let cur = vec![Value::F32(0.1), Value::F32(0.2), Value::F32(0.3), Value::F32(0.4), Value::F32(0.5)];
    let o = knob_order(5, &[3, 1], &[], &cur);
    assert_eq!(o.iter().map(|k| (k.index, k.moved)).collect::<Vec<_>>(), vec![(1, true), (3, true), (0, false), (2, false), (4, false)]);
    assert!(o.iter().all(|k| !k.changed), "no dots before the first gesture");
    // Knobs mode (no Focus indices): the normal order, everything counts as moved.
    let plain = knob_order(5, &[], &[], &cur);
    assert_eq!(plain.iter().map(|k| k.index).collect::<Vec<_>>(), vec![0, 1, 2, 3, 4]);
    assert!(plain.iter().all(|k| k.moved));
}

#[test]
fn a_knob_that_differs_from_before_the_first_gesture_is_marked() {
    let originals = vec![(1, Value::F32(0.2)), (3, Value::F32(0.4))];
    let cur = vec![Value::F32(0.1), Value::F32(0.9), Value::F32(0.3), Value::F32(0.4), Value::F32(0.5)];
    let o = knob_order(5, &[1, 3], &originals, &cur);
    let changed: Vec<usize> = o.iter().filter(|k| k.changed).map(|k| k.index).collect();
    assert_eq!(changed, vec![1], "knob 3 is back at its original, knob 0 was never captured");
    // After Revert the originals are gone: no dots.
    assert!(knob_order(5, &[1, 3], &[], &cur).iter().all(|k| !k.changed));
}

#[test]
fn the_saved_choice_beats_the_picture_variable_beats_the_default() {
    // (explicit, TONESTRAND_FOCUS, focus_default) -> Focus?
    assert!(!focus_choice(None, false, false), "Knobs by default");
    assert!(focus_choice(None, false, true), "the setting");
    assert!(focus_choice(None, true, false), "the picture variable");
    assert!(focus_choice(Some(true), false, false), "a saved Focus");
    assert!(!focus_choice(Some(false), true, true), "a saved Knobs beats both");
    assert!(focus_choice(Some(true), false, false));
}

#[test]
fn opening_focus_asks_for_nothing() {
    let inner = inner_rect(pad(), Look::new(false).inset);
    // No pointer, no button: no gesture, so nothing is written, sent or marked dirty.
    assert_eq!(decide(Input::default(), inner, Look::new(false).snap), None);
    // A drag, a click (snapping to a tone) and the buttons each ask for something.
    let p = pos_of(inner, 0.5, 0.5);
    assert!(matches!(decide(Input { dragging: Some(p), ..Default::default() }, inner, 22.0), Some(Gesture::Move(..))));
    let near_corner = pos_of(inner, 1.0, 1.0) + Vec2::new(-4.0, 4.0);
    assert_eq!(decide(Input { clicked: Some(near_corner), ..Default::default() }, inner, 22.0), Some(Gesture::Jump(1.0, 1.0)));
    assert_eq!(decide(Input { centre: true, ..Default::default() }, inner, 22.0), Some(Gesture::Jump(0.0, 0.0)));
    assert_eq!(decide(Input { revert: true, ..Default::default() }, inner, 22.0), Some(Gesture::Revert));
    assert_eq!(decide(Input { undo: true, ..Default::default() }, inner, 22.0), Some(Gesture::Undo));
    assert_eq!(decide(Input { drag_stopped: true, ..Default::default() }, inner, 22.0), Some(Gesture::Release));
}

#[test]
fn the_puck_state_follows_the_rule() {
    let near = Located { x: 0.2, y: -0.4, error: GHOST_MAX_ERROR / 2.0 };
    let far = Located { x: -0.1, y: 0.6, error: GHOST_MAX_ERROR * 5.0 };
    // A gesture's own values: solid, wherever the fit says.
    assert_eq!(shown(true, Some((0.5, 0.5)), Some(far)), Shown::Solid(0.5, 0.5));
    // Not from a gesture: a ghost when it fits, none (set by hand) when it does not.
    assert_eq!(shown(false, Some((0.5, 0.5)), Some(near)), Shown::Ghost(0.2, -0.4));
    assert_eq!(shown(false, None, Some(far)), Shown::Hand(-0.1, 0.6));
    assert_eq!(shown(false, None, None), Shown::Nothing);
}

fn step(before: f32, after: f32) -> Step {
    Step { before: vec![(0, Value::F32(before))], after: vec![(0, Value::F32(after))] }
}

#[test]
fn undo_and_redo_walk_the_steps_and_a_new_gesture_drops_the_redo() {
    let mut h = History::default();
    assert!(h.undo().is_none() && h.redo().is_none());
    assert!(h.push(step(0.1, 0.5)));
    assert!(h.push(step(0.5, 0.9)));
    assert!(!h.push(step(0.9, 0.9)), "a gesture that changed nothing is not a step");
    assert_eq!(h.undo(), Some(vec![(0, Value::F32(0.5))]));
    assert_eq!(h.undo(), Some(vec![(0, Value::F32(0.1))]));
    assert!(h.undo().is_none());
    assert_eq!(h.redo(), Some(vec![(0, Value::F32(0.5))]));
    // A new gesture starts a new line: nothing to redo.
    assert!(h.push(step(0.5, 0.7)));
    assert!(h.redo().is_none());
    assert_eq!(h.undo(), Some(vec![(0, Value::F32(0.5))]));
}

#[test]
fn revert_is_a_step_that_can_be_undone() {
    let mut h = History::default();
    h.push(step(0.1, 0.8)); // a gesture
    h.push(step(0.8, 0.1)); // Revert: back to the originals
    assert_eq!(h.undo(), Some(vec![(0, Value::F32(0.8))]), "undoing Revert brings the gesture back");
    assert_eq!(h.redo(), Some(vec![(0, Value::F32(0.1))]));
}

#[test]
fn touch_makes_everything_bigger() {
    let (d, t) = (Look::new(false), Look::new(true));
    assert_eq!((d.snap, d.puck, d.inset, d.fade, d.button_h), (22.0, 11.0, 34.0, 40.0, 26.0));
    assert_eq!((t.snap, t.puck, t.inset, t.fade, t.button_h, t.text), (32.0, 14.0, 40.0, 48.0, 36.0, 14.0));
    assert!(t.halo >= 26.0 && t.halo > t.puck * 1.5);
    assert!(t.below() > d.below());
    // Width: min(640, 55%), at least 260 on touch; the desktop is as before.
    assert_eq!(pad_width(1080.0, true), 1080.0 * 0.55);
    assert_eq!(pad_width(2000.0, true), 640.0);
    assert_eq!(pad_width(400.0, true), 260.0);
    assert_eq!(pad_width(1080.0, false), 324.0);
}

#[test]
fn on_touch_the_pad_height_is_capped_to_the_window() {
    // 1280x800 tablet: the pad would be 0.85 x 518 = 440 tall, the window leaves less.
    let tall = pad_size(1080.0, 800.0, true);
    assert!(tall.y < tall.x * PAD_ASPECT);
    assert!(panel_height(tall, true) + CHROME_H <= 800.0 + 1.0);
    // A huge window: no cap. A tiny one: never under 200.
    assert_eq!(pad_size(1080.0, 3000.0, true).y, (1080.0f32 * 0.55 * PAD_ASPECT).round());
    assert_eq!(pad_size(1080.0, 300.0, true).y, 200.0);
    // The desktop pad is never capped.
    assert_eq!(pad_size(1500.0, 300.0, false).y, (340.0f32 * PAD_ASPECT).round());
}

#[test]
fn nearest_tone_names_the_corner() {
    assert_eq!(nearest_tone(0.0, 0.0), RegionKey::Origin);
    assert_eq!(nearest_tone(-0.9, 0.9), RegionKey::TopLeft);
    assert_eq!(nearest_tone(0.9, -0.9), RegionKey::BottomRight);
}

#[test]
fn values_keep_the_stored_type() {
    assert_eq!(to_value(&Value::Bool(false), FocusValue::Bool(true)), Value::Bool(true));
    assert_eq!(to_value(&Value::Bool(true), FocusValue::Float(0.0)), Value::Bool(false));
    assert_eq!(to_value(&Value::int(3), FocusValue::Int(7)), Value::int(7));
    assert_eq!(to_value(&Value::int(3), FocusValue::Float(4.6)), Value::int(5));
    assert_eq!(to_value(&Value::F32(0.1), FocusValue::Float(0.5)), Value::F32(0.5));
    assert_eq!(to_value(&Value::F32(0.1), FocusValue::Bool(true)), Value::F32(1.0));
    assert_eq!(to_value(&Value::F64(0.1), FocusValue::Float(0.3)), Value::F64(0.3), "a float keeps its width");
    assert_eq!(to_value(&Value::F64(0.1), FocusValue::Bool(true)), Value::F64(1.0));
}

#[test]
fn two_documents_never_share_a_pads_memory() {
    let slot = SlotView {
        global: 0,
        path: 0,
        position: 2,
        kind: crate::devpreset::Kind::Block,
        model: None,
        paired: None,
        enabled: Some(true),
        values: Vec::new(),
    };
    assert_ne!(pad_id(1, &slot, "HD2_AmpX", 0), pad_id(2, &slot, "HD2_AmpX", 0));
    assert_eq!(pad_id(1, &slot, "HD2_AmpX", 0), pad_id(1, &slot, "HD2_AmpX", 0));
    assert_ne!(pad_id(1, &slot, "HD2_AmpX", 0), pad_id(1, &slot, "HD2_AmpX", 1), "a snapshot has its own");
    assert_ne!(hlx_pad_id(1, "Tone", "dsp0", "block0", "HD2_AmpX", 0), hlx_pad_id(2, "Tone", "dsp0", "block0", "HD2_AmpX", 0));
    assert_eq!(hlx_pad_id(5, "Tone", "dsp0", "block0", "HD2_AmpX", 0), hlx_pad_id(5, "Tone", "dsp0", "block0", "HD2_AmpX", 0));
}

#[test]
fn flush_is_paced_and_always_at_the_end() {
    assert!(should_flush(None, 1.0, false));
    assert!(!should_flush(Some(1.0), 1.02, false));
    assert!(should_flush(Some(1.0), 1.06, false));
    assert!(should_flush(Some(1.0), 1.001, true));
}

#[test]
fn a_tiny_change_is_not_sent_but_the_end_of_a_gesture_always_sends() {
    let sent = Value::F32(0.5);
    assert!(worth_sending(None, &Value::F32(0.5), 1.0, false), "never sent: send");
    assert!(!worth_sending(Some(&sent), &Value::F32(0.5004), 1.0, false), "0.04% of the range");
    assert!(worth_sending(Some(&sent), &Value::F32(0.502), 1.0, false), "0.2% of the range");
    assert!(!worth_sending(Some(&sent), &Value::F32(0.5004), 1.0, false));
    assert!(worth_sending(Some(&sent), &Value::F32(0.5004), 1.0, true), "the end always sends");
    // The range scales the limit: 0.05 of a 0-100 range is small, of a 0-1 range it is big.
    assert!(!worth_sending(Some(&Value::F32(50.0)), &Value::F32(50.05), 100.0, false));
    assert!(worth_sending(Some(&Value::F32(0.5)), &Value::F32(0.55), 1.0, false));
    // A switch is sent when it changes, and not when it is the same.
    assert!(worth_sending(Some(&Value::Bool(false)), &Value::Bool(true), 1.0, false));
    assert!(!worth_sending(Some(&Value::Bool(true)), &Value::Bool(true), 1.0, false));
}

#[test]
fn take_flush_keeps_switches_until_the_end() {
    let mut pending: BTreeMap<usize, Value> = [(1, Value::F32(0.2)), (4, Value::Bool(true)), (7, Value::F32(0.9))].into();
    let first = take_flush(&mut pending, |i| i == 4, false);
    assert_eq!(first.iter().map(|x| x.0).collect::<Vec<_>>(), vec![1, 7]);
    assert_eq!(pending.len(), 1);
    let last = take_flush(&mut pending, |i| i == 4, true);
    assert_eq!(last, vec![(4, Value::Bool(true))]);
    assert!(pending.is_empty());
}
