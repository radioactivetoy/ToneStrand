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
        self.tones.scan(opts);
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

    pub(super) fn scan_library(&mut self) {
        let cat = self.catalog.clone();
        self.lib.skip = vec![self.tone_dir(), self.library_dir.join("Self-test backups")];
        self.lib.scan(cat.as_deref());
        if let Some(n) = self.lib.notice.take() {
            self.note(LogLevel::Bad, n);
        }
        let mut files = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&self.library_dir) {
            for e in rd.flatten() {
                let p = e.path();
                let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                if ext == "hlx" || ext == "hxpreset" {
                    files.push(p);
                }
            }
        }
        files.sort();
        self.library = files;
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
