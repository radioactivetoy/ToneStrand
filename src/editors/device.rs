//! The editor for the pedal's own preset documents, and its controllers card.

use super::focus_pad;
use super::*;

mod block;
mod paths;

use block::block_panel;
use paths::{chain_section, strip};

/// The same editing context, lent for a shorter time.
fn lend<'b>(ed: &'b mut DeviceEdit<'_>) -> DeviceEdit<'b> {
    DeviceEdit { preset: &mut *ed.preset, live: ed.live, cmds: &mut *ed.cmds, cat: ed.cat, dirty: &mut *ed.dirty, doc_id: ed.doc_id }
}

// ------------------------------------------------------------ pedal preset ---

pub fn device_editor(ui: &mut egui::Ui, mut ed: DeviceEdit, selected: &mut Option<usize>, picker: &mut Option<PickerState>) {
    if strip_part() {
        strip(ui, ed.preset, ed.cat, selected);
        return;
    }
    if chain_part() {
        chain_section(ui, &mut ed, selected, picker);
    }
    if !panel_part() {
        return;
    }
    block_panel(ui, &mut ed, selected, picker);
}

/// The Controllers card of a pedal preset: every knob on an expression pedal,
/// footswitch, snapshots or MIDI, with its range (and CC), to change or remove,
/// and adding a knob. Edits are kept in the preset (written when it's saved or
/// sent); on the live preset they are also sent to the pedal at once.
pub fn device_controllers(
    ui: &mut egui::Ui,
    preset: &mut DevicePreset,
    live: bool,
    cmds: &mut Vec<Cmd>,
    cat: Option<&Catalog>,
    dirty: &mut bool,
) {
    let fam = snapshots::family_of_device(preset.unit_for(crate::nam::unit(), live));
    let mut list = preset.controllers();
    let slots = preset.slots();
    let name_of_ctl = |c: i64| snapshots::Source::from_code(c, fam).map(|s| s.label()).unwrap_or_else(|| format!("Controller {c}"));
    let snap_names: Vec<String> =
        preset.snapshot_names().into_iter().enumerate().map(|(i, n)| if n.trim().is_empty() { format!("{}", i + 1) } else { n }).collect();
    // Effects whose on/off sits on a footswitch (kept apart from knob assignments).
    let fs_blocks: Vec<(usize, i64, String, bool)> = slots
        .iter()
        .filter(|s| s.kind == Kind::Block)
        .filter_map(|s| {
            let fs = preset.block_footswitch(s.wire_block())?;
            let name = s.model.map(|m| describe(cat, m).0).unwrap_or_else(|| "Block".into());
            Some((fs, s.wire_block(), name, s.enabled.unwrap_or(true)))
        })
        .collect();
    let mut changed = false;
    // Values typed for the snapshot the preset is on: they are the knobs' values now, so they go to the block too.
    let mut snap_edits: Vec<(i64, bool, usize, Value)> = Vec::new();
    let mut remove: Option<usize> = None;
    theme::flat(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Controllers").size(17.0).strong());
            theme::help(
                ui,
                "Knobs moved by an expression pedal, a footswitch, snapshots or MIDI CC, with the range each sweeps. \
                 Changes are kept in the preset and written when you save or send it; on the live preset they go to the pedal at once.",
            );
            let total = list.len() + fs_blocks.len();
            ui.label(RichText::new(format!("{} assignment{}", total, if total == 1 { "" } else { "s" })).color(muted()));
        });
        ui.add_space(4.0);
        // The same tabs as a .hlx preset's Controllers card.
        let tab_of = |code: i64| -> usize {
            match snapshots::Source::from_code(code, fam) {
                Some(snapshots::Source::Footswitch(_)) => 0,
                Some(snapshots::Source::Exp(_)) => 1,
                Some(snapshots::Source::Snapshots) => 2,
                Some(snapshots::Source::Midi) => 3,
                None => 4,
            }
        };
        let tab_id = egui::Id::unique("dev-ctl-tab");
        let mut tab: usize = ui
            .data(|d| d.get_temp(tab_id))
            .unwrap_or_else(|| std::env::var("TONESTRAND_CTL_TAB").ok().and_then(|v| v.parse().ok()).unwrap_or(0));
        let count = |t: usize| list.iter().filter(|c| tab_of(c.controller) == t).count() + if t == 0 { fs_blocks.len() } else { 0 };
        let mut labels = vec![
            format!("Footswitches ({})", count(0)),
            format!("Expression ({})", count(1)),
            format!("Snapshots ({})", count(2)),
            format!("MIDI CC ({})", count(3)),
        ];
        if count(4) > 0 {
            labels.push(format!("Other ({})", count(4)));
        }
        labels.push("Command Center".to_owned());
        let cc_tab = labels.len() - 1;
        tab = tab.min(labels.len() - 1);
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        if let Some(t) = theme::segmented(ui, &refs, tab) {
            tab = t;
        }
        ui.data_mut(|d| d.insert_temp(tab_id, tab));
        if tab == cc_tab {
            crate::controllers::device_command_center(ui, preset, live, cmds, dirty);
            return;
        }
        ui.add_space(4.0);
        if count(tab) == 0 {
            ui.label(
                RichText::new(match tab {
                    0 => "Nothing is on a footswitch.",
                    1 => "No knob is on an expression pedal.",
                    2 => "No knob changes with the snapshots.",
                    3 => "No knob is on a MIDI CC.",
                    _ => "Nothing here.",
                })
                .color(muted()),
            );
        }
        // The pedal's switches at a glance: each one with what it does.
        if tab == 0 {
            let mut items: Vec<FootswitchItem> =
                fs_blocks.iter().map(|(fs, _, name, on)| (*fs, format!("{name}: on/off"), Some(*on))).collect();
            for c in list.iter().filter(|c| tab_of(c.controller) == 0) {
                let Some(snapshots::Source::Footswitch(n)) = snapshots::Source::from_code(c.controller, fam) else { continue };
                let slot = slots.iter().find(|s| s.wire_block() == c.wire);
                let model = slot.and_then(|s| if c.cab { s.paired } else { s.model });
                let block = model.map(|m| describe(cat, m).0).unwrap_or_else(|| format!("Position {}", c.wire));
                let knob = match (model, cat) {
                    (Some(m), Some(cat)) => cat.param(m, c.index).0,
                    _ => format!("setting {}", c.index + 1),
                };
                items.push((n as usize, format!("{block} › {knob}"), None));
            }
            let shown = if fam.name.starts_with("Helix") { fam.fs_count.min(11) } else { fam.fs_count };
            footswitch_strip(ui, shown.max(0) as usize, &items);
        }
        // Footswitches: which effects they switch on and off.
        if tab == 0 && !fs_blocks.is_empty() {
            let mut sorted = fs_blocks.clone();
            sorted.sort_by_key(|x| x.0);
            for (fs, wire, name, on) in sorted {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("FS {fs}")).strong().color(orange()));
                    ui.label(RichText::new(format!("{name}: on/off")).strong());
                    ui.label(RichText::new(if on { "(on now)" } else { "(off now)" }).small().color(muted()));
                    if ui.small_button("✖").on_hover_text("Take this effect off the footswitch").clicked() {
                        preset.set_block_footswitch(wire, None, &name, on);
                        *dirty = true;
                        if live {
                            cmds.push(Cmd::UnassignFootswitch { block: wire, fs: fs as i64 });
                        }
                    }
                });
            }
            theme::help(ui, "To put an effect on a footswitch, pick it in the chain and choose its Footswitch in the block panel.");
            ui.add_space(4.0);
        }
        let mut order: Vec<usize> = (0..list.len()).filter(|&i| tab_of(list[i].controller) == tab).collect();
        order.sort_by_key(|&i| (list[i].controller, list[i].wire));
        let mut last_ctl = -1;
        for i in order {
            let c = list[i].clone();
            if c.controller != last_ctl {
                last_ctl = c.controller;
                ui.add_space(4.0);
                ui.label(RichText::new(name_of_ctl(c.controller)).strong().color(orange()));
            }
            let slot = slots.iter().find(|s| s.wire_block() == c.wire);
            let model = slot.and_then(|s| if c.cab { s.paired } else { s.model });
            let block_name = model
                .map(|m| describe(cat, m).0)
                .or_else(|| slot.map(|s| s.kind.label().to_owned()))
                .unwrap_or_else(|| format!("Position {}", c.wire));
            let (knob, meta) = match (model, cat) {
                (Some(m), Some(cat)) => cat.param(m, c.index),
                _ => (format!("setting {}", c.index + 1), None),
            };
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                match c.kind {
                    2 => {
                        ui.label(format!("{block_name}: on/off"));
                        // A block's on/off on a MIDI CC: the number can be changed and the assignment taken off, like a knob's.
                        if c.controller == fam.midi_ctrl {
                            ui.label(RichText::new("CC").color(muted()));
                            let mut cc = c.cc;
                            if ui.add(egui::DragValue::new(&mut cc).range(0..=127)).changed() {
                                list[i].cc = cc;
                                changed = true;
                                if live {
                                    cmds.push(Cmd::SetBlockCc { block: c.wire, cc: Some(cc) });
                                }
                            }
                            if ui.small_button("✖").on_hover_text("Take this block's on/off off the MIDI CC").clicked() {
                                remove = Some(i);
                            }
                        }
                    }
                    1 => {
                        ui.label(RichText::new("a global setting").color(muted()));
                    }
                    // Under snapshot control a knob has one value per snapshot, not a range.
                    _ if c.controller == fam.snapshots_ctrl => {
                        ui.label(RichText::new(format!("{block_name} › {knob}")).strong());
                        for (s, sname) in snap_names.iter().enumerate() {
                            let (on, v) = c.snaps.get(s).cloned().flatten().unwrap_or((false, Value::Nil));
                            ui.add_space(6.0);
                            ui.label(RichText::new(sname).small().color(muted()));
                            if matches!(v, Value::Nil) {
                                ui.label(RichText::new("-").color(muted()));
                                continue;
                            }
                            // On the loaded preset the pedal only takes a value for the snapshot it is on: another
                            // snapshot's value can't be sent, so it is shown, not edited.
                            let editable = !live || s == preset.current_snapshot();
                            let r = ui
                                .add_enabled_ui(editable, |ui| ui.push_id(("snapv", i, s), |ui| bound_cell(ui, &v, meta.as_ref())).inner)
                                .inner;
                            if let Some(nv) = r {
                                if let Some(slot) = list[i].snaps.get_mut(s) {
                                    *slot = Some((on, nv.clone()));
                                    changed = true;
                                    if s == preset.current_snapshot() {
                                        snap_edits.push((c.wire, c.cab, c.index, nv));
                                    }
                                }
                            }
                        }
                        if ui.small_button("✖").on_hover_text("Take this knob off snapshot control").clicked() {
                            remove = Some(i);
                        }
                    }
                    _ => {
                        ui.label(RichText::new(format!("{block_name} › {knob}")).strong());
                        ui.label(RichText::new("from").color(muted()));
                        if let Some(v) = bound_cell(ui, &c.min, meta.as_ref()) {
                            list[i].min = v.clone();
                            changed = true;
                            if live {
                                cmds.push(Cmd::ControllerBound { max: false, block: c.wire, cab: c.cab, index: c.index as i64, value: v });
                            }
                        }
                        if let Some((nmin, nmax)) =
                            bound_slider(ui, ui.scope_id().with(("dev-bound-slider", i)), &list[i].min, &list[i].max, meta.as_ref())
                        {
                            for (is_max, old, new) in [(false, &c.min, nmin), (true, &c.max, nmax)] {
                                if *old != new {
                                    if is_max {
                                        list[i].max = new.clone();
                                    } else {
                                        list[i].min = new.clone();
                                    }
                                    changed = true;
                                    if live {
                                        cmds.push(Cmd::ControllerBound {
                                            max: is_max,
                                            block: c.wire,
                                            cab: c.cab,
                                            index: c.index as i64,
                                            value: new,
                                        });
                                    }
                                }
                            }
                        }
                        ui.label(RichText::new("to").color(muted()));
                        if let Some(v) = bound_cell(ui, &c.max, meta.as_ref()) {
                            list[i].max = v.clone();
                            changed = true;
                            if live {
                                cmds.push(Cmd::ControllerBound { max: true, block: c.wire, cab: c.cab, index: c.index as i64, value: v });
                            }
                        }
                        if c.controller == fam.midi_ctrl {
                            ui.label(RichText::new("CC").color(muted()));
                            let mut cc = c.cc;
                            if ui.add(egui::DragValue::new(&mut cc).range(1..=127)).changed() {
                                list[i].cc = cc;
                                changed = true;
                                if live {
                                    cmds.push(Cmd::ControllerCc { block: c.wire, cab: c.cab, index: c.index as i64, cc });
                                }
                            }
                        }
                        if ui.small_button("✖").on_hover_text("Take this knob off the controller").clicked() {
                            remove = Some(i);
                        }
                    }
                }
            });
        }
        // Adding a knob.
        ui.add_space(6.0);
        if let Some(cat) = cat {
            ui.menu_button(if tab == 3 { "+ Add" } else { "+ Add knob" }, |ui| {
                let sources: Vec<snapshots::Source> = match tab {
                    0 => (1..=fam.fs_count).map(snapshots::Source::Footswitch).collect(),
                    1 => (1..=fam.exp_count).map(snapshots::Source::Exp).collect(),
                    2 => vec![snapshots::Source::Snapshots],
                    3 => vec![snapshots::Source::Midi],
                    _ => {
                        let mut s = vec![snapshots::Source::Snapshots];
                        s.extend((1..=fam.exp_count).map(snapshots::Source::Exp));
                        s.extend((1..=fam.fs_count).map(snapshots::Source::Footswitch));
                        s.push(snapshots::Source::Midi);
                        s
                    }
                };
                for src in sources {
                    ui.menu_button(src.label(), |ui| {
                        for s in slots.iter().filter(|s| s.kind == Kind::Block) {
                            // The block's own knobs, and those of the cab paired with it (an amp's cab, a dual cab's second).
                            for (model, cab) in [(s.model, false), (s.paired, true)] {
                                let Some(m) = model else { continue };
                                let title = if cab { format!("{} (cab)", describe(Some(cat), m).0) } else { describe(Some(cat), m).0 };
                                ui.menu_button(title, |ui| {
                                    // A block's own on/off can go on a MIDI CC too (not a cab's, which is not a block of its own).
                                    if src == snapshots::Source::Midi && !cab {
                                        let had =
                                            list.iter().find(|c| c.kind == 2 && c.wire == s.wire_block() && c.controller == fam.midi_ctrl);
                                        let used: Vec<i64> = list.iter().filter(|c| c.controller == fam.midi_ctrl).map(|c| c.cc).collect();
                                        let r = ui.add_enabled(had.is_none(), egui::Button::new("On/off"));
                                        let r = match had {
                                            Some(h) => r.on_disabled_hover_text(format!(
                                                "Already on CC {}: take it off first, or change the number",
                                                h.cc
                                            )),
                                            None => r.on_hover_text("A MIDI CC that switches this block on and off"),
                                        };
                                        if r.clicked() {
                                            // The first number not used by another MIDI assignment of this preset.
                                            let cc = (1..=127).find(|n| !used.contains(n)).unwrap_or(1);
                                            if preset.set_block_cc(s.wire_block(), Some(cc)) {
                                                list = preset.controllers();
                                                *dirty = true;
                                                if live {
                                                    cmds.push(Cmd::SetBlockCc { block: s.wire_block(), cc: Some(cc) });
                                                }
                                            }
                                            ui.close_menu();
                                        }
                                        ui.separator();
                                    }
                                    for (k, (id, vt, _)) in cat.default_values(m).into_iter().enumerate() {
                                        let (label, meta) = cat.param(m, k);
                                        let label = if label.is_empty() { id } else { label };
                                        let taken =
                                            list.iter().any(|c| c.wire == s.wire_block() && c.index == k && c.cab == cab && c.kind == 0);
                                        if ui.add_enabled(!taken, egui::Button::new(label)).clicked() {
                                            let (lo, hi) = meta.as_ref().map(|p| (p.min, p.max)).unwrap_or((0.0, 1.0));
                                            let typed = |x: f64| match vt {
                                                2 => Value::Bool(x != 0.0),
                                                0 => Value::int(x.round() as i64),
                                                _ => Value::F32(x as f32),
                                            };
                                            let code = src.code(fam);
                                            let snaps = (0..preset.snapshot_names().len())
                                                .map(|_| {
                                                    (code == fam.snapshots_ctrl)
                                                        .then(|| (false, preset.knob_value(s.wire_block(), k, cab).unwrap_or(Value::Nil)))
                                                })
                                                .collect();
                                            let cc = if code == fam.midi_ctrl { 1 } else { 4 };
                                            if live {
                                                cmds.push(Cmd::AssignController {
                                                    block: s.wire_block(),
                                                    cab,
                                                    index: k as i64,
                                                    controller: code,
                                                    cc,
                                                });
                                            } else {
                                                let mut c = crate::devpreset::Ctl::knob(code, s.wire_block(), k);
                                                c.cab = cab;
                                                (c.min, c.max, c.cc, c.snaps) = (typed(lo), typed(hi), cc, snaps);
                                                // The pedal's order: by controller, then slot, then knob.
                                                let at = list
                                                    .iter()
                                                    .position(|x| (x.controller, x.wire, x.index) > (c.controller, c.wire, c.index))
                                                    .unwrap_or(list.len());
                                                list.insert(at, c);
                                                changed = true;
                                            }
                                            ui.close();
                                        }
                                    }
                                });
                            }
                        }
                    });
                }
            });
        }
        if !live && !list.iter().all(|c| c.kind == 0) {
            theme::help(ui, "Global settings and expression-pedal on/off assignments are kept as they are.");
        }
    });
    if let Some(i) = remove {
        let c = list.remove(i);
        changed = true;
        if live {
            cmds.push(if c.kind == 2 {
                Cmd::SetBlockCc { block: c.wire, cc: None }
            } else {
                Cmd::UnassignController { block: c.wire, cab: c.cab, index: c.index as i64 }
            });
        }
    }
    if changed {
        // On the live preset, adding and removing come back with the pedal's own document.
        preset.set_controllers(&list);
        for (wire, cab, index, value) in snap_edits {
            // The block's own value follows (the Block tab shows it), and on the live preset the pedal is told.
            if let Some(slot) = preset.slots().into_iter().find(|s| s.wire_block() == wire) {
                if cab {
                    preset.set_paired_value(slot.path, slot.position, index, value.clone());
                } else {
                    preset.set_value(slot.path, slot.position, index, value.clone());
                }
                if live {
                    cmds.push(Cmd::SetParam { block: wire, path: cab as i64, index: index as i64, value });
                }
            }
        }
        *dirty = true;
    }
}

