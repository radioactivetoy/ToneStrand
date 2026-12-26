//! The pedal's slot backups (`Pedal backups/`): listing them with their slot and date, and
//! writing one back (through the same confirm-and-back-up path as any other slot write).

use super::*;

/// One `.hxpreset` in the backup folder.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct BackupFile {
    pub path: PathBuf,
    /// The slot from the file name (zero-based), when it can be read.
    pub slot: Option<usize>,
    pub name: String,
    /// Unix seconds: from the file name when it has one, else the file's date.
    pub when: Option<u64>,
    /// Made by a write ("before overwrite") rather than by "Back up this setlist".
    pub before_write: bool,
    /// The setlist (zero-based) its name says it came from (" sl2"), when it says; the first setlist is not named.
    pub setlist: Option<i64>,
    /// The file's size in bytes.
    pub size: u64,
}

/// One IR kept in the backup folder's `IRs` folder: "003 Room.wav", or "003 Room - before overwrite <secs>.wav" when
/// it was kept before a slot was replaced or removed.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct IrBackup {
    pub path: PathBuf,
    /// The User IR slot (zero-based) its name starts with.
    pub slot: Option<i64>,
    pub name: String,
    pub when: Option<u64>,
    pub before_write: bool,
    pub size: u64,
}

/// The window's state: the files found and the slots picked for files whose own slot
/// can't be read.
pub(super) struct RestoreState {
    files: Vec<BackupFile>,
    asked: std::collections::BTreeMap<PathBuf, usize>,
    irs: Vec<IrBackup>,
    /// 0: presets, 1: IRs.
    tab: usize,
    /// A look at the folders or a tidy-up running on another thread, and where it reports.
    work: Option<Receiver<Work>>,
    /// The tidy-up panel, when open.
    tidy: Option<Tidy>,
    /// What the last tidy-up did.
    notice: Option<String>,
}

/// What a background job of the window found or did.
enum Work {
    Scanned(Vec<BackupFile>, Vec<IrBackup>),
    Tidied(usize, Vec<String>),
}

/// Per folder: the backup folder (or its `IRs` folder), whether these are IRs, and the file names to remove.
type TidyItems = Vec<(PathBuf, bool, Vec<String>)>;

/// A tidy-up the person is looking at: the rule picked and what it would remove (nothing goes until they say so).
struct Tidy {
    by_age: bool,
    per_slot: u32,
    days: u32,
    /// Per folder: the backup folder (or its IRs folder), whether these are IRs, and the file names.
    items: TidyItems,
    count: usize,
    bytes: u64,
}

/// Counts for the overview at the top of the window.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Overview {
    pub presets: usize,
    pub irs: usize,
    pub bytes: u64,
    pub oldest: Option<u64>,
    pub newest: Option<u64>,
    /// Copies made before a write (the ones a tidy-up may remove).
    pub automatic: usize,
}

pub(super) fn overview(files: &[BackupFile], irs: &[IrBackup]) -> Overview {
    let whens = files.iter().filter_map(|f| f.when).chain(irs.iter().filter_map(|f| f.when));
    let (oldest, newest) = whens
        .fold((None, None), |(lo, hi): (Option<u64>, Option<u64>), w| (Some(lo.map_or(w, |l| l.min(w))), Some(hi.map_or(w, |h| h.max(w)))));
    Overview {
        presets: files.len(),
        irs: irs.len(),
        bytes: files.iter().map(|f| f.size).chain(irs.iter().map(|f| f.size)).sum(),
        oldest,
        newest,
        automatic: files.iter().filter(|f| f.before_write).count() + irs.iter().filter(|f| f.before_write).count(),
    }
}

/// Where tidied-up files go.
fn gone_text() -> &'static str {
    if crate::files::HAS_RECYCLE_BIN {
        "go to the Recycle Bin"
    } else {
        "are deleted"
    }
}

/// "3.2 MB", "840 KB".
pub(super) fn size_text(bytes: u64) -> String {
    if bytes >= 10 << 20 {
        format!("{} MB", bytes >> 20)
    } else if bytes >= 1 << 20 {
        format!("{:.1} MB", bytes as f64 / (1 << 20) as f64)
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

/// Start looking at the backup folders on another thread.
fn start_scan(dirs: Vec<PathBuf>, ctx: &egui::Context) -> Receiver<Work> {
    let (tx, rx) = std::sync::mpsc::channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(Work::Scanned(scan_backup_dirs(&dirs), scan_ir_backups(&dirs)));
        ctx.request_repaint();
    });
    rx
}

