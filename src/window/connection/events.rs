//! What the pedal thread says: one method per event that needs more than a line.

use super::link::{reconnect_delay, RECONNECT_TRIES};
use super::*;

impl App {
    pub(in crate::window) fn on_event(&mut self, e: Event) {
        match e {
            Event::ProductId(pid) => self.product_id = Some(pid),
            Event::Connected(name) => self.on_connected(name),
            Event::Failed(why) => self.on_failed(why),
            Event::Disconnected(why) => self.on_disconnected(why),
            Event::Busy(m) => self.busy = Some(m),
            Event::Info(m) => self.note(LogLevel::Info, m),
            Event::Refused { code, action } => self.on_refused(code, action),
            Event::EditFailed => self.refresh.failed(),
            Event::SaveFailed => {
                if let Some(doc) = self.docs.iter_mut().find(|d| d.is_live()) {
                    doc.dirty = true;
                }
            }
            Event::Error(m) => {
                self.setlist_asked = None;
                self.long_op = false;
                self.busy = None;
                self.show_loaded = None;
                self.llm_slotops_failed(&m);
                self.llm_knob_cc_failed(&m);
                self.note(LogLevel::Bad, m);
            }
            Event::Done(m) => {
                if m.starts_with("Knob on MIDI CC") || m.starts_with("Expression pedal assigned") {
                    self.llm_knob_cc_done();
                }
                self.long_op = false;
                self.busy = None;
                self.note(LogLevel::Good, m);
            }
            Event::TestStep { name, ok, detail } => self.tests.log.push((name, ok, detail)),
            Event::TestDone { failures } => {
                self.tests.running = false;
                self.tests.done = Some(failures);
            }
            Event::Irs(list) => self.on_irs(list),
            Event::IrUsage { setlist, uses } => self.on_ir_usage(setlist, uses),
            Event::IrKinds(kinds) => self.on_ir_kinds(kinds),
            Event::Setlists(s) => self.setlists = s,
            Event::Presets(sl, p) => {
                // A copy-swap-move asked about the list that was showing is not carried over to another one.
                if sl != self.setlist {
                    self.slot_drop = None;
                }
                self.setlist = sl;
                self.setlist_asked = None;
                self.presets = p;
            }
            Event::InputRoute(r) => self.llm_input_read(r),
            Event::Current(sl, idx, name) => self.current = Some((sl, idx, name)),
            Event::Renamed(sl, idx, name) => self.on_renamed(sl, idx, name),
            Event::ParamChanged(block, cab, index, value) => self.on_param_changed(block, cab, index, value),
            Event::SnapshotPicked(i) => self.on_snapshot_picked(i),
            Event::TempoChanged(bpm) => self.on_tempo_changed(bpm),
            Event::BlockSelected(block) => self.on_block_selected(block),
            Event::BlockEnabled(block, on) => self.on_block_enabled(block, on),
            Event::Document { setlist, index, live, purpose, blob } => self.on_document(setlist, index, live, purpose, blob),
        }
    }

    fn on_connected(&mut self, name: String) {
        self.reconnect = None;
        self.last_error = None;
        if !self.settings.hide_getting_started {
            self.settings.hide_getting_started = true;
            self.settings.save();
        }
        self.view = View::Editor;
        self.connecting = false;
        self.busy = None;
        self.note(LogLevel::Good, format!("Connected to {name}"));
        // The connected pedal decides the unit: by its USB id first, as a Helix LT calls itself just "HELIX".
        let pid = self.product_id;
        self.ask_helix = crate::snapshots::helix_model_unknown(pid, &name);
        let by_name = || crate::snapshots::unit_for_product(&name);
        let chosen = self.settings.helix_model.filter(|_| self.ask_helix);
        if let Some(u) = chosen.or_else(|| pid.and_then(crate::snapshots::unit_for_pid)).or_else(by_name) {
            if u != self.unit {
                self.note(LogLevel::Info, format!("Detected {}", crate::units::unit_name(u)));
                self.set_unit(u);
            }
        }
        self.connected = Some(name);
        if !self.settings.units_seen.contains(&self.unit) && self.screenshot.is_none() {
            self.settings.units_seen.push(self.unit);
            self.settings.save();
            self.unit_notice = Some(self.unit);
        }
    }