/// The guitar input impedance and pad of a pedal preset, as two drop-downs. "Auto" and "Global" follow
/// the pedal's own settings; any other value is this preset's own. On the loaded preset a change goes to the
/// pedal at once. Nothing is drawn for a document without these settings.
pub(super) fn guitar_input_controls(ui: &mut egui::Ui, preset: &mut DevicePreset, live: bool, cmds: &mut Vec<Cmd>, dirty: &mut bool) {
    let (Some(z), Some(pad)) =
        (preset.setting_int(crate::devpreset::key::GUITAR_IN_Z), preset.setting_int(crate::devpreset::key::GUITAR_PAD))
    else {
        return;
    };
    let mut change: Option<(i64, i64)> = None;
    let help = "Guitar In-Z: Auto lets the pedal pick the impedance from the first effect in the chain (if you fixed a value in the pedal's Global Settings, an Auto preset uses that). Any other value is this preset's own and wins.\nGuitar Pad: Global uses the pedal's Global Settings; Off or On is this preset's own.";
    ui.label(RichText::new("Guitar In-Z").color(muted()));
    let mut v = z;
    let choices: Vec<(i64, &str)> = super::hlx_file::GUITAR_IN_Z.iter().enumerate().map(|(i, n)| (i as i64, *n)).collect();
    if super::hlx_file::choice_combo_w(ui, "dev-inz", &mut v, &choices, 100.0) {
        change = Some((crate::devpreset::key::GUITAR_IN_Z, v));
    }
    ui.add_space(14.0);
    ui.label(RichText::new("Guitar Pad").color(muted()));
    let mut p = pad;
    let choices: Vec<(i64, &str)> = super::hlx_file::GUITAR_PAD.iter().enumerate().map(|(i, n)| (i as i64, *n)).collect();
    if super::hlx_file::choice_combo_w(ui, "dev-pad", &mut p, &choices, 100.0) {
        change = Some((crate::devpreset::key::GUITAR_PAD, p));
    }
    theme::help(ui, help);
    if let Some((field, value)) = change {
        if preset.set_setting_int(field, value) {
            *dirty = true;
            if live {
                cmds.push(Cmd::SetSetting { field, value });
            }
        }
    }
}
