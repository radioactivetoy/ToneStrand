//! Opening, saving and closing documents, undo history, changing the unit, converting.

use super::*;

impl App {
    pub(super) fn open_file(&mut self, path: &Path) {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        if let Some(i) = self.docs.iter().position(|d| d.path.as_deref() == Some(path)) {
            self.active = i;
            return;
        }
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Preset").to_owned();
        let kind = if ext == "hxpreset" {
            match crate::files::read_capped(path, crate::files::MAX_PRESET_FILE)
                .map_err(|e| e.to_string())
                .and_then(|b| DevicePreset::parse(&b))
            {
                Ok(preset) => DocKind::Device { preset, origin: Origin::File },
                Err(e) => return self.note(LogLevel::Bad, format!("Could not open {}: {e}", path.display())),
            }
        } else {
            match crate::files::read_to_string_capped(path, crate::files::MAX_PRESET_FILE)
                .map_err(|e| e.to_string())
                .and_then(|s| crate::hlx::parse_text(&s))
            {
                Ok(json) if json.pointer("/data/tone").is_some() => DocKind::Hlx { json },
                Ok(_) => return self.note(LogLevel::Bad, "That file is not a Helix preset (.hlx)."),
                Err(e) => return self.note(LogLevel::Bad, format!("Could not open {}: {e}", path.display())),
            }
        };
        let (title, name) = match &kind {
            DocKind::Hlx { json } => (hlx::name(json), String::new()),
            _ => {
                // Files saved from the pedal start with the slot label; drop it for the name.
                // The name kept next to the file (when there is one) is exact; the file name is not.
                let name = crate::files::read_name_sidecar(path).unwrap_or_else(|| backups::strip_slot_label(&stem).to_owned());
                (stem.clone(), name)
            }
        };
        self.docs.push(Doc {
            id: next_doc_id(),
            title,
            name,
            // A temporary copy (Android's picker) has no file of its own to save back to.
            path: Some(path.to_owned()).filter(|p| picks::rememberable(p)),
            kind,
            dirty: false,
            selected: None,
            example: false,
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: None,
            snap: None,
        });
        self.active = self.docs.len() - 1;
        self.remember_recent(path);
        // A preset made for another unit is converted to this one, or explained.
        let i = self.active;
        let unit = crate::units::unit_name(self.unit);
        match self.convert_doc(i) {
            Some(Err(why)) => {
                let mut lines = vec![format!("It was made for another unit and cannot run on the {unit} as it is:")];
                lines.extend(why.into_iter().map(|w| format!("   • {w}")));
                lines.push("It is open unchanged; pick its own unit at the top to edit it as it is.".into());
                self.unit_report = Some((format!("\"{}\" does not fit the {unit}", self.docs[i].title), lines, true));
            }
            Some(Ok(lines)) if !lines.is_empty() => {
                self.unit_report = Some((format!("\"{}\" converted to the {unit}", self.docs[i].title), lines, false));
            }
            _ => {}
        }
    }

    /// Put a file at the top of the recent list (at most 10, no repeats).
    fn remember_recent(&mut self, path: &Path) {
        if self.screenshot.is_some() || !picks::rememberable(path) {
            return;
        }
        let p = path.to_string_lossy().into_owned();
        self.settings.recent.retain(|r| *r != p);
        self.settings.recent.insert(0, p);
        self.settings.recent.truncate(10);
        self.settings.save();
    }

    /// The saved preset files that are open now, for "reopen last session's tabs". Live and
    /// pedal-slot documents have no file and are left out.
    pub(super) fn open_file_paths(&self) -> Vec<String> {
        self.docs
            .iter()
            .filter_map(|d| d.path.as_ref())
            .filter(|p| picks::rememberable(p))
            .map(|p| p.to_string_lossy().into_owned())
            .collect()
    }

    pub(super) fn save_doc(&mut self, i: usize, save_as: bool) {
        let lib = self.library_dir.clone();
        let Some(doc) = self.docs.get_mut(i) else { return };
        let doc_id = doc.id;
        let (ext, bytes) = (doc.kind.doc().file_ext(), doc.kind.doc().encode());
        let path = match doc.path.clone().filter(|_| !save_as) {
            Some(path) => path,
            None => {
                // Where to save is asked first; the file is written when the answer comes (picks.rs).
                let _ = std::fs::create_dir_all(&lib);
                let base = if doc.name.is_empty() { doc.title.clone() } else { doc.name.clone() };
                let id = crate::platform::FileDialog::new()
                    .set_directory(&lib)
                    .set_file_name(format!("{}.{ext}", device::sanitize(&base)))
                    .add_filter("Preset", &[ext])
                    .save_file();
                return self.start_pick(id, picks::Pick::SaveAs(doc_id, bytes));
            }
        };
        match crate::files::write_atomic(&path, &bytes) {
            Ok(_) => {
                if ext == "hxpreset" && !doc.name.is_empty() {
                    let _ = crate::files::write_name_sidecar(&path, &doc.name);
                }
                doc.path = Some(path.clone());
                doc.dirty = false;
                doc.example = false;
                self.note(LogLevel::Good, format!("Saved {}", path.display()));
                self.scan_library();
            }
            Err(e) => self.note(LogLevel::Bad, format!("Could not save: {e}")),
        }
    }

