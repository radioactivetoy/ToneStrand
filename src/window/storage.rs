//! Library, backup and tone folders, the shared-storage follow-up, scanning the library.

use super::*;

impl App {
    /// Where the IR and NAM library lives.
    pub(super) fn tone_dir(&self) -> PathBuf {
        // For checks: look at another folder without changing the person's setting.
        if let Some(d) = std::env::var_os("TONESTRAND_TONES") {
            return PathBuf::from(d);
        }
        self.settings.tone_library.clone().map(PathBuf::from).unwrap_or_else(|| self.library_dir.join("IRs and NAM"))
    }

    pub(super) fn scan_tones(&mut self) {
        let dir = self.tone_dir();
        if self.tones.root != dir {
            self.tones = crate::tonelib::ToneLib::new(dir);
        }
        let opts = self.nam_opts();
        self.start_tones_scan(opts);
    }

    /// Look at the IR and NAM folder: in the background, or here and now for a picture (`--screenshot`).
    pub(super) fn start_tones_scan(&mut self, opts: crate::nam::Options) {
        if self.screenshot.is_some() {
            self.tones.scan(opts);
        } else {
            let ctx = self.scan.ctx.clone();
            self.tones.start_scan(opts, &ctx);
        }
    }

    /// Where a slot or IR is kept before the pedal writes over it (sent with each write).
    pub(super) fn backup_dir(&self) -> PathBuf {
        self.library_dir.join("Pedal backups")
    }

    /// The folders holding pedal backups: the library's first, then the private one and the last
    /// shared one when they are other folders that exist.
    pub(super) fn backup_dirs(&self) -> Vec<PathBuf> {
        let mut dirs = vec![self.backup_dir()];
        for base in self.private_library.iter().chain(self.last_shared.iter()) {
            let d = base.join("Pedal backups");
            if !dirs.contains(&d) && std::fs::read_dir(&d).is_ok() {
                dirs.push(d);
            }
        }
        dirs
    }

    /// The storage state, except that a shared folder that failed its write test counts as refused.
    pub(super) fn effective_storage(&self) -> crate::platform::Storage {
        use crate::platform::Storage;
        match crate::platform::storage() {
            Storage::Shared(d) if self.shared_failed.as_ref() == Some(&d) => Storage::Refused,
            s => s,
        }
    }

    /// Android: whether backups are only kept inside the app (no shared folder).
    pub(super) fn storage_warning(&self) -> bool {
        cfg!(target_os = "android") && self.private_library.as_ref().is_some_and(|p| library_for(&self.effective_storage(), p).1)
    }

    /// Android, at the start of a frame: follow the storage state. A usable shared folder gets a
    /// background copy of what it lacks and becomes the library at once; when it goes away, back
    /// to the private one.
    pub(super) fn follow_storage(&mut self, ctx: &egui::Context) {
        use crate::platform::Storage;
        let Some(private) = self.private_library.clone() else { return };
        self.poll_copy(ctx);
        let live = crate::platform::storage();
        if live == Storage::Unknown {
            return;
        }
        // Any storage report (also the same value again, after a permission answer) earns the
        // shared folder another write test.
        let epoch = crate::platform::storage_epoch();
        if epoch != self.storage_epoch {
            self.storage_epoch = epoch;
            self.shared_failed = None;
        }
        if !matches!(live, Storage::Shared(_)) {
            // Regaining the shared folder copies again.
            self.copied_for = None;
        }
        if let Storage::Shared(d) = self.effective_storage() {
            if self.copied_for.as_ref() != Some(&d) {
                if self.copy_job.is_some() {
                    return;
                }
                match check_writable(&d) {
                    Ok(()) => {
                        self.copied_for = Some(d.clone());
                        self.last_shared = Some(d.clone());
                        let (tx, rx) = channel();
                        let from = private.clone();
                        std::thread::spawn(move || {
                            let _ = tx.send(crate::files::copy_missing_report(&from, &d, &crate::platform::is_cache_path));
                        });
                        self.copy_job = Some(rx);
                    }
                    Err(e) => {
                        self.note(LogLevel::Bad, format!("Cannot use {}: {e}", d.display()));
                        self.shared_failed = Some(d);
                    }
                }
            }
        }
        let (dir, _) = library_for(&self.effective_storage(), &private);
        if dir != self.library_dir {
            self.library_dir = dir.clone();
            self.lib = Library::new(dir);
            self.scan_library();
            self.scan_tones();
        }
    }