/// What a tidy-up with this rule would remove from what the window lists, folder by folder.
fn tidy_items(
    files: &[BackupFile],
    irs: &[IrBackup],
    dirs: &[PathBuf],
    policy: crate::device::Retention,
    several: bool,
) -> (TidyItems, usize, u64) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let name = |p: &Path| p.file_name().and_then(|n| n.to_str()).map(str::to_owned);
    let (mut items, mut count, mut bytes) = (Vec::new(), 0, 0);
    for d in dirs {
        let ir_dir = d.join("IRs");
        for (dir, ir) in [(d, false), (&ir_dir, true)] {
            let here: Vec<(String, u64)> = if ir {
                irs.iter().filter(|f| f.path.parent() == Some(dir.as_path())).filter_map(|f| Some((name(&f.path)?, f.size))).collect()
            } else {
                files.iter().filter(|f| f.path.parent() == Some(dir.as_path())).filter_map(|f| Some((name(&f.path)?, f.size))).collect()
            };
            let names: Vec<String> = here.iter().map(|h| h.0.clone()).collect();
            let plan = crate::device::tidy_plan(&names, ir, now, policy, several);
            if plan.is_empty() {
                continue;
            }
            bytes += here.iter().filter(|h| plan.contains(&h.0)).map(|h| h.1).sum::<u64>();
            count += plan.len();
            items.push((dir.clone(), ir, plan));
        }
    }
    (items, count, bytes)
}

/// A slot label such as "01A" back to its zero-based index.
/// A preset's file name without the slot label it was saved with ("01A Name" gives "Name"); anything else as it is.
pub(super) fn strip_slot_label(stem: &str) -> &str {
    match stem.split_once(' ') {
        Some((a, b)) if parse_slot_label(a).is_some() => b,
        _ => stem,
    }
}

pub(super) fn parse_slot_label(label: &str) -> Option<usize> {
    crate::proto::parse_slot(label)
}

/// Read a backup's file name: "<slot> <name> - before overwrite <secs>.hxpreset" (made by
/// a write; after the time it may say the setlist, " sl2") or "<slot> <name>.hxpreset" (made by "Back up this setlist"). The slot is None when the
/// name doesn't start with one.
pub(super) fn parse_backup_name(file_name: &str) -> (Option<usize>, String, Option<u64>, bool) {
    let stem = file_name.rsplit_once('.').map_or(file_name, |(s, _)| s);
    let (slot, rest) = match stem.split_once(' ') {
        Some((a, b)) if parse_slot_label(a).is_some() => (parse_slot_label(a), b),
        _ => (None, stem),
    };
    if let Some((name, tail)) = rest.rsplit_once(" - before overwrite ") {
        // A second backup in the same second gets " (2)" added by `unique_path`.
        let secs = tail.split(' ').next().and_then(|s| s.parse::<u64>().ok());
        return (slot, name.to_owned(), secs, true);
    }
    (slot, rest.to_owned(), None, false)
}

/// The setlist a backup's file name says it came from: a write's backup ends " sl<n>" after the time (the first
/// setlist is not named, so a name with none says nothing).
pub(super) fn parse_backup_setlist(file_name: &str) -> Option<i64> {
    let stem = file_name.rsplit_once('.').map_or(file_name, |(s, _)| s);
    let (_, tail) = stem.rsplit_once(" - before overwrite ")?;
    tail.split(' ').find_map(|w| w.strip_prefix("sl")?.parse::<i64>().ok())
}

/// Read an IR backup's file name: the slot number it starts with (1 to 128), its name, and the time when it says one.
pub(super) fn parse_ir_backup_name(file_name: &str) -> (Option<i64>, String, Option<u64>, bool) {
    let stem = file_name.rsplit_once('.').map_or(file_name, |(s, _)| s);
    let (slot, rest) = match stem.split_once(' ') {
        Some((n, rest)) if n.len() == 3 && n.bytes().all(|b| b.is_ascii_digit()) => {
            (n.parse::<i64>().ok().filter(|n| (1..=crate::session::IR_SLOTS).contains(n)).map(|n| n - 1), rest)
        }
        _ => (None, stem),
    };
    if let Some((name, tail)) = rest.rsplit_once(" - before overwrite ") {
        let secs = tail.split(' ').next().and_then(|s| s.parse::<u64>().ok());
        return (slot, name.to_owned(), secs, true);
    }
    (slot, rest.to_owned(), None, false)
}

/// The IRs kept in the `IRs` folder of each backup folder, each file name once, newest first.
pub(super) fn scan_ir_backups(dirs: &[PathBuf]) -> Vec<IrBackup> {
    let mut out: Vec<IrBackup> = Vec::new();
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(d.join("IRs")) else { continue };
        for e in rd.flatten() {
            let path = e.path();
            if !path.is_file() || !path.extension().is_some_and(|x| x.eq_ignore_ascii_case("wav")) {
                continue;
            }
            if out.iter().any(|o| o.path.file_name() == path.file_name()) {
                continue;
            }
            let file = path.file_name().and_then(|s| s.to_str()).unwrap_or("").to_owned();
            let (slot, name, stamp, before_write) = parse_ir_backup_name(&file);
            let meta = e.metadata().ok();
            let size = meta.as_ref().map_or(0, |m| m.len());
            let modified =
                meta.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs());
            out.push(IrBackup { path, slot, name, when: stamp.or(modified), before_write, size });
        }
    }
    out.sort_by(|a, b| b.when.cmp(&a.when).then_with(|| a.path.cmp(&b.path)));
    out
}