    fn on_failed(&mut self, why: String) {
        self.product_id = None;
        self.connecting = false;
        self.busy = None;
        self.link = None;
        self.last_error = Some(why.clone());
        match self.reconnect.as_mut().filter(|r| r.trying) {
            Some(r) => {
                r.trying = false;
                r.tries += 1;
                if r.tries >= RECONNECT_TRIES {
                    self.reconnect = None;
                    self.note(LogLevel::Bad, format!("Could not connect again: {why}. Gave up; connect by hand."));
                } else {
                    r.next = Instant::now() + reconnect_delay(r.tries);
                    let (n, wait) = (r.tries, reconnect_delay(r.tries).as_secs());
                    self.note(LogLevel::Info, format!("Could not connect again ({why}); try {} of {RECONNECT_TRIES} in {wait} s", n + 1));
                }
            }
            None => {
                self.reconnect = None;
                self.note(LogLevel::Bad, format!("Could not connect: {why}"));
            }
        }
    }

    fn on_disconnected(&mut self, why: String) {
        self.llm_pedal_lost();
        self.busy = None;
        self.link = None;
        self.connected = None;
        self.product_id = None;
        self.ask_helix = false;
        self.presets.clear();
        self.setlists.clear();
        self.irs = None;
        self.ir_sel.clear();
        self.ir_kinds.clear();
        self.current = None;
        self.chosen = None;
        self.show_loaded = None;
        // Whatever was waiting for an answer, or built for this pedal, must not outlive the link: it could be
        // accepted after connecting another pedal.
        self.confirm = None;
        self.unsaved_ask = None;
        self.picker = None;
        self.slot_drop = None;
        self.setlist_asked = None;
        self.long_op = false;
        self.rename = None;
        self.ir_rename = None;
        self.ir_plan = None;
        self.restore = None;
        self.restore_all = None;
        self.tests.running = false;
        self.refresh.reset();
        for d in &mut self.docs {
            if let DocKind::Device { origin, .. } = &mut d.kind {
                if matches!(origin, Origin::Live { .. }) {
                    *origin = Origin::File;
                    d.title = format!("{} (offline)", d.title);
                }
            }
        }
        self.note(LogLevel::Info, why);
        if self.settings.auto_reconnect && !self.user_disconnected {
            if let Some(t) = self.last_target.clone() {
                self.reconnect = Some(Reconnect::new(t));
                self.note(LogLevel::Info, "It will try to connect again");
            }
        }
    }

    fn on_refused(&mut self, code: i64, action: device::RefusedAction) {
        // The Error that follows keeps it in the Activity log and the status line.
        let cat = self.catalog.clone();
        let name = |n: i64| cat.as_ref().map(|c| c.model_name(n)).unwrap_or_else(|| format!("Model {n}"));
        self.refusal = Some((device::refusal_message(code, &action, name), Instant::now()));
    }

    fn on_irs(&mut self, list: Vec<(i64, String)>) {
        crate::nam::set_ir_names(&list);
        // Slots not looked at yet (or holding something new) get sorted into IRs and NAM captures.
        let unknown: Vec<(i64, String)> = list.iter().filter(|(s, n)| !self.ir_kinds.contains_key(&(*s, n.clone()))).cloned().collect();
        self.ir_kinds.retain(|k, _| list.contains(k));
        crate::nam::set_slot_kinds(self.ir_kinds.iter().map(|((s, _), n)| (*s, *n)).collect());
        self.irs = Some(list);
        if let Some(irs) = &self.irs {
            keep_existing_irs(&mut self.ir_sel, irs);
        }
        if !unknown.is_empty() {
            if let Some(l) = &self.link {
                if l.tx.send(Cmd::IrKinds(unknown)).is_err() {
                    self.link_dead = true;
                }
            }
        }
    }