    /// Close a tab, asking first when it has changes that aren't saved.
    pub(super) fn request_close_tab(&mut self, i: usize) {
        if let Some(d) = self.docs.get(i).filter(|d| d.needs_save()) {
            self.close_ask = Some(CloseAsk::Tab(d.id));
        } else {
            self.close_tab(i);
        }
    }

    pub(super) fn close_tab(&mut self, i: usize) {
        if i >= self.docs.len() {
            return;
        }
        self.docs.remove(i);
        self.active = active_after_close(self.active, i, self.docs.len());
    }

    /// The window's close button: ask first when presets have unsaved changes.
    pub(super) fn guard_quit(&mut self, ctx: &egui::Context) {
        // A picture run (--screenshot) never asks: the pad preview or a knob may have made the document dirty, and nobody is there to answer.
        if ctx.input(|i| i.viewport().close_requested())
            && !self.quit_ok
            && self.screenshot.is_none()
            && self.docs.iter().any(Doc::needs_save)
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.close_ask = Some(CloseAsk::Quit);
        }
    }

    /// "Save your changes?" for closing a tab or quitting.
    pub(super) fn close_dialog(&mut self, ctx: &egui::Context) {
        let Some(ask) = self.close_ask.take() else { return };
        let unsaved: Vec<usize> = (0..self.docs.len()).filter(|&i| self.docs[i].needs_save()).collect();
        let (text, title) = match &ask {
            CloseAsk::Tab(id) => match picks::doc_index(&self.docs, *id).map(|i| (i, &self.docs[i])) {
                Some((_, d)) if d.needs_save() => (format!("\"{}\" has changes that aren't saved.", d.title), "Close preset"),
                // Saved since: nothing to ask. Gone: nothing to close.
                Some((i, _)) => return self.close_tab(i),
                None => return,
            },
            CloseAsk::Quit => {
                if unsaved.is_empty() {
                    return;
                }
                let names: Vec<String> = unsaved.iter().map(|&i| format!("\"{}\"", self.docs[i].title)).collect();
                let text = if names.len() == 1 {
                    format!("{} has changes that aren't saved.", names[0])
                } else {
                    format!("These presets have changes that aren't saved: {}.", names.join(", "))
                };
                (text, "Quit ToneStrand")
            }
        };
        let mut choice = None;
        egui::Window::new(title).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.label(&text);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let save = if matches!(ask, CloseAsk::Quit) && unsaved.len() > 1 { "Save all" } else { "Save" };
                if theme::primary_button(ui, save).clicked() {
                    choice = Some(0);
                }
                let discard = if matches!(ask, CloseAsk::Quit) { "Quit without saving" } else { "Close without saving" };
                if ui.button(RichText::new(discard).color(bad())).clicked() {
                    choice = Some(1);
                }
                if ui.button("Cancel").clicked() {
                    choice = Some(2);
                }
            });
        });
        match (choice, ask) {
            (None, ask) => self.close_ask = Some(ask),
            (Some(2), _) => {}
            (Some(0), CloseAsk::Tab(id)) => {
                let Some(i) = picks::doc_index(&self.docs, id) else { return };
                self.save_doc(i, false);
                if !self.docs.get(i).is_some_and(Doc::needs_save) {
                    self.close_tab(i);
                } else if self.pending.values().any(|p| matches!(p, picks::Pick::SaveAs(t, _) if *t == id)) {
                    // Asking where to save: the tab closes when that is done.
                    self.after_save = Some(CloseAsk::Tab(id));
                }
                // Otherwise the save failed: keep the tab.
            }
            (Some(_), CloseAsk::Tab(id)) => {
                if let Some(i) = picks::doc_index(&self.docs, id) {
                    self.close_tab(i);
                }
            }
            (Some(0), CloseAsk::Quit) => self.save_unsaved_then_quit(),
            (Some(_), CloseAsk::Quit) => {
                self.quit_ok = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    /// Keep the undo history of a preset: an edit that starts after a short pause is a new
    /// step (so one knob drag is one step); `history` asks to undo (true) or redo (false).
    pub(super) fn track_history(&mut self, i: usize, before: Arc<DocKind>, history: Option<bool>) {
        let active = crate::editors::focus_gesture_active();
        let Some(doc) = self.docs.get_mut(i) else { return };
        doc.track_history(before, history, active, crate::editors::focus_gesture_start_pending, crate::editors::focus_gesture_started);
    }

    /// Change the unit everything is made for, and convert the open .hlx presets to it.
    /// Switch to `unit` without touching any open preset.
    fn apply_unit(&mut self, unit: i64) {
        self.unit = unit;
        crate::nam::set_unit(unit);
        crate::proto::set_unit(unit);
        if self.connected.is_none() {
            self.settings.unit = Some(unit);
            self.settings.save();
        }
    }

    pub(super) fn set_unit(&mut self, unit: i64) {
        let before = self.unit;
        self.apply_unit(unit);
        let mut refused = Vec::new();
        let mut adjusted = Vec::new();
        let mut saved = Vec::new();
        for i in 0..self.docs.len() {
            let d = &self.docs[i];
            let old = matches!(d.kind, DocKind::Hlx { .. }).then(|| (d.id, d.path.clone(), d.selected, d.dirty, d.kind.clone()));
            let r = self.convert_doc(i);
            if let (Some(Ok(_)), Some(old)) = (&r, old) {
                saved.push(old);
            }
            match r {
                Some(Err(lines)) => refused.push((self.docs[i].title.clone(), lines)),
                Some(Ok(lines)) if lines.len() > 1 => adjusted.push((self.docs[i].title.clone(), lines)),
                _ => {}
            }
        }
        let name = crate::units::unit_name(unit);
        if !refused.is_empty() {
            let mut lines = Vec::new();
            for (title, why) in refused {
                lines.push(format!("\"{title}\" stays as it was:"));
                lines.extend(why.into_iter().map(|w| format!("   • {w}")));
            }
            self.unit_report = Some((format!("Some presets do not fit the {name}"), lines, true));
        } else if !adjusted.is_empty() {
            let mut lines = Vec::new();
            for (title, what) in adjusted {
                lines.push(format!("\"{title}\":"));
                lines.extend(what.into_iter().map(|w| format!("   • {w}")));
            }
            self.unit_report = Some((format!("Presets converted to the {name}"), lines, false));
        }
        // Only offered when something was converted; a refusal changes no tab.
        self.unit_undo = (!saved.is_empty()).then_some(UnitUndo { unit: before, docs: saved });
    }

    /// "Undo" on the conversion card: the unit and the converted tabs go back as they were.
    pub(super) fn undo_unit_change(&mut self) {
        let Some(u) = self.unit_undo.take() else { return };
        for (id, path, selected, dirty, kind) in u.docs {
            if let Some(d) = self.docs.iter_mut().find(|d| d.id == id) {
                d.path = path;
                d.selected = selected;
                d.dirty = dirty;
                d.kind = kind;
                d.snap = None;
            }
        }
        self.apply_unit(u.unit);
        self.unit_report = None;
    }

    /// Convert one open .hlx preset to the current unit. None when there was nothing to do.
    pub(super) fn convert_doc(&mut self, i: usize) -> Option<Result<Vec<String>, Vec<String>>> {
        let unit = self.unit;
        let cat = self.catalog.clone();
        let doc = self.docs.get_mut(i)?;
        let DocKind::Hlx { json } = &mut doc.kind else { return None };
        if crate::snapshots::device(json) == unit {
            return None;
        }
        let r = crate::units::convert(json, unit, cat.as_deref());
        if r.is_ok() {
            doc.dirty = true;
            // Converted for another unit: saving asks where to put it, so the original file is not replaced.
            doc.path = None;
            doc.selected = None;
        }
        Some(r)
    }
}

/// Which tab is shown after tab `closed` was closed and `left` tabs remain: the same tab when one to its left closed, the
/// next one when the shown tab closed, never past the last (and 0 when none is left).
fn active_after_close(active: usize, closed: usize, left: usize) -> usize {
    let active = if closed < active { active - 1 } else { active };
    active.min(left.saturating_sub(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_a_tab_keeps_the_same_tab_shown() {
        // Tabs A B C D, C (2) shown.
        assert_eq!(active_after_close(2, 0, 3), 1, "A closed: C is now at 1");
        assert_eq!(active_after_close(2, 1, 3), 1, "B closed: C is now at 1");
        assert_eq!(active_after_close(2, 2, 3), 2, "C closed: D takes its place");
        assert_eq!(active_after_close(2, 3, 3), 2, "D closed: C stays");
        // The last tab shown and closed: the new last one.
        assert_eq!(active_after_close(3, 3, 3), 2);
        // The only tab closed.
        assert_eq!(active_after_close(0, 0, 0), 0);
        // The first tab shown, a later one closed.
        assert_eq!(active_after_close(0, 2, 3), 0);
    }
}
