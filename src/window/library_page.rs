//! The Library page: presets on disk, importing backups, saving to the library.

use super::*;

/// What an import did.
pub(super) struct ImportDone {
    n: usize,
    report: Vec<String>,
    /// IRs were written to the IR library (it needs a new look).
    tones: bool,
}

/// Take the presets out of a device backup (.hxb) or setlist export (.hls) into `into`: a folder named after the
/// file, with a folder per setlist, one .hlx per preset. The backup's IRs go to the IR library at `tone_dir`.
/// Returns the preset count, report lines and whether IRs were written.
fn import_backup(file: &Path, into: &Path, tone_dir: &Path) -> Result<(usize, Vec<String>, bool), String> {
    let bytes = crate::files::read_capped(file, crate::backup::TOTAL_CEILING).map_err(|e| e.to_string())?;
    let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let (setlists, irs) = if ext == "hxb" {
        let c = crate::backup::read_hxb(&bytes)?;
        (c.setlists, c.irs)
    } else {
        (vec![crate::backup::read_hls(&bytes)?], Vec::new())
    };
    let stem = device::sanitize(file.file_stem().and_then(|s| s.to_str()).unwrap_or("Backup"));
    let base = into.join(&stem);
    let mut n = 0;
    let mut lines = Vec::new();
    for s in &setlists {
        let dir = if setlists.len() == 1 && ext == "hls" { base.clone() } else { base.join(device::sanitize(&s.name)) };
        let _ = std::fs::create_dir_all(&dir);
        let mut written = 0;
        for p in &s.presets {
            let path = crate::files::unique_path(&dir, &format!("{} {}.hlx", slot_label(p.slot), device::sanitize(&p.name)));
            match crate::files::write_atomic(&path, &serde_json::to_vec_pretty(&p.hlx).unwrap_or_default()) {
                Ok(_) => written += 1,
                Err(e) => lines.push(format!("✖ {}: {e}", path.display())),
            }
        }
        n += written;
        let skipped = if s.skipped > 0 { format!(", {} unreadable slots skipped", s.skipped) } else { String::new() };
        lines.push(format!(
            "✔ {} -> {stem}/{}: {written} presets{skipped}",
            file.file_name().and_then(|x| x.to_str()).unwrap_or("?"),
            s.name
        ));
    }
    let tones = !irs.is_empty();
    if tones {
        // The backup's IRs go to the IR library, in a folder named after the backup.
        let ir_dir = tone_dir.join(&stem);
        let _ = std::fs::create_dir_all(&ir_dir);
        let written = irs
            .iter()
            .filter(|ir| {
                crate::files::write_atomic(&crate::files::unique_path(&ir_dir, &crate::irs::file_name(ir.slot as i64, &ir.name)), &ir.wav)
                    .is_ok()
            })
            .count();
        lines.push(format!("✔ {written} IRs -> IR library/{stem}"));
    }
    Ok((n, lines, tones))
}

/// The work of an import, apart from the window.
fn run_import(files: &[PathBuf], dir: &Path, tone_dir: &Path) -> ImportDone {
    let mut n = 0;
    let mut tones = false;
    let mut report = Vec::new();
    for f in files {
        let ext = f.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        if ext == "hxb" || ext == "hls" {
            match import_backup(f, dir, tone_dir) {
                Ok((count, lines, t)) => {
                    n += count;
                    tones |= t;
                    report.extend(lines);
                }
                Err(e) => report.push(format!("✖ {}: {e}", f.file_name().and_then(|s| s.to_str()).unwrap_or("?"))),
            }
        } else {
            let shown = f.file_name().and_then(|s| s.to_str()).unwrap_or("?").to_owned();
            match crate::files::copy_into(f, dir) {
                Ok(to) => {
                    n += 1;
                    if to.file_name() != f.file_name() {
                        let new = to.file_name().and_then(|s| s.to_str()).unwrap_or("?");
                        report.push(format!("✔ {shown} was already there; kept both (new copy: {new})"));
                    }
                }
                Err(e) => report.push(format!("✖ {shown}: {e}")),
            }
        }
    }
    ImportDone { n, report, tones }
}

