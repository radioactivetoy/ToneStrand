use super::*;
use crate::msgpack::Value;
use crate::session::{Session, SNAPSHOT_NAME_MAX};

/// Commands on the loaded preset: knobs, blocks, snapshots and settings.
pub(super) fn live_ops(s: &mut Session, send: &dyn Fn(Event), cmd: Cmd) -> Result<(), String> {
    match cmd {
        Cmd::SetParam { block, path, index, value } => {
            s.set_param(block, path, index, value).map_err(|e| format!("Setting block {block} parameter {index}: {e}"))?;
        }
        Cmd::SetHidden { block, cab, index, value } => set_hidden(s, send, block, cab, index, value)?,
        Cmd::SetEnabled { block, enabled } => {
            s.set_enabled(block, enabled).map_err(|e| e.to_string())?;
        }
        Cmd::SetModel { block, model, paired } => {
            send(Event::Busy("Changing the effect...".into()));
            s.set_model(block, model, paired).map_err(|e| e.to_string())?;
            read_live(s, send)?;
            send(Event::Done("Effect changed".into()));
        }
        Cmd::ReplaceBlock { block, slot } => replace_block(s, send, block, slot)?,
        Cmd::AddBlock { block, body } => {
            send(Event::Busy("Adding the effect...".into()));
            s.add_block(block, body).map_err(|e| e.to_string())?;
            read_live(s, send)?;
            send(Event::Done("Effect added".into()));
        }
        Cmd::SetRoute { block, input, value } => {
            s.set_route(block, input, value).map_err(|e| e.to_string())?;
        }
        Cmd::MoveBlock { from, to } => {
            s.move_block(from, to).map_err(|e| e.to_string())?;
            read_live(s, send)?;
        }
        Cmd::MoveSplit { block } => {
            s.move_split(block).map_err(|e| e.to_string())?;
            read_live(s, send)?;
        }
        Cmd::MoveJoin { block } => {
            s.move_join(block).map_err(|e| e.to_string())?;
            read_live(s, send)?;
        }
        Cmd::ClearBlock { block } => {
            s.clear_block(block).map_err(|e| e.to_string())?;
            read_live(s, send)?;
            send(Event::Done("Block removed".into()));
        }
        Cmd::Snapshot(i) => {
            s.select_snapshot(i).map_err(|e| e.to_string())?;
            read_live(s, send)?;
        }
        Cmd::RenameSnapshot { index, name } => {
            s.rename_snapshot(index, &name).map_err(|e| e.to_string())?;
            note_name(send, &name, SNAPSHOT_NAME_MAX);
        }
        Cmd::RestoreBlock { saved, path, position } => {
            let from = crate::devpreset::DevicePreset::parse(&saved)?;
            let mut doc = crate::devpreset::DevicePreset::parse(&s.read_current().map_err(|e| e.to_string())?)?;
            if !doc.restore_block(&from, path, position) {
                return Err("this preset has no such place".into());
            }
            s.write_edit_buffer(doc.encode_checked()?).map_err(|e| e.to_string())?;
            read_live(s, send)?;
            send(Event::Done("Effect put back on the pedal (Save on pedal keeps it)".into()));
        }
        Cmd::Audition { doc, name } => {
            let now = crate::devpreset::DevicePreset::parse(&s.read_current().map_err(|e| e.to_string())?)?;
            super::exec_backup::check_doc_layout(&now, &name, 0, &doc)?;
            send(Event::Busy("Loading it on the pedal...".into()));
            s.write_edit_buffer(doc).map_err(|e| e.to_string())?;
            read_live(s, send)?;
            send(Event::Done(format!("\"{name}\" is loaded on the pedal to try (not saved; Save on pedal keeps it)")));
        }
        Cmd::SetSetting { field, value } => {
            let mut doc = crate::devpreset::DevicePreset::parse(&s.read_current().map_err(|e| e.to_string())?)?;
            if !doc.set_setting_int(field, value) {
                return Err("this preset has no such setting".into());
            }
            s.write_edit_buffer(doc.encode_checked()?).map_err(|e| e.to_string())?;
            read_live(s, send)?;
            send(Event::Done("Changed on the pedal (Save on pedal keeps it)".into()));
        }
        Cmd::RepairTable => {
            let doc = crate::devpreset::DevicePreset::parse(&s.read_current().map_err(|e| e.to_string())?)?;
            let Some(fixed) = doc.with_consistent_table() else {
                send(Event::Done("The controller table is already in order".into()));
                return Ok(());
            };
            s.write_edit_buffer(fixed.encode_checked()?).map_err(|e| e.to_string())?;
            read_live(s, send)?;
            send(Event::Done("Controller table put in order on the pedal (Save on pedal keeps it)".into()));
        }
        Cmd::CopySnapshot { from, to, keep_name } => {
            send(Event::Busy("Copying the snapshot...".into()));
            s.copy_snapshot(from, to, &keep_name).map_err(|e| e.to_string())?;
            read_live(s, send)?;
            send(Event::Done(format!("Snapshot {} is now the same as snapshot {}", to + 1, from + 1)));
        }
        _ => unreachable!("`execute` sends only this group's commands here"),
    }
    Ok(())
}

