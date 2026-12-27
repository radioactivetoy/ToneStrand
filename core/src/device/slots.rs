use std::path::Path;

use super::*;
use crate::session::{Session, PRESET_NAME_MAX};

/// Tell the person when a name reads differently on the pedal.
pub(super) fn note_name(send: &dyn Fn(Event), name: &str, max_len: usize) {
    if let Some(n) = crate::session::name_note(name, max_len) {
        send(Event::Info(n));
    }
}

/// Read a slot just written and compare it with what was sent.
pub(super) fn reads_back_same(s: &mut Session, setlist: i64, index: i64, sent: &[u8]) -> Result<bool, String> {
    let back = s
        .fetch_slot(setlist, index)
        .map_err(|e| format!("it was written, but couldn't be read back to check ({e}): check it on the pedal"))?;
    Ok(back.as_deref().and_then(|b| crate::devpreset::DevicePreset::parse(b).ok()).map(|d| d.encode()).as_deref() == Some(sent))
}

/// What dropping one preset slot onto another does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotOp {
    /// The target gets a copy; the source stays.
    Copy,
    /// The target gets the source; the source is emptied.
    Move,
    /// The two exchange places (with an empty target this is a move).
    Swap,
}

/// Copy, move or swap two preset slots of a setlist. Every slot that is about to change is kept
/// in `backup` first, every written slot is read back and compared before anything else is
/// touched, and a failure stops there (the backups say where the old presets are).
pub fn slot_op(s: &mut Session, send: &dyn Fn(Event), sl: i64, from: i64, to: i64, op: SlotOp, backup: &Path) -> Result<(), String> {
    if from == to {
        return Err("pick two different slots".into());
    }
    let label = |i: i64| crate::proto::slot_label(i.max(0) as usize);
    send(Event::Busy("Reading the two presets...".into()));
    let names = s.presets(sl).map_err(|e| e.to_string())?;
    let name_of = |i: i64| names.get(i.max(0) as usize).cloned().unwrap_or_default();
    let a = s.fetch_slot(sl, from).map_err(|e| e.to_string())?.ok_or_else(|| format!("{} is empty: nothing to copy", label(from)))?;
    // The target's bytes are read as they are: a damaged one (cut short by a write that broke off) is kept by the backup below
    // and may be written over by a copy or a move, but not swapped back (it is not a preset to put in the other slot).
    let b = s.fetch_slot_raw(sl, to).map_err(|e| e.to_string())?;
    let b = match b {
        Some(bytes) if super::backup::is_damaged_preset(&bytes) => {
            if op == SlotOp::Swap {
                return Err(format!(
                    "{} is damaged (it can't be read as a preset), so it can't be swapped. Copy or move onto it, or clear it",
                    label(to)
                ));
            }
            None
        }
        Some(bytes) => {
            crate::devpreset::DevicePreset::parse(&bytes).map_err(|e| format!("{} was not read as a preset: {e}", label(to)))?;
            Some(bytes)
        }
        None => None,
    };

    send(Event::Busy("Backing up the slots that change...".into()));
    let changing = if op == SlotOp::Copy { vec![to] } else { vec![to, from] };
    for i in changing {
        if let Some(note) = backup_slot(s, backup, sl, i)? {
            send(Event::Info(note));
        }
    }

    send(Event::Busy(format!("Writing {}...", label(to))));
    let sent = s.write_slot(sl, to, &name_of(from), a).map_err(|e| e.to_string())?;
    note_name(send, &name_of(from), PRESET_NAME_MAX);
    if !reads_back_same(s, sl, to, &sent)? {
        return Err(format!(
            "{} reads back different from what was written, so nothing else was changed. The old presets are kept in {}",
            label(to),
            backup.display()
        ));
    }
    let kept = backup.display();
    match (op, b) {
        (SlotOp::Copy, _) => {}
        (SlotOp::Move, _) | (SlotOp::Swap, None) => {
            send(Event::Busy(format!("Emptying {}...", label(from))));
            s.clear_slot(sl, from).map_err(|e| {
                format!(
                    "{to_l} now holds \"{n}\" (written and read back) and {from_l} still holds the original \"{n}\", because it could not be emptied ({e}). Nothing is lost. The preset {to_l} held before is kept in {kept}",
                    to_l = label(to),
                    from_l = label(from),
                    n = name_of(from),
                )
            })?;
            let left = s.fetch_slot(sl, from).map_err(|e| {
                format!("{} was emptied but could not be read back to check ({e}): check it on the pedal. {} holds \"{}\". Backups are in {kept}", label(from), label(to), name_of(from))
            })?;
            if left.is_some() {
                return Err(format!(
                    "{from_l} still holds a preset after it was emptied. {to_l} holds \"{n}\", so the preset is in both. The preset {to_l} held before is kept in {kept}",
                    to_l = label(to),
                    from_l = label(from),
                    n = name_of(from),
                ));
            }
        }
        (SlotOp::Swap, Some(b)) => {
            send(Event::Busy(format!("Writing {}...", label(from))));
            let second = |why: String| {
                format!(
                    "{to_l} now holds \"{a}\" (written and read back), but {from_l} {why}. So \"{a}\" may be in both slots and \"{b}\" may be only in the backup. Both old presets are kept in {kept}; restore \"{b}\" from there",
                    to_l = label(to),
                    from_l = label(from),
                    a = name_of(from),
                    b = name_of(to),
                )
            };
            let sent = s.write_slot(sl, from, &name_of(to), b).map_err(|e| second(format!("could not be written ({e})")))?;
            note_name(send, &name_of(to), PRESET_NAME_MAX);
            if !reads_back_same(s, sl, from, &sent).map_err(&second)? {
                return Err(second("reads back different from what was written".into()));
            }
        }
    }
    send(Event::Done(match op {
        SlotOp::Copy => format!("Copied {} to {}", label(from), label(to)),
        SlotOp::Move => format!("Moved {} to {}", label(from), label(to)),
        SlotOp::Swap => format!("Swapped {} and {}", label(from), label(to)),
    }));
    Ok(())
}