/// "16 Nov 2026 14:03" for Unix seconds, in this computer's local time (the file names keep UTC).
pub(super) fn when_text(secs: u64) -> String {
    civil_text(crate::localtime::civil(secs))
}

/// "16 Nov 2026 14:03" for a calendar time.
fn civil_text((year, month, day, hour, minute): (i64, u32, u32, u32, u32)) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{day} {} {year} {hour:02}:{minute:02}", MONTHS[(month - 1) as usize])
}

/// The backups in a folder, newest first.
pub(super) fn scan_backups(dir: &Path) -> Vec<BackupFile> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return out };
    for e in rd.flatten() {
        let path = e.path();
        if !path.is_file() || !path.extension().is_some_and(|x| x.eq_ignore_ascii_case("hxpreset")) {
            continue;
        }
        let file = path.file_name().and_then(|s| s.to_str()).unwrap_or("").to_owned();
        let (slot, parsed, stamp, before_write) = parse_backup_name(&file);
        // The name kept next to the file is exact; the file name has lost the characters it cannot hold.
        let name = crate::files::read_name_sidecar(&path).unwrap_or(parsed);
        let meta = e.metadata().ok();
        let size = meta.as_ref().map_or(0, |m| m.len());
        let modified = meta.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs());
        let setlist = parse_backup_setlist(&file);
        out.push(BackupFile { path, slot, name, when: stamp.or(modified), before_write, setlist, size });
    }
    out.sort_by(|a, b| b.when.cmp(&a.when).then_with(|| a.path.cmp(&b.path)));
    out
}

/// The backups of several folders, each file name once (the first folder's copy wins), newest first.
pub(super) fn scan_backup_dirs(dirs: &[PathBuf]) -> Vec<BackupFile> {
    let mut out: Vec<BackupFile> = Vec::new();
    for d in dirs {
        for f in scan_backups(d) {
            if !out.iter().any(|o| o.path.file_name() == f.path.file_name()) {
                out.push(f);
            }
        }
    }
    out.sort_by(|a, b| b.when.cmp(&a.when).then_with(|| a.path.cmp(&b.path)));
    out
}

impl App {
    pub(super) fn open_restore(&mut self) {
        let dirs = self.backup_dirs();
        // The folders are read on another thread (thousands of files, or a OneDrive folder, would stall the window).
        let work = Some(start_scan(dirs, &self.scan.ctx));
        self.restore =
            Some(RestoreState { files: Vec::new(), asked: Default::default(), irs: Vec::new(), tab: 0, work, tidy: None, notice: None });
    }

    /// What will happen when a preset is written into `slot`: what is replaced, what is kept first and where, and
    /// how long older copies stay (the person's setting). Shown in the confirmation of every preset write.
    pub(super) fn write_preview(&self, slot: usize, now: &str) -> String {
        let dir = self.backup_dir();
        let keep = match self.settings.backup_retention() {
            crate::device::Retention::Everything => "every copy is kept".to_owned(),
            crate::device::Retention::PerSlot(n) => format!("the newest {n} of each slot are kept, older ones {}", gone_text()),
            crate::device::Retention::Days(n) => {
                format!("copies from the last {n} days are kept (and each slot's newest), older ones {}", gone_text())
            }
        };
        let first = if now.trim().is_empty() {
            format!("Nothing to back up: {} is empty.", slot_label(slot))
        } else {
            format!(
                "First, \"{now}\" is kept as \"{} {} - before overwrite ….hxpreset\" in {} (if an identical copy is already kept, it is reused).",
                slot_label(slot),
                device::sanitize(now),
                dir.display()
            )
        };
        format!("{first}\nThen {} is overwritten.\nOlder copies: {keep}.", slot_label(slot))
    }

    /// Put a kept IR back: the IR window opens with it in the slot it came from (changeable), showing what is there
    /// now, and asks about NAM captures, as for any file sent to the pedal. Nothing is written until it is confirmed.
    fn restore_ir_backup(&mut self, f: &IrBackup) {
        let loaded = match crate::irs::load_file(&f.path, self.nam_opts()) {
            Ok(l) => l,
            Err(e) => return self.note(LogLevel::Bad, format!("Cannot read {}: {e}", f.path.display())),
        };
        let nam = crate::irs::is_nam_capture(&loaded.audio);
        let Some(slot) = f.slot else { return self.note(LogLevel::Bad, "That file's name doesn't say which slot it came from.") };
        let name = crate::irs::clean_name(&f.name);
        let file = f.path.file_name().and_then(|s| s.to_str()).unwrap_or("?").to_owned();
        let row = IrPlanRow { file, name, audio: loaded.audio, slot, nam, notes: loaded.notes.join(", ") };
        self.ir_plan = Some(IrPlan { rows: vec![row], problems: Vec::new(), firmware_ok: crate::nam::enabled() });
        // The window shows what each slot holds now; it needs the pedal's list.
        if self.irs.is_none() {
            self.send(Cmd::ListIrs);
        }
    }

