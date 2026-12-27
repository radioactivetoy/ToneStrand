use std::path::{Path, PathBuf};

use super::retention::{backup_retention, parse_auto_name, prune_copies, same_as_newest, Kind};
use super::*;
use crate::session::Session;

/// A backup gives up when this many slots in a row fail: the pedal is probably gone.
pub(super) const BACKUP_STOP_AFTER: usize = 3;

/// How a backup is going: what was saved, what failed, and the failures in a row.
#[derive(Default)]
pub(super) struct BackupRun {
    pub(super) saved: usize,
    pub(super) failed: Vec<String>,
    pub(super) in_a_row: usize,
}

impl BackupRun {
    /// Note how one item went (`Ok(false)`: nothing there to save). True when it is time to
    /// stop.
    pub(super) fn record(&mut self, label: &str, outcome: Result<bool, String>) -> bool {
        match outcome {
            Ok(wrote) => {
                self.saved += wrote as usize;
                self.in_a_row = 0;
            }
            Err(e) => {
                self.failed.push(format!("{label} ({e})"));
                self.in_a_row += 1;
            }
        }
        self.in_a_row >= BACKUP_STOP_AFTER
    }
}

/// Save the presets of one setlist as `.hxpreset` files in `folder`. Keeps going past a slot
/// that fails; true when it stopped because the pedal seems gone. `what` starts the
/// progress text ("" or "Setlist 2: ").
#[allow(clippy::too_many_arguments)]
pub(super) fn backup_setlist(
    s: &mut Session,
    send: &dyn Fn(Event),
    sl: i64,
    count: usize,
    names: &[String],
    folder: &Path,
    what: &str,
    run: &mut BackupRun,
) -> bool {
    for i in 0..count {
        send(Event::Busy(format!("Backing up {what}{}/{count}...", i + 1)));
        let label = crate::proto::slot_label(i);
        let outcome = s.fetch_slot(sl, i as i64).map_err(|e| e.to_string()).and_then(|blob| {
            let Some(blob) = blob else { return Ok(false) };
            let n = names.get(i).cloned().unwrap_or_default();
            let file = crate::files::unique_path(folder, &format!("{label} {}.hxpreset", sanitize(&n)));
            crate::files::write_atomic(&file, &blob).map_err(|e| e.to_string())?;
            // The exact name (the file name cannot hold every character); never a reason to fail the backup.
            let _ = crate::files::write_name_sidecar(&file, &n);
            Ok(true)
        });
        if run.record(&label, outcome) {
            return true;
        }
    }
    false
}

