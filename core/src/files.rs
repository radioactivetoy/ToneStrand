//! Safe file writes: never leave a half-written preset behind, never write over
//! a file that is already there unless asked to.

use std::io::Write as _;
use std::path::{Path, PathBuf};

/// A temporary file name no other write in this process or another one is using: the process id tells programs apart,
/// a counter tells two writes in one program apart (two threads writing the same file used to share one name).
fn temp_name(name: &str) -> String {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!(".{name}.{}.{n}.tmp", std::process::id())
}

/// Write `bytes` to `path` through a temporary file next to it, so a crash or a
/// full disk leaves either the old file or the new one, never a truncated mix.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_atomic_with(path, bytes, false)
}

/// `write_atomic` for a file that holds secrets (pairing tokens): on Unix only its owner can read it (mode 0600).
/// Elsewhere the folder's own permissions apply.
pub fn write_atomic_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_atomic_with(path, bytes, true)
}

fn create_file(path: &Path, private: bool) -> std::io::Result<std::fs::File> {
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt;
        return std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path);
    }
    let _ = private;
    std::fs::File::create(path)
}

fn write_atomic_with(path: &Path, bytes: &[u8], private: bool) -> std::io::Result<()> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
    let tmp = dir.join(temp_name(&name));
    let result = (|| {
        let mut f = create_file(&tmp, private)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        // On Windows, std's rename replaces an existing file (MoveFileEx with REPLACE_EXISTING).
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// The sidecar that keeps a pedal preset's real name next to its file: `X.hxpreset` has `X.hxpreset.name`.
/// A pedal preset document has no name of its own, and a file name cannot hold every character a name can.
pub fn name_sidecar_path(file: &Path) -> PathBuf {
    let mut s = file.as_os_str().to_owned();
    s.push(".name");
    PathBuf::from(s)
}

/// The most a preset document (.hxpreset, .hlx) on disk may hold: they are a few hundred KB at most.
pub const MAX_PRESET_FILE: u64 = 16 * 1024 * 1024;

/// Read a file only when it is no larger than `max` bytes: a scan of a folder must not load a huge file into memory
/// just because it is there.
pub fn read_capped(path: &Path, max: u64) -> std::io::Result<Vec<u8>> {
    if std::fs::metadata(path)?.len() > max {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, format!("it is larger than {} MB", max / (1024 * 1024))));
    }
    std::fs::read(path)
}

/// `read_capped`, as text.
pub fn read_to_string_capped(path: &Path, max: u64) -> std::io::Result<String> {
    String::from_utf8(read_capped(path, max)?).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

/// Keep `name` next to `file` (UTF-8 text). Best effort: a name that cannot be kept only costs the exact
/// spelling, so callers ignore the result. A stale sidecar is removed when the new one cannot be written.
pub fn write_name_sidecar(file: &Path, name: &str) -> std::io::Result<()> {
    let side = name_sidecar_path(file);
    let name = name.trim();
    let result = if name.is_empty() { std::fs::remove_file(&side) } else { write_atomic(&side, name.as_bytes()) };
    if result.is_err() {
        let _ = std::fs::remove_file(&side);
    }
    result
}

/// The name kept next to `file`, if there is one: valid UTF-8, not empty after trimming. At most 256 bytes are read.
pub fn read_name_sidecar(file: &Path) -> Option<String> {
    use std::io::Read as _;
    let mut buf = Vec::new();
    std::fs::File::open(name_sidecar_path(file)).ok()?.take(256).read_to_end(&mut buf).ok()?;
    let text = String::from_utf8(buf).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Move, copy or remove the sidecar along with a file (when it has one); failures are ignored.
fn carry_sidecar(from: &Path, to: Option<&Path>, copy: bool) {
    let side = name_sidecar_path(from);
    if !side.is_file() {
        // A stale sidecar left at the destination must not name the wrong preset.
        if let Some(to) = to {
            let _ = std::fs::remove_file(name_sidecar_path(to));
        }
        return;
    }
    match (to, copy) {
        (Some(to), true) => {
            let _ = std::fs::copy(&side, name_sidecar_path(to));
        }
        (Some(to), false) => {
            if std::fs::rename(&side, name_sidecar_path(to)).is_err() {
                let _ = std::fs::remove_file(&side);
            }
        }
        (None, _) => {
            let _ = std::fs::remove_file(&side);
        }
    }
}

/// Move a file and its name sidecar to `to` (a rename).
pub fn rename_with_sidecar(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::rename(from, to)?;
    carry_sidecar(from, Some(to), false);
    Ok(())
}

/// `dir/file_name`, or `dir/stem (2).ext`, `dir/stem (3).ext`, ... when that is taken.
pub fn unique_path(dir: &Path, file_name: &str) -> PathBuf {
    let first = dir.join(file_name);
    if !first.exists() {
        return first;
    }
    let p = Path::new(file_name);
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| file_name.to_owned());
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|c| !c.exists()).expect("an unused name exists")
}

