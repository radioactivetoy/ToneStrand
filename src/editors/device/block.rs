//! The pedal-document editor's block panel: the selected slot's title row, split or merge settings, footswitch, knobs and cab.

use super::*;

/// The selected slot's panel: title row, photo (or Focus pad), footswitch, knobs, and the cab's knobs.
pub(super) fn block_panel(ui: &mut egui::Ui, ed: &mut DeviceEdit, selected: &mut Option<usize>, picker: &mut Option<PickerState>) {
    let (live, cat) = (ed.live, ed.cat);
    let slots = ed.preset.slots();
    // Nothing picked yet (just opened): show the amp's knobs, or else the first effect's.
    if selected.is_none() {
        let blocks = || slots.iter().enumerate().filter(|(_, s)| s.kind == Kind::Block && s.model.is_some());
        let is_amp = |s: &SlotView| cat.zip(s.model).is_some_and(|(c, m)| c.category_name(m).starts_with("Amp"));
        *selected = blocks().find(|(_, s)| is_amp(s)).or_else(|| blocks().next()).map(|(i, _)| i);
    }

    let Some(sel) = selected.filter(|s| *s < slots.len()) else {
        ui.add_space(20.0);
        ui.vertical_centered(|ui| ui.label(RichText::new("Pick a block in the chain to see its knobs.").color(muted())));
        return;
    };
    let s = slots[sel].clone();
    // The effect's symbol when it has Focus tones (only blocks do): the Focus toggle in the header and the pad use it.
    let header_focus_sym: Option<String> = if s.kind == Kind::Block {
        s.model.zip(cat).and_then(|(m, c)| c.symbol(m)).filter(|y| focus_pad::model_for(y).is_some()).map(str::to_owned)
    } else {
        None
    };
    theme::flat(ui, |ui| {
        slot_header(ui, ed, picker, &s, &slots, header_focus_sym.as_deref());
        if s.kind == Kind::Empty {
            ui.label(RichText::new("Use Add effect to put something here.").color(muted()));
            return;
        }
        if matches!(s.kind, Kind::Input | Kind::Output) {
            io_panel(ui, &mut *ed.preset, &s, live, &mut *ed.cmds, &mut *ed.dirty);
            return;
        }
        if matches!(s.kind, Kind::Split | Kind::Join) {
            split_join_controls(ui, ed, &s, &slots);
        }
        ui.add_space(8.0);
        if s.values.is_empty() {
            ui.label(RichText::new("This block has no knobs.").color(muted()));
        }
        let sym = cat.zip(s.model).and_then(|(c, m)| c.symbol(m)).map(str::to_owned);
        // An amp + cab (or dual cab) is two sections, each with its own photo.
        let cab_sym = s.paired.zip(cat).and_then(|(m, c)| c.symbol(m)).map(str::to_owned);
        let has_photo = |x: &Option<String>| x.as_deref().is_some_and(|x| crate::modelinfo::photo(ui.ctx(), x).is_some());
        let focus_model = if s.kind == Kind::Block { sym.as_deref().and_then(focus_pad::model_for) } else { None };
        let side = (has_photo(&sym) || has_photo(&cab_sym)) && ui.available_width() > 700.0;
        let full = ui.available_width();
        let focus_on = focus_model.is_some() && sym.as_deref().is_some_and(focus_pad::in_focus);
        let touch = theme::touch();
        let pad = focus_pad::pad_size(full, ui.ctx().content_rect().height(), touch);
        let pad_w = pad.x;
        let h = if focus_on { focus_pad::panel_height(pad, touch) } else { super::BODY_H };
        // A cab with a mic: the pad stands in for the photo (as the Focus pad does), when there is room for a photo column.
        let mic_left = side && !focus_on && s.kind == Kind::Block && super::mic_pad::has_pad(cat, s.model);
        let mut content = |ui: &mut egui::Ui, left: bool| {
            if left && mic_left {
                super::mic_pad::mic_pad(
                    ui,
                    DeviceEdit { preset: &mut *ed.preset, live, cmds: &mut *ed.cmds, cat, dirty: &mut *ed.dirty, doc_id: ed.doc_id },
                    &s,
                    false,
                    Some(super::mic_pad::tile_size(super::SIDE_W, h)),
                );
                return;
            }
            if left {
                if let (Some(sy), Some(model)) = (sym.as_deref(), focus_model) {
                    let id = focus_pad::pad_id(ed.doc_id, &s, sy, ed.preset.current_snapshot());
                    let mut target = focus_pad::DeviceTarget { preset: &mut *ed.preset, slot: &s };
                    focus_pad::focus_pad(ui, &mut target, id, live, &mut *ed.cmds, &mut *ed.dirty, sy, model, pad);
                }
                return;
            }
            if s.kind == Kind::Block {
                footswitch_row(ui, ed, &s);
                ui.add_space(4.0);
            }
            if !focus_on && !mic_left {
                super::mic_pad::mic_pad(
                    ui,
                    DeviceEdit { preset: &mut *ed.preset, live, cmds: &mut *ed.cmds, cat, dirty: &mut *ed.dirty, doc_id: ed.doc_id },
                    &s,
                    false,
                    None,
                );
            }
            let focus_knobs = match (focus_on, sym.as_deref(), focus_model) {
                (true, Some(sy), Some(model)) => {
                    Some(focus_pad::knobs_for(ui.ctx(), focus_pad::pad_id(ed.doc_id, &s, sy, ed.preset.current_snapshot()), model))
                }
                _ => None,
            };
            knob_grid(
                ui,
                DeviceEdit { preset: &mut *ed.preset, live, cmds: &mut *ed.cmds, cat, dirty: &mut *ed.dirty, doc_id: ed.doc_id },
                &s,
                sel,
                false,
                focus_knobs.as_ref(),
            );
        };
        if focus_on {
            super::body_section_pad(ui, pad_w, full, h, &mut content);
        } else if mic_left {
            super::body_section_pad(ui, super::SIDE_W, full, h, &mut content);
        } else {
            super::body_section(ui, side, full, h, sym.as_deref(), |ui| content(ui, false));
        }
        cab_section(ui, ed, &s, sel, side, full, cab_sym.as_deref());
    });
}