    /// Collect the background copy into the shared folder, when it is done.
    fn poll_copy(&mut self, ctx: &egui::Context) {
        use std::sync::mpsc::TryRecvError;
        let Some(rx) = &self.copy_job else { return };
        match rx.try_recv() {
            Ok(rep) => {
                self.copy_job = None;
                if rep.copied > 0 {
                    self.note(LogLevel::Good, format!("Copied {} files into Documents/ToneStrand", rep.copied));
                }
                if !rep.failed.is_empty() {
                    self.note(LogLevel::Bad, format!("Could not copy {} files", rep.failed.len()));
                    for (p, why) in rep.failed.iter().take(20) {
                        self.note(LogLevel::Info, format!("{}: {why}", p.display()));
                    }
                }
                self.scan_library();
                self.scan_tones();
            }
            Err(TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(300)),
            Err(TryRecvError::Disconnected) => {
                self.copy_job = None;
                self.note(LogLevel::Bad, "Copying into Documents/ToneStrand stopped unexpectedly");
                self.scan_library();
                self.scan_tones();
            }
        }
    }

    /// The warning card with its button (Android, no shared folder).
    pub(super) fn storage_card(&self, ui: &mut egui::Ui) {
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label("Backups are only kept inside the app and are lost if it is uninstalled. Allow storage access to keep them in Documents/ToneStrand.");
            if ui.add(egui::Button::new("Allow storage access").min_size(egui::vec2(0.0, 32.0))).clicked() {
                crate::platform::request_storage_permission();
            }
        });
    }

    /// Read the library folder again. The reading (every preset is parsed) happens on another thread; the page keeps
    /// showing the old list, with "Scanning...", until `poll_scan` takes the result. A pending result for an older
    /// call is dropped. Pictures (`--screenshot`) read here and now, so they stay the same every time.
    pub(super) fn scan_library(&mut self) {
        self.lib.skip = vec![self.tone_dir(), self.backup_dir(), self.library_dir.join("Self-test backups")];
        let job = ScanJob {
            gen: self.scan.begin(),
            root: self.lib.root.clone(),
            skip: self.lib.skip.clone(),
            top: self.library_dir.clone(),
            cat: self.catalog.clone(),
            cache: self.scan.cache.clone(),
        };
        self.scan.last_check = Instant::now();
        if self.screenshot.is_some() {
            self.finish_scan(job.run());
            return;
        }
        self.lib.scanning = true;
        let (tx, ctx) = (self.scan.tx.clone(), self.scan.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(job.run());
            ctx.request_repaint();
        });
    }

    /// Start of each frame: take the library scan that finished, if it is the newest one asked for.
    pub(super) fn poll_scan(&mut self) {
        if let Some(done) = self.scan.take_current() {
            self.finish_scan(done);
        }
    }

    fn finish_scan(&mut self, done: ScanDone) {
        // A scan of a folder that is no longer the library (it was changed meanwhile) shows nothing.
        if done.root != self.lib.root {
            return;
        }
        self.lib.apply(done.found);
        self.lib.scanning = false;
        if let Some(n) = self.lib.notice.take() {
            self.note(LogLevel::Bad, n);
        }
        self.library = done.top_files;
        self.scan.seen = Some(done.seen);
    }

    /// While the Library page is open, notice files and folders changed by hand in the library folder: every couple of
    /// seconds a thread takes a cheap fingerprint (names, sizes, dates); when it differs from the one the last scan saw,
    /// the library is read again.
    pub(super) fn watch_library(&mut self, ctx: &egui::Context) {
        const EVERY: Duration = Duration::from_secs(2);
        if self.screenshot.is_some() || self.view != View::Library {
            return;
        }
        ctx.request_repaint_after(EVERY);
        if let Ok((root, fp)) = self.scan.watch_rx.try_recv() {
            self.scan.checking = false;
            if root == self.lib.root && !self.lib.scanning && self.scan.seen.is_some_and(|s| s != fp) {
                self.scan_library();
            }
        }
        if self.scan.checking || self.lib.scanning || self.scan.last_check.elapsed() < EVERY {
            return;
        }
        self.scan.checking = true;
        self.scan.last_check = Instant::now();
        let (root, skip, tx, ctx) = (self.lib.root.clone(), self.lib.skip.clone(), self.scan.watch_tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let fp = library::fingerprint(&root, &skip);
            let _ = tx.send((root, fp));
            ctx.request_repaint();
        });
    }

    pub(super) fn default_library_dir() -> PathBuf {
        let docs = dirs::document_dir().unwrap_or_else(|| PathBuf::from("."));
        docs.join("ToneStrand Presets")
    }

    /// Point the library at another folder (None = the usual one in Documents).
    pub(super) fn set_library_dir(&mut self, dir: Option<PathBuf>) {
        let d = dir.clone().unwrap_or_else(Self::default_library_dir);
        let _ = std::fs::create_dir_all(&d);
        self.settings.library = dir.map(|d| d.to_string_lossy().into_owned());
        self.settings.save();
        self.library_dir = d.clone();
        self.lib = Library::new(d.clone());
        self.scan_library();
        self.note(LogLevel::Good, format!("Library folder: {}", d.display()));
    }

    /// Choose the effects list again: HX Edit's files (custom folder or the usual place) when
    /// found and not older than the built-in list, else the list built into ToneStrand.
    pub(super) fn reload_catalog(&mut self) {
        self.catalog = crate::catalog::load_best(self.settings.hx_edit.as_deref()).map(Arc::new);
        self.catalog_why = catalog_why(self.catalog.as_deref(), self.settings.hx_edit.as_deref());
        // The cards show effect names and colours from the list: read every file again.
        self.scan.cache.clear();
        self.scan_library();
        match self.catalog.as_ref().map(|c| c.source().clone()) {
            Some(crate::catalog::CatalogSource::HxEdit(dir)) => {
                self.note(LogLevel::Good, format!("Using HX Edit's effects list ({}).", dir.display()));
            }
            Some(crate::catalog::CatalogSource::Builtin { hx_edit_version }) => {
                let msg = match self.catalog_why.unwrap_or(BuiltinWhy::NotInstalled) {
                    BuiltinWhy::FolderHasNoFiles => {
                        format!("That folder has no HX Edit files; using the list built into ToneStrand (HX Edit {hx_edit_version}).")
                    }
                    BuiltinWhy::FolderOlder => format!(
                        "The list built into ToneStrand (HX Edit {hx_edit_version}) is newer than the one in that folder; using it."
                    ),
                    BuiltinWhy::NotInstalled => {
                        format!("HX Edit not found; using the list built into ToneStrand (HX Edit {hx_edit_version}).")
                    }
                    BuiltinWhy::InstalledOlder => {
                        format!("The list built into ToneStrand (HX Edit {hx_edit_version}) is newer than HX Edit's; using it.")
                    }
                };
                self.note(LogLevel::Good, msg);
            }
            None => self.note(LogLevel::Bad, "No effects list found."),
        }
    }
}

