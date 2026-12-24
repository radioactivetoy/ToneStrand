use super::*;
use std::path::{Path, PathBuf};

use crate::session::Session;

/// Backing up the pedal to a folder and restoring from one.
pub(super) fn backup_ops(s: &mut Session, send: &dyn Fn(Event), last: &mut Loaded, cmd: Cmd) -> Result<(), String> {
    match cmd {
        Cmd::Backup { setlist: sl, count, folder, names } => backup_presets(s, send, sl, count, folder, names)?,
        Cmd::FullBackup { folder } => full_backup(s, send, folder)?,
        Cmd::RestoreAll { presets, irs, backup } => restore_all(s, send, last, presets, irs, backup)?,
        _ => unreachable!("`execute` sends only this group's commands here"),
    }
    Ok(())
}

/// Save one setlist's presets to a folder.
fn backup_presets(s: &mut Session, send: &dyn Fn(Event), sl: i64, count: usize, folder: PathBuf, names: Vec<String>) -> Result<(), String> {
    std::fs::create_dir_all(&folder).map_err(|e| format!("can't make {} ({e})", folder.display()))?;
    let mut run = BackupRun::default();
    if backup_setlist(s, send, sl, count, &names, &folder, "", &mut run) {
        return Err(format!(
            "Backed up {} presets to {}, then stopped: {} slots in a row failed: {}",
            run.saved,
            folder.display(),
            run.in_a_row,
            run.failed.join(", ")
        ));
    }
    if run.failed.is_empty() {
        send(Event::Done(format!("Backed up {} presets to {}", run.saved, folder.display())));
    } else {
        send(Event::Error(format!(
            "Backed up {} presets to {}; {} failed: {}",
            run.saved,
            folder.display(),
            run.failed.len(),
            run.failed.join(", ")
        )));
    }
    Ok(())
}

/// Save every setlist and the IRs into one new folder named by the time.
fn full_backup(s: &mut Session, send: &dyn Fn(Event), folder: PathBuf) -> Result<(), String> {
    // One new folder, named by the time, with a folder per setlist and the IRs.
    let root = crate::files::unique_path(&folder, &format!("Full backup {} UTC", crate::files::stamp_text(stamp())));
    std::fs::create_dir_all(&root).map_err(|e| format!("can't make {} ({e})", root.display()))?;
    let setlists = s.setlists().map_err(|e| e.to_string())?;
    let mut run = BackupRun::default();
    let mut stopped = false;
    for (sl, set_name) in setlists.iter().enumerate() {
        let names = s.presets(sl as i64).map_err(|e| format!("can't read setlist {set_name} ({e})"))?;
        // Two setlists whose names come out the same get folders of their own: nothing is replaced.
        let dir = crate::files::unique_path(&root, &sanitize(set_name));
        std::fs::create_dir_all(&dir).map_err(|e| format!("can't make {} ({e})", dir.display()))?;
        if backup_setlist(s, send, sl as i64, names.len(), &names, &dir, &format!("{set_name}: "), &mut run) {
            stopped = true;
            break;
        }
    }
    let presets_saved = run.saved;
    let mut irs_saved = 0;
    if !stopped {
        let in_use = s
            .list_irs()
            .map_err(|e| format!("Backed up {presets_saved} presets to {}, but can't read the IR list ({e})", root.display()))?;
        let dir = root.join("IRs");
        for (i, (slot, name)) in in_use.iter().enumerate() {
            send(Event::Busy(format!("Backing up IR {}/{}...", i + 1, in_use.len())));
            let outcome = s.ir_audio(*slot).map_err(|e| e.to_string()).and_then(|audio| {
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let file = crate::files::unique_path(&dir, &crate::irs::file_name(*slot, name));
                crate::files::write_atomic(&file, &crate::irs::audio_to_wav(&audio)).map_err(|e| e.to_string())?;
                Ok(true)
            });
            let before = run.saved;
            if run.record(&format!("IR {}", slot + 1), outcome) {
                stopped = true;
                break;
            }
            irs_saved += run.saved - before;
        }
    }
    let summary = format!("{presets_saved} presets and {irs_saved} IRs to {}", root.display());
    if stopped {
        return Err(format!("Backed up {summary}, then stopped: {} in a row failed: {}", run.in_a_row, run.failed.join(", ")));
    }
    if run.failed.is_empty() {
        send(Event::Done(format!("Backed up {summary}")));
    } else {
        send(Event::Error(format!("Backed up {summary}; {} failed: {}", run.failed.len(), run.failed.join(", "))));
    }
    Ok(())
}