/// The title row: the effect, its switch, and swapping or removing it.
fn slot_header(
    ui: &mut egui::Ui,
    ed: &mut DeviceEdit,
    picker: &mut Option<PickerState>,
    s: &SlotView,
    slots: &[SlotView],
    header_focus_sym: Option<&str>,
) {
    let DeviceEdit { preset, live, cmds, cat, dirty, .. } = lend(ed);
    // Header: the effect, its switch, and swapping or removing it.
    ui.horizontal(|ui| {
        if s.kind == Kind::Empty {
            block_header(ui, line(), "Empty slot", &format!("position {}", s.wire_block()));
        } else {
            let (name, cname, col) = s.model.map(|m| describe(cat, m)).unwrap_or((s.kind.label().to_owned(), "".into(), muted()));
            let based = s.model.zip(cat).and_then(|(m, c)| c.symbol(m)).and_then(crate::modelinfo::based_on);
            let symbol = s.model.zip(cat).and_then(|(m, c)| c.symbol(m)).unwrap_or_default().to_owned();
            let kind = crate::icons::kind_label(&cname, s.paired.is_some());
            if matches!(s.kind, Kind::Input | Kind::Output) {
                io_header(ui, s.kind == Kind::Input, &name);
            } else {
                block_header_icon(ui, col, &kind, &symbol, &name, &based_line(&name, based));
                if let Some(about) = crate::modelinfo::about(&symbol) {
                    theme::help(ui, &about);
                }
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(mut on) = s.enabled {
                let label = if on { "ON" } else { "OFF" };
                if super::switch_response(ui, label, on).clicked() {
                    on = !on;
                    preset.set_enabled(s.path, s.position, on);
                    *dirty = true;
                    if live {
                        cmds.push(Cmd::SetEnabled { block: s.wire_block(), enabled: on });
                    }
                }
            }
            if matches!(s.kind, Kind::Block | Kind::Empty) {
                if s.kind == Kind::Block && ui.button(RichText::new("Remove").color(bad())).clicked() {
                    if live {
                        cmds.push(Cmd::ClearBlock { block: s.wire_block() });
                    }
                    preset.clear_slot(s.path, s.position);
                    *dirty = true;
                }
                match cat {
                    Some(c) => {
                        let label = if s.kind == Kind::Empty { "Add effect..." } else { "Change effect..." };
                        if ui.button(label).clicked() {
                            *picker = Some(change_picker(c, slots, s));
                        }
                    }
                    None => {
                        ui.label(RichText::new("Effect list needs HX Edit's files").small().color(muted()));
                    }
                }
                // Right to left: this sits just before (left of) "Change effect...".
                if let Some(sy) = header_focus_sym {
                    let on = focus_pad::in_focus(sy);
                    if super::switch_button(ui, "Focus", on) {
                        focus_pad::set_focus(sy, !on);
                    }
                }
            }
        });
    });
}