/// Copy `from` into `dir` under its own name, picking a new name rather than replacing a file.
pub fn copy_into(from: &Path, dir: &Path) -> std::io::Result<PathBuf> {
    let name = from
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "no file name"))?;
    let to = unique_path(dir, &name);
    std::fs::copy(from, &to)?;
    carry_sidecar(from, Some(&to), true);
    Ok(to)
}

/// What a copy did: files copied, and the entries that could not be (with why).
#[derive(Debug, Default)]
pub struct CopyReport {
    pub copied: usize,
    pub failed: Vec<(PathBuf, String)>,
}

/// Temporary names used while copying: `.<name>.tonestrand-copy`.
fn is_copy_temp(name: &std::ffi::OsStr) -> bool {
    let n = name.to_string_lossy();
    n.starts_with('.') && n.ends_with(".tonestrand-copy")
}

/// Copy every file under `from` whose relative path does not exist under `to`, creating folders;
/// never overwrites. Returns how many files were copied (the first failure is an error).
pub fn copy_missing(from: &Path, to: &Path) -> std::io::Result<usize> {
    let r = copy_missing_report(from, to, &|_| false);
    match r.failed.into_iter().next() {
        Some((p, why)) => Err(std::io::Error::other(format!("{}: {why}", p.display()))),
        None => Ok(r.copied),
    }
}

/// Like `copy_missing`, but a bad entry is reported and the rest still copies; every path for
/// which `skip` is true is left out. Each file goes to a temporary name next to its destination
/// and is renamed into place only if the final name is still free, so a half copy is never
/// taken for a file and nothing is replaced.
pub fn copy_missing_report(from: &Path, to: &Path, skip: &dyn Fn(&Path) -> bool) -> CopyReport {
    let mut rep = CopyReport::default();
    let rd = match std::fs::read_dir(from) {
        Ok(rd) => rd,
        Err(e) => {
            rep.failed.push((from.to_path_buf(), e.to_string()));
            return rep;
        }
    };
    for e in rd.flatten() {
        let src = e.path();
        if skip(&src) || is_copy_temp(&e.file_name()) {
            continue;
        }
        let dst = to.join(e.file_name());
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            let sub = copy_missing_report(&src, &dst, skip);
            rep.copied += sub.copied;
            rep.failed.extend(sub.failed);
        } else if kind.is_file() {
            if dst.is_dir() {
                rep.failed.push((src, "a folder is in the way at the destination".into()));
            } else if !dst.exists() {
                match copy_one(&src, &dst) {
                    Ok(true) => rep.copied += 1,
                    Ok(false) => {}
                    Err(err) => rep.failed.push((src, err.to_string())),
                }
            }
        }
    }
    rep
}

