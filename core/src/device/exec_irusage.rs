use super::*;
use std::path::PathBuf;

use crate::irusage::IrRef;
use crate::session::Session;

/// One preset that points at User IR slots.
#[derive(Clone, Debug, PartialEq)]
pub struct IrUse {
    pub index: i64,
    pub name: String,
    pub refs: Vec<IrRef>,
}

/// Reading a setlist for the IR slots its presets use, and moving presets from one slot to another.
pub(super) fn irusage_ops(s: &mut Session, send: &dyn Fn(Event), last: &mut Loaded, cmd: Cmd) -> Result<(), String> {
    match cmd {
        Cmd::ScanIrUsage { setlist, cat } => scan(s, send, setlist, &cat),
        Cmd::RelinkIr { setlist, from, to, indices, cat, backup } => relink(s, send, last, setlist, from, to, indices, &cat, backup),
        _ => unreachable!("`execute` sends only this group's commands here"),
    }
}

fn scan(s: &mut Session, send: &dyn Fn(Event), setlist: i64, cat: &crate::catalog::Catalog) -> Result<(), String> {
    let names = s.presets(setlist).map_err(|e| e.to_string())?;
    let mut uses = Vec::new();
    let total = names.iter().filter(|n| !n.trim().is_empty()).count();
    let mut seen = 0;
    for (i, name) in names.iter().enumerate() {
        if name.trim().is_empty() {
            continue;
        }
        seen += 1;
        send(Event::Busy(format!("Reading presets for IR slots... {seen}/{total}")));
        // A preset that can't be read is left out of the list, but the scan stops if the link is gone.
        match s.fetch_slot(setlist, i as i64) {
            Ok(Some(bytes)) => {
                if let Ok(p) = crate::devpreset::DevicePreset::parse(&bytes) {
                    let refs = crate::irusage::refs(&p, cat);
                    if !refs.is_empty() {
                        uses.push(IrUse { index: i as i64, name: name.clone(), refs });
                    }
                }
            }
            Ok(None) => {}
            Err(e) => {
                if s.broken().is_some() {
                    return Err(e.to_string());
                }
            }
        }
    }
    send(Event::IrUsage { setlist, uses });
    send(Event::Done(format!("Read {total} presets")));
    Ok(())
}

/// Move the listed presets' blocks from IR slot `from` to `to` (1 to 128). Each preset is backed up first, written
/// through the same checked path as any slot, and read back. It stops at the first one that goes wrong.
#[allow(clippy::too_many_arguments)]
fn relink(
    s: &mut Session,
    send: &dyn Fn(Event),
    last: &mut Loaded,
    setlist: i64,
    from: i64,
    to: i64,
    indices: Vec<i64>,
    cat: &crate::catalog::Catalog,
    backup: PathBuf,
) -> Result<(), String> {
    if from == to || !(1..=crate::session::IR_SLOTS).contains(&from) || !(1..=crate::session::IR_SLOTS).contains(&to) {
        return Err("Pick two different IR slots between 1 and 128".into());
    }
    let names = s.presets(setlist).map_err(|e| e.to_string())?;
    let total = indices.len();
    let mut changed = 0;
    for (n, index) in indices.into_iter().enumerate() {
        let name = names.get(index.max(0) as usize).cloned().unwrap_or_default();
        send(Event::Busy(format!("Moving IR {from} to {to}: preset {}/{total}", n + 1)));
        let fail = |why: String| {
            format!(
                "Stopped at {} \"{name}\" ({why}); {changed} preset(s) were changed before it",
                crate::proto::slot_label(index.max(0) as usize)
            )
        };
        let Some(bytes) = s.fetch_slot(setlist, index).map_err(|e| fail(e.to_string()))? else { continue };
        let mut p = crate::devpreset::DevicePreset::parse(&bytes).map_err(|e| fail(e))?;
        if crate::irusage::relink(&mut p, cat, from, to) == 0 {
            continue; // nothing points at the slot here any more
        }
        let doc = p.encode_checked().map_err(|e| fail(e))?;
        if let Some(note) = backup_slot(s, &backup, setlist, index).map_err(&fail)? {
            send(Event::Info(note));
        }
        let sent = s.write_slot(setlist, index, &name, doc).map_err(|e| fail(e.to_string()))?;
        if !reads_back_same(s, setlist, index, &sent).map_err(&fail)? {
            return Err(fail("it reads back different from what was sent: check it on the pedal".into()));
        }
        changed += 1;
        follow_write(s, send, setlist, index, last);
    }
    send(Event::Done(format!("Moved IR {from} to {to} in {changed} preset{}", if changed == 1 { "" } else { "s" })));
    Ok(())
}