impl App {
    /// Put preset files (.hlx, .hxpreset) and backups (.hxb, .hls) into the library folder
    /// being shown, and report what happened. Used by Import and by dropping files. The copying and unpacking
    /// (a backup can be hundreds of MB) runs on another thread; `poll_imports` reports. Pictures (`--screenshot`)
    /// do it here and now.
    pub(super) fn import_files(&mut self, files: Vec<PathBuf>) {
        let dir = self.lib.folder();
        let _ = std::fs::create_dir_all(&dir);
        let tone_dir = self.tone_dir();
        if self.screenshot.is_some() {
            let done = run_import(&files, &dir, &tone_dir);
            self.finish_import(done);
            return;
        }
        self.scan.importing += 1;
        let (tx, ctx) = (self.scan.import_tx.clone(), self.scan.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(run_import(&files, &dir, &tone_dir));
            ctx.request_repaint();
        });
    }

    /// Start of each frame: report the imports that finished.
    pub(super) fn poll_imports(&mut self) {
        while let Ok(done) = self.scan.import_rx.try_recv() {
            self.scan.importing = self.scan.importing.saturating_sub(1);
            self.finish_import(done);
        }
        self.lib.importing = self.scan.importing > 0;
    }

    fn finish_import(&mut self, done: ImportDone) {
        let ImportDone { n, report, tones } = done;
        let failures = report.iter().filter(|l| l.starts_with('✖')).count();
        let (level, summary) = match (n, failures) {
            (_, 0) if n > 0 => (LogLevel::Good, format!("Imported {n} presets")),
            (0, 0) => (LogLevel::Info, "Nothing was imported".to_owned()),
            (_, f) => (LogLevel::Bad, format!("Imported {n} presets; {f} could not be imported (see the report)")),
        };
        self.note(level, summary);
        if !report.is_empty() {
            self.unit_report = Some((format!("Imported {n} presets"), report, false));
        }
        if tones {
            self.scan_tones();
        }
        self.scan_library();
    }

    pub(super) fn library_page(&mut self, ui: &mut egui::Ui) {
        let ctx = &ui.ctx().clone();
        let can_send = self.connected.is_some() && self.chosen.is_some();
        self.lib.show_hxtra = self.hxtra_on();
        let actions = egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(bg()).inner_margin(egui::Margin::same(18)))
            .show(ui, |ui| self.lib.ui(ui, can_send))
            .inner;
        for a in actions {
            match a {
                library::Action::Open(p) => {
                    self.open_file(&p);
                    self.view = View::Editor;
                }
                library::Action::SendToPedal(p) if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("hlx")) => {
                    let Some(slot) = self.chosen else { continue };
                    let Some(cat) = self.catalog.clone() else {
                        self.note(LogLevel::Bad, "Sending .hlx presets needs HX Edit's effect list (see Settings).");
                        continue;
                    };
                    let json = crate::files::read_to_string_capped(&p, crate::files::MAX_PRESET_FILE)
                        .map_err(|e| e.to_string())
                        .and_then(|t| crate::hlx::parse_text(&t));
                    let mut json = match json {
                        Ok(j) => j,
                        Err(e) => {
                            self.note(LogLevel::Bad, format!("Cannot read {}: {e}", p.display()));
                            continue;
                        }
                    };
                    // A preset made for another unit is converted to this pedal first.
                    if crate::snapshots::device(&json) != self.unit {
                        if let Err(why) = crate::units::convert(&mut json, self.unit, Some(&cat)) {
                            self.unit_report =
                                Some((format!("This preset doesn't fit the {}", crate::units::unit_name(self.unit)), why, true));
                            continue;
                        }
                    }
                    let warning = dsp_warning(&cat, &json).map(|w| format!("\n\n{w}")).unwrap_or_default();
                    let name = crate::hlx::name(&json);
                    let now = self.presets.get(slot).cloned().unwrap_or_default();
                    let preview = self.write_preview(slot, &now);
                    self.confirm = Some((
                        format!("Write \"{name}\" into {} (now \"{now}\")?\n\nIt is converted from .hlx using the pedal's loaded preset as the template.\n{preview}{warning}", slot_label(slot)),
                        Cmd::WriteHlx { setlist: self.setlist, index: slot as i64, name, json, cat, backup: self.backup_dir() },
                    ));
                }
                library::Action::SendToPedal(p) => {
                    let Some(slot) = self.chosen else { continue };
                    match crate::files::read_capped(&p, crate::files::MAX_PRESET_FILE)
                        .map_err(|e| e.to_string())
                        .and_then(|b| DevicePreset::parse(&b))
                    {
                        Ok(preset) => {
                            let doc = match preset.encode_checked() {
                                Ok(d) => d,
                                Err(e) => {
                                    self.note(LogLevel::Bad, e);
                                    continue;
                                }
                            };
                            // The name kept beside the file is exact; the file name is only its sanitized form.
                            let name = crate::files::read_name_sidecar(&p).unwrap_or_else(|| {
                                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("Preset");
                                super::backups::strip_slot_label(stem).to_owned()
                            });
                            let now = self.presets.get(slot).cloned().unwrap_or_default();
                            let preview = self.write_preview(slot, &now);
                            self.confirm = Some((
                                format!("Write \"{name}\" into {} (now \"{now}\")?\n\n{preview}", slot_label(slot)),
                                Cmd::WriteSlot { setlist: self.setlist, index: slot as i64, name, doc, backup: self.backup_dir() },
                            ));
                        }
                        Err(e) => self.note(LogLevel::Bad, format!("Cannot send {} to the pedal: {e}", p.display())),
                    }
                }
                library::Action::Delete(p) => {
                    // Without a Recycle Bin the delete is final, so it is always asked about.
                    if self.settings.confirm_delete || !crate::files::HAS_RECYCLE_BIN {
                        self.pending_delete = Some(p);
                    } else {
                        self.delete_library_file(&p);
                    }
                }
                library::Action::MoveTo(p, setlist) => {
                    let dir = if setlist.is_empty() { self.lib.root.clone() } else { self.lib.root.join(&setlist) };
                    if p.parent() != Some(dir.as_path()) {
                        match crate::folders::move_into(&p, &dir) {
                            Ok(to) => {
                                if let Err(e) = self.lib.tags_moved(&p, &to) {
                                    self.note(LogLevel::Bad, format!("Moved, but its tags could not follow: {e}"));
                                }
                                // A tab open on this file follows it: saving must not recreate the old file.
                                for d in self.docs.iter_mut().filter(|d| d.path.as_deref() == Some(p.as_path())) {
                                    d.path = Some(to.clone());
                                }
                                self.note(
                                    LogLevel::Good,
                                    format!("Moved to {}", if setlist.is_empty() { "the top folder" } else { &setlist }),
                                )
                            }
                            Err(e) => self.note(LogLevel::Bad, format!("Could not move: {e}")),
                        }
                    }
                    self.scan_library();
                }
                library::Action::Rescan => self.scan_library(),
                library::Action::FolderRenamed(from, to) => {
                    if let Err(e) = self.lib.tags_folder_renamed(&from, &to) {
                        self.note(LogLevel::Bad, format!("Renamed, but the tags could not follow: {e}"));
                    }
                    self.scan_library();
                }
                library::Action::OpenBackups => self.open_restore(),
                library::Action::SetTags(p, tags) => {
                    if let Err(e) = self.lib.set_tags(&p, tags) {
                        self.note(LogLevel::Bad, format!("Could not save the tags: {e}"));
                    } else {
                        // A scan still running may have read the old tags: look again.
                        self.scan_library();
                    }
                    if let Some(n) = self.lib.notice.take() {
                        self.note(LogLevel::Bad, n);
                    }
                }
                library::Action::Import => {
                    let id = crate::platform::FileDialog::new()
                        .add_filter("Presets, backups and setlists", &["hlx", "hxpreset", "hxb", "hls"])
                        .open_files();
                    self.start_pick(id, picks::Pick::ImportLibrary);
                }
            }
        }
        if let Some(p) = self.pending_delete.clone() {
            let mut result = None;
            egui::Window::new("Delete preset").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(
                ctx,
                |ui| {
                    let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                    if crate::files::HAS_RECYCLE_BIN {
                        ui.label(format!("Move {name} to the Recycle Bin?"));
                    } else {
                        ui.label(format!("Delete {name} from your library? This cannot be undone."));
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .button(
                                RichText::new(if crate::files::HAS_RECYCLE_BIN { "Move to Recycle Bin" } else { "Delete" }).color(bad()),
                            )
                            .clicked()
                        {
                            result = Some(true);
                        }
                        if ui.button("Cancel").clicked() {
                            result = Some(false);
                        }
                    });
                },
            );
            if let Some(yes) = result {
                if yes {
                    self.delete_library_file(&p);
                }
                self.pending_delete = None;
            }
        }
    }

    /// Delete a library preset: to the Recycle Bin where there is one.
    fn delete_library_file(&mut self, p: &Path) {
        match crate::files::delete_file(p) {
            Ok(_) => {
                let _ = self.lib.tags_forget(p);
                // A tab open on it is now an unsaved copy: saving asks where, and doesn't bring the file back.
                for d in self.docs.iter_mut().filter(|d| d.path.as_deref() == Some(p)) {
                    d.path = None;
                    d.dirty = true;
                }
                self.note(LogLevel::Good, if crate::files::HAS_RECYCLE_BIN { "Moved to the Recycle Bin" } else { "Deleted" });
            }
            Err(e) => self.note(LogLevel::Bad, format!("Could not delete: {e}")),
        }
        self.scan_library();
    }

    /// Keep a copy of an open preset in the library (in the setlist being shown there).
    pub(super) fn save_to_library(&mut self, i: usize) {
        let Some(doc) = self.docs.get(i) else { return };
        let (ext, bytes) = (doc.kind.doc().file_ext(), doc.kind.doc().encode());
        let base = device::sanitize(if doc.name.is_empty() { &doc.title } else { &doc.name });
        let dir = self.lib.folder();
        let _ = std::fs::create_dir_all(&dir);
        let path = crate::files::unique_path(&dir, &format!("{base}.{ext}"));
        match crate::files::write_atomic(&path, &bytes) {
            Ok(_) => {
                if ext == "hxpreset" && !doc.name.is_empty() {
                    let _ = crate::files::write_name_sidecar(&path, &doc.name);
                }
                self.note(LogLevel::Good, format!("Saved to your library as {}", path.file_name().and_then(|s| s.to_str()).unwrap_or("")))
            }
            Err(e) => self.note(LogLevel::Bad, format!("Could not save to the library: {e}")),
        }
        self.scan_library();
    }
}

#[cfg(test)]
mod import_tests {
    use super::*;

    #[test]
    fn an_import_copies_presets_and_reports_without_the_window() {
        let d = std::env::temp_dir().join(format!("tonestrand-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (src, lib, tones) = (d.join("src"), d.join("lib"), d.join("tones"));
        for x in [&src, &lib] {
            std::fs::create_dir_all(x).unwrap();
        }
        std::fs::write(src.join("a.hlx"), "{}").unwrap();
        std::fs::write(src.join("bad.hxb"), "not a backup").unwrap();
        let done = run_import(&[src.join("a.hlx"), src.join("bad.hxb")], &lib, &tones);
        assert_eq!(done.n, 1);
        assert!(lib.join("a.hlx").exists());
        assert!(!done.tones);
        assert_eq!(done.report.iter().filter(|l| l.starts_with('✖')).count(), 1, "the unreadable backup is reported");
        let _ = std::fs::remove_dir_all(&d);
    }
}
