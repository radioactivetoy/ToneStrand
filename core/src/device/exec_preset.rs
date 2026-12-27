use std::path::PathBuf;

use super::*;
use crate::session::{Session, PRESET_NAME_MAX};

/// Commands on whole presets: reading, writing, moving and naming slots (and the self-test, which writes a slot).
pub(super) fn preset_ops(s: &mut Session, send: &dyn Fn(Event), last: &mut Loaded, cmd: Cmd) -> Result<(), String> {
    match cmd {
        Cmd::Refresh => {
            refresh(s, send)?;
        }
        Cmd::Presets(sl) => {
            let p = s.presets(sl).map_err(|e| e.to_string())?;
            send(Event::Presets(sl, p));
        }
        Cmd::Select(sl, idx) => {
            send(Event::Busy("Loading preset...".into()));
            s.select_preset(sl, idx).map_err(|e| e.to_string())?;
            *last = read_loaded(s, send)?;
            send(Event::Done("Preset loaded".into()));
        }
        Cmd::FetchSlot { setlist: sl, index, purpose } => {
            send(Event::Busy("Reading preset from the pedal...".into()));
            let blob = s.fetch_slot(sl, index).map_err(|e| e.to_string())?;
            send(Event::Document { setlist: sl, index, live: false, purpose, blob });
            send(Event::Done("Preset read".into()));
        }
        Cmd::WriteSlot { setlist: sl, index, name, doc, backup } => write_slot(s, send, last, sl, index, name, doc, backup)?,
        Cmd::SlotOp { setlist: sl, from, to, op, backup } => {
            slot_op(s, send, sl, from, to, op, &backup)?;
            let p = s.presets(sl).map_err(|e| e.to_string())?;
            send(Event::Presets(sl, p));
        }
        Cmd::Rename { setlist: sl, index, name } => {
            s.rename_slot(sl, index, &name).map_err(|e| e.to_string())?;
            note_name(send, &name, PRESET_NAME_MAX);
            let p = s.presets(sl).map_err(|e| e.to_string())?;
            // The loaded preset has a new name too: say so, as the live tab is named after it.
            let loaded = *last == Loaded { setlist: sl.max(0), index };
            let stored = p.get(index.max(0) as usize).filter(|_| loaded).cloned();
            send(Event::Presets(sl, p));
            if let Some(n) = stored {
                send(Event::Renamed(sl, index, n));
            }
            send(Event::Done(format!("Renamed to \"{name}\"")));
        }
        Cmd::Clear { setlist: sl, index, backup } => {
            send(Event::Busy("Backing up the slot...".into()));
            if let Some(note) = backup_slot(s, &backup, sl, index)? {
                send(Event::Info(note));
            }
            s.clear_slot(sl, index).map_err(|e| e.to_string())?;
            let p = s.presets(sl).map_err(|e| e.to_string())?;
            send(Event::Presets(sl, p));
            send(Event::Done("Slot cleared".into()));
        }
        Cmd::SaveCurrent { setlist: sl, index, name, backup } => {
            send(Event::Busy("Backing up the slot...".into()));
            if let Some(note) = backup_slot(s, &backup, sl, index)? {
                send(Event::Info(note));
            }
            // The pedal stores its own copy of the loaded preset, whatever is in it: when the controller table is out of
            // order (a live unassign leaves a stray entry; a copy loaded from the pedal may have more), it is put in
            // order first, or the save would keep it that way.
            put_table_in_order_before_saving(s, send)?;
            // The pedal stores what it holds, not what the window shows. Say so when the loaded preset's knobs on snapshots
            // disagree with the snapshot it is on, read twice so that a snapshot still catching up is not mistaken.
            let held = |s: &mut Session| s.read_current().ok().and_then(|b| crate::devpreset::DevicePreset::parse(&b).ok());
            let _ = held(s);
            std::thread::sleep(std::time::Duration::from_millis(150));
            if let Some(d) = held(s) {
                let off = d.snapshot_value_mismatches().len();
                if off > 0 {
                    let snap = d.snapshot_names().get(d.current_snapshot()).cloned().unwrap_or_default();
                    send(Event::Info(format!(
                        "Warning: {off} knob(s) on snapshots hold other values than the ones stored for snapshot \"{snap}\"; saving keeps the knobs' values. If that is not what you want, load the preset again and check it."
                    )));
                }
            }
            send(Event::Busy("Saving on the pedal...".into()));
            s.save_current(sl, index, &name).map_err(|e| e.to_string())?;
            note_name(send, &name, PRESET_NAME_MAX);
            let p = s.presets(sl).map_err(|e| e.to_string())?;
            send(Event::Presets(sl, p));
            send(Event::Done(format!("Saved \"{name}\" on the pedal")));
        }
        Cmd::WriteHlx { setlist: sl, index, name, json, cat, backup } => write_hlx(s, send, last, sl, index, name, json, cat, backup)?,
        Cmd::SelfTest(plan) => self_test(s, send, plan),
        _ => unreachable!("`execute` sends only this group's commands here"),
    }
    Ok(())
}