/// One library scan to run (on a thread of its own, or at once in pictures).
struct ScanJob {
    gen: u64,
    root: PathBuf,
    skip: Vec<PathBuf>,
    /// The library folder, for the count of preset files at its top.
    top: PathBuf,
    cat: Option<Arc<Catalog>>,
    cache: library::PresetCache,
}

/// What a scan found.
pub(super) struct ScanDone {
    gen: u64,
    root: PathBuf,
    found: library::ScanResult,
    top_files: Vec<PathBuf>,
    /// The library's fingerprint taken just before reading it (see `library::fingerprint`).
    seen: u64,
}

impl ScanJob {
    fn run(self) -> ScanDone {
        let seen = library::fingerprint(&self.root, &self.skip);
        let found = library::scan_folder(&self.root, &self.skip, self.cat.as_deref(), &self.cache);
        let mut top_files = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&self.top) {
            for e in rd.flatten() {
                let p = e.path();
                let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                if ext == "hlx" || ext == "hxpreset" {
                    top_files.push(p);
                }
            }
        }
        top_files.sort();
        ScanDone { gen: self.gen, root: self.root, found, top_files, seen }
    }
}

/// The background library scans: each one asked for gets a number; only the newest one's result is taken.
pub(super) struct ScanState {
    gen: u64,
    tx: std::sync::mpsc::Sender<ScanDone>,
    rx: Receiver<ScanDone>,
    /// To wake the window when a result is ready.
    pub(super) ctx: egui::Context,
    /// The fingerprint of the folder as the last scan saw it, and the checks for changes made by hand (`watch_library`).
    seen: Option<u64>,
    last_check: Instant,
    checking: bool,
    watch_tx: std::sync::mpsc::Sender<(PathBuf, u64)>,
    watch_rx: Receiver<(PathBuf, u64)>,
    /// What the scans read from preset files that have not changed since.
    pub(super) cache: library::PresetCache,
    /// Imports running on their own threads, and where they report.
    pub(super) importing: usize,
    pub(super) import_tx: std::sync::mpsc::Sender<super::library_page::ImportDone>,
    pub(super) import_rx: Receiver<super::library_page::ImportDone>,
}