    fn on_ir_kinds(&mut self, kinds: Vec<(i64, String, bool)>) {
        self.busy = None;
        for (s, n, nam) in kinds {
            self.ir_kinds.insert((s, n), nam);
        }
        crate::nam::set_slot_kinds(self.ir_kinds.iter().map(|((s, _), n)| (*s, *n)).collect());
    }

    fn on_param_changed(&mut self, block: i64, cab: i64, index: usize, value: crate::msgpack::Value) {
        // A knob turned on the pedal. The pedal also says it for what this window sent a moment ago: that is
        // skipped (the same knob and value), so that an older value doesn't pull a knob back while it is being
        // dragged. Any other message is a knob turned on the unit and is shown.
        let ours = self.sent_knobs.is_echo(Instant::now(), block, cab, index as i64, &value);
        if !ours {
            if let Some(doc) = self.docs.iter_mut().find(|d| matches!(d.kind, DocKind::Device { origin: Origin::Live { .. }, .. })) {
                if let DocKind::Device { preset, .. } = &mut doc.kind {
                    let (path, position) = (block.div_euclid(20), block.rem_euclid(20) as usize);
                    if cab == 1 {
                        preset.set_paired_value(path, position, index, value);
                    } else {
                        preset.set_value(path, position, index, value);
                    }
                }
            }
        }
    }

    fn on_snapshot_picked(&mut self, i: usize) {
        if let Some(doc) = self.docs.iter_mut().find(|d| matches!(d.kind, DocKind::Device { origin: Origin::Live { .. }, .. })) {
            if let DocKind::Device { preset, .. } = &mut doc.kind {
                preset.show_snapshot(i);
            }
        }
    }

    fn on_tempo_changed(&mut self, bpm: f64) {
        // The window never sends a tempo to the pedal (the BPM box only edits the document), so a tempo message
        // is always the unit's own and is always shown.
        if let Some(doc) = self.docs.iter_mut().find(|d| matches!(d.kind, DocKind::Device { origin: Origin::Live { .. }, .. })) {
            if let DocKind::Device { preset, .. } = &mut doc.kind {
                preset.set_tempo(bpm);
            }
        }
    }

    fn on_block_selected(&mut self, block: i64) {
        if let Some(doc) = self.docs.iter_mut().find(|d| matches!(d.kind, DocKind::Device { origin: Origin::Live { .. }, .. })) {
            if let DocKind::Device { preset, .. } = &doc.kind {
                if let Some(s) = preset.slots().iter().find(|s| s.wire_block() == block) {
                    doc.selected = Some(s.global);
                }
            }
        }
    }

    fn on_renamed(&mut self, setlist: i64, index: i64, name: String) {
        // The loaded preset's live tab takes its new name at once, and later copies of it are named so too.
        for doc in &mut self.docs {
            if let DocKind::Device { origin: Origin::Live { setlist: sl, index: i }, .. } = doc.kind {
                if sl == setlist && i == index && !name.is_empty() {
                    doc.title = format!("Live · {} {name}", slot_label(index.max(0) as usize));
                    doc.name = name.clone();
                }
            }
        }
        self.current = Some((setlist, index, name));
    }

    fn on_block_enabled(&mut self, block: i64, on: bool) {
        // A footswitch on the pedal: show it in the live tab. Nothing goes back to the pedal, and it is not
        // an edit (not undoable, the tab is not marked changed).
        if let Some(doc) = self.docs.iter_mut().find(|d| matches!(d.kind, DocKind::Device { origin: Origin::Live { .. }, .. })) {
            if let DocKind::Device { preset, .. } = &mut doc.kind {
                preset.set_enabled(block.div_euclid(20), block.rem_euclid(20) as usize, on);
            }
        }
    }