/// Change a knob that is not sent as a live change: edit the loaded preset's document and write it back.
fn set_hidden(s: &mut Session, send: &dyn Fn(Event), block: i64, cab: bool, index: i64, value: Value) -> Result<(), String> {
    let done: Result<(), String> = (|| {
        let mut doc = crate::devpreset::DevicePreset::parse(&s.read_current().map_err(|e| e.to_string())?)?;
        let (path, position) = (block / 20, (block % 20) as usize);
        if cab {
            doc.set_paired_value(path, position, index as usize, value);
        } else {
            doc.set_value(path, position, index as usize, value);
        }
        s.write_edit_buffer(doc.encode_checked()?).map_err(|e| e.to_string())?;
        // The window already shows the change: it is handed the pedal's copy only when the pedal kept something else.
        let kept = crate::devpreset::DevicePreset::parse(&s.read_current().map_err(|e| e.to_string())?)
            .is_ok_and(|back| back.knob_value(block, index as usize, cab) == doc.knob_value(block, index as usize, cab));
        if !kept {
            read_live(s, send)?;
        }
        Ok(())
    })();
    done.map_err(|e| format!("Setting block {block} parameter {index}: {e}"))?;
    Ok(())
}

/// Put another effect in the place of a block; when the pedal refuses it, put the old one back.
fn replace_block(s: &mut Session, send: &dyn Fn(Event), block: i64, slot: Value) -> Result<(), String> {
    send(Event::Busy("Replacing the effect...".into()));
    // What the pedal has in that place now, to put back if it refuses the new effect.
    let kept = crate::devpreset::DevicePreset::parse(&s.read_current().map_err(|e| e.to_string())?)?;
    let old = kept.live_add_slot(block / 20, (block % 20) as usize);
    let model = slot_model(&slot);
    s.clear_block(block).map_err(|e| e.to_string())?;
    if let Err(e) = s.add_block(block, slot) {
        let code = s.take_refused();
        // The old effect was in this exact place, so it fits.
        let restored = old.is_some_and(|old| s.add_block(block, old).is_ok());
        if restored {
            // A live add starts at the default knobs: the document read before brings back the old ones.
            if let Err(w) = kept.encode_checked().and_then(|d| s.write_edit_buffer(d).map_err(|e| e.to_string())) {
                send(Event::Info(format!("The previous effect is back with its default settings ({w})")));
            }
        }
        let _ = s.take_refused();
        if let Some(code) = code {
            send(Event::Refused { code, action: RefusedAction::Replace { block, model, restored } });
        }
        return Err(e.to_string());
    }
    read_live(s, send)?;
    send(Event::Done("Effect replaced".into()));
    Ok(())
}