fn copy_one(src: &Path, dst: &Path) -> std::io::Result<bool> {
    let dir = dst.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let name = dst.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = dir.join(format!(".{name}.tonestrand-copy"));
    let _ = std::fs::remove_file(&tmp);
    let result = (|| {
        std::fs::copy(src, &tmp)?;
        // A hard link fails when the name is taken, so a file created meanwhile is never replaced.
        match std::fs::hard_link(&tmp, dst) {
            Ok(()) => {
                let _ = std::fs::remove_file(&tmp);
                Ok(true)
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            Err(_) => {
                // No hard links here (some shared storage). Residual race: a file created between
                // this check and the rename would be replaced; the window is tiny.
                if dst.exists() {
                    return Ok(false);
                }
                std::fs::rename(&tmp, dst)?;
                Ok(true)
            }
        }
    })();
    if !matches!(result, Ok(true)) {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Unix seconds as (year, month, day, hour, minute) in UTC.
pub fn civil(secs: u64) -> (i64, u32, u32, u32, u32) {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Days since 1970-01-01 to a calendar date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day, (rem / 3600) as u32, (rem % 3600 / 60) as u32)
}

/// "2026-11-16 1403": a sortable stamp for folder names (UTC).
pub fn stamp_text(secs: u64) -> String {
    let (y, mo, d, h, mi) = civil(secs);
    format!("{y}-{mo:02}-{d:02} {h:02}{mi:02}")
}

/// Whether `delete_file` can put files in a recycle bin on this system (Windows only so
/// far). Elsewhere it deletes for good, so callers always ask first.
pub const HAS_RECYCLE_BIN: bool = cfg!(windows);

/// Remove a file the person chose to delete: to the Recycle Bin on Windows (so it can be
/// taken back), for good elsewhere. On Windows a file that can't be recycled is left alone
/// and an error returned; it is never deleted for good as a fallback.
pub fn delete_file(path: &Path) -> std::io::Result<()> {
    delete_file_only(path)?;
    carry_sidecar(path, None, false);
    Ok(())
}

fn delete_file_only(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        recycle(path)
    }
    #[cfg(not(windows))]
    {
        std::fs::remove_file(path)
    }
}

/// Not a link or junction, and (on Windows) really on this disk. OneDrive marks everything it syncs as a "reparse
/// point" without it being a link, so that mark alone does not count; a file kept online only does, as removing
/// one would skip this computer's Recycle Bin.
pub(crate) fn is_plain(m: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        if online_only(m.file_attributes()) {
            return false;
        }
    }
    // On Windows this is true for symbolic links and junctions, the reparse points that lead somewhere else.
    !m.file_type().is_symlink()
}

/// "Offline", "recall on open" or "recall on data access": the content is not on this disk.
#[cfg(windows)]
fn online_only(attributes: u32) -> bool {
    attributes & (0x0000_1000 | 0x0004_0000 | 0x0040_0000) != 0
}

/// Remove one file that ToneStrand made by itself and is now clearing out, with nobody asking. On Windows only into
/// the Recycle Bin, and only when the bin is sure to take it (else it stays and this is an error); elsewhere for
/// good. A `.name` file beside it is not touched. The caller says which file; only a plain file is removed.
pub(crate) fn delete_automatic(path: &Path) -> std::io::Result<()> {
    let m = std::fs::symlink_metadata(path)?;
    if !m.is_file() || !is_plain(&m) {
        return Err(std::io::Error::other(format!("{} is not a plain file", path.display())));
    }
    #[cfg(windows)]
    {
        automatic_recycle(path, &[path.to_path_buf()], m.len())
    }
    #[cfg(not(windows))]
    {
        std::fs::remove_file(path)
    }
}

/// The same for a folder of plain files. Only where there is a Recycle Bin: elsewhere it is always an error.
pub(crate) fn recycle_folder_automatic(path: &Path) -> std::io::Result<()> {
    let refuse = || std::io::Error::other(format!("{} is left where it is", path.display()));
    let m = std::fs::symlink_metadata(path)?;
    if !HAS_RECYCLE_BIN || !m.is_dir() || !is_plain(&m) {
        return Err(refuse());
    }
    let mut all = vec![path.to_path_buf()];
    let mut size = 0;
    for e in std::fs::read_dir(path)? {
        let p = e?.path();
        let m = std::fs::symlink_metadata(&p)?;
        if !m.is_file() || !is_plain(&m) {
            return Err(refuse());
        }
        size += m.len();
        all.push(p);
    }
    #[cfg(windows)]
    {
        automatic_recycle(path, &all, size)
    }
    #[cfg(not(windows))]
    {
        let _ = (all, size);
        Err(refuse())
    }
}