/// Make the backup folder, or stop: nothing is written to the pedal unless what it
/// replaces can be kept first.
pub(super) fn ready_backup_dir(dir: &Path) -> Result<PathBuf, String> {
    if dir.as_os_str().is_empty() {
        return Err("there is no folder to keep a backup in; nothing was written".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("can't make the backup folder ({e}); nothing was written"))?;
    Ok(dir.to_owned())
}

pub(super) fn stamp() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Whether an identical earlier copy can stand for today's. When copies are kept by age, one from more than a day
/// ago would be cleared out too soon, so a fresh one is made.
fn reusable(file: &Path, kind: Kind) -> bool {
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
    still_recent(parse_auto_name(name, kind).map(|n| n.secs), stamp(), backup_retention())
}

fn still_recent(made: Option<u64>, now: u64, policy: Retention) -> bool {
    !matches!(policy, Retention::Days(_)) || made.is_some_and(|t| now.saturating_sub(t) < 86_400)
}

/// Whether bytes that don't parse still start the way a preset document does (the pedal's own header), so they are a preset
/// that was cut short or spoiled, and not some other answer: only then may the slot be written over.
pub(super) fn is_damaged_preset(bytes: &[u8]) -> bool {
    let head = crate::msgpack::Value::str("l6-helix\0").encode();
    bytes.starts_with(&head) && crate::devpreset::DevicePreset::parse(bytes).is_err()
}

/// What a slot holds that is not a preset document (usually one cut short by a write that broke off): its bytes go in a
/// file of their own, with an extension no other part of the app reads or removes, and the person is told that this slot
/// has no ordinary backup. Without the file, nothing is written.
fn keep_damaged(dir: &Path, slot: usize, sl: u32, name: &str, old: &[u8], why: &str) -> Result<Option<String>, String> {
    let in_setlist = if sl > 0 { format!(" sl{sl}") } else { String::new() };
    let file = crate::files::unique_path(
        dir,
        &format!("{} {} - damaged slot before overwrite {}{in_setlist}.damaged", crate::proto::slot_label(slot), sanitize(name), stamp()),
    );
    crate::files::write_atomic(&file, old).map_err(|e| format!("can't keep a copy of the damaged slot ({e}); nothing was written"))?;
    Ok(Some(format!(
        "{} can't be read as a preset ({why}), so it has no ordinary backup. Its raw bytes were kept in {} before it was written over.",
        crate::proto::slot_label(slot),
        file.display()
    )))
}

/// Keep a copy of what a slot holds before writing over it. Returns a note for the person. When the slot's newest
/// copy already holds the same preset, no second one is made. Older copies are then cleared out as the person's
/// setting says (see `retention`).
pub(super) fn backup_slot(s: &mut Session, backup: &Path, setlist: i64, index: i64) -> Result<Option<String>, String> {
    let dir = ready_backup_dir(backup)?;
    // The stored bytes are read without checking them as a preset: a slot a write broke off in the middle holds a truncated
    // document, and the person must still be able to write over it. A failed link or a reply that is not binary still stops.
    let Some(old) = s.fetch_slot_raw(setlist, index).map_err(|e| e.to_string())? else { return Ok(None) };
    let name = s.presets(setlist).ok().and_then(|p| p.get(index.max(0) as usize).cloned()).unwrap_or_default();
    let slot = index.max(0) as usize;
    let sl = u32::try_from(setlist.max(0)).unwrap_or(0);
    match crate::devpreset::DevicePreset::parse(&old) {
        Ok(_) => {}
        Err(why) if is_damaged_preset(&old) => return keep_damaged(&dir, slot, sl, &name, &old, &why),
        Err(why) => return Err(format!("the pedal's answer for {} was not a preset document: {why}", crate::proto::slot_label(slot))),
    }
    if let Some(file) = same_as_newest(&dir, Kind::Preset, slot, sl, &name, &old).filter(|f| reusable(f, Kind::Preset)) {
        return Ok(Some(format!("The old \"{name}\" is already kept in {}", file.display())));
    }
    let now = stamp();
    // The first setlist is not named, so units without setlists keep the plain names.
    let in_setlist = if sl > 0 { format!(" sl{sl}") } else { String::new() };
    let file = crate::files::unique_path(
        &dir,
        &format!("{} {} - before overwrite {now}{in_setlist}.hxpreset", crate::proto::slot_label(slot), sanitize(&name)),
    );
    crate::files::write_atomic(&file, &old).map_err(|e| format!("can't keep a backup of the slot ({e}); nothing was written"))?;
    let _ = crate::files::write_name_sidecar(&file, &name);
    let policy = backup_retention();
    if policy != Retention::Everything {
        // Not knowing how many setlists there are counts as several: then more is kept.
        let several = sl > 0 || s.setlists().map_or(true, |l| l.len() > 1);
        prune_copies(&dir, Kind::Preset, &file, now, policy, several, &crate::files::delete_automatic);
    }
    Ok(Some(format!("The old \"{name}\" was kept in {}", file.display())))
}

/// Keep a copy of a User IR slot before it is replaced or removed (`IRs` in the backup
/// folder). Empty slots need nothing. Returns a note for the person. Duplicates and old copies are handled as
/// for presets.
pub(super) fn backup_ir(s: &mut Session, backup: &Path, slot: i64, in_use: &[(i64, String)]) -> Result<Option<String>, String> {
    let dir = ready_backup_dir(backup)?.join("IRs");
    let Some((_, name)) = in_use.iter().find(|(n, _)| *n == slot) else { return Ok(None) };
    let audio = s.ir_audio(slot).map_err(|e| format!("can't read IR slot {} to back it up ({e}); nothing was changed", slot + 1))?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("can't make the IR backup folder ({e}); nothing was changed"))?;
    let wav = crate::irs::audio_to_wav(&audio);
    if let Some(file) = same_as_newest(&dir, Kind::Ir, slot.max(0) as usize, 0, name, &wav).filter(|f| reusable(f, Kind::Ir)) {
        return Ok(Some(format!("The old IR \"{name}\" is already kept in {}", file.display())));
    }
    let base = crate::irs::file_name(slot, name);
    let stem = base.strip_suffix(".wav").unwrap_or(&base);
    let now = stamp();
    let file = crate::files::unique_path(&dir, &format!("{stem} - before overwrite {now}.wav"));
    crate::files::write_atomic(&file, &wav)
        .map_err(|e| format!("can't keep a backup of IR slot {} ({e}); nothing was changed", slot + 1))?;
    prune_copies(&dir, Kind::Ir, &file, now, backup_retention(), false, &crate::files::delete_automatic);
    Ok(Some(format!("The old IR \"{name}\" was kept in {}", file.display())))
}

