//! Tests of `on_event`. The `App` is `App::bare` with default settings: nothing is read from disk, nothing is
//! started, and settings saving is off. Only events that touch no file and open no dialog are sent (so never a
//! `Document` with `Purpose::SaveToFile`).

use super::link::{reconnect_delay, RECONNECT_TRIES};
use super::*;
use crate::msgpack::{Value, AUTO};

const STOMP: i64 = 2162694;

fn app() -> App {
    let (tx, rx) = channel();
    let library = std::env::temp_dir().join("tonestrand-events-tests-never-created");
    App::bare(Settings::default(), egui::Context::default(), tx, rx, library)
}

fn target() -> Target {
    Target::Box { host: "box.invalid".into(), token: "test".into(), label: "Test box".into() }
}

fn array(items: Vec<Value>) -> Value {
    Value::Array(items, AUTO)
}

/// A block that is on, with two knobs and one knob on its paired cab.
fn block() -> Value {
    let knobs = |v: Vec<f32>| Value::map(vec![(4, array(v.into_iter().map(Value::F32).collect()))]);
    let body = Value::map(vec![(10, Value::Bool(true)), (11, knobs(vec![0.5, 0.25])), (12, knobs(vec![0.1]))]);
    Value::map(vec![(19, Value::int(6)), (20, body)])
}

/// A made-up pedal document: two paths of two blocks, 120 BPM, and two snapshots of which the second has the first
/// block off.
fn blob() -> Vec<u8> {
    let path = || Value::map(vec![(22, array(vec![block(), block()]))]);
    let snapshot = |name: &str, first_on: bool| {
        let entry = |on: bool| array(vec![Value::int(0), Value::Bool(on)]);
        Value::map(vec![(3, array(vec![entry(first_on), entry(true)])), (4, Value::str(name)), (5, Value::F32(120.0))])
    };
    let tone = Value::map(vec![
        (0, path()),
        (1, path()),
        (5, Value::map(vec![(16, Value::F32(120.0))])),
        (10, Value::map(vec![(6, Value::int(0)), (10, array(vec![snapshot("One", true), snapshot("Two", false)]))])),
    ]);
    let mut out = Value::str("l6-helix\0").encode();
    out.extend(Value::Bin(Vec::new(), 0xc4).encode());
    out.extend(tone.encode());
    out
}

fn doc(title: &str, origin: Origin) -> Doc {
    let preset = DevicePreset::parse(&blob()).expect("the made-up document");
    Doc {
        id: next_doc_id(),
        title: title.into(),
        name: "Name".into(),
        path: None,
        kind: DocKind::Device { preset, origin },
        dirty: false,
        selected: None,
        example: false,
        undo: Vec::new(),
        redo: Vec::new(),
        last_edit: None,
        snap: None,
    }
}

fn live() -> Origin {
    Origin::Live { setlist: 0, index: 0 }
}

fn preset(app: &App, i: usize) -> &DevicePreset {
    match &app.docs[i].kind {
        DocKind::Device { preset, .. } => preset,
        _ => panic!("not a pedal document"),
    }
}

fn knob(app: &App, tab: usize, slot: usize, index: usize) -> f64 {
    preset(app, tab).slot_at(slot).unwrap().values[index].as_f64().unwrap()
}

fn enabled(app: &App, tab: usize, slot: usize) -> bool {
    preset(app, tab).slot_at(slot).unwrap().enabled.unwrap()
}

/// The loaded preset (setlist 0, slot 0), called `name`, as the pedal thread sends it.
fn send_live(app: &mut App, name: &str, purpose: Purpose) {
    app.on_event(Event::Current(0, 0, name.into()));
    app.on_event(Event::Document { setlist: 0, index: 0, live: true, purpose, blob: Some(blob()) });
}

fn titles(app: &App) -> Vec<&str> {
    app.docs.iter().map(|d| d.title.as_str()).collect()
}

fn last_log(app: &App) -> &str {
    &app.log.back().expect("something was logged").1
}

#[test]
fn a_first_connection_that_fails_is_not_tried_again() {
    let mut app = app();
    app.link = Some(Link::for_tests().0);
    app.connecting = true;
    app.busy = Some("Connecting...".into());
    app.on_event(Event::Failed("no answer".into()));
    assert!(app.link.is_none() && !app.connecting && app.busy.is_none() && app.reconnect.is_none());
    assert_eq!(app.last_error.as_deref(), Some("no answer"));
    assert_eq!(last_log(&app), "Could not connect: no answer");
    assert_eq!(app.errors_unseen, 1);

    // A reconnect that was waiting, with no try under way, is dropped too.
    app.reconnect = Some(Reconnect::new(target()));
    app.on_event(Event::Failed("no answer".into()));
    assert!(app.reconnect.is_none());
}