/// Write a whole backup back: presets first, then IRs, each with a backup of what it replaces.
fn restore_all(
    s: &mut Session,
    send: &dyn Fn(Event),
    last: &mut Loaded,
    presets: Vec<(i64, i64, String, Vec<u8>)>,
    irs: Vec<(i64, String, Vec<u8>)>,
    backup: PathBuf,
) -> Result<(), String> {
    check_restore_layouts(s, &presets)?;
    let (np, ni) = (presets.len(), irs.len());
    let mut run = BackupRun::default();
    let mut stopped = false;
    let mut written = 0;
    let mut sets = std::collections::BTreeSet::new();
    for (i, (sl, index, name, doc)) in presets.into_iter().enumerate() {
        send(Event::Busy(format!("Restoring preset {}/{np}: {name}", i + 1)));
        let label = crate::proto::slot_label(index as usize);
        let outcome: Result<bool, String> = (|| {
            backup_slot(s, &backup, sl, index)?;
            let sent = s.write_slot(sl, index, &name, doc).map_err(|e| e.to_string())?;
            if reads_back_same(s, sl, index, &sent)? {
                Ok(true)
            } else {
                Err("it reads back different from what was sent".into())
            }
        })();
        sets.insert(sl);
        let before = run.saved;
        let stop = run.record(&label, outcome);
        written += run.saved - before;
        if stop {
            stopped = true;
            break;
        }
    }
    let (irs_written, ir_stop) = restore_irs(s, send, irs, ni, &backup, &mut run, stopped);
    stopped |= ir_stop;
    for sl in sets {
        if let Ok(p) = s.presets(sl) {
            send(Event::Presets(sl, p));
        }
    }
    if irs_written > 0 {
        if let Ok(l) = s.list_irs() {
            send(Event::Irs(l));
        }
    }
    // The loaded preset may be one of those written.
    if let Ok(i) = read_live(s, send) {
        *last = i;
    }
    let summary = format!("{written} of {np} presets and {irs_written} of {ni} IRs restored");
    if stopped {
        return Err(format!("{summary}, then stopped: {} in a row failed: {}", run.in_a_row, run.failed.join(", ")));
    }
    if run.failed.is_empty() {
        send(Event::Done(format!("{summary}. The replaced presets were kept in {}", backup.display())));
    } else {
        send(Event::Error(format!("{summary}; {} failed: {}", run.failed.len(), run.failed.join(", "))));
    }
    Ok(())
}

/// Every document must have the shape of this pedal's presets before anything is written.
fn check_restore_layouts(s: &mut Session, presets: &[(i64, i64, String, Vec<u8>)]) -> Result<(), String> {
    let now = loaded_preset(s)?;
    for (_, index, name, doc) in presets {
        check_doc_layout(&now, name, *index, doc)?;
    }
    Ok(())
}

/// The pedal's loaded preset, parsed: the shape every document written to it has to have.
/// Fails closed: when it can't be read, nothing may be written.
pub(super) fn loaded_preset(s: &mut Session) -> Result<crate::devpreset::DevicePreset, String> {
    s.read_current()
        .map_err(|e| e.to_string())
        .and_then(|b| crate::devpreset::DevicePreset::parse(&b))
        .map_err(|e| format!("can't read the loaded preset to check the document against ({e}); nothing was written"))
}