    /// Ask to write a backup back into a slot of the shown setlist. The write itself keeps
    /// the slot's current preset first and goes through the usual confirmation.
    fn restore_to(&mut self, file: &BackupFile, slot: usize) {
        let bytes = match crate::files::read_capped(&file.path, crate::files::MAX_PRESET_FILE) {
            Ok(b) => b,
            Err(e) => return self.note(LogLevel::Bad, format!("Cannot read {}: {e}", file.path.display())),
        };
        let doc = match DevicePreset::parse(&bytes).and_then(|p| p.encode_checked()) {
            Ok(d) => d,
            Err(e) => return self.note(LogLevel::Bad, format!("{} is not a usable preset: {e}", file.path.display())),
        };
        let now = self.presets.get(slot).cloned().unwrap_or_default();
        let setlist_name = self.setlists.get(self.setlist as usize).cloned().filter(|_| self.setlists.len() > 1);
        let into = match setlist_name {
            Some(s) => format!("{} in {s}", slot_label(slot)),
            None => slot_label(slot),
        };
        let from = file.when.map(|w| format!(" saved {}", when_text(w))).unwrap_or_default();
        // A backup made from another setlist goes where it is asked to, but not without saying so.
        let other = match file.setlist {
            Some(sl) if sl != self.setlist => {
                let name = |i: i64| self.setlists.get(i as usize).cloned().unwrap_or_else(|| format!("setlist {}", i + 1));
                format!("\n\nNote: this backup was made from {}, and it is being written into {}.", name(sl), name(self.setlist))
            }
            None if file.before_write && self.setlist > 0 => {
                format!(
                    "\n\nNote: a backup with no setlist in its name comes from the first setlist; it is being written into {}.",
                    self.setlists.get(self.setlist as usize).cloned().unwrap_or_else(|| format!("setlist {}", self.setlist + 1))
                )
            }
            _ => String::new(),
        };
        let preview = self.write_preview(slot, &now);
        self.confirm = Some((
            format!("Write back \"{}\"{from} into {into} (now \"{now}\")?\n\n{preview}{other}", file.name),
            Cmd::WriteSlot { setlist: self.setlist, index: slot as i64, name: file.name.clone(), doc, backup: self.backup_dir() },
        ));
    }
}

/// The rule a tidy-up panel has picked.
fn rule_of(t: &Tidy) -> crate::device::Retention {
    if t.by_age {
        crate::device::Retention::Days(t.days.max(1))
    } else {
        crate::device::Retention::PerSlot(t.per_slot.max(1))
    }
}