#[test]
fn failed_reconnects_are_counted_and_given_up() {
    let mut app = app();
    app.reconnect = Some(Reconnect::new(target()));
    for tries in 1..RECONNECT_TRIES {
        app.reconnect.as_mut().unwrap().trying = true;
        let before = Instant::now();
        app.on_event(Event::Failed("gone".into()));
        let r = app.reconnect.as_ref().expect("still trying");
        assert_eq!((r.tries, r.trying), (tries, false));
        assert!(r.next >= before + reconnect_delay(tries) && r.next <= Instant::now() + reconnect_delay(tries));
        assert!(last_log(&app).contains(&format!("try {} of {RECONNECT_TRIES}", tries + 1)));
        assert_eq!(app.errors_unseen, 0, "a try that will be repeated is not a problem yet");
    }
    app.reconnect.as_mut().unwrap().trying = true;
    app.on_event(Event::Failed("gone".into()));
    assert!(app.reconnect.is_none());
    assert!(last_log(&app).contains("Gave up"));
    assert_eq!(app.errors_unseen, 1);
}

#[test]
fn connecting_clears_the_retry_and_goes_to_the_editor() {
    let mut app = app();
    app.reconnect = Some(Reconnect::new(target()));
    app.last_error = Some("old".into());
    app.connecting = true;
    app.busy = Some("Connecting...".into());
    app.view = View::Settings;
    // The same unit as the one in use, so the global unit is not changed.
    app.on_event(Event::Connected("HX Stomp (USB)".into()));
    assert_eq!(app.connected.as_deref(), Some("HX Stomp (USB)"));
    assert!(app.reconnect.is_none() && app.last_error.is_none() && !app.connecting && app.busy.is_none());
    assert!(app.view == View::Editor);
    assert!(app.settings.hide_getting_started);
    assert_eq!(app.settings.units_seen, vec![STOMP]);
    assert_eq!(app.unit_notice, Some(STOMP));

    // A unit seen before shows no notice again.
    app.unit_notice = None;
    app.on_event(Event::Connected("HX Stomp (USB)".into()));
    assert_eq!(app.unit_notice, None);
    assert_eq!(app.settings.units_seen, vec![STOMP]);
}

#[test]
fn disconnecting_clears_what_belonged_to_the_pedal() {
    let mut app = app();
    app.link = Some(Link::for_tests().0);
    app.connected = Some("HX Stomp".into());
    app.busy = Some("Reading".into());
    app.presets = vec!["A".into()];
    app.setlists = vec!["S".into()];
    app.irs = Some(vec![(0, "ir".into())]);
    app.ir_sel.insert(0);
    app.ir_kinds.insert((0, "ir".into()), false);
    app.current = Some((0, 0, "A".into()));
    app.chosen = Some(0);
    app.confirm = Some(("Sure?".into(), Cmd::Disconnect));
    app.picker = Some(Default::default());
    app.slot_drop = Some((0, 1));
    app.ir_rename = Some((0, "ir".into()));
    app.ir_plan = Some(IrPlan { rows: Vec::new(), problems: Vec::new(), firmware_ok: false });
    app.rename = Some((0, 0, "A".into()));
    app.tests.running = true;
    app.refresh.sent(Instant::now());
    app.refresh.sent(Instant::now());
    app.docs = vec![doc("Live · 01A A", live()), doc("01B B", Origin::Slot { setlist: 0, index: 1 })];

    app.on_event(Event::Disconnected("Unplugged".into()));

    assert!(app.link.is_none() && app.connected.is_none() && app.busy.is_none());
    assert!(app.presets.is_empty() && app.setlists.is_empty() && app.irs.is_none());
    assert!(app.ir_sel.is_empty() && app.ir_kinds.is_empty() && app.current.is_none() && app.chosen.is_none());
    assert!(app.confirm.is_none() && app.picker.is_none() && app.slot_drop.is_none());
    assert!(app.ir_rename.is_none() && app.ir_plan.is_none() && !app.tests.running);
    assert!(app.refresh.arrived(Instant::now()), "no copy is waited for any more");
    // As it is today: the "Rename preset" question is not cleared. Change this line if that is fixed.
    assert!(app.rename.is_none());
    // The live tab is an offline copy now; a slot tab is as it was.
    assert_eq!(titles(&app), ["Live · 01A A (offline)", "01B B"]);
    assert!(matches!(app.docs[0].kind, DocKind::Device { origin: Origin::File, .. }));
    assert!(matches!(app.docs[1].kind, DocKind::Device { origin: Origin::Slot { .. }, .. }));
    assert_eq!(last_log(&app), "Unplugged");
    assert!(app.reconnect.is_none(), "nothing was connected to, so there is nothing to try again");
}