impl ScanState {
    pub(super) fn new(ctx: egui::Context) -> ScanState {
        let (tx, rx) = channel();
        let (watch_tx, watch_rx) = channel();
        let (import_tx, import_rx) = channel();
        ScanState {
            gen: 0,
            tx,
            rx,
            ctx,
            seen: None,
            last_check: Instant::now(),
            checking: false,
            watch_tx,
            watch_rx,
            cache: Default::default(),
            importing: 0,
            import_tx,
            import_rx,
        }
    }

    /// A new scan is starting: the number it carries; results of earlier ones are stale from now on.
    fn begin(&mut self) -> u64 {
        self.gen += 1;
        self.gen
    }

    /// The finished scan that is still the newest one asked for (older results are dropped).
    fn take_current(&mut self) -> Option<ScanDone> {
        let mut found = None;
        while let Ok(done) = self.rx.try_recv() {
            if done.gen == self.gen {
                found = Some(done);
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn done(gen: u64, root: &str) -> ScanDone {
        ScanDone {
            gen,
            root: PathBuf::from(root),
            found: library::ScanResult { entries: Vec::new(), setlists: Vec::new(), notice: None },
            top_files: Vec::new(),
            seen: 0,
        }
    }

    #[test]
    fn only_the_newest_scan_is_taken() {
        let mut s = ScanState::new(egui::Context::default());
        let first = s.begin();
        let second = s.begin();
        s.tx.send(done(first, "old")).unwrap();
        assert!(s.take_current().is_none(), "a result for an older scan is dropped");
        s.tx.send(done(second, "new")).unwrap();
        s.tx.send(done(first, "old")).unwrap();
        let got = s.take_current().expect("the newest result");
        assert_eq!(got.root, PathBuf::from("new"));
        assert!(s.take_current().is_none(), "taken once");
    }

    #[test]
    fn a_scan_job_reads_the_folder_apart_from_the_window() {
        let dir = std::env::temp_dir().join(format!("ts_scan_job_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Gig")).unwrap();
        std::fs::write(dir.join("a.hlx"), r#"{"version":6,"data":{"meta":{"name":"Alpha"},"device":0,"tone":{}}}"#).unwrap();
        std::fs::write(dir.join("Gig").join("b.hlx"), r#"{"version":6,"data":{"meta":{"name":"Beta"},"device":0,"tone":{}}}"#).unwrap();
        let job = ScanJob { gen: 7, root: dir.clone(), skip: Vec::new(), top: dir.clone(), cat: None, cache: Default::default() };
        let out = job.run();
        assert_eq!(out.gen, 7);
        assert_eq!(out.found.entries.len(), 2);
        assert_eq!(out.found.setlists, vec!["Gig".to_owned()]);
        assert_eq!(out.top_files.len(), 1);
        // The same list as scanning in place, and a vanished folder is dropped from `current`.
        let mut lib = Library::new(dir.clone());
        lib.current = Some("Gone".into());
        lib.apply(out.found);
        assert_eq!(lib.entries.len(), 2);
        assert!(lib.current.is_none());
        let mut direct = Library::new(dir.clone());
        direct.scan(None);
        let names = |l: &Library| l.entries.iter().map(|e| (e.name.clone(), e.setlist.clone())).collect::<Vec<_>>();
        assert_eq!(names(&lib), names(&direct));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