/// The overview at the top of the restore window: how much is kept, how old, and a tidy-up that shows what it would
/// remove before anything is removed.
#[allow(clippy::too_many_arguments)]
fn overview_ui(
    ui: &mut egui::Ui,
    st: &mut RestoreState,
    dir: &Path,
    busy: bool,
    tidy_open: &mut bool,
    tidy_go: &mut Option<TidyItems>,
    dirs: &[PathBuf],
    several: bool,
    connected: bool,
) {
    let o = overview(&st.files, &st.irs);
    theme::card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            if busy && st.files.is_empty() && st.irs.is_empty() {
                ui.label(RichText::new("Looking at the backup folder...").color(muted()));
                return;
            }
            let span = match (o.oldest, o.newest) {
                (Some(a), Some(b)) => format!(" · oldest {} · newest {}", when_text(a), when_text(b)),
                _ => String::new(),
            };
            ui.label(
                RichText::new(format!(
                    "{} preset{} · {} IR{} · {}{span}",
                    o.presets,
                    if o.presets == 1 { "" } else { "s" },
                    o.irs,
                    if o.irs == 1 { "" } else { "s" },
                    size_text(o.bytes)
                ))
                .strong(),
            );
            if busy {
                ui.label(RichText::new("Looking...").small().color(accent()));
            }
        });
        let onedrive = dir.to_string_lossy().to_ascii_lowercase().contains("onedrive");
        if onedrive {
            ui.label(
                RichText::new("This folder is in OneDrive: it can be slow to read, and files kept \"online only\" are never tidied up.")
                    .small()
                    .color(muted()),
            );
        }
        if let Some(n) = &st.notice {
            ui.label(RichText::new(n).small().color(accent()));
        }
        if let Some(t) = st.tidy.as_mut() {
            ui.separator();
            let mut changed = false;
            ui.horizontal_wrapped(|ui| {
            ui.label("Keep");
            if let Some(i) = theme::segmented(ui, &["the newest of each slot", "the last few days"], usize::from(t.by_age)) {
                t.by_age = i == 1;
                changed = true;
            }
            if t.by_age {
                changed |= ui.add(egui::DragValue::new(&mut t.days).range(1..=3650).suffix(" days")).changed();
            } else {
                let unit = if t.per_slot == 1 { " copy" } else { " copies" };
                changed |= ui.add(egui::DragValue::new(&mut t.per_slot).range(1..=100).suffix(unit)).changed();
            }
            theme::help(
                ui,
                "Only the copies ToneStrand made by itself before a write (\"before overwrite\") are ever removed, and each slot's newest always stays. Your own files, presets saved with \"Back up this setlist\" and anything with another name are never touched.",
            );
        });
            if changed {
                (t.items, t.count, t.bytes) = tidy_items(&st.files, &st.irs, dirs, rule_of(t), several);
            }
            let mut close = false;
            ui.horizontal_wrapped(|ui| {
                if t.count == 0 {
                    let why = if several && !connected {
                        " Connect the pedal, so ToneStrand knows how many setlists it has: copies from the first setlist can't be told apart without that."
                    } else {
                        ""
                    };
                    ui.label(RichText::new(format!("Nothing to tidy up with this rule.{why}")).color(muted()));
                } else {
                    ui.label(format!(
                        "{} file{} ({}) would {}.",
                        t.count,
                        if t.count == 1 { "" } else { "s" },
                        size_text(t.bytes),
                        if crate::files::HAS_RECYCLE_BIN { "go to the Recycle Bin" } else { "be deleted for good" }
                    ));
                    if ui.add_enabled(!busy, egui::Button::new(format!("Remove {}", t.count))).clicked() {
                        *tidy_go = Some(std::mem::take(&mut t.items));
                    }
                }
                if ui.button("Close").clicked() {
                    close = true;
                }
            });
            if close {
                st.tidy = None;
            }
        } else if o.automatic > 0 {
            ui.horizontal(|ui| {
                if ui.add_enabled(!busy, egui::Button::new("Tidy up...")).clicked() {
                    *tidy_open = true;
                }
                ui.label(RichText::new(format!("{} are copies made before a write", o.automatic)).small().color(muted()));
            });
        }
    });
    ui.add_space(6.0);
}