#[test]
fn a_dropped_link_is_tried_again_unless_the_person_or_the_setting_says_no() {
    let drop_with = |auto: bool, asked: bool| {
        let mut app = app();
        app.last_target = Some(target());
        app.settings.auto_reconnect = auto;
        app.user_disconnected = asked;
        app.on_event(Event::Disconnected("gone".into()));
        app
    };
    let app = drop_with(true, false);
    let r = app.reconnect.as_ref().expect("a reconnect");
    assert_eq!((r.tries, r.trying), (0, false));
    assert_eq!(last_log(&app), "It will try to connect again");
    assert!(drop_with(false, false).reconnect.is_none());
    assert!(drop_with(true, true).reconnect.is_none());
}

#[test]
fn an_older_copy_after_several_edits_is_ignored() {
    let mut app = app();
    app.refresh.sent(Instant::now());
    app.refresh.sent(Instant::now());
    app.busy = Some("Writing".into());
    send_live(&mut app, "Tone", Purpose::Edit);
    assert!(app.docs.is_empty(), "the copy from before the newest edit is not shown");
    assert!(app.busy.is_some(), "and nothing else happens");
    send_live(&mut app, "Tone", Purpose::Edit);
    assert_eq!(titles(&app), ["Live · 01A Tone"]);
    assert!(app.busy.is_none());

    // An edit that failed brings no copy: it is not waited for.
    app.refresh.sent(Instant::now());
    app.refresh.sent(Instant::now());
    app.on_event(Event::EditFailed);
    send_live(&mut app, "Newer", Purpose::Edit);
    assert_eq!(titles(&app), ["Live · 01A Newer"]);
}

#[test]
fn a_failed_save_on_the_pedal_marks_the_live_tab_as_changed_again() {
    let mut app = app();
    let (link, _rx) = Link::for_tests();
    app.link = Some(link);
    send_live(&mut app, "Tone", Purpose::Edit);
    let live = app.docs.iter().position(|d| d.is_live()).unwrap();
    app.docs[live].dirty = false;
    app.on_event(Event::SaveFailed);
    assert!(app.docs[live].dirty);
}

#[test]
fn loading_a_preset_by_hand_brings_the_live_tab_to_the_front() {
    let mut app = app();
    let (link, _rx) = Link::for_tests();
    app.link = Some(link);
    app.docs = vec![doc("Other", Origin::File), doc("Live · 01B Old", Origin::Live { setlist: 0, index: 1 })];
    app.active = 0;
    app.view = View::Library;

    app.send(Cmd::Select(0, 0));
    // A late copy of the preset that was loaded before does not count as the answer.
    app.view = View::Editor;
    app.on_event(Event::Document { setlist: 0, index: 1, live: true, purpose: Purpose::Follow, blob: Some(blob()) });
    assert_eq!(app.active, 0);

    send_live(&mut app, "Tone", Purpose::Edit);
    assert_eq!(app.active, 1);

    // Once only: later refreshes leave the person where they are.
    app.active = 0;
    send_live(&mut app, "Tone", Purpose::Follow);
    assert_eq!(app.active, 0);
}

#[test]
fn loading_by_hand_brings_back_a_closed_live_tab() {
    let mut app = app();
    let (link, _rx) = Link::for_tests();
    app.link = Some(link);
    app.live_focused = true;
    app.docs = vec![doc("Other", Origin::File)];
    app.docs[0].dirty = true;
    app.view = View::Settings;

    app.send(Cmd::Select(0, 0));
    send_live(&mut app, "Tone", Purpose::Edit);
    assert_eq!((app.docs.len(), app.active), (2, 1));
    assert!(app.view == View::Editor);
}

#[test]
fn a_load_that_failed_does_not_move_the_person_later() {
    let mut app = app();
    let (link, _rx) = Link::for_tests();
    app.link = Some(link);
    app.docs = vec![doc("Other", Origin::File), doc("Live · 01A Tone", live())];
    app.active = 0;

    app.send(Cmd::Select(0, 0));
    app.on_event(Event::Error("the pedal did not finish switching".into()));
    send_live(&mut app, "Tone", Purpose::Follow);
    assert_eq!(app.active, 0);
}

