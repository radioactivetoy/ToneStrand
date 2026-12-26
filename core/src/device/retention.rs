//! Clearing out old backups that ToneStrand made by itself: the "before overwrite" copies and the self-test's
//! run folders. Nothing else is ever removed. The rule everywhere here: when in doubt, keep.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

use super::sanitize;

/// How long the copies made before a write are kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Retention {
    /// Nothing is removed (the default: command-line tools and tests never remove anything).
    Everything,
    /// The newest this many of each slot (at least 1).
    PerSlot(u32),
    /// Those of the last this many days (at least 1), and each slot's newest whatever its age.
    Days(u32),
}

static RETENTION: Mutex<Retention> = Mutex::new(Retention::Everything);

/// Say how long the pedal thread keeps the copies it makes (a setting; the app sets it).
pub fn set_backup_retention(r: Retention) {
    *RETENTION.lock().unwrap_or_else(|e| e.into_inner()) = r;
}

pub(super) fn backup_retention() -> Retention {
    *RETENTION.lock().unwrap_or_else(|e| e.into_inner())
}

/// The most removed in one go, so the pedal thread is not held up for long (the rest goes next time).
const MAX_PER_PASS: usize = 10;

/// The self-test runs kept, the one just made included.
pub const SELF_TEST_RUNS_KEPT: usize = 3;

/// Which kind of automatic copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Preset,
    Ir,
}

/// The parts of an automatic copy's file name.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct AutoName<'a> {
    /// The preset or IR slot, from 0.
    pub slot: usize,
    /// The setlist (0 also when the name has none).
    pub setlist: u32,
    pub name: &'a str,
    pub secs: u64,
}

/// `text` as a number written the plain way: digits only, no leading zero.
fn plain_number(text: &str) -> Option<u32> {
    let ok = (1..=4).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit()) && !text.starts_with('0');
    ok.then(|| text.parse().ok()).flatten()
}

/// Ten digits: a time in Unix seconds between 2001 and 2286.
fn stamp_digits(text: &str) -> Option<u64> {
    let ok = text.len() == 10 && text.bytes().all(|b| b.is_ascii_digit()) && !text.starts_with('0');
    ok.then(|| text.parse().ok()).flatten()
}

/// "07B" as a slot from 0.
fn preset_slot(label: &str) -> Option<usize> {
    let b = label.as_bytes();
    if b.len() != 3 || !b[0].is_ascii_digit() || !b[1].is_ascii_digit() || !(b'A'..=b'C').contains(&b[2]) {
        return None;
    }
    let bank = usize::from(b[0] - b'0') * 10 + usize::from(b[1] - b'0');
    (bank >= 1).then(|| (bank - 1) * 3 + usize::from(b[2] - b'A'))
}

/// "005" as an IR slot from 0.
fn ir_slot(number: &str) -> Option<usize> {
    if number.len() != 3 || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: i64 = number.parse().ok()?;
    (1..=crate::session::IR_SLOTS).contains(&n).then(|| (n - 1) as usize)
}

/// Read a file name exactly as `backup_slot` and `backup_ir` write it, or None. The whole name must fit:
/// "<slot> <name> - before overwrite <10 digits>[ sl<n>][ (<k>)].hxpreset" (IRs: "<nnn> <name> - before
/// overwrite <10 digits>[ (<k>)].wav").
pub(super) fn parse_auto_name(file: &str, kind: Kind) -> Option<AutoName<'_>> {
    let mut stem = file.strip_suffix(match kind {
        Kind::Preset => ".hxpreset",
        Kind::Ir => ".wav",
    })?;
    // " (2)" and up: added by `unique_path`.
    if let Some(inside) = stem.strip_suffix(')') {
        let (rest, k) = inside.rsplit_once(" (")?;
        plain_number(k).filter(|k| *k >= 2)?;
        stem = rest;
    }
    let mut setlist = 0;
    if kind == Kind::Preset {
        if let Some((rest, n)) = stem.rsplit_once(" sl") {
            if let Some(n) = plain_number(n).filter(|n| *n <= 99) {
                setlist = n;
                stem = rest;
            }
        }
    }
    let (head, secs) = stem.rsplit_once(" - before overwrite ")?;
    let secs = stamp_digits(secs)?;
    let (label, name) = head.split_once(' ')?;
    let slot = match kind {
        Kind::Preset => preset_slot(label)?,
        Kind::Ir => ir_slot(label)?,
    };
    // The name part is always a sanitized one.
    (!name.is_empty() && sanitize(name) == name).then_some(AutoName { slot, setlist, name, secs })
}

