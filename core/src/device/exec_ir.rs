use super::*;
use std::path::PathBuf;

use crate::session::{Session, IR_NAME_MAX};

/// Commands on the pedal's impulse responses.
pub(super) fn ir_ops(s: &mut Session, send: &dyn Fn(Event), cmd: Cmd) -> Result<(), String> {
    match cmd {
        Cmd::ListIrs => {
            send(Event::Busy("Reading the pedal's IRs...".into()));
            let l = s.list_irs().map_err(|e| e.to_string())?;
            let n = l.len();
            send(Event::Irs(l));
            send(Event::Done(format!("{n} IR slots in use")));
        }
        Cmd::ImportIrs { items, backup } => import_irs(s, send, items, backup)?,
        Cmd::ExportIrs { slots, folder } => {
            let _ = std::fs::create_dir_all(&folder);
            let total = slots.len();
            for (i, (slot, name)) in slots.iter().enumerate() {
                send(Event::Busy(format!("Downloading IR {}/{total}...", i + 1)));
                let audio = s.ir_audio(*slot).map_err(|e| e.to_string())?;
                let file = crate::files::unique_path(&folder, &crate::irs::file_name(*slot, name));
                crate::files::write_atomic(&file, &crate::irs::audio_to_wav(&audio)).map_err(|e| e.to_string())?;
            }
            send(Event::Done(format!("Downloaded {total} IR{} to {}", if total == 1 { "" } else { "s" }, folder.display())));
        }
        Cmd::RenameIr { slot, name } => {
            s.rename_ir(slot, &name).map_err(|e| e.to_string())?;
            note_name(send, &name, IR_NAME_MAX);
            send(Event::Irs(s.list_irs().map_err(|e| e.to_string())?));
            send(Event::Done(format!("IR slot {} renamed", slot + 1)));
        }
        Cmd::IrKinds(slots) => {
            let total = slots.len();
            let mut out = Vec::new();
            for (i, (slot, name)) in slots.into_iter().enumerate() {
                if i % 8 == 0 {
                    send(Event::Busy(format!("Sorting IRs from NAM captures {}/{total}...", i + 1)));
                }
                if let Ok(audio) = s.ir_audio(slot) {
                    out.push((slot, name, crate::irs::is_nam_capture(&audio)));
                }
            }
            send(Event::IrKinds(out));
        }
        Cmd::DeleteIrs { slots, backup } => delete_irs(s, send, slots, backup)?,
        _ => unreachable!("`execute` sends only this group's commands here"),
    }
    Ok(())
}

/// Back up the slots about to be replaced, then write each IR.
fn import_irs(s: &mut Session, send: &dyn Fn(Event), items: Vec<(i64, String, Vec<u8>)>, backup: PathBuf) -> Result<(), String> {
    let total = items.len();
    let mut done = 0;
    send(Event::Busy("Backing up the IR slots...".into()));
    let in_use = s.list_irs().map_err(|e| format!("can't read the IR list to back it up ({e}); nothing was written"))?;
    for (slot, _, _) in &items {
        if let Some(note) = backup_ir(s, &backup, *slot, &in_use)? {
            send(Event::Info(note));
        }
    }
    for (i, (slot, name, audio)) in items.into_iter().enumerate() {
        send(Event::Busy(format!("Writing IR {}/{total} to slot {}...", i + 1, slot + 1)));
        if let Err(e) = s.import_ir(slot, &name, &audio) {
            if let Ok(l) = s.list_irs() {
                send(Event::Irs(l));
            }
            return Err(format!("Wrote {done} of {total} IRs; slot {} failed: {e}", slot + 1));
        }
        note_name(send, &name, IR_NAME_MAX);
        done += 1;
    }
    send(Event::Irs(s.list_irs().map_err(|e| e.to_string())?));
    send(Event::Done(format!("Wrote {done} IR{} to the pedal", if done == 1 { "" } else { "s" })));
    Ok(())
}

/// Back up the slots about to be emptied, then remove each IR.
fn delete_irs(s: &mut Session, send: &dyn Fn(Event), slots: Vec<i64>, backup: PathBuf) -> Result<(), String> {
    send(Event::Busy("Backing up the IR slots...".into()));
    let in_use = s.list_irs().map_err(|e| format!("can't read the IR list to back it up ({e}); nothing was removed"))?;
    for slot in &slots {
        if let Some(note) = backup_ir(s, &backup, *slot, &in_use)? {
            send(Event::Info(note));
        }
    }
    for (i, slot) in slots.iter().enumerate() {
        send(Event::Busy(format!("Removing IR {}/{}...", i + 1, slots.len())));
        if let Err(e) = s.delete_ir(*slot) {
            // Some were already removed: show the list as it is now.
            if let Ok(l) = s.list_irs() {
                send(Event::Irs(l));
            }
            return Err(format!("Removed {i} of {} IRs; slot {} failed: {e}", slots.len(), slot + 1));
        }
    }
    send(Event::Irs(s.list_irs().map_err(|e| e.to_string())?));
    send(Event::Done(format!("Removed {} IR{}", slots.len(), if slots.len() == 1 { "" } else { "s" })));
    Ok(())
}