#[test]
fn the_first_live_copy_opens_a_tab_and_takes_the_focus_once() {
    let mut app = app();
    app.docs = vec![doc("Other", Origin::File)];
    send_live(&mut app, "Tone", Purpose::Edit);
    assert_eq!(titles(&app), ["Other", "Live · 01A Tone"]);
    assert_eq!(app.active, 1);
    assert!(app.live_focused);

    // Closed by the person and brought back by the pedal: it does not take the focus again.
    app.close_tab(1);
    send_live(&mut app, "Tone", Purpose::Edit);
    assert_eq!(app.docs.len(), 2);
    assert_eq!(app.active, 0);
}

#[test]
fn the_first_live_copy_does_not_pull_the_person_off_unsaved_changes() {
    let mut app = app();
    app.docs = vec![doc("Other", Origin::File)];
    app.docs[0].dirty = true;
    send_live(&mut app, "Tone", Purpose::Edit);
    assert_eq!(app.docs.len(), 2);
    assert_eq!(app.active, 0);
}

#[test]
fn a_new_live_copy_replaces_the_live_tab_and_keeps_the_focus() {
    let mut app = app();
    app.docs = vec![doc("Other", Origin::File), doc("Live · 01A Tone", live())];
    app.docs[1].name = "Tone".into();
    app.docs[1].selected = Some(1);
    app.docs[1].dirty = true;
    if let DocKind::Device { preset, .. } = &mut app.docs[1].kind {
        preset.set_tempo(99.0);
    }
    let id = app.docs[1].id;
    app.active = 0;

    send_live(&mut app, "Tone", Purpose::Edit);
    assert_eq!(app.docs.len(), 2);
    assert_eq!(
        (app.docs[1].id, app.docs[1].dirty, app.docs[1].selected),
        (id, true, Some(1)),
        "the copy is the pedal's, but the edit is still unsaved"
    );
    assert_eq!(
        preset(&app, 1).tempo(),
        Some(99.0),
        "the copy is the pedal's, but the tempo the unit reported stays (the copy holds the saved one)"
    );
    assert_eq!(app.active, 0, "the person stays on the other tab");

    // Another preset on the pedal: the same tab, nothing selected.
    app.active = 1;
    send_live(&mut app, "Next", Purpose::Edit);
    assert_eq!(titles(&app), ["Other", "Live · 01A Next"]);
    assert_eq!((app.docs[1].selected, app.active), (None, 1));

    // Away from the editor page, a refresh does move to the live tab.
    app.active = 0;
    app.view = View::Library;
    send_live(&mut app, "Next", Purpose::Edit);
    assert_eq!(app.active, 1);
    assert!(app.view == View::Library);
}

#[test]
fn a_new_live_tab_removes_clean_offline_copies_and_keeps_the_others() {
    let mut app = app();
    app.docs = vec![
        doc("Live · 01A Clean (offline)", Origin::File),
        doc("Live · 01B Changed (offline)", Origin::File),
        doc("Live · 01C Saved (offline)", Origin::File),
        doc("A file", Origin::File),
    ];
    app.docs[1].dirty = true;
    app.docs[2].path = Some(PathBuf::from("saved.hxpreset"));
    app.active = 3;
    send_live(&mut app, "Tone", Purpose::Edit);
    assert_eq!(titles(&app), ["Live · 01B Changed (offline)", "Live · 01C Saved (offline)", "A file", "Live · 01A Tone"]);
    assert_eq!(app.active, 3);
}

#[test]
fn a_slot_copy_never_replaces_a_tab_with_changes() {
    let mut app = app();
    app.presets = vec!["First".into(), "Second".into()];
    let slot = |app: &mut App| {
        app.on_event(Event::Document { setlist: 0, index: 1, live: false, purpose: Purpose::Edit, blob: Some(blob()) });
    };
    // A copy of a slot is not held back by edits of the loaded preset.
    app.refresh.sent(Instant::now());
    app.refresh.sent(Instant::now());
    slot(&mut app);
    assert_eq!(titles(&app), ["01B Second"]);
    let kind = app.docs[0].kind.clone();
    app.docs[0].undo.push(kind);
    slot(&mut app);
    assert_eq!(app.docs.len(), 1, "a clean tab is read again in place");
    assert!(app.docs[0].undo.is_empty());
    app.docs[0].dirty = true;
    slot(&mut app);
    assert_eq!(titles(&app), ["01B Second", "01B Second"]);
    assert!(app.docs[0].dirty);
    assert_eq!(app.active, 1);
}

#[test]
fn an_empty_or_unreadable_document_opens_nothing() {
    let mut app = app();
    app.on_event(Event::Document { setlist: 0, index: 1, live: false, purpose: Purpose::Edit, blob: None });
    assert_eq!(last_log(&app), "01B is empty");
    app.on_event(Event::Document { setlist: 0, index: 1, live: false, purpose: Purpose::Edit, blob: Some(vec![0xc0]) });
    assert!(app.docs.is_empty());
    assert_eq!(app.errors_unseen, 1);
}