/// Recycle without anyone watching: first make sure the bin will take it, as the shell can otherwise delete for good.
#[cfg(windows)]
fn automatic_recycle(path: &Path, all: &[PathBuf], size: u64) -> std::io::Result<()> {
    let full = std::path::absolute(path)?;
    // The shell cannot recycle a path of 260 characters or more.
    let short = all.iter().all(|p| std::path::absolute(p).is_ok_and(|p| p.as_os_str().to_string_lossy().encode_utf16().count() < 260));
    if !short || !bin::will_take(&full, size) {
        return Err(std::io::Error::other(format!("the Recycle Bin may not take {}, so it is left", path.display())));
    }
    // Should Windows still mean to destroy it, it has to warn first.
    const FOF_NO_CONNECTED_ELEMENTS: u16 = 0x2000;
    const FOF_WANTNUKEWARNING: u16 = 0x4000;
    shell_recycle(path, &full, FOF_NO_CONNECTED_ELEMENTS | FOF_WANTNUKEWARNING)
}

/// What Windows says about the Recycle Bin of a drive.
#[cfg(windows)]
mod bin {
    use std::ffi::c_void;
    use std::path::{Component, Path, Prefix};

    #[link(name = "kernel32")]
    extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
        fn GetVolumeNameForVolumeMountPointW(mount: *const u16, name: *mut u16, len: u32) -> i32;
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            key: *mut c_void,
            subkey: *const u16,
            value: *const u16,
            flags: u32,
            kind: *mut u32,
            data: *mut c_void,
            size: *mut u32,
        ) -> i32;
    }
    const CURRENT_USER: u32 = 0x8000_0001;
    const LOCAL_MACHINE: u32 = 0x8000_0002;
    const EXPLORER: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer";
    const POLICIES: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    /// A number in the registry: Ok(None) when it is not set, Err when it can't be told.
    fn number(root: u32, key: &str, value: &str) -> Result<Option<u32>, ()> {
        const RRF_RT_REG_DWORD: u32 = 0x10;
        const NOT_FOUND: i32 = 2;
        let (key, value) = (wide(key), wide(value));
        let mut data: u32 = 0;
        let mut size: u32 = 4;
        // The predefined keys are these numbers, sign extended.
        let root = root as i32 as isize as *mut c_void;
        let code = unsafe {
            RegGetValueW(
                root,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&mut data as *mut u32).cast(),
                &mut size,
            )
        };
        match code {
            0 => Ok(Some(data)),
            NOT_FOUND => Ok(None),
            _ => Err(()),
        }
    }

    /// Whether something of `size` bytes at `full` (an absolute path) would go to the bin: a fixed local drive
    /// whose bin is not switched off, with room set aside for it. Anything unclear is a no.
    pub(super) fn will_take(full: &Path, size: u64) -> bool {
        const DRIVE_FIXED: u32 = 3;
        let Some(Component::Prefix(prefix)) = full.components().next() else { return false };
        let Prefix::Disk(letter) = prefix.kind() else { return false };
        let root = wide(&format!("{}:\\", letter as char));
        if unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_FIXED {
            return false;
        }
        let off = |root: u32, key: &str, value: &str| !matches!(number(root, key, value), Ok(None | Some(0)));
        if off(CURRENT_USER, POLICIES, "NoRecycleFiles")
            || off(LOCAL_MACHINE, POLICIES, "NoRecycleFiles")
            || off(CURRENT_USER, &format!(r"{EXPLORER}\BitBucket"), "NukeOnDelete")
        {
            return false;
        }
        // "\\?\Volume{...}\": the bin's settings are kept under the part in braces.
        let mut name = [0u16; 64];
        if unsafe { GetVolumeNameForVolumeMountPointW(root.as_ptr(), name.as_mut_ptr(), name.len() as u32) } == 0 {
            return false;
        }
        let name = String::from_utf16_lossy(&name);
        let (Some(a), Some(b)) = (name.find('{'), name.find('}')) else { return false };
        let volume = format!(r"{EXPLORER}\BitBucket\Volume\{}", &name[a..=b]);
        if off(CURRENT_USER, &volume, "NukeOnDelete") {
            return false;
        }
        match number(CURRENT_USER, &volume, "MaxCapacity") {
            Ok(None) => true,
            Ok(Some(megabytes)) => size < u64::from(megabytes) * 1024 * 1024,
            Err(()) => false,
        }
    }
}