/// The settings of a split or a merge: where it sits, and (for a merge of lanes that stay apart) lane B's output.
fn split_join_controls(ui: &mut egui::Ui, ed: &mut DeviceEdit, s: &SlotView, slots: &[SlotView]) {
    let preset: &DevicePreset = ed.preset;
    let in_path: Vec<&SlotView> = slots.iter().filter(|x| x.path == s.path).collect();
    let (part, main_slots, _) = super::paths::cut(&in_path);
    let out = part.output;
    let main_positions: Vec<usize> = main_slots.iter().map(|x| x.position).collect();
    let attach_of = |p: Option<usize>| p.and_then(|p| preset.attach(s.path, p));
    let shared::Columns { cols, split_col: sp_col, merge_col: jp_col } =
        shared::columns(&main_positions, attach_of(part.split), attach_of(part.join), chain::COLS);
    let merge = s.kind == Kind::Join;
    let min_c = if merge { sp_col } else { 0 };
    let max_c = if merge { cols } else { jp_col.min(cols.saturating_sub(1)) };
    let cur = (if merge { jp_col } else { sp_col }).clamp(min_c, max_c);
    // The lanes don't merge: lane B has its own output, with its own destination.
    lane_b_controls(ui, ed, s, merge);
    let DeviceEdit { preset, live, cmds, dirty, .. } = lend(ed);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Position").color(muted()));
        if let Some(new) = shared::position_stepper(ui, cur as i64, min_c as i64, max_c as i64) {
            super::paths::put_marker(preset, live, cmds, s, shared::attach_for(&main_positions, new as usize, out), merge);
            *dirty = true;
        }
    });
}

/// Lane B's output and its pan and level, for a merge of lanes that don't merge again.
fn lane_b_controls(ui: &mut egui::Ui, ed: &mut DeviceEdit, s: &SlotView, merge: bool) {
    let DeviceEdit { preset, live, dirty, .. } = lend(ed);
    if merge && !preset.lanes_merge(s.path) {
        if let Some(route) = preset.lane_b_output(s.path) {
            let fam = snapshots::family_of_device(preset.unit_for(crate::nam::unit(), live));
            let mut names: Vec<(i64, String)> =
                crate::routes::route_names(fam, false, s.path > 0).into_iter().map(|(v, n)| (v, n.to_owned())).collect();
            if !names.iter().any(|(v, _)| *v == route) {
                names.push((route, format!("Other ({route})")));
            }
            let shown = names.iter().find(|(v, _)| *v == route).map(|(_, n)| n.clone()).unwrap_or_default();
            let mut pick = route;
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Lane B output").color(muted()));
                        // Connected, a change would only be in this window: the pedal has no command for it yet.
                        ui.add_enabled_ui(!live, |ui| {
                            egui::ComboBox::from_id_salt(("dev-route-b", s.global)).selected_text(shown).width(150.0).show_ui(ui, |ui| {
                                for (v, n) in &names {
                                    ui.selectable_value(&mut pick, *v, n);
                                }
                            });
                        });
                        theme::help(
                            ui,
                            "Where the lower lane's sound goes, since it doesn't merge back. Saved with the preset; while connected, change it on the pedal or in HX Edit.",
                        );
                    });
            if pick != route {
                preset.set_lane_b_output(s.path, pick);
                *dirty = true;
            }
            // Its pan and level, as an output has them (read only while connected, like the destination).
            let knobs = preset.lane_b_values(s.path);
            let mut edited: Option<(usize, Value)> = None;
            ui.add_space(6.0);
            ui.add_enabled_ui(!live, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 12.0);
                    for (vi, (name, meta)) in io_params_pedal(false).into_iter().enumerate() {
                        if let Some(v) = knobs.get(vi) {
                            let (nv, _) = param_cell(ui, &format!("Lane B {}", name.to_lowercase()), Some(&meta), v);
                            if let Some(nv) = nv {
                                edited = Some((vi, nv));
                            }
                        }
                    }
                });
            });
            if let Some((vi, nv)) = edited {
                preset.set_lane_b_value(s.path, vi, nv);
                *dirty = true;
            }
        }
    }
}