/// A slot tab in front of the live one, so that a handler that took "any pedal document" would be caught.
fn with_live_tab() -> App {
    let mut app = app();
    app.docs = vec![doc("Slot", Origin::Slot { setlist: 0, index: 1 }), doc("Live", live())];
    app
}

#[test]
fn a_block_picked_on_the_pedal_is_selected_in_the_live_tab() {
    let mut app = with_live_tab();
    // Wire block 21 is path 1, position 1: the fourth slot of the document.
    app.on_event(Event::BlockSelected(21));
    assert_eq!((app.docs[0].selected, app.docs[1].selected), (None, Some(3)));
    app.on_event(Event::BlockSelected(7));
    assert_eq!(app.docs[1].selected, Some(3), "an unknown block changes nothing");
}

#[test]
fn knobs_and_switches_on_the_pedal_change_the_live_tab_only() {
    let mut app = with_live_tab();
    app.on_event(Event::ParamChanged(21, 0, 1, Value::F32(0.75)));
    assert_eq!(knob(&app, 1, 3, 1), 0.75);
    assert_eq!(knob(&app, 0, 3, 1), 0.25);
    app.on_event(Event::ParamChanged(1, 1, 0, Value::F32(0.5)));
    assert_eq!(preset(&app, 1).paired_values(0, 1)[0].as_f64(), Some(0.5));
    assert_eq!(knob(&app, 1, 1, 0), 0.5, "the amp's own knob is as it was");
    app.on_event(Event::BlockEnabled(20, false));
    assert!(!enabled(&app, 1, 2) && enabled(&app, 0, 2));
    assert!(!app.docs[1].dirty && app.docs[1].undo.is_empty(), "not an edit");
}

#[test]
fn the_echo_of_a_knob_just_sent_is_skipped() {
    let mut app = with_live_tab();
    app.sent_knobs.sent(Instant::now(), 0, 0, 0, &Value::F32(0.9));
    app.on_event(Event::ParamChanged(0, 0, 0, Value::F32(0.9)));
    assert_eq!(knob(&app, 1, 0, 0), 0.5);
    app.on_event(Event::ParamChanged(0, 0, 0, Value::F32(0.8)));
    assert!((knob(&app, 1, 0, 0) - 0.8).abs() < 1e-6, "another value is the unit's own knob");
}

#[test]
fn snapshot_and_tempo_on_the_pedal_change_the_live_tab_only() {
    let mut app = with_live_tab();
    app.on_event(Event::SnapshotPicked(1));
    assert_eq!((preset(&app, 1).current_snapshot(), preset(&app, 0).current_snapshot()), (1, 0));
    assert!(!enabled(&app, 1, 0), "the snapshot's on/off is shown");
    app.on_event(Event::TempoChanged(140.0));
    assert_eq!((preset(&app, 1).tempo(), preset(&app, 0).tempo()), (Some(140.0), Some(120.0)));
}

#[test]
fn new_ir_slots_are_asked_about_and_gone_ones_forgotten() {
    let mut app = app();
    let (link, cmds) = Link::for_tests();
    app.link = Some(link);
    app.ir_kinds.insert((0, "Kept".into()), false);
    app.ir_kinds.insert((1, "Gone".into()), true);
    app.ir_sel.extend([0, 1]);
    app.on_event(Event::Irs(vec![(0, "Kept".into()), (2, "New".into())]));
    assert!(matches!(cmds.try_recv(), Ok(Cmd::IrKinds(u)) if u == [(2, "New".to_string())]));
    assert_eq!(app.ir_kinds.len(), 1);
    assert_eq!(app.ir_sel.iter().copied().collect::<Vec<_>>(), vec![0]);
    assert!(!app.link_dead);

    app.busy = Some("Looking".into());
    app.on_event(Event::IrKinds(vec![(2, "New".into(), true)]));
    assert_eq!(app.ir_kinds.get(&(2, "New".into())), Some(&true));
    assert!(app.busy.is_none());

    // A send that finds the pedal thread gone is noted for `poll`.
    drop(cmds);
    app.on_event(Event::Irs(vec![(3, "Another".into())]));
    assert!(app.link_dead);
}

