use super::*;
use crate::session::Session;

/// Write a changed Command Center to the pedal's edit buffer. The window already shows the change, so it is
/// only handed the pedal's document back when the slot that was edited came back different (a refresh after every
/// edit raced with the next one and put an older state back on screen; the pedal keeps other slots' snapshot copies
/// in its own way, so those are not compared).
pub(super) fn write_command_center(
    s: &mut Session,
    send: &dyn Fn(Event),
    doc: &crate::devpreset::DevicePreset,
    slot: usize,
) -> Result<(), String> {
    s.write_edit_buffer(doc.encode_checked()?).map_err(|e| e.to_string())?;
    let blob = s.read_current().map_err(|e| e.to_string())?;
    let key = |d: &crate::devpreset::DevicePreset| {
        (d.command(slot).map(|(id, a)| (id, a.into_iter().take(5).collect::<Vec<i64>>())), d.command_momentary(slot))
    };
    let same = crate::devpreset::DevicePreset::parse(&blob).is_ok_and(|back| key(&back) == key(doc));
    if !same {
        read_live(s, send)?;
    }
    Ok(())
}

/// A Command Center edit to reach the pedal.
pub enum CcChange {
    /// A slot's new command type, with the values the window gave it.
    Type { slot: usize, id: i64, args: Vec<i64> },
    /// A command's values in one snapshot.
    Values { snapshot: usize, slot: usize, args: Vec<i64> },
    /// A footswitch's Momentary switch.
    Momentary { slot: usize, momentary: bool },
}

/// Make a Command Center edit on the loaded preset. The pedal's own requests are tried first (they change one
/// thing and leave a knob turned on the pedal alone); the pedal's document is then read back, and if it isn't
/// what the edit should have made (a change for a snapshot the pedal hasn't selected, which would recall that
/// snapshot, or anything the pedal did differently) the whole edit buffer is written instead.
pub fn change_command_center(s: &mut Session, send: &dyn Fn(Event), change: CcChange) -> Result<bool, String> {
    use crate::devpreset::DevicePreset;
    let before = DevicePreset::parse(&s.read_current().map_err(|e| e.to_string())?)?;
    let mut expected = before.clone();
    let made = match &change {
        CcChange::Type { slot, id, args } => expected.set_command(*slot, *id, args),
        CcChange::Values { snapshot, slot, args } => expected.set_command_values(*snapshot, *slot, args),
        CcChange::Momentary { slot, momentary } => expected.set_command_momentary(*slot, *momentary),
    };
    if !made {
        return Err("this preset has no such Command Center slot".into());
    }
    let switches = before.command_fs_count();
    let is_switch = |slot: usize| slot >= 6 && slot < 6 + switches;
    let live: Option<Result<(), String>> = match &change {
        CcChange::Type { slot, id, .. } => {
            Some(s.set_command_type(*slot, *id, is_switch(*slot).then_some(*slot - 5)).map_err(|e| e.to_string()))
        }
        CcChange::Values { snapshot, slot, args } if *snapshot == before.current_snapshot() => before.command(*slot).map(|(id, base)| {
            let now = before.snapshot_command_args(*snapshot, *slot).filter(|_| id != 14).unwrap_or(base);
            for (i, v) in args.iter().take(6).enumerate() {
                if now.get(i) != Some(v) {
                    s.set_command_value(*slot, id, i + 1, *v).map_err(|e| e.to_string())?;
                }
            }
            Ok(())
        }),
        CcChange::Momentary { slot, momentary } if is_switch(*slot) => {
            Some(s.set_momentary(*slot - 6, *momentary).map_err(|e| e.to_string()))
        }
        _ => None,
    };
    let slot = match &change {
        CcChange::Type { slot, .. } | CcChange::Values { slot, .. } | CcChange::Momentary { slot, .. } => *slot,
    };
    match &live {
        Some(Ok(())) => {
            // What the edit changed on the pedal: the slot's command and values (the pedal keeps the live values in
            // the command itself and writes a snapshot's own copy later) and its Momentary flag. The other slots and
            // the snapshots' stored copies are the pedal's to keep as it keeps them.
            let after = DevicePreset::parse(&s.read_current().map_err(|e| e.to_string())?).ok();
            // (A CC Toggle's sixth value is its running state, which the pedal sets as it likes: left out.)
            let key = |d: &DevicePreset| {
                (d.command(slot).map(|(id, a)| (id, a.into_iter().take(5).collect::<Vec<i64>>())), d.command_momentary(slot))
            };
            let same = |d: &DevicePreset| key(d) == key(&expected);
            if after.as_ref().is_some_and(same) {
                return Ok(true);
            }
            if std::env::var_os("TONESTRAND_DEBUG_CC").is_some() {
                eprintln!(
                    "live check: slot {slot}: pedal has {:?} / momentary {:?}; expected {:?} / momentary {:?}",
                    after.as_ref().and_then(|d| d.command(slot)),
                    after.as_ref().and_then(|d| d.command_momentary(slot)),
                    expected.command(slot),
                    expected.command_momentary(slot)
                );
            }
        }
        Some(Err(e)) if std::env::var_os("TONESTRAND_DEBUG_CC").is_some() => eprintln!("live request failed: {e}"),
        _ => {}
    }
    write_command_center(s, send, &expected, slot)?;
    Ok(false)
}