/// Which of `files` (the names of the plain files in one backup folder) are old enough to remove, oldest first.
/// `written` is the copy just made and is never among them, nor is any slot's newest. `keep_unnumbered`: on a
/// pedal with several setlists a preset copy without "sl" may be from any of them (older versions did not say), so
/// those are all kept.
pub(super) fn to_prune(files: &[String], kind: Kind, written: &str, now: u64, policy: Retention, keep_unnumbered: bool) -> Vec<String> {
    if policy == Retention::Everything {
        return Vec::new();
    }
    let mut slots: BTreeMap<(usize, u32), Vec<(u64, &String)>> = BTreeMap::new();
    for f in files {
        if let Some(n) = parse_auto_name(f, kind) {
            if keep_unnumbered && kind == Kind::Preset && n.setlist == 0 {
                continue;
            }
            slots.entry((n.slot, n.setlist)).or_default().push((n.secs, f));
        }
    }
    let mut old: Vec<(u64, &String)> = Vec::new();
    for copies in slots.values_mut() {
        copies.sort_by(|a, b| b.cmp(a));
        let newest = copies[0].0;
        // Copies of the same second can't be told apart, so they are kept or removed together.
        match policy {
            Retention::Everything => {}
            Retention::PerSlot(n) => {
                if let Some((last_kept, _)) = copies.get(n.max(1) as usize - 1) {
                    old.extend(copies.iter().filter(|c| c.0 < *last_kept));
                }
            }
            Retention::Days(days) => {
                let limit = u64::from(days.max(1)) * 86_400;
                old.extend(copies.iter().filter(|c| c.0 < newest && now.saturating_sub(c.0) > limit));
            }
        }
    }
    old.retain(|(_, f)| f.as_str() != written);
    old.sort();
    old.into_iter().map(|(_, f)| f.clone()).collect()
}

/// What a tidy-up that the person asked for would remove: the names among `files` (plain files of one backup folder)
/// that the rule `policy` calls old. The same rule, and the same strict name check, as the automatic clearing out
/// after a write, but with nothing just written to spare: each slot's newest copy still always stays.
pub fn tidy_plan(files: &[String], ir: bool, now: u64, policy: Retention, several_setlists: bool) -> Vec<String> {
    let kind = if ir { Kind::Ir } else { Kind::Preset };
    to_prune(files, kind, "", now, policy, several_setlists)
}

/// Remove the files a tidy-up planned from `dir` (the preset backups folder, or its `IRs` folder when `ir`), after
/// the person said yes. Each one is looked at again right before it goes: the name must still be one ToneStrand
/// writes, and the file a plain one. On Windows they go to the Recycle Bin only. Returns how many went and what was
/// left, with the reason.
pub fn tidy_remove(dir: &Path, names: &[String], ir: bool) -> (usize, Vec<String>) {
    tidy_remove_with(dir, names, ir, &crate::files::delete_automatic)
}

fn tidy_remove_with(dir: &Path, names: &[String], ir: bool, remove: &dyn Fn(&Path) -> io::Result<()>) -> (usize, Vec<String>) {
    let kind = if ir { Kind::Ir } else { Kind::Preset };
    let (mut gone, mut left) = (0, Vec::new());
    if !safe_folder(dir) {
        return (gone, vec![format!("{} is not a folder it is safe to remove from", dir.display())]);
    }
    for name in names {
        let path = dir.join(name);
        if parse_auto_name(name, kind).is_none() || path.parent() != Some(dir) || !plain_file(&path) {
            left.push(format!("{name}: left alone (not a copy ToneStrand made, or changed)"));
            continue;
        }
        match remove(&path) {
            Ok(()) => {
                gone += 1;
                if kind == Kind::Preset {
                    let side = crate::files::name_sidecar_path(&path);
                    if side.parent() == Some(dir) && plain_file(&side) {
                        let _ = remove(&side);
                    }
                }
            }
            Err(e) => left.push(format!("{name}: {e}")),
        }
    }
    (gone, left)
}

/// A folder it is safe to remove things from: a full path, not a drive's root, with no ".." in it, a real folder
/// and (on Windows, where a link could lead to a drive with no Recycle Bin) not reached through a link.
pub(super) fn safe_folder(dir: &Path) -> bool {
    if !dir.is_absolute() || dir.parent().is_none() || dir.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
        return false;
    }
    let real = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| !m.file_type().is_symlink());
    if cfg!(windows) && !dir.ancestors().filter(|a| a.parent().is_some()).all(real) {
        return false;
    }
    std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
}

/// A regular file that is not a link or another reparse point.
fn plain_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && crate::files::is_plain(&m))
}

/// A real folder that is not a link, junction or another reparse point.
fn plain_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && crate::files::is_plain(&m))
}

/// Remove the old automatic copies directly in `dir`, after `written` was made there. Whatever fails is left.
pub(super) fn prune_copies(
    dir: &Path,
    kind: Kind,
    written: &Path,
    now: u64,
    policy: Retention,
    keep_unnumbered: bool,
    remove: &dyn Fn(&Path) -> io::Result<()>,
) {
    if policy == Retention::Everything || !safe_folder(dir) || written.parent() != Some(dir) {
        return;
    }
    let Some(written) = written.file_name().and_then(|n| n.to_str()) else { return };
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let files: Vec<String> = rd.flatten().filter(|e| plain_file(&e.path())).filter_map(|e| e.file_name().into_string().ok()).collect();
    for name in to_prune(&files, kind, written, now, policy, keep_unnumbered).into_iter().take(MAX_PER_PASS) {
        // Looked at again right before it goes.
        let path = dir.join(&name);
        if parse_auto_name(&name, kind).is_none() || path.parent() != Some(dir) || !plain_file(&path) {
            continue;
        }
        if remove(&path).is_ok() && kind == Kind::Preset {
            let side = crate::files::name_sidecar_path(&path);
            if side.parent() == Some(dir) && plain_file(&side) {
                let _ = remove(&side);
            }
        }
    }
}