#[test]
fn the_simple_events_set_what_they_say() {
    let mut app = app();
    app.on_event(Event::Busy("Reading".into()));
    assert_eq!(app.busy.as_deref(), Some("Reading"));
    app.on_event(Event::Done("Read".into()));
    assert!(app.busy.is_none() && last_log(&app) == "Read");
    app.on_event(Event::Busy("Writing".into()));
    app.on_event(Event::Error("No".into()));
    assert!(app.busy.is_none() && app.errors_unseen == 1);
    app.on_event(Event::Setlists(vec!["S".into()]));
    app.on_event(Event::Presets(1, vec!["P".into()]));
    assert_eq!((app.setlists.len(), app.setlist, app.presets.len()), (1, 1, 1));
    app.on_event(Event::Refused { code: -306, action: device::RefusedAction::Other });
    assert!(app.refusal.is_some());
    app.tests.running = true;
    app.on_event(Event::TestStep { name: "x".into(), ok: Some(true), detail: String::new() });
    app.on_event(Event::TestDone { failures: 2 });
    assert!(!app.tests.running && app.tests.done == Some(2) && app.tests.log.len() == 1);
}

#[test]
fn a_new_name_for_the_loaded_slot_renames_the_live_tab() {
    let mut app = app();
    send_live(&mut app, "Old", Purpose::Follow);
    app.on_event(Event::Renamed(0, 1, "Other".into()));
    assert_eq!(app.docs[0].name, "Old", "another slot's name does not rename this tab");
    app.on_event(Event::Renamed(0, 0, "New".into()));
    assert_eq!(app.docs[0].name, "New");
    assert!(app.docs[0].title.ends_with(" New") && !app.docs[0].dirty);
}

#[test]
fn the_product_id_is_remembered_for_the_connection_only() {
    let mut app = app();
    app.on_event(Event::ProductId(0x424a));
    assert_eq!(app.product_id, Some(0x424a));
    app.on_event(Event::Disconnected("gone".into()));
    assert!(app.product_id.is_none() && !app.ask_helix);
}

#[test]
fn a_preset_loaded_by_hand_with_its_table_out_of_order_says_so_once() {
    let bad = tonestrand_core::devpreset::DevicePreset::table_out_of_order_for_tests().encode_for_tests_as_is();
    let mut app = app();
    app.presets = vec!["First".into(), "Second".into()];
    app.show_loaded = Some((0, 1));
    app.on_event(Event::Document { setlist: 0, index: 1, live: true, purpose: Purpose::Follow, blob: Some(bad.clone()) });
    assert!(
        last_log(&app).contains("do not match the way the pedal reads them") && last_log(&app).contains("Repair table"),
        "{}",
        last_log(&app)
    );
    // Followed again (the pedal's own change, not asked for): nothing more is said.
    let before = app.log.len();
    app.on_event(Event::Document { setlist: 0, index: 1, live: true, purpose: Purpose::Follow, blob: Some(bad) });
    assert_eq!(app.log.len(), before);
}

// ---- asking before the loaded preset's unsaved changes are dropped (`unsaved.rs`) ----

fn live_app_with_edit() -> (App, std::sync::mpsc::Receiver<Cmd>) {
    let mut app = app();
    let (link, rx) = Link::for_tests();
    app.link = Some(link);
    send_live(&mut app, "Tone", Purpose::Edit);
    app.docs.iter_mut().for_each(|d| d.dirty = false);
    rx.try_iter().for_each(drop);
    (app, rx)
}

type MakeCmd = fn() -> Cmd;

fn replacing_commands() -> Vec<(&'static str, MakeCmd)> {
    vec![
        ("load (list, double-click, menu)", || Cmd::Select(0, 3)),
        ("write over the loaded slot", || Cmd::WriteSlot {
            setlist: 0,
            index: 0,
            name: "x".into(),
            doc: Vec::new(),
            backup: "backups".into(),
        }),
        ("clear the loaded slot", || Cmd::Clear { setlist: 0, index: 0, backup: "backups".into() }),
        ("move onto the loaded slot", || Cmd::SlotOp {
            setlist: 0,
            from: 5,
            to: 0,
            op: crate::device::SlotOp::Move,
            backup: "backups".into(),
        }),
        ("move away from the loaded slot", || Cmd::SlotOp {
            setlist: 0,
            from: 0,
            to: 5,
            op: crate::device::SlotOp::Swap,
            backup: "backups".into(),
        }),
    ]
}

#[test]
fn every_way_of_replacing_the_loaded_preset_asks_when_it_has_unsaved_changes() {
    for (what, make) in replacing_commands() {
        let (mut app, rx) = live_app_with_edit();
        app.send_replacing(make());
        assert!(rx.try_recv().is_ok() && app.unsaved_ask.is_none(), "{what}: nothing unsaved goes straight through");
        app.docs.iter_mut().for_each(|d| d.dirty = true);
        app.send_replacing(make());
        assert!(app.unsaved_ask.is_some() && rx.try_recv().is_err(), "{what}: asked, nothing sent");
    }
}

