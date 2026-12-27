//! The tab strip, the preset bar and renaming the preset.

use super::*;

impl App {
    pub(super) fn tabs(&mut self, ui: &mut egui::Ui) {
        let mut close = None;
        let middle = ui.input(|i| i.pointer.button_clicked(egui::PointerButton::Middle));
        let font = egui::TextStyle::Body.resolve(ui.style());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
            for (i, d) in self.docs.iter().enumerate() {
                let active = i == self.active;
                let galley = ui.painter().layout_no_wrap(d.title.clone(), font.clone(), ink());
                let dot = if d.dirty { 12.0 } else { 0.0 };
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(10.0 + dot + galley.size().x + 6.0 + 16.0 + 5.0, 26.0), egui::Sense::click());
                // The close cross sits at the right end; it is its own target.
                let x_rect = egui::Rect::from_center_size(egui::pos2(rect.right() - 5.0 - 8.0, rect.center().y), Vec2::splat(16.0));
                let x_resp = ui.interact(x_rect, resp.id.with("close"), egui::Sense::click());
                crate::theme::focus_ring(ui, &resp, 7);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &d.title));
                x_resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Close {}", d.title)));
                let hot = resp.hovered() || x_resp.hovered();
                let p = ui.painter();
                let fill = if active {
                    card_hi()
                } else if hot {
                    card_bg()
                } else {
                    Color32::TRANSPARENT
                };
                p.rect_filled(rect, CornerRadius::same(7), fill);
                if active {
                    // A thin accent underline, inside the pill's lower edge.
                    let under = egui::Rect::from_min_max(
                        egui::pos2(rect.left() + 8.0, rect.bottom() - 2.0),
                        egui::pos2(rect.right() - 8.0, rect.bottom() - 1.0),
                    );
                    p.rect_filled(under, CornerRadius::same(1), accent());
                }
                let mut x = rect.left() + 10.0;
                if d.dirty {
                    // Unsaved changes: a small painted dot.
                    p.circle_filled(egui::pos2(x + 3.0, rect.center().y), 3.0, orange());
                    x += dot;
                }
                let col = if active {
                    accent()
                } else if hot {
                    ink()
                } else {
                    muted()
                };
                p.galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, col);
                if active || hot {
                    if x_resp.hovered() {
                        p.rect_filled(x_rect, CornerRadius::same(4), line());
                    }
                    let c = if x_resp.hovered() { ink() } else { muted() };
                    let m = x_rect.center();
                    let s = Stroke::new(1.4_f32, c);
                    p.line_segment([m + Vec2::new(-3.0, -3.0), m + Vec2::new(3.0, 3.0)], s);
                    p.line_segment([m + Vec2::new(-3.0, 3.0), m + Vec2::new(3.0, -3.0)], s);
                }
                let x_resp = x_resp.on_hover_text("Close");
                if x_resp.clicked() {
                    close = Some(i);
                } else if resp.clicked() && !x_resp.hovered() {
                    self.active = i;
                }
                // A middle click anywhere on the tab closes it.
                if middle && hot {
                    close = Some(i);
                }
            }
        });
        if let Some(i) = close {
            self.request_close_tab(i);
        }
    }

    /// F2: rename what is at hand. On the IRs page, the one IR picked on the pedal; in the
    /// editor, the chosen pedal preset when the pointer is over the preset list, else the
    /// open preset (its name box gets the focus, with the name selected).
    pub(super) fn rename_here(&mut self, ctx: &egui::Context) {
        match self.view {
            View::Irs if !self.irs_local && self.ir_sel.len() == 1 => {
                let slot = *self.ir_sel.iter().next().expect("one picked");
                if let Some(name) = self.irs.as_ref().and_then(|l| l.iter().find(|(s, _)| *s == slot)).map(|(_, n)| n.clone()) {
                    self.ir_rename = Some((slot, name));
                }
            }
            View::Editor => {
                let over_list = ctx.input(|i| i.pointer.hover_pos()).is_some_and(|p| self.left_rect.contains(p));
                let slot = self.chosen.filter(|_| self.connected.is_some() && over_list);
                if let Some(i) = slot {
                    self.rename = Some((self.setlist, i, self.presets.get(i).cloned().unwrap_or_default()));
                } else if !self.docs.is_empty() {
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("focus-doc-name"), true));
                }
            }
            _ => {}
        }
    }

    /// The preset's own controls: its name and kind, save / save as / library, undo / redo,
    /// and the pedal actions (save on pedal, write back, send to a slot).
    /// mode 1: the preset bar's first row (name, undo,
    /// save); 2: its second row (library and pedal actions).
    pub(super) fn doc_bar(&mut self, ui: &mut egui::Ui, i: usize, mode: u8) {
        if i >= self.docs.len() {
            return;
        }
        let connected = self.connected.is_some();
        let chosen = self.chosen;
        let chosen_name = chosen.and_then(|c| self.presets.get(c).cloned()).unwrap_or_default();
        let setlist = self.setlist;
        let backup = self.backup_dir();
        let sent_recently = self.last_live_send.is_some_and(|t| t.elapsed() < Duration::from_millis(1500));
        let mut cmds: Vec<Cmd> = Vec::new();
        let mut save = None;
        let mut confirm = None;
        let mut to_library = false;
        let mut convert: Option<Option<i64>> = None; // Some(None) an .hlx copy, Some(Some(unit)) one made for that unit
        let unit_now = self.unit;
        let mut history: Option<bool> = None; // Some(true) undo, Some(false) redo
        let cat = self.catalog.clone();
        let foreign_unit = self.llm.foreign.get(&self.docs[i].id).copied().filter(|u| *u != unit_now);
        let doc = &mut self.docs[i];
        let before = doc.before_edit();

        let header = |ui: &mut egui::Ui, doc: &mut Doc, compact: bool, cmds: &mut Vec<Cmd>| {
            let w = if compact { 190.0 } else { 320.0 };
            let font = if compact { egui::TextStyle::Body } else { egui::TextStyle::Heading };
            match &mut doc.kind {
                DocKind::Hlx { json } => {
                    let mut name = hlx::name(json);
                    let r = ui.add(egui::TextEdit::singleline(&mut name).font(font).desired_width(w));
                    focus_if_asked(ui, &r, name.chars().count());
                    if r.has_focus() {
                        theme::name_hint(ui, &name, crate::session::PRESET_NAME_MAX);
                    }
                    if r.changed() {
                        hlx::set_name(json, &name);
                        doc.title = name;
                        doc.dirty = true;
                    }
                    if !compact {
                        theme::pill(ui, "HLX file", blue());
                    }
                }
                DocKind::Device { origin: Origin::Live { setlist: sl, index }, .. } => {
                    // The live preset's name goes to the pedal when it is entered, not letter by letter. What is being
                    // typed is kept apart, so a fresh copy from the pedal does not overwrite it.
                    let (sl, index) = (*sl, *index);
                    let id = egui::Id::new(("live-name", doc.id, sl, index));
                    let mut name = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| doc.name.clone());
                    let r = ui
                        .add(
                            egui::TextEdit::singleline(&mut name)
                                .id(id)
                                .font(font)
                                .desired_width(w)
                                .char_limit(crate::session::PRESET_NAME_MAX),
                        )
                        .on_hover_text("Press Enter to rename it on the pedal (sound changes still wait for Save on pedal)");
                    focus_if_asked(ui, &r, name.chars().count());
                    if r.has_focus() {
                        theme::name_hint(ui, &name, crate::session::PRESET_NAME_MAX);
                        ui.data_mut(|d| d.insert_temp(id, name));
                    } else {
                        ui.data_mut(|d| d.remove::<String>(id));
                        let escaped = ui.input(|i| i.key_pressed(egui::Key::Escape));
                        if let Some(new) = (r.lost_focus() && connected).then(|| live_rename(&name, &doc.name, escaped)).flatten() {
                            cmds.push(Cmd::Rename { setlist: sl, index, name: new.clone() });
                            doc.title = format!("Live · {} {new}", slot_label(index.max(0) as usize));
                            // Also so that Save on pedal, right after, keeps the new name.
                            doc.name = new;
                        }
                    }
                }
                DocKind::Device { origin, .. } => {
                    let r = ui
                        .add(
                            egui::TextEdit::singleline(&mut doc.name)
                                .font(font)
                                .desired_width(w)
                                .char_limit(crate::session::PRESET_NAME_MAX),
                        )
                        .on_hover_text("The name it gets on the pedal when you write or save it");
                    focus_if_asked(ui, &r, doc.name.chars().count());
                    if r.has_focus() {
                        theme::name_hint(ui, &doc.name, crate::session::PRESET_NAME_MAX);
                    }
                    if r.changed() {
                        doc.dirty = true;
                    }
                    match origin {
                        Origin::Live { .. } => {}
                        Origin::Slot { index, .. } => {
                            theme::pill(ui, &format!("from pedal · {}", slot_label((*index).max(0) as usize)), accent())
                        }
                        Origin::File => theme::pill(ui, "pedal preset file", orange()),
                    }
                }
            }
            if doc.example && !compact {
                theme::pill(ui, "example", muted());
            }
        };
        let save_buttons = |ui: &mut egui::Ui, save: &mut Option<bool>| {
            if ui.button("Save as...").clicked() {
                *save = Some(true);
            }
            let primary = egui::Button::new(RichText::new("Save").strong().color(on_accent())).fill(accent_fill());
            if ui.add(primary).on_hover_text("Save this preset (Ctrl+S)").clicked() {
                *save = Some(false);
            }
        };
        // A pedal preset can become a .hlx (and from there be made for another unit).
        let convert_menu = |ui: &mut egui::Ui, doc: &Doc, convert: &mut Option<Option<i64>>| {
            if !matches!(doc.kind, DocKind::Device { .. }) {
                return;
            }
            ui.menu_button("Make .hlx", |ui| {
                if ui
                    .button("A .hlx copy of this preset")
                    .on_hover_text("A new tab with this preset as a .hlx file, for the unit it came from")
                    .clicked()
                {
                    *convert = Some(None);
                    ui.close_menu();
                }
                let name = crate::units::unit_name(unit_now);
                if ui
                    .button(format!("A .hlx made for the {name}"))
                    .on_hover_text("A new tab with this preset fitted to the unit set at the top, with a list of what had to change")
                    .clicked()
                {
                    *convert = Some(Some(unit_now));
                    ui.close_menu();
                }
            });
        };
        let undo_buttons = |ui: &mut egui::Ui, doc: &Doc, history: &mut Option<bool>| {
            let live_doc = doc.is_live();
            let undo_tip = if live_doc { "Not on the live preset: its changes are already on the pedal" } else { "Undo (Ctrl+Z)" };
            let (u, r) = ("⟲", "⟳");
            if ui
                .add_enabled(!live_doc && !doc.undo.is_empty(), egui::Button::new(u))
                .on_hover_text(undo_tip)
                .on_disabled_hover_text(undo_tip)
                .clicked()
            {
                *history = Some(true);
            }
            if ui.add_enabled(!live_doc && !doc.redo.is_empty(), egui::Button::new(r)).on_hover_text("Redo (Ctrl+Y)").clicked() {
                *history = Some(false);
            }
            if !live_doc && history.is_none() {
                ui.input_mut(|inp| {
                    if inp.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Z)
                        || inp.consume_key(egui::Modifiers::COMMAND, egui::Key::Y)
                    {
                        *history = Some(false);
                    } else if inp.consume_key(egui::Modifiers::COMMAND, egui::Key::Z) {
                        *history = Some(true);
                    }
                });
            }
        };
        let pedal_row = |ui: &mut egui::Ui, doc: &mut Doc, cmds: &mut Vec<Cmd>, confirm: &mut Option<(String, Cmd)>| match &doc.kind {
            DocKind::Device { preset, origin } => {
                let name = doc.name.clone();
                let mut clean = false;
                if let Origin::Live { setlist: sl, index } = origin {
                    let btn = egui::Button::new(RichText::new("Save on pedal").strong().color(on_accent())).fill(accent_fill());
                    // How the preset's controller table and the snapshots' values refer to each other: out of order, the pedal
                    // recalls the wrong values on a snapshot switch, and saving keeps that.
                    let table_problems = preset.controller_table_problems();
                    if ui
                        .add_enabled(connected, btn)
                        .on_hover_text("Keep the live changes in this preset slot (what the slot held is backed up first)")
                        .clicked()
                    {
                        let save = Cmd::SaveCurrent { setlist: *sl, index: *index, name: name.clone(), backup: backup.clone() };
                        if table_problems.is_empty() {
                            // Marked saved now; the pedal thread says so (`Event::SaveFailed`) if it did not go through.
                            cmds.push(save);
                            clean = true;
                        } else {
                            *confirm = Some((
                                format!(
                                    "This preset's controller table is out of order ({}). The pedal then recalls some knobs' values wrongly when you switch snapshots, and saving keeps it that way. Use \"Repair table\" first, or save as it is?",
                                    table_problems.join("; ")
                                ),
                                save,
                            ));
                        }
                    }
                    if !table_problems.is_empty() {
                        let tip = format!(
                            "The controller table and the snapshots' values do not match: {}.\nThe pedal recalls some knobs' values wrongly on a snapshot switch. Repair puts them in order on the pedal; nothing is saved until you press Save on pedal.",
                            table_problems.join("; ")
                        );
                        if ui
                            .add_enabled(connected, egui::Button::new(RichText::new("Repair table").color(orange())))
                            .on_hover_text(tip)
                            .clicked()
                        {
                            cmds.push(Cmd::RepairTable);
                        }
                    }
                    // Live edits have no undo: this goes back to what the pedal has stored.
                    if ui
                        .add_enabled(connected, egui::Button::new("Revert"))
                        .on_hover_text("Reload this preset from the pedal's memory and drop the live changes you haven't saved")
                        .clicked()
                    {
                        *confirm = Some((
                            format!(
                                "Reload {} from the pedal's memory? Live changes you haven't saved on the pedal are lost.",
                                slot_label((*index).max(0) as usize)
                            ),
                            Cmd::Select(*sl, *index),
                        ));
                    }
                }
                if let Origin::Slot { setlist: sl, index } = origin {
                    if ui.add_enabled(connected && doc.dirty, egui::Button::new("Write back to its slot")).clicked() {
                        // The tab stays marked as changed: it is only saved once the pedal has it (the confirm can
                        // be cancelled and the write can fail).
                        if let Some(bytes) = checked_bytes(ui, preset) {
                            *confirm = Some((
                                format!("Replace {} on the pedal with your edited version?", slot_label((*index).max(0) as usize)),
                                Cmd::WriteSlot { setlist: *sl, index: *index, name: name.clone(), doc: bytes, backup: backup.clone() },
                            ));
                        }
                    }
                }
                let label = chosen.map(|c| format!("Send to {}", slot_label(c))).unwrap_or_else(|| "Send to pedal...".into());
                let foreign_text = foreign_unit.map(|u| {
                    format!(
                        "The assistant made this for the {}, not the unit ToneStrand is set to: it cannot be sent to this pedal",
                        crate::units::unit_name(u)
                    )
                });
                let hover = if let Some(t) = &foreign_text {
                    t.as_str()
                } else if !connected {
                    "Connect to a pedal first"
                } else if chosen.is_none() {
                    "Pick a slot in the pedal list first"
                } else {
                    "Write this preset into the picked slot"
                };
                if ui
                    .add_enabled(connected && chosen.is_some() && foreign_unit.is_none(), egui::Button::new(label))
                    .on_hover_text(hover)
                    .on_disabled_hover_text(hover)
                    .clicked()
                {
                    if let (Some(c), Some(bytes)) = (chosen, checked_bytes(ui, preset)) {
                        *confirm = Some((
                            format!("Write \"{}\" into {} (now \"{}\")?", name, slot_label(c), chosen_name),
                            Cmd::WriteSlot { setlist, index: c as i64, name, doc: bytes, backup: backup.clone() },
                        ));
                    }
                }
                if let Some(e) = ui.data(|d| d.get_temp::<String>(egui::Id::new("tonestrand-send-error"))) {
                    ui.label(RichText::new(e).small().color(bad()));
                }
                if clean {
                    doc.dirty = false;
                }
            }
            DocKind::Hlx { json } => {
                let label = chosen.map(|c| format!("Send to {}", slot_label(c))).unwrap_or_else(|| "Send to pedal...".into());
                let other_unit = crate::snapshots::device(json) != crate::nam::unit();
                let hover = if !connected {
                    "Connect to a pedal first"
                } else if other_unit {
                    "This preset is for another unit: reopen it so it is converted to the connected pedal (or pick that unit at the top)"
                } else if chosen.is_none() {
                    "Pick a slot in the pedal list first"
                } else if cat.is_none() {
                    "Needs HX Edit's effect list (see Settings)"
                } else {
                    "Convert this preset to the pedal's format and write it into the picked slot (it's read back to check)"
                };
                if ui
                    .add_enabled(connected && !other_unit && chosen.is_some() && cat.is_some(), egui::Button::new(label))
                    .on_hover_text(hover)
                    .on_disabled_hover_text(hover)
                    .clicked()
                {
                    if let (Some(c), Some(catalog)) = (chosen, cat.clone()) {
                        let name = crate::hlx::name(json);
                        let warning = dsp_warning(&catalog, json).map(|w| format!("\n\n{w}")).unwrap_or_default();
                        *confirm = Some((
                            format!(
                                "Write \"{name}\" into {} (now \"{chosen_name}\")?\n\nIt is converted from .hlx using the pedal's loaded preset as the template. The slot's current preset is backed up first.{warning}",
                                slot_label(c)
                            ),
                            Cmd::WriteHlx { setlist, index: c as i64, name, json: json.clone(), cat: catalog, backup: backup.clone() },
                        ));
                    }
                }
            }
        };

        let live = doc.is_live();
        match mode {
            1 => {
                header(ui, doc, true, &mut cmds);
                if live && sent_recently {
                    // A live change just went to the pedal (a failure shows in red in the status bar).
                    ui.label(RichText::new("sent").small().color(good()));
                    ui.ctx().request_repaint_after(Duration::from_millis(200));
                }
                undo_buttons(ui, doc, &mut history);
                convert_menu(ui, doc, &mut convert);
                if live {
                    // The pedal is where a live preset is kept ("Save on pedal"); the file and
                    // library copies are quieter.
                    ui.menu_button("File", |ui| {
                        if ui.button("Save as a file...").on_hover_text("Keep a copy of this preset as a file on this computer").clicked() {
                            save = Some(true);
                            ui.close_menu();
                        }
                        if ui.button("Save to library").on_hover_text("Keep a copy in your preset library on this computer").clicked() {
                            to_library = true;
                            ui.close_menu();
                        }
                    });
                } else {
                    save_buttons(ui, &mut save);
                }
            }
            _ => {
                if !live && ui.button("📚 Save to library").on_hover_text("Keep a copy in your preset library on this computer").clicked()
                {
                    to_library = true;
                }
                // "Make .hlx" is drawn once, in the first half (both halves share one row).
                pedal_row(ui, doc, &mut cmds, &mut confirm);
            }
        }
        if save.is_none() && mode != 2 && ui.input_mut(|inp| inp.consume_key(egui::Modifiers::COMMAND, egui::Key::S)) {
            save = Some(false);
        }
        if let Some(target) = convert {
            self.convert_device_doc(i, target);
        }
        if to_library {
            self.save_to_library(i);
        }
        for c in cmds {
            self.send(c);
        }
        if let Some(c) = confirm {
            self.confirm = Some(c);
        }
        self.track_history(i, before, history);
        if let Some(as_) = save {
            self.save_doc(i, as_);
        }
    }
}

/// The name to send to the pedal when the live preset's name field is left: nothing after Escape, for an empty
/// name, or when it did not change.
fn live_rename(typed: &str, current: &str, escaped: bool) -> Option<String> {
    let typed = typed.trim();
    (!escaped && !typed.is_empty() && typed != current).then(|| typed.to_string())
}

#[cfg(test)]
mod tests {
    use super::live_rename;

    #[test]
    fn a_live_name_is_sent_only_when_it_was_really_changed() {
        assert_eq!(live_rename(" New ", "Old", false).as_deref(), Some("New"));
        assert_eq!(live_rename("Old", "Old", false), None);
        assert_eq!(live_rename("  ", "Old", false), None);
        assert_eq!(live_rename("New", "Old", true), None);
    }
}