/// A name made safe as a file or folder name: letters, digits and a few marks only, never empty, never only dots
/// (`..` would leave the folder), no trailing dots or spaces and none of Windows' reserved names, and not too long.
pub fn sanitize(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_alphanumeric() || " -_.()".contains(c) { c } else { '_' }).collect();
    let t: String = s.trim().chars().take(100).collect();
    let t = t.trim_end_matches(['.', ' ']).to_owned();
    if t.is_empty() {
        return "preset".into();
    }
    let stem = t.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || ["COM", "LPT"].iter().any(|p| stem.strip_prefix(p).is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit()));
    if reserved {
        format!("_{t}")
    } else {
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_cannot_leave_their_folder_or_be_windows_reserved() {
        for bad in ["..", ".", "...", "", "  ", " . "] {
            assert_eq!(sanitize(bad), "preset", "{bad:?}");
        }
        assert_eq!(sanitize("CON"), "_CON");
        assert_eq!(sanitize("nul.txt"), "_nul.txt");
        assert_eq!(sanitize("com1"), "_com1");
        assert_eq!(sanitize("Com10"), "Com10");
        assert_eq!(sanitize("A/B"), "A_B");
        assert_eq!(sanitize("Name. "), "Name");
        assert_eq!(sanitize(&"x".repeat(300)).chars().count(), 100);
    }

    #[test]
    fn by_age_only_a_copy_from_the_last_day_stands_for_today() {
        let (now, day) = (1_800_000_000, 86_400);
        assert!(still_recent(Some(now - 60 * day), now, Retention::PerSlot(10)));
        assert!(still_recent(Some(now - 3600), now, Retention::Days(30)));
        assert!(!still_recent(Some(now - 2 * day), now, Retention::Days(30)));
        assert!(!still_recent(None, now, Retention::Days(30)));
    }

    #[test]
    fn a_backup_stops_after_three_failures_in_a_row() {
        let mut run = BackupRun::default();
        assert!(!run.record("01A", Err("no answer".into())));
        assert!(!run.record("01B", Err("no answer".into())));
        // A good slot (or an empty one) starts the count again.
        assert!(!run.record("01C", Ok(false)));
        assert!(!run.record("02A", Err("no answer".into())));
        assert!(!run.record("02B", Ok(true)));
        assert!(!run.record("02C", Err("no answer".into())));
        assert!(!run.record("03A", Err("no answer".into())));
        assert!(run.record("03B", Err("no answer".into())));
        assert_eq!(run.saved, 1);
        assert_eq!(run.failed.len(), 6);
    }
}