#[test]
fn a_command_that_leaves_the_loaded_preset_alone_never_asks() {
    let (mut app, rx) = live_app_with_edit();
    app.docs.iter_mut().for_each(|d| d.dirty = true);
    let backup = std::path::PathBuf::from("backups");
    app.send_replacing(Cmd::WriteSlot { setlist: 0, index: 7, name: "x".into(), doc: Vec::new(), backup: backup.clone() });
    app.send_replacing(Cmd::SlotOp { setlist: 0, from: 5, to: 6, op: crate::device::SlotOp::Copy, backup });
    app.send_replacing(Cmd::Refresh);
    assert!(app.unsaved_ask.is_none());
    assert_eq!(rx.try_iter().count(), 3);
}

#[test]
fn the_answer_saves_first_goes_on_or_cancels() {
    // Save it first: the normal save (with its backup) goes before the load, and nothing is left marked.
    let (mut app, rx) = live_app_with_edit();
    app.docs.iter_mut().for_each(|d| d.dirty = true);
    app.send_replacing(Cmd::Select(0, 3));
    app.unsaved_decide(Some(true));
    assert!(matches!(rx.try_recv().unwrap(), Cmd::SaveCurrent { setlist: 0, index: 0, .. }));
    assert!(matches!(rx.try_recv().unwrap(), Cmd::Select(0, 3)));
    assert!(app.unsaved_ask.is_none() && !app.docs[0].dirty);
    // Go on without saving: only the load goes.
    app.docs.iter_mut().for_each(|d| d.dirty = true);
    app.send_replacing(Cmd::Select(0, 4));
    app.unsaved_decide(Some(false));
    assert!(matches!(rx.try_recv().unwrap(), Cmd::Select(0, 4)));
    assert!(rx.try_recv().is_err());
    // Cancel: nothing goes, the changes stay marked.
    app.docs.iter_mut().for_each(|d| d.dirty = true);
    app.send_replacing(Cmd::Select(0, 5));
    app.unsaved_decide(None);
    assert!(rx.try_recv().is_err() && app.docs[0].dirty && app.unsaved_ask.is_none());
}

#[test]
fn no_question_when_the_option_is_off_nothing_is_unsaved_or_no_pedal_is_connected() {
    let (mut app, rx) = live_app_with_edit();
    app.docs.iter_mut().for_each(|d| d.dirty = true);
    app.settings.confirm_unsaved_switch = false;
    app.send_replacing(Cmd::Select(0, 3));
    assert!(app.unsaved_ask.is_none() && matches!(rx.try_recv().unwrap(), Cmd::Select(0, 3)));
    app.settings.confirm_unsaved_switch = true;
    app.docs.iter_mut().for_each(|d| d.dirty = false);
    app.send_replacing(Cmd::Select(0, 3));
    assert!(app.unsaved_ask.is_none() && rx.try_recv().is_ok());
    // A tab that is not the pedal's loaded preset does not count.
    app.docs.push(doc("Other", Origin::File));
    app.docs.last_mut().unwrap().dirty = true;
    app.send_replacing(Cmd::Select(0, 3));
    assert!(app.unsaved_ask.is_none() && rx.try_recv().is_ok());
    // Disconnected: the live tab is an offline copy and the pedal is gone, nothing to ask.
    app.docs[0].dirty = true;
    app.on_event(Event::Disconnected("unplugged".into()));
    app.link = None;
    app.send_replacing(Cmd::Select(0, 3));
    assert!(app.unsaved_ask.is_none());
}

#[test]
fn a_reload_the_person_already_confirmed_is_not_asked_again_and_the_mark_survives_structural_edits() {
    let (mut app, rx) = live_app_with_edit();
    app.docs.iter_mut().for_each(|d| d.dirty = true);
    app.send_confirmed(Cmd::Select(0, 0));
    assert!(app.unsaved_ask.is_none() && matches!(rx.try_recv().unwrap(), Cmd::Select(0, 0)));
    // The copy the pedal sends back after an add, move or replace keeps the mark; a reload by hand clears it.
    app.show_loaded = None;
    send_live(&mut app, "Tone", Purpose::Edit);
    assert!(app.docs[0].dirty);
    app.show_loaded = Some((0, 0));
    app.on_event(Event::Document { setlist: 0, index: 0, live: true, purpose: Purpose::Edit, blob: Some(blob()) });
    assert!(!app.docs[0].dirty);
}