/// One document must be readable and have the shape of the loaded preset.
pub(super) fn check_doc_layout(now: &crate::devpreset::DevicePreset, name: &str, index: i64, doc: &[u8]) -> Result<(), String> {
    let new = crate::devpreset::DevicePreset::parse(doc).map_err(|e| format!("\"{name}\" isn't readable ({e}); nothing was written"))?;
    if new.layout() != now.layout() {
        return Err(format!(
            "\"{name}\" ({}) was made for another unit (its paths have {:?} slots, this pedal's {:?}); nothing was written",
            crate::proto::slot_label(index as usize),
            new.layout(),
            now.layout()
        ));
    }
    // Units with the same paths and slots still differ in their Command Center (HX Stomp 13, Stomp XL 16, HX Effects 14,
    // Helix 24): a document of another one is refused too. When either document has none (a bare or odd document) the unit
    // cannot be told from it, and only the layout above decides. The Helix Floor, LT and Rack share one layout and cannot
    // be told apart by their documents.
    let (a, b) = (new.command_count(), now.command_count());
    if a > 0 && b > 0 && a != b {
        let unit = |p: &crate::devpreset::DevicePreset| {
            let d = p.guess_device();
            crate::snapshots::UNITS.iter().find(|(n, _)| *n == d).map_or("another unit", |(_, n)| *n)
        };
        return Err(format!(
            "\"{name}\" ({}) looks made for the {} ({a} Command Center switches), but this pedal looks like the {} ({b}); nothing was written",
            crate::proto::slot_label(index as usize),
            unit(&new),
            unit(now)
        ));
    }
    Ok(())
}

/// Write the IRs of a backup (unless the presets already stopped): the count written, and whether it is time to stop.
fn restore_irs(
    s: &mut Session,
    send: &dyn Fn(Event),
    irs: Vec<(i64, String, Vec<u8>)>,
    ni: usize,
    backup: &Path,
    run: &mut BackupRun,
    mut stopped: bool,
) -> (usize, bool) {
    let mut irs_written = 0;
    if !stopped && ni > 0 {
        match s.list_irs() {
            Ok(in_use) => {
                for (i, (slot, name, audio)) in irs.into_iter().enumerate() {
                    send(Event::Busy(format!("Restoring IR {}/{ni}: {name}", i + 1)));
                    let outcome: Result<bool, String> = (|| {
                        backup_ir(s, backup, slot, &in_use)?;
                        s.import_ir(slot, &name, &audio).map_err(|e| e.to_string())?;
                        Ok(true)
                    })();
                    let before = run.saved;
                    let stop = run.record(&format!("IR {}", slot + 1), outcome);
                    irs_written += run.saved - before;
                    if stop {
                        stopped = true;
                        break;
                    }
                }
            }
            Err(e) => run.failed.push(format!("IRs (can't read the IR list to back it up: {e}; none were written)")),
        }
    }
    (irs_written, stopped)
}

/// Write a document to a slot the way the app does, for the command-line tools: the document must have the shape of
/// the pedal's loaded preset, the slot's old contents are kept in `backup` first, and if either can't be done nothing
/// is written. Returns the old copy's note (if the slot held anything) and the bytes that were sent.
pub fn write_slot_guarded(
    s: &mut Session,
    setlist: i64,
    index: i64,
    name: &str,
    doc: Vec<u8>,
    backup: &Path,
) -> Result<(Option<String>, Vec<u8>), String> {
    let now = loaded_preset(s)?;
    check_doc_layout(&now, name, index, &doc)?;
    let note = backup_slot(s, backup, setlist, index)?;
    let sent = s.write_slot(setlist, index, name, doc).map_err(|e| e.to_string())?;
    Ok((note, sent))
}

#[cfg(test)]
mod layout_tests {
    use super::check_doc_layout;
    use crate::devpreset::DevicePreset;

    fn doc(commands: usize) -> DevicePreset {
        let p = DevicePreset::path_for_tests(vec![crate::msgpack::Value::map(vec![]); 3]);
        if commands == 0 {
            p
        } else {
            p.with_commands_for_tests(commands)
        }
    }

    #[test]
    fn a_document_of_another_unit_with_the_same_slots_is_refused_by_its_command_center() {
        let stomp = doc(13);
        let xl = doc(16);
        assert_eq!(stomp.layout(), xl.layout(), "same slots, so only the Command Center tells them apart");
        let e = check_doc_layout(&stomp, "Lead", 0, &xl.encode()).unwrap_err();
        assert!(e.contains("HX Stomp XL") && e.contains("HX Stomp") && e.contains("nothing was written"), "{e}");
    }

    #[test]
    fn the_same_unit_restores_and_an_undecidable_document_is_left_to_the_layout() {
        assert!(check_doc_layout(&doc(13), "Lead", 0, &doc(13).encode()).is_ok());
        assert!(check_doc_layout(&doc(24), "Lead", 0, &doc(24).encode()).is_ok());
        // No Command Center in one of them: the unit cannot be told, the layout still matches.
        assert!(check_doc_layout(&doc(13), "Lead", 0, &doc(0).encode()).is_ok());
    }
}