    fn on_document(&mut self, setlist: i64, index: i64, live: bool, purpose: Purpose, blob: Option<Vec<u8>>) {
        // Edits sent in a row each bring a copy of the loaded preset back; only the last one is current.
        // An older copy would put the state from before the newest edit back on screen.
        if live && purpose == Purpose::Edit && !self.refresh.arrived(std::time::Instant::now()) {
            return;
        }
        self.busy = None;
        let slot = index.max(0) as usize;
        // The pedal's own name for it (sent just before) when it is for this slot; else the list's.
        let name = match &self.current {
            Some((sl, idx, n)) if *idx == index && *sl == setlist && !n.is_empty() => n.clone(),
            // The list holds the shown setlist's names only.
            _ if setlist == self.setlist => self.presets.get(slot).cloned().unwrap_or_default(),
            _ => String::new(),
        };
        let Some(blob) = blob else {
            self.note(LogLevel::Info, format!("{} is empty", slot_label(slot)));
            return;
        };
        if purpose == Purpose::SaveToFile {
            let _ = std::fs::create_dir_all(&self.library_dir);
            let default = format!("{} {}.hxpreset", slot_label(slot), device::sanitize(&name));
            let id = crate::platform::FileDialog::new()
                .set_directory(&self.library_dir)
                .set_file_name(&default)
                .add_filter("Pedal preset", &["hxpreset"])
                .save_file();
            self.start_pick(id, picks::Pick::SavePedalPreset(blob, name));
            return;
        }
        match DevicePreset::parse(&blob) {
            Ok(preset) => {
                let origin = if live { Origin::Live { setlist, index } } else { Origin::Slot { setlist, index } };
                let label = slot_label(slot);
                let title = if live { format!("Live · {label} {name}") } else { format!("{label} {name}") };
                // A preset loaded by hand (list, menu, Revert) is shown at once, whatever else is in front.
                let asked = live && self.show_loaded == Some((setlist, index));
                if asked {
                    self.show_loaded = None;
                    self.view = View::Editor;
                }
                // There is one live tab: it follows whatever the pedal is playing.
                // A slot tab with changes you haven't saved is never replaced: the pedal's copy opens next to it.
                let existing = if live {
                    self.docs.iter().position(|d| d.is_live())
                } else {
                    // Only this very slot's own tab: never one opened from a file, or another setlist's slot.
                    self.docs.iter().position(|d| {
                        !d.dirty
                            && matches!(&d.kind, DocKind::Device { origin: Origin::Slot { setlist: sl, index: idx }, .. } if *sl == setlist && *idx == index)
                    })
                };
                let mut preset = preset;
                // A preset the pedal handed over whose knobs on snapshots disagree with the snapshot it is on plays the
                // knobs' values until another snapshot is picked: say so, so that what the window shows is not a surprise.
                if asked {
                    let off = preset.snapshot_value_mismatches();
                    if !off.is_empty() {
                        let snap = preset.snapshot_names().get(preset.current_snapshot()).cloned().unwrap_or_default();
                        self.note(
                            LogLevel::Info,
                            format!(
                                "{name}: {} knob(s) hold other values than the ones stored for snapshot \"{snap}\" (the pedal plays the knobs' values until you pick another snapshot).",
                                off.len()
                            ),
                        );
                    }
                }
                // A preset whose controller table and snapshot values do not fit the way the pedal reads them is recalled wrongly on a
                // snapshot switch. Said once when it is loaded by hand; "Repair table" next to Save on pedal puts it right.
                if asked {
                    let problems = preset.controller_table_problems();
                    if !problems.is_empty() {
                        self.note(
                            LogLevel::Bad,
                            format!(
                                "{name}: its controller table and snapshot values do not match the way the pedal reads them ({}). The pedal recalls some knobs' values wrongly when you switch snapshots. \"Repair table\" next to Save on pedal puts it in order on the pedal, and Save on pedal does it first too.",
                                problems.join("; ")
                            ),
                        );
                    }
                }
                if let Some(i) = existing {
                    // The pedal keeps its running tempo outside the preset it hands over, so a copy read after our own edit says
                    // the saved tempo. The same preset, still loaded, keeps the tempo the unit reported.
                    if let (
                        true,
                        Purpose::Edit | Purpose::Reread,
                        DocKind::Device { preset: old, origin: Origin::Live { setlist: osl, index: oi } },
                    ) = (live, purpose, &self.docs[i].kind)
                    {
                        if (*osl, *oi) == (setlist, index) {
                            if let Some(t) = old.tempo() {
                                preset.set_tempo(t);
                            }
                        }
                    }
                    if !live {
                        self.docs[i].undo.clear();
                        self.docs[i].redo.clear();
                    }
                    let keep = self.docs[i].selected.filter(|_| self.docs[i].name == name);
                    let same = matches!(&self.docs[i].kind, DocKind::Device { origin: Origin::Live { setlist: s, index: x }, .. } if (*s, *x) == (setlist, index));
                    self.docs[i].kind = DocKind::Device { preset, origin };
                    self.docs[i].path = None;
                    // The copy read back after an edit of the same loaded preset (a window edit or the assistant's) is still unsaved
                    // until it is saved or reloaded; a preset loaded or reloaded by hand, or another one, starts clean.
                    let keep_mark = live && matches!(purpose, Purpose::Edit | Purpose::Reread) && !asked && same && self.docs[i].dirty;
                    self.docs[i].dirty = keep_mark;
                    self.docs[i].title = title;
                    self.docs[i].name = name;
                    self.docs[i].selected = keep;
                    if live && !asked && !self.docs[self.active.min(self.docs.len() - 1)].is_live() && self.view == View::Editor {
                        // Do not pull the person away from another tab on a refresh.
                    } else {
                        self.active = i;
                    }
                } else {
                    // The copies kept from an earlier link are out of date now: the live tab replaces them.
                    // (One with changes is kept.)
                    if live {
                        while let Some(i) = self.docs.iter().position(|d| {
                            !d.dirty
                                && d.path.is_none()
                                && d.title.ends_with(" (offline)")
                                && matches!(d.kind, DocKind::Device { origin: Origin::File, .. })
                        }) {
                            self.close_tab(i);
                        }
                    }
                    self.docs.push(Doc::new(title, name, None, DocKind::Device { preset, origin }, false));
                    // A live tab that comes back (it was closed, or the link was made again) does not pull the
                    // person off a tab with changes they have not saved.
                    let elsewhere = self.docs.get(self.active).is_some_and(|d| !d.is_live() && d.dirty) && self.view == View::Editor;
                    // Nor does it when the person closed it: only the first one of a connection takes the focus.
                    let first = live && !std::mem::replace(&mut self.live_focused, true);
                    if !live || asked || (!elsewhere && first) {
                        self.active = self.docs.len() - 1;
                    }
                }
            }
            Err(e) => self.note(LogLevel::Bad, e),
        }
    }
}

/// Drop the selected IR slots that are not in the new list.
fn keep_existing_irs(sel: &mut std::collections::BTreeSet<i64>, list: &[(i64, String)]) {
    sel.retain(|s| list.iter().any(|(slot, _)| slot == s));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_keeps_only_slots_that_still_exist() {
        let mut sel: std::collections::BTreeSet<i64> = [1, 2, 9].into_iter().collect();
        keep_existing_irs(&mut sel, &[(1, "A".into()), (2, "B".into()), (3, "C".into())]);
        assert_eq!(sel.into_iter().collect::<Vec<_>>(), vec![1, 2]);
    }
}