/// The newest automatic copy of this slot, when it holds exactly `bytes` under the same name.
pub(super) fn same_as_newest(dir: &Path, kind: Kind, slot: usize, setlist: u32, name: &str, bytes: &[u8]) -> Option<PathBuf> {
    let rd = std::fs::read_dir(dir).ok()?;
    let copies: Vec<(u64, String)> = rd
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|f| {
            let n = parse_auto_name(&f, kind)?;
            (n.slot == slot && n.setlist == setlist).then_some((n.secs, f))
        })
        .collect();
    let newest = copies.iter().map(|c| c.0).max()?;
    let wanted = name.trim();
    copies.into_iter().filter(|c| c.0 == newest).map(|c| (dir.join(&c.1), c.1)).find_map(|(path, file)| {
        let part = parse_auto_name(&file, kind)?.name;
        let same_name = match kind {
            Kind::Preset => {
                part == sanitize(name) && crate::files::read_name_sidecar(&path).as_deref() == (!wanted.is_empty()).then_some(wanted)
            }
            Kind::Ir => part == sanitize(if name.is_empty() { "IR" } else { name }),
        };
        (same_name && std::fs::read(&path).is_ok_and(|b| b == bytes)).then_some(path)
    })
}

/// The time in a self-test run folder's name: exactly "backup-<10 digits>".
fn run_stamp(name: &str) -> Option<u64> {
    stamp_digits(name.strip_prefix("backup-")?)
}

/// Whether a folder holds what a self-test writes and nothing else: the IR list, preset files of the setlist with
/// their `.name` files, and at most the test IR. One other entry (a folder, a link, an unknown file) and it is not.
fn looks_like_run(dir: &Path) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else { return false };
    let mut files = BTreeSet::new();
    for e in rd {
        let Ok(e) = e else { return false };
        let Ok(name) = e.file_name().into_string() else { return false };
        if !plain_file(&e.path()) {
            return false;
        }
        files.insert(name);
    }
    let labelled = |file: &str, ext: &str, slot: fn(&str) -> Option<usize>| -> Option<usize> {
        let (label, name) = file.strip_suffix(ext)?.split_once(' ')?;
        let slot = slot(label)?;
        (!name.is_empty() && sanitize(name) == name).then_some(slot)
    };
    let mut presets = BTreeSet::new();
    let mut irs = 0;
    for f in &files {
        let known = if f == "ir-list.txt" {
            true
        } else if let Some(preset) = f.strip_suffix(".name") {
            files.contains(preset) && labelled(preset, ".hxpreset", preset_slot).is_some()
        } else if let Some(slot) = labelled(f, ".hxpreset", preset_slot) {
            presets.insert(slot)
        } else {
            irs += 1;
            labelled(f, ".wav", ir_slot).is_some() && irs == 1
        };
        if !known {
            return false;
        }
    }
    files.contains("ir-list.txt")
}

/// After a self-test that went well, remove its older runs next to `current`, keeping the newest
/// [`SELF_TEST_RUNS_KEPT`] (`current` among them). Only where there is a Recycle Bin (`has_bin`). Returns how many
/// went, and what could not be moved.
pub(crate) fn prune_self_test_runs(current: &Path, has_bin: bool, remove: &dyn Fn(&Path) -> io::Result<()>) -> (usize, Vec<String>) {
    let (mut gone, mut failed) = (0, Vec::new());
    let (Some(base), Some(own)) = (current.parent(), current.file_name().and_then(|n| n.to_str())) else { return (gone, failed) };
    // Its own backup must be there and whole, or nothing older is touched.
    if !has_bin || !safe_folder(base) || run_stamp(own).is_none() || !plain_dir(current) || !looks_like_run(current) {
        return (gone, failed);
    }
    let Ok(rd) = std::fs::read_dir(base) else { return (gone, failed) };
    let mut older: Vec<(u64, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let stamp = run_stamp(&name)?;
            let path = base.join(&name);
            (name != own && plain_dir(&path) && looks_like_run(&path)).then_some((stamp, path))
        })
        .collect();
    older.sort_by(|a, b| b.cmp(a));
    for (_, path) in older.into_iter().skip(SELF_TEST_RUNS_KEPT - 1).take(MAX_PER_PASS) {
        // Looked at again right before it goes.
        if path.parent() != Some(base) || path == current || !plain_dir(&path) || !looks_like_run(&path) {
            continue;
        }
        match remove(&path) {
            Ok(()) => gone += 1,
            Err(e) => failed.push(e.to_string()),
        }
    }
    (gone, failed)
}

#[cfg(test)]
mod tests;