impl App {
    /// "Restore from a backup": the files in `Pedal backups`, each with a "Write back".
    pub(super) fn restore_window(&mut self, ctx: &egui::Context) {
        let Some(mut st) = self.restore.take() else { return };
        // Take what the background job found or did.
        let mut again = false;
        if let Some(rx) = &st.work {
            match rx.try_recv() {
                Ok(Work::Scanned(files, irs)) => {
                    st.files = files;
                    st.irs = irs;
                    st.work = None;
                }
                Ok(Work::Tidied(gone, left)) => {
                    st.notice = Some(if left.is_empty() {
                        format!(
                            "Tidied up: {gone} file{} {}.",
                            if gone == 1 { "" } else { "s" },
                            gone_text().replace("are ", "").replace("go to", "moved to")
                        )
                    } else {
                        format!("Tidied up: {gone} done, {} left where they were ({}).", left.len(), left[0])
                    });
                    st.work = None;
                    again = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(150)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => st.work = None,
            }
        }
        let busy = st.work.is_some();
        let mut open = true;
        let mut tidy_open = false;
        let mut tidy_go: Option<TidyItems> = None;
        let several = self.setlists.len() != 1;
        let current_rule = self.settings.backup_retention();
        let mut pick: Option<(BackupFile, usize)> = None;
        let mut pick_ir: Option<IrBackup> = None;
        let mut rescan = false;
        let slots = self.presets.len();
        let connected = self.connected.is_some();
        let dir = self.backup_dir();
        let dirs = self.backup_dirs();
        let warn = self.storage_warning();
        egui::Window::new("Restore from a backup")
            .open(&mut open)
            .collapsible(false)
            .default_width(560.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                if warn {
                    self.storage_card(ui);
                }
                overview_ui(ui, &mut st, &dir, busy, &mut tidy_open, &mut tidy_go, &dirs, several, connected);
                if !connected {
                    ui.label(RichText::new("Connect your pedal to write a backup back into a slot.").small().color(muted()));
                }
                if let Some(t) = theme::segmented(ui, &["Presets", "IRs"], st.tab) {
                    st.tab = t;
                }
                ui.add_space(4.0);
                if st.tab == 1 {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("IRs kept before a slot was replaced or removed, and from a whole-pedal backup").color(muted()));
                        theme::help(
                            ui,
                            &format!(
                                "These files are in the IRs folder of {}.\nRestoring one opens the usual IR window, with the slot it came from filled in. You see what is in that slot now, can pick another, and nothing is written until you confirm; the slot's current IR is backed up first.",
                                dir.display()
                            ),
                        );
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Look again").clicked() {
                            rescan = true;
                        }
                    });
                    ui.add_space(4.0);
                    if st.irs.is_empty() {
                        ui.label(RichText::new("No IR backups yet. One is made each time an IR slot is replaced or removed.").color(muted()));
                    }
                    egui::ScrollArea::vertical().max_height(360.0).auto_shrink([true, true]).show(ui, |ui| {
                        for f in &st.irs {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(f.slot.map(|s| format!("{:03}", s + 1)).unwrap_or_else(|| "???".into())).monospace().color(accent()));
                                ui.label(RichText::new(&f.name).strong());
                                if f.before_write {
                                    theme::pill(ui, "before a change", muted());
                                }
                                if let Some(w) = f.when {
                                    ui.label(RichText::new(when_text(w)).small().color(muted()));
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let go = ui.add_enabled(connected && f.slot.is_some(), egui::Button::new("Restore..."));
                                    let go = go.on_disabled_hover_text(if connected { "The file name doesn't say a slot" } else { "Connect to a pedal first" });
                                    if go.clicked() {
                                        pick_ir = Some(f.clone());
                                    }
                                });
                            });
                        }
                    });
                    return;
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Presets kept before a write, and from \"Back up this setlist\"").color(muted()));
                    theme::help(
                        ui,
                        &format!(
                            "These files are in {}.\nWriting one back replaces whatever is in the slot now; the slot's current preset is backed up first.\nIt is written into the setlist shown in the pedal list.",
                            dir.display()
                        ),
                    );
                });
                ui.horizontal(|ui| {
                    if ui.button("Look again").clicked() {
                        rescan = true;
                    }
                    if !cfg!(target_os = "android") && ui.button("Show folder").clicked() {
                        crate::folders::open_in_explorer(&dir);
                    }
                });
                ui.add_space(4.0);
                if st.files.is_empty() {
                    ui.label(RichText::new("No backups yet. One is made each time a slot is written over.").color(muted()));
                }
                egui::ScrollArea::vertical().max_height(360.0).auto_shrink([true, true]).show(ui, |ui| {
                    for f in &st.files {
                        let own = f.slot.filter(|s| *s < slots);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(f.slot.map(slot_label).unwrap_or_else(|| "???".into())).monospace().color(accent()));
                            ui.label(RichText::new(&f.name).strong());
                            if f.before_write {
                                theme::pill(ui, "before a write", muted());
                            }
                            if let Some(sl) = f.setlist {
                                theme::pill(ui, &format!("setlist {}", sl + 1), blue());
                            }
                            if let Some(w) = f.when {
                                ui.label(RichText::new(when_text(w)).small().color(muted()));
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let target = own.or_else(|| st.asked.get(&f.path).copied());
                                let label = target.map(|s| format!("Write back to {}", slot_label(s))).unwrap_or_else(|| "Write back".into());
                                let go = ui.add_enabled(connected && target.is_some(), egui::Button::new(label));
                                let go = go.on_disabled_hover_text(if connected { "Pick a slot first" } else { "Connect to a pedal first" });
                                if go.clicked() {
                                    if let Some(t) = target {
                                        pick = Some((f.clone(), t));
                                    }
                                }
                                if own.is_none() && connected {
                                    // The file name doesn't say which slot it came from: ask.
                                    let cur = st.asked.get(&f.path).copied();
                                    egui::ComboBox::from_id_salt(("restore-slot", &f.path))
                                        .width(70.0)
                                        .selected_text(cur.map(slot_label).unwrap_or_else(|| "Slot".into()))
                                        .show_ui(ui, |ui| {
                                            for s in 0..slots {
                                                if ui.selectable_label(cur == Some(s), slot_label(s)).clicked() {
                                                    st.asked.insert(f.path.clone(), s);
                                                }
                                            }
                                        });
                                }
                            });
                        });
                    }
                });
            });
        if tidy_open && st.tidy.is_none() {
            let (by_age, per_slot, days) = match current_rule {
                crate::device::Retention::Days(n) => (true, 10, n),
                crate::device::Retention::PerSlot(n) => (false, n, 30),
                crate::device::Retention::Everything => (false, 10, 30),
            };
            let mut t = Tidy { by_age, per_slot, days, items: Vec::new(), count: 0, bytes: 0 };
            (t.items, t.count, t.bytes) = tidy_items(&st.files, &st.irs, &dirs, rule_of(&t), several);
            st.tidy = Some(t);
        }
        if let Some(items) = tidy_go {
            // The person saw the list and said yes: remove on another thread, then look again.
            let (tx, rx) = std::sync::mpsc::channel();
            let wake = self.scan.ctx.clone();
            std::thread::spawn(move || {
                let (mut gone, mut left) = (0, Vec::new());
                for (dir, ir, names) in items {
                    let (g, l) = crate::device::tidy_remove(&dir, &names, ir);
                    gone += g;
                    left.extend(l);
                }
                let _ = tx.send(Work::Tidied(gone, left));
                wake.request_repaint();
            });
            st.work = Some(rx);
            st.tidy = None;
        }
        if rescan || again {
            st.work = Some(start_scan(dirs.clone(), &self.scan.ctx));
        }
        if let Some(f) = pick_ir {
            self.restore_ir_backup(&f);
            open = false;
        }
        if let Some((f, slot)) = pick {
            self.restore_to(&f, slot);
            open = false;
        }
        if open {
            self.restore = Some(st);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_labels_parse_back() {
        for i in 0..126 {
            assert_eq!(parse_slot_label(&slot_label(i)), Some(i));
        }
        assert_eq!(parse_slot_label("00A"), None);
        assert_eq!(parse_slot_label("01D"), None, "an HX Stomp has no D presets");
        assert_eq!(parse_slot_label("1A"), None);
    }

    #[test]
    fn ir_backup_names_are_read() {
        let (slot, name, when, before) = parse_ir_backup_name("003 Room - before overwrite 1763300000.wav");
        assert_eq!((slot, name.as_str(), when, before), (Some(2), "Room", Some(1763300000), true));
        let (slot, name, when, before) = parse_ir_backup_name("128 Big Hall.wav");
        assert_eq!((slot, name.as_str(), when, before), (Some(127), "Big Hall", None, false));
        // Not a slot number: 000, 129, or no number at all.
        for f in ["000 X.wav", "129 X.wav", "room.wav"] {
            assert_eq!(parse_ir_backup_name(f).0, None, "{f}");
        }
    }

    #[test]
    fn ir_backups_are_listed_from_the_irs_folders_once() {
        let d = std::env::temp_dir().join(format!("tonestrand-ir-backups-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (a, b) = (d.join("a"), d.join("b"));
        for x in [&a, &b] {
            std::fs::create_dir_all(x.join("IRs")).unwrap();
        }
        std::fs::write(a.join("IRs/001 One - before overwrite 200.wav"), "x").unwrap();
        std::fs::write(b.join("IRs/001 One - before overwrite 200.wav"), "y").unwrap();
        std::fs::write(b.join("IRs/002 Two - before overwrite 300.wav"), "y").unwrap();
        std::fs::write(b.join("IRs/notes.txt"), "y").unwrap();
        let list = scan_ir_backups(&[a.clone(), b]);
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].slot, list[0].name.as_str()), (Some(1), "Two"));
        assert_eq!(list[1].path, a.join("IRs/001 One - before overwrite 200.wav"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_backups_setlist_is_read_from_its_name() {
        assert_eq!(parse_backup_setlist("01A Lead - before overwrite 1763300000 sl2.hxpreset"), Some(2));
        assert_eq!(parse_backup_setlist("01A Lead - before overwrite 1763300000 sl2 (2).hxpreset"), Some(2));
        assert_eq!(parse_backup_setlist("01A Lead - before overwrite 1763300000.hxpreset"), None);
        assert_eq!(parse_backup_setlist("01A Lead.hxpreset"), None);
    }

    #[test]
    fn backup_names_are_read() {
        let (slot, name, when, before) = parse_backup_name("03B Clean - Dry - before overwrite 1763300000.hxpreset");
        assert_eq!((slot, name.as_str(), when, before), (Some(7), "Clean - Dry", Some(1763300000), true));
        // The setlist and a same-second number come after the time.
        for file in ["01A Lead - before overwrite 1763300000 sl2.hxpreset", "01A Lead - before overwrite 1763300000 sl2 (2).hxpreset"] {
            let (slot, name, when, before) = parse_backup_name(file);
            assert_eq!((slot, name.as_str(), when, before), (Some(0), "Lead", Some(1763300000), true));
        }
        let (slot, name, when, before) = parse_backup_name("01A Lead (2).hxpreset");
        assert_eq!((slot, name.as_str(), when, before), (Some(0), "Lead (2)", None, false));
        let (slot, name, _, _) = parse_backup_name("My preset.hxpreset");
        assert_eq!((slot, name.as_str()), (None, "My preset"));
    }

    #[test]
    fn backups_listed_from_both_folders_once() {
        let d = std::env::temp_dir().join(format!("tonestrand-backups-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (a, b) = (d.join("a"), d.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("01A One - before overwrite 200.hxpreset"), "a").unwrap();
        std::fs::write(b.join("01A One - before overwrite 200.hxpreset"), "b").unwrap();
        std::fs::write(b.join("02A Two - before overwrite 300.hxpreset"), "b").unwrap();
        let list = scan_backup_dirs(&[a.clone(), b]);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "Two");
        assert_eq!(list[1].path, a.join("01A One - before overwrite 200.hxpreset"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_kept_name_beats_the_file_name_and_a_bad_one_falls_back() {
        let d = std::env::temp_dir().join(format!("tonestrand-backup-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let (a, b, c) =
            (d.join("01A A_B_ _x___ - before overwrite 100.hxpreset"), d.join("02A Two.hxpreset"), d.join("03A Three.hxpreset"));
        for f in [&a, &b, &c] {
            std::fs::write(f, "x").unwrap();
        }
        crate::files::write_name_sidecar(&a, "A/B: \"x\"?*").unwrap();
        std::fs::write(crate::files::name_sidecar_path(&b), [0xff, 0xfe]).unwrap();
        std::fs::write(crate::files::name_sidecar_path(&c), "  ").unwrap();
        let list = scan_backups(&d);
        let name_of = |p: &PathBuf| list.iter().find(|f| &f.path == p).unwrap().name.clone();
        assert_eq!(name_of(&a), "A/B: \"x\"?*");
        assert_eq!(name_of(&b), "Two");
        assert_eq!(name_of(&c), "Three");
        // The sidecars are not listed as backups of their own.
        assert_eq!(list.len(), 3);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn library_follows_storage() {
        use crate::platform::Storage;
        let private = Path::new("/p");
        assert_eq!(library_for(&Storage::Shared("/s".into()), private), (PathBuf::from("/s"), false));
        assert_eq!(library_for(&Storage::Unknown, private), (PathBuf::from("/p"), false));
        assert_eq!(library_for(&Storage::Private, private), (PathBuf::from("/p"), true));
        assert_eq!(library_for(&Storage::Refused, private), (PathBuf::from("/p"), true));
    }

    #[test]
    fn dates_read_plainly() {
        assert_eq!(civil_text(crate::files::civil(0)), "1 Jan 1970 00:00");
        assert_eq!(crate::files::stamp_text(1_763_300_000), "2025-11-16 1333");
        assert_eq!(civil_text(crate::files::civil(1_763_300_000)), "16 Nov 2025 13:33");
        assert_eq!(civil_text(crate::files::civil(951_782_400 + 3600 + 120)), "29 Feb 2000 01:02");
        assert!(!when_text(1_763_300_000).contains("UTC"), "shown in the computer's own time, with no zone name");
    }

    fn file(path: &str, when: u64, before_write: bool, size: u64) -> BackupFile {
        BackupFile { path: PathBuf::from(path), slot: Some(0), name: "Lead".into(), when: Some(when), before_write, setlist: None, size }
    }

    #[test]
    fn the_overview_counts_sizes_and_dates() {
        assert_eq!(overview(&[], &[]), Overview::default());
        let files =
            vec![file("/b/01A Lead - before overwrite 200.hxpreset", 200, true, 1000), file("/b/01A Lead.hxpreset", 500, false, 2000)];
        let irs = vec![IrBackup {
            path: "/b/IRs/001 Room.wav".into(),
            slot: Some(0),
            name: "Room".into(),
            when: Some(100),
            before_write: true,
            size: 5000,
        }];
        let o = overview(&files, &irs);
        assert_eq!((o.presets, o.irs, o.bytes, o.automatic), (2, 1, 8000, 2));
        assert_eq!((o.oldest, o.newest), (Some(100), Some(500)));
    }

    #[test]
    fn sizes_read_plainly() {
        assert_eq!(size_text(0), "0 KB");
        assert_eq!(size_text(1500), "2 KB");
        assert_eq!(size_text(3 << 20), "3.0 MB");
        assert_eq!(size_text(40 << 20), "40 MB");
    }

    #[test]
    fn a_tidy_lists_only_old_automatic_copies_per_folder() {
        let dir = PathBuf::from("/backups");
        let f = |secs: u64| file(&format!("/backups/01A Lead - before overwrite {secs}.hxpreset"), secs, true, 100);
        let mine = file("/backups/01A Mine.hxpreset", 1, false, 100);
        let files = vec![f(1_700_000_003), f(1_700_000_002), f(1_700_000_001), mine];
        let (items, count, bytes) = tidy_items(&files, &[], std::slice::from_ref(&dir), crate::device::Retention::PerSlot(1), false);
        assert_eq!((count, bytes), (2, 200));
        assert_eq!(items.len(), 1);
        assert_eq!((&items[0].0, items[0].1), (&dir, false));
        assert!(!items[0].2.iter().any(|n| n.contains("Mine")));
        assert!(!items[0].2.iter().any(|n| n.contains("1700000003")), "the newest stays");
        let (none, ..) = tidy_items(&files, &[], &[dir], crate::device::Retention::Everything, false);
        assert!(none.is_empty());
    }
}