#[cfg(windows)]
fn recycle(path: &Path) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind};

    // The shell only recycles a full path; a relative one would be deleted for good.
    let full = std::path::absolute(path)?;
    if !full.is_absolute() || !full.is_file() {
        return Err(Error::new(ErrorKind::NotFound, format!("{} is not a file", path.display())));
    }
    shell_recycle(path, &full, 0)
}

/// Hand one full path (a file or a folder) to the shell to move to the Recycle Bin.
#[cfg(windows)]
fn shell_recycle(path: &Path, full: &Path, extra: u16) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind};
    use std::os::windows::ffi::OsStrExt;

    #[repr(C)]
    struct ShFileOpStruct {
        hwnd: *mut core::ffi::c_void,
        func: u32,
        from: *const u16,
        to: *const u16,
        flags: u16,
        aborted: i32,
        mappings: *mut core::ffi::c_void,
        title: *const u16,
    }
    #[link(name = "shell32")]
    extern "system" {
        fn SHFileOperationW(op: *mut ShFileOpStruct) -> i32;
    }
    const FO_DELETE: u32 = 3;
    const FOF_SILENT: u16 = 0x0004;
    const FOF_ALLOWUNDO: u16 = 0x0040;
    const FOF_NOERRORUI: u16 = 0x0400;

    // A relative path would be deleted for good, and the shell reads * and ? as many files.
    if !full.is_absolute() || full.file_name().is_none_or(|n| n.to_string_lossy().contains(['*', '?'])) {
        return Err(Error::new(ErrorKind::InvalidInput, format!("{} can't be recycled", path.display())));
    }
    // A list of paths ends with two zero characters.
    let mut from: Vec<u16> = full.as_os_str().encode_wide().collect();
    from.extend([0, 0]);
    let mut op = ShFileOpStruct {
        hwnd: core::ptr::null_mut(),
        func: FO_DELETE,
        from: from.as_ptr(),
        to: core::ptr::null(),
        flags: FOF_ALLOWUNDO | FOF_SILENT | FOF_NOERRORUI | extra,
        aborted: 0,
        mappings: core::ptr::null_mut(),
        title: core::ptr::null(),
    };
    let code = unsafe { SHFileOperationW(&mut op) };
    if code != 0 || op.aborted != 0 || full.exists() {
        return Err(Error::other(format!("could not move {} to the Recycle Bin (code {code})", path.display())));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_private_write_is_readable_by_its_owner_only_and_replaces_the_old_file() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("tonestrand-private-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("settings.json");
        std::fs::write(&f, b"old").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_atomic_private(&f, b"new").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"new");
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Moves a scratch file to the real Recycle Bin, so it is left out of normal runs:
    /// `cargo test -- --ignored recycles_to_the_bin`.
    #[test]
    #[ignore]
    fn recycles_to_the_bin() {
        let p = std::env::temp_dir().join(format!("tonestrand-recycle-test-{}.txt", std::process::id()));
        std::fs::write(&p, b"x").unwrap();
        delete_file(&p).unwrap();
        assert!(!p.exists());
        assert!(delete_file(&p).is_err());
    }

    /// Moves a scratch file and a scratch folder to the real Recycle Bin the way old backups go, so it is left out
    /// of normal runs: `cargo test -p tonestrand-core -- --ignored clears_out_to_the_bin`.
    #[test]
    #[ignore]
    fn clears_out_to_the_bin() {
        let d = scratch("automatic");
        let file = d.join("a.txt");
        std::fs::write(&file, b"x").unwrap();
        assert!(recycle_folder_automatic(&file).is_err(), "not a folder");
        assert!(delete_automatic(&d).is_err(), "not a file");
        if HAS_RECYCLE_BIN {
            delete_automatic(&file).unwrap();
            assert!(!file.exists());
            std::fs::write(d.join("b.txt"), b"x").unwrap();
            std::fs::create_dir(d.join("sub")).unwrap();
            assert!(recycle_folder_automatic(&d).is_err(), "a folder inside: left alone");
            std::fs::remove_dir(d.join("sub")).unwrap();
            recycle_folder_automatic(&d).unwrap();
            assert!(!d.exists());
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(windows)]
    #[test]
    fn online_only_files_are_never_removed_but_synced_ones_may_be() {
        const ARCHIVE_AND_REPARSE: u32 = 0x420;
        assert!(!online_only(ARCHIVE_AND_REPARSE), "a OneDrive file that is on this disk");
        for attr in [0x0000_1000, 0x0004_0000, 0x0040_0000] {
            assert!(online_only(ARCHIVE_AND_REPARSE | attr), "{attr:#x}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_network_path_has_no_recycle_bin_to_count_on() {
        assert!(!bin::will_take(Path::new(r"\\server\share\a.txt"), 1));
        assert!(!bin::will_take(Path::new("a.txt"), 1));
    }

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tonestrand-files-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn temp_names_differ_within_one_process() {
        let names: std::collections::HashSet<String> = (0..100).map(|_| temp_name("a.hlx")).collect();
        assert_eq!(names.len(), 100);
        assert!(names.iter().all(|n| n.starts_with(".a.hlx.") && n.ends_with(".tmp")));
    }

    #[test]
    fn copy_missing_never_overwrites() {
        let d = scratch("copy-a");
        let (from, to) = (d.join("from"), d.join("to"));
        std::fs::create_dir_all(from.join("sub")).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(from.join("a.txt"), "new").unwrap();
        std::fs::write(from.join("sub/b.txt"), "b").unwrap();
        std::fs::write(to.join("a.txt"), "old").unwrap();
        assert_eq!(copy_missing(&from, &to).unwrap(), 1);
        assert_eq!(std::fs::read_to_string(to.join("a.txt")).unwrap(), "old");
        assert!(to.join("sub/b.txt").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn copy_missing_twice_copies_nothing_more() {
        let d = scratch("copy-b");
        let (from, to) = (d.join("from"), d.join("to"));
        std::fs::create_dir_all(from.join("sub")).unwrap();
        std::fs::write(from.join("a.txt"), "a").unwrap();
        std::fs::write(from.join("sub/b.txt"), "b").unwrap();
        assert_eq!(copy_missing(&from, &to).unwrap(), 2);
        assert_eq!(copy_missing(&from, &to).unwrap(), 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn copy_missing_skips_what_it_is_told() {
        let d = scratch("copy-c");
        let (from, to) = (d.join("from"), d.join("to"));
        std::fs::create_dir_all(from.join("cache")).unwrap();
        std::fs::write(from.join("cache/x.txt"), "x").unwrap();
        std::fs::write(from.join("a.txt"), "a").unwrap();
        assert_eq!(copy_missing_report(&from, &to, &|p| p.ends_with("cache")).copied, 1);
        assert!(!to.join("cache").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn stale_temp_file_does_not_stop_the_copy() {
        let d = scratch("copy-d");
        let (from, to) = (d.join("from"), d.join("to"));
        std::fs::create_dir_all(&from).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(from.join("a.txt"), "real").unwrap();
        std::fs::write(from.join(".old.txt.tonestrand-copy"), "junk").unwrap();
        std::fs::write(to.join(".a.txt.tonestrand-copy"), "half").unwrap();
        let r = copy_missing_report(&from, &to, &|_| false);
        assert_eq!((r.copied, r.failed.len()), (1, 0));
        assert_eq!(std::fs::read_to_string(to.join("a.txt")).unwrap(), "real");
        assert!(!to.join(".a.txt.tonestrand-copy").exists());
        assert!(!to.join(".old.txt.tonestrand-copy").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_bad_entry_is_reported_and_the_rest_copies() {
        let d = scratch("copy-e");
        let (from, to) = (d.join("from"), d.join("to"));
        std::fs::create_dir_all(&from).unwrap();
        std::fs::create_dir_all(to.join("a.txt")).unwrap(); // a folder where a file should go
        std::fs::write(from.join("a.txt"), "a").unwrap();
        std::fs::write(from.join("b.txt"), "b").unwrap();
        let r = copy_missing_report(&from, &to, &|_| false);
        assert_eq!(r.copied, 1);
        assert_eq!(r.failed.len(), 1);
        assert!(r.failed[0].0.ends_with("a.txt"));
        assert!(to.join("b.txt").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_name_the_file_name_cannot_hold_round_trips_through_the_sidecar() {
        let d = scratch("sidecar-a");
        let f = d.join("01A A_B_ _x___.hxpreset");
        std::fs::write(&f, b"doc").unwrap();
        assert_eq!(read_name_sidecar(&f), None);
        let name = "A/B: \"x\"?*";
        write_name_sidecar(&f, name).unwrap();
        assert_eq!(name_sidecar_path(&f), d.join("01A A_B_ _x___.hxpreset.name"));
        assert_eq!(read_name_sidecar(&f).as_deref(), Some(name));
        write_name_sidecar(&f, "  Café ★ \n").unwrap();
        assert_eq!(read_name_sidecar(&f).as_deref(), Some("Café ★"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_empty_or_invalid_or_missing_sidecar_reads_as_none() {
        let d = scratch("sidecar-b");
        let f = d.join("x.hxpreset");
        std::fs::write(&f, b"doc").unwrap();
        assert_eq!(read_name_sidecar(&f), None);
        std::fs::write(name_sidecar_path(&f), b"  \r\n ").unwrap();
        assert_eq!(read_name_sidecar(&f), None);
        std::fs::write(name_sidecar_path(&f), [0xff, 0xfe, b'a']).unwrap();
        assert_eq!(read_name_sidecar(&f), None);
        // Writing an empty name removes the sidecar rather than leaving a blank one.
        write_name_sidecar(&f, "Real").unwrap();
        let _ = write_name_sidecar(&f, " ");
        assert!(!name_sidecar_path(&f).exists());
        // Only the first 256 bytes are read.
        std::fs::write(name_sidecar_path(&f), "a".repeat(1000)).unwrap();
        assert_eq!(read_name_sidecar(&f).unwrap().len(), 256);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_sidecar_follows_a_rename_a_copy_and_a_delete() {
        let d = scratch("sidecar-c");
        let a = d.join("a.hxpreset");
        std::fs::write(&a, b"doc").unwrap();
        write_name_sidecar(&a, "A/B").unwrap();
        let b = d.join("b.hxpreset");
        rename_with_sidecar(&a, &b).unwrap();
        assert!(!name_sidecar_path(&a).exists());
        assert_eq!(read_name_sidecar(&b).as_deref(), Some("A/B"));
        let sub = d.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let c = copy_into(&b, &sub).unwrap();
        assert_eq!(read_name_sidecar(&c).as_deref(), Some("A/B"));
        assert_eq!(read_name_sidecar(&b).as_deref(), Some("A/B"));
        // A stale sidecar at the destination is not taken for the new file's.
        std::fs::write(name_sidecar_path(&sub.join("plain (2).hxpreset")), "Stale").unwrap();
        std::fs::write(d.join("plain.hxpreset"), b"x").unwrap();
        std::fs::write(sub.join("plain.hxpreset"), b"x").unwrap();
        let p = copy_into(&d.join("plain.hxpreset"), &sub).unwrap();
        assert!(p.ends_with("plain (2).hxpreset"));
        assert_eq!(read_name_sidecar(&p), None);
        #[cfg(not(windows))]
        {
            delete_file(&c).unwrap();
            assert!(!name_sidecar_path(&c).exists());
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn atomic_write_replaces_and_leaves_no_temp() {
        let d = scratch("atomic");
        let p = d.join("a.hlx");
        write_atomic(&p, b"one").unwrap();
        write_atomic(&p, b"two").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn unique_names_never_clash() {
        let d = scratch("unique");
        assert_eq!(unique_path(&d, "x.wav"), d.join("x.wav"));
        std::fs::write(d.join("x.wav"), b"").unwrap();
        assert_eq!(unique_path(&d, "x.wav"), d.join("x (2).wav"));
        std::fs::write(d.join("x (2).wav"), b"").unwrap();
        assert_eq!(unique_path(&d, "x.wav"), d.join("x (3).wav"));
        let src = d.join("x.wav");
        let sub = d.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        assert_eq!(copy_into(&src, &sub).unwrap(), sub.join("x.wav"));
        assert_eq!(copy_into(&src, &sub).unwrap(), sub.join("x (2).wav"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