/// The loaded preset as the pedal holds it, laid out again when its controller table is out of order. Nothing is
/// written when it is in order or cannot be read; when the layout is needed and cannot be written, the save stops.
fn put_table_in_order_before_saving(s: &mut Session, send: &dyn Fn(Event)) -> Result<(), String> {
    let Ok(blob) = s.read_current() else { return Ok(()) };
    let Some(fixed) = crate::devpreset::DevicePreset::parse(&blob).ok().and_then(|d| d.with_consistent_table()) else { return Ok(()) };
    s.write_edit_buffer(fixed.encode_checked()?)
        .map_err(|e| format!("Could not put the controller table in order before saving; nothing was saved ({e})"))?;
    send(Event::Info("The controller table was out of order: it was put in order on the pedal before saving".into()));
    read_live(s, send)?;
    Ok(())
}

/// Write a document into a slot after backing the slot up, then check it reads back the same.
#[allow(clippy::too_many_arguments)]
fn write_slot(
    s: &mut Session,
    send: &dyn Fn(Event),
    last: &mut Loaded,
    sl: i64,
    index: i64,
    name: String,
    doc: Vec<u8>,
    backup: PathBuf,
) -> Result<(), String> {
    // A document for another unit has other paths and slots: the pedal's own loaded
    // preset shows the shape this one has to have.
    // Fails closed: if either can't be read, nothing is written.
    let now = loaded_preset(s)?;
    check_doc_layout(&now, &name, index, &doc)?;
    send(Event::Busy("Backing up the slot...".into()));
    if let Some(note) = backup_slot(s, &backup, sl, index)? {
        send(Event::Info(note));
    }
    send(Event::Busy("Writing preset to the pedal...".into()));
    let sent = s.write_slot(sl, index, &name, doc).map_err(|e| e.to_string())?;
    note_name(send, &name, PRESET_NAME_MAX);
    let same = reads_back_same(s, sl, index, &sent)?;
    follow_write(s, send, sl, index, last);
    let p = s.presets(sl).map_err(|e| e.to_string())?;
    send(Event::Presets(sl, p));
    if same {
        send(Event::Done(format!("Wrote \"{name}\" to the pedal (read back the same)")));
    } else {
        send(Event::Error(format!("Wrote \"{name}\", but it reads back different from what was sent: check it on the pedal")));
    }
    Ok(())
}

/// Convert a `.hlx` preset with the loaded preset as the template, then write it like `write_slot`.
#[allow(clippy::too_many_arguments)]
fn write_hlx(
    s: &mut Session,
    send: &dyn Fn(Event),
    last: &mut Loaded,
    sl: i64,
    index: i64,
    name: String,
    json: serde_json::Value,
    cat: std::sync::Arc<crate::catalog::Catalog>,
    backup: PathBuf,
) -> Result<(), String> {
    send(Event::Busy("Converting the .hlx preset...".into()));
    let template = s.read_current().map_err(|e| e.to_string())?;
    let template = crate::devpreset::DevicePreset::parse(&template)?;
    let (doc, notes) = crate::devpreset::DevicePreset::from_hlx(&template, &json, &cat).map_err(|e| format!("Can't convert it: {e}"))?;
    let bytes = doc.encode_checked()?;
    send(Event::Busy("Backing up the slot...".into()));
    if let Some(note) = backup_slot(s, &backup, sl, index)? {
        send(Event::Info(note));
    }
    send(Event::Busy("Writing preset to the pedal...".into()));
    let sent = s.write_slot(sl, index, &name, bytes).map_err(|e| e.to_string())?;
    note_name(send, &name, PRESET_NAME_MAX);
    let same = reads_back_same(s, sl, index, &sent)?;
    follow_write(s, send, sl, index, last);
    for n in notes {
        send(Event::Info(n));
    }
    let p = s.presets(sl).map_err(|e| e.to_string())?;
    send(Event::Presets(sl, p));
    if same {
        send(Event::Done(format!("Wrote \"{name}\" to the pedal (converted from .hlx; read back the same)")));
    } else {
        send(Event::Error(format!("Wrote \"{name}\", but it reads back different from what was sent: check it on the pedal")));
    }
    Ok(())
}

/// Run the self-test, then show the slots and IRs as it left them.
fn self_test(s: &mut Session, send: &dyn Fn(Event), plan: crate::selftest::Plan) {
    let sl = plan.setlist;
    crate::selftest::run(s, plan, send);
    if let Ok(p) = s.presets(sl) {
        send(Event::Presets(sl, p));
    }
    if let Ok(l) = s.list_irs() {
        send(Event::Irs(l));
    }
    send(Event::Done("Self-test finished".into()));
}