/// Which footswitch turns this block on and off.
fn footswitch_row(ui: &mut egui::Ui, ed: &mut DeviceEdit, s: &SlotView) {
    let DeviceEdit { preset, live, cmds, cat, dirty, .. } = lend(ed);
    let fam = snapshots::family_of_device(preset.unit_for(crate::nam::unit(), live));
    let wire = s.wire_block();
    let current = preset.block_footswitch(wire);
    ui.horizontal(|ui| {
                ui.label(RichText::new("Footswitch").color(muted()));
                let mut pick = current.unwrap_or(0);
                egui::ComboBox::from_id_salt(("dev-fs", wire))
                    .selected_text(if pick == 0 { "None".to_owned() } else { format!("FS {pick}") })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut pick, 0, "None");
                        for n in 1..=fam.fs_count.max(0) as usize {
                            ui.selectable_value(&mut pick, n, format!("FS {n}"));
                        }
                    });
                if pick != current.unwrap_or(0) {
                    let label = s.model.and_then(|m| cat.map(|c| c.model_name(m))).unwrap_or_default();
                    preset.set_block_footswitch(wire, (pick > 0).then_some(pick), &label, s.enabled.unwrap_or(true));
                    *dirty = true;
                    if live {
                        if let Some(old) = current {
                            cmds.push(Cmd::UnassignFootswitch { block: wire, fs: old as i64 });
                        }
                        if pick > 0 {
                            cmds.push(Cmd::AssignFootswitch { block: wire, fs: pick as i64 });
                        }
                    }
                }
                theme::help(ui, "The footswitch that turns this block on and off. Knobs on footswitches, expression pedals, snapshots and MIDI are in the Controllers card below.");
            });
}

/// The paired cab (or second cab) of an amp (or dual cab), with its knobs.
fn cab_section(ui: &mut egui::Ui, ed: &mut DeviceEdit, s: &SlotView, sel: usize, side: bool, full: f32, cab_sym: Option<&str>) {
    let DeviceEdit { preset, live, cmds, cat, dirty, doc_id } = lend(ed);
    if let Some(cab) = s.paired {
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(6.0);
        let mic_left = side && super::mic_pad::has_pad(cat, Some(cab));
        let h = super::BODY_H;
        let mut section = |ui: &mut egui::Ui, left: bool| {
            if left {
                super::mic_pad::mic_pad(
                    ui,
                    DeviceEdit { preset: &mut *preset, live, cmds: &mut *cmds, cat, dirty: &mut *dirty, doc_id },
                    s,
                    true,
                    Some(super::mic_pad::tile_size(super::SIDE_W, h)),
                );
                return;
            }
            let (name, _, col) = describe(cat, cab);
            let dual = s.model.zip(cat).is_some_and(|(m, c)| c.symbol(m).is_some_and(|x| x.starts_with("HD2_Cab")));
            let mut pick = None;
            ui.horizontal(|ui| {
                block_header(ui, col, &name, if dual { "second cab" } else { "cab in this block" });
                if let Some(c) = cat {
                    pick = cab_menu(ui, c, cab, dual);
                }
            });
            if let (Some(new), Some(c), Some(first)) = (pick, cat, s.model) {
                preset.set_paired_model(c, s.path, s.position, new);
                *dirty = true;
                if live {
                    cmds.push(Cmd::SetModel { block: s.wire_block(), model: first, paired: Some(new) });
                }
            }
            ui.add_space(4.0);
            if !mic_left {
                super::mic_pad::mic_pad(
                    ui,
                    DeviceEdit { preset: &mut *preset, live, cmds: &mut *cmds, cat, dirty: &mut *dirty, doc_id },
                    s,
                    true,
                    None,
                );
            }
            knob_grid(ui, DeviceEdit { preset: &mut *preset, live, cmds: &mut *cmds, cat, dirty: &mut *dirty, doc_id }, s, sel, true, None);
        };
        if mic_left {
            super::body_section_pad(ui, super::SIDE_W, full, h, &mut section);
        } else {
            super::body_section(ui, side, full, h, cab_sym, |ui| section(ui, false));
        }
    }
}