/// Whatever editor sends it, an edit of the loaded preset marks the live tab as unsaved (the real pedal never marked a block
/// added, moved, replaced or removed in the window, because only knob edits set the mark themselves).
#[test]
fn every_edit_of_the_loaded_preset_marks_it_unsaved_and_a_snapshot_switch_does_not() {
    let edits: Vec<(&str, MakeCmd)> = vec![
        ("add a block", || Cmd::AddBlock { block: 3, body: Value::map(vec![]) }),
        ("replace a block", || Cmd::ReplaceBlock { block: 3, slot: Value::map(vec![]) }),
        ("remove a block", || Cmd::ClearBlock { block: 3 }),
        ("change a block's model", || Cmd::SetModel { block: 3, model: 1, paired: None }),
        ("move a block", || Cmd::MoveBlock { from: 3, to: 4 }),
        ("move the split", || Cmd::MoveSplit { block: 3 }),
        ("move the join", || Cmd::MoveJoin { block: 3 }),
        ("change a path's route", || Cmd::SetRoute { block: 3, input: true, value: 1 }),
        ("switch a block on or off", || Cmd::SetEnabled { block: 3, enabled: false }),
    ];
    for (what, make) in edits {
        let (mut app, _rx) = live_app_with_edit();
        app.send(make());
        assert!(app.docs[0].dirty, "{what}: marked unsaved");
        // The pedal's copy of the edited preset comes back: still unsaved.
        app.on_event(Event::Document { setlist: 0, index: 0, live: true, purpose: Purpose::Edit, blob: Some(blob()) });
        assert!(app.docs[0].dirty, "{what}: still unsaved after the read-back");
        // So loading another preset asks.
        app.send_replacing(Cmd::Select(0, 3));
        assert!(app.unsaved_ask.is_some(), "{what}: loading another preset asks");
    }
    let (mut app, _rx) = live_app_with_edit();
    app.send(Cmd::Snapshot(1));
    assert!(!app.docs[0].dirty, "switching snapshot is not an edit");
    app.link = None;
    app.send(Cmd::ClearBlock { block: 3 });
    assert!(!app.docs[0].dirty, "nothing was sent without a pedal");
}

/// The real sequence after a block is added, moved, replaced or removed in the window (seen on a pedal): the edit is sent, the
/// pedal's copy comes back, and a few seconds later the pedal's own "chain changed" message makes the pedal thread read the
/// loaded preset again, which reaches the window as one more copy. That copy must not clear the unsaved mark (it is the same
/// preset with the edit still in it); a preset reloaded on the pedal itself (a `Follow` copy) still does.
#[test]
fn the_pedals_reread_after_a_structural_edit_keeps_the_unsaved_mark() {
    let (mut app, _rx) = live_app_with_edit();
    app.send(Cmd::ClearBlock { block: 3 });
    assert!(app.docs[0].dirty);
    app.on_event(Event::Document { setlist: 0, index: 0, live: true, purpose: Purpose::Edit, blob: Some(blob()) });
    assert!(app.docs[0].dirty, "after the copy the edit brings back");
    app.on_event(Event::Document { setlist: 0, index: 0, live: true, purpose: Purpose::Reread, blob: Some(blob()) });
    assert!(app.docs[0].dirty, "after the pedal's re-read of the chain");
    app.send_replacing(Cmd::Select(0, 3));
    assert!(app.unsaved_ask.is_some(), "so loading another preset asks");
    // The loaded preset picked again on the pedal drops its edits there: the tab follows, clean.
    app.unsaved_ask = None;
    app.on_event(Event::Document { setlist: 0, index: 0, live: true, purpose: Purpose::Follow, blob: Some(blob()) });
    assert!(!app.docs[0].dirty);
    // A re-read when nothing was edited marks nothing.
    app.on_event(Event::Document { setlist: 0, index: 0, live: true, purpose: Purpose::Reread, blob: Some(blob()) });
    assert!(!app.docs[0].dirty);
}

#[test]
fn a_pairing_that_runs_out_of_time_says_so_in_the_boxes_own_details() {
    let mut app = app();
    let (tx, rx) = channel();
    app.pairing = Some(Pairing { host: "10.0.0.5".into(), key: "k".into(), rx, started: Instant::now() });
    tx.send(Err("the button on the box was not pressed in time".to_string())).unwrap();
    app.poll(&egui::Context::default());
    assert!(app.pairing.is_none());
    let (host, level, text) = app.pair_note.clone().expect("the result is kept for the box's details");
    assert_eq!(host, "10.0.0.5");
    assert!(level == LogLevel::Bad && text.contains("not pressed in time"), "{text}");
}
