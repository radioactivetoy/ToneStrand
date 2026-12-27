//! The top-bar strips: snapshot chips, BPM and path meters.

use super::*;

/// One snapshot chip of the Studio top bar ("1 CLEAN"); `on` when it is the current one.
fn snap_chip(ui: &mut egui::Ui, n: usize, name: &str, on: bool) -> egui::Response {
    // A snapshot still called by the pedal's own "SNAPSHOT 3" shows just its number.
    let plain = name.trim().is_empty() || name.trim().eq_ignore_ascii_case(&format!("snapshot {n}"));
    let label = if plain { format!("{n}") } else { format!("{n}  {}", name.trim()) };
    let text = RichText::new(label).monospace().size(12.5).color(if on { on_accent() } else { ink() });
    crate::theme::add_steady(
        ui,
        egui::Button::new(text)
            .fill(if on { accent_fill() } else { Color32::TRANSPARENT })
            .stroke(Stroke::NONE)
            .min_size(Vec2::new(0.0, 24.0)),
    )
}

/// The top bar's preset strip for a .hlx preset: BPM and the snapshot chips
/// (click to recall; right-click to rename, copy, paste, duplicate or delete; + adds one).
pub fn studio_strip_hlx(ui: &mut egui::Ui, json: &mut serde_json::Value, dirty: &mut bool) {
    let list = snapshots::list(json);
    let cur = snapshots::current(json);
    let fam = snapshots::family(json);
    let clip_id = egui::Id::unique("tonestrand-snapshot-clipboard");
    let clip: Option<(String, serde_json::Value)> = ui.data(|d| d.get_temp(clip_id));
    let mut action: Option<(&str, usize)> = None;
    egui::Frame::new().fill(bg()).corner_radius(CornerRadius::same(7)).inner_margin(egui::Margin::same(2)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (i, name) in &list {
                let r = snap_chip(ui, i + 1, name, *i == cur)
                    .on_hover_text("Recall this snapshot. Right-click to rename, copy, paste, duplicate or delete.");
                if r.clicked() && *i != cur {
                    snapshots::select(json, *i);
                    *dirty = true;
                }
                r.context_menu(|ui| {
                    let mut n = name.clone();
                    ui.horizontal(|ui| {
                        ui.label("Name");
                        let r =
                            ui.add(egui::TextEdit::singleline(&mut n).desired_width(110.0).char_limit(crate::session::SNAPSHOT_NAME_MAX));
                        theme::name_hint(ui, &n, crate::session::SNAPSHOT_NAME_MAX);
                        if r.changed() {
                            snapshots::rename(json, *i, &n);
                            *dirty = true;
                        }
                    });
                    ui.separator();
                    if ui.button("Copy").clicked() {
                        action = Some(("copy", *i));
                        ui.close();
                    }
                    let paste = clip.as_ref().map(|(f, _)| format!("Paste {f} here")).unwrap_or_else(|| "Paste".into());
                    if ui.add_enabled(clip.is_some(), egui::Button::new(paste)).clicked() {
                        action = Some(("paste", *i));
                        ui.close();
                    }
                    if ui.add_enabled(list.len() < fam.snapshot_count, egui::Button::new("Duplicate")).clicked() {
                        action = Some(("duplicate", *i));
                        ui.close();
                    }
                    ui.separator();
                    if ui.add_enabled(list.len() > 1, egui::Button::new(RichText::new("Delete").color(bad()))).clicked() {
                        action = Some(("delete", *i));
                        ui.close();
                    }
                });
            }
            if list.len() < fam.snapshot_count && ui.small_button("+").on_hover_text("Add a snapshot (a copy of the current one)").clicked()
            {
                if let Some(n) = snapshots::add(json) {
                    snapshots::select(json, n);
                    *dirty = true;
                }
            }
        });
    });
    match action {
        Some(("copy", i)) => {
            if let Some(v) = snapshots::copy(json, i) {
                let name = list
                    .iter()
                    .find(|(x, _)| *x == i)
                    .map(|(_, n)| n.clone())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| format!("Snapshot {}", i + 1));
                ui.data_mut(|d| d.insert_temp(clip_id, (name, v)));
            }
        }
        Some(("paste", i)) => {
            if let Some((_, v)) = &clip {
                snapshots::paste(json, i, v);
                *dirty = true;
            }
        }
        Some(("duplicate", i)) => {
            if i != cur {
                snapshots::select(json, i);
            }
            if let Some(n) = snapshots::add(json) {
                snapshots::select(json, n);
            }
            *dirty = true;
        }
        Some(("delete", i)) if snapshots::delete(json, i) => {
            *dirty = true;
        }
        _ => {}
    }
}

/// The top bar's snapshot chips for a pedal preset: a click switches the pedal on the live
/// preset, and only what is shown otherwise; right-click renames it or copies another snapshot into it.
pub fn studio_strip_device(ui: &mut egui::Ui, preset: &mut DevicePreset, dirty: &mut bool, live: bool, cmds: &mut Vec<Cmd>) {
    let names = preset.snapshot_names();
    if names.is_empty() {
        return;
    }
    let cur = preset.current_snapshot();
    egui::Frame::new().fill(bg()).corner_radius(CornerRadius::same(7)).inner_margin(egui::Margin::same(2)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (i, name) in names.iter().enumerate() {
                let tip = if live {
                    "Switch the pedal to this snapshot. Right-click to rename it or copy another snapshot into it."
                } else {
                    "Show and edit this snapshot (nothing goes to the pedal). Right-click to rename it or copy another snapshot into it."
                };
                let r = snap_chip(ui, i + 1, name, i == cur).on_hover_text(tip);
                if r.clicked() && i != cur {
                    if live {
                        cmds.push(Cmd::Snapshot(i as i64));
                    } else if preset.show_snapshot(i) {
                        *dirty = true;
                    }
                }
                r.context_menu(|ui| {
                    let mut n = name.clone();
                    ui.horizontal(|ui| {
                        ui.label("Name");
                        let te =
                            ui.add(egui::TextEdit::singleline(&mut n).desired_width(110.0).char_limit(crate::session::SNAPSHOT_NAME_MAX));
                        theme::name_hint(ui, &n, crate::session::SNAPSHOT_NAME_MAX);
                        if te.changed() {
                            preset.set_snapshot_name(i, &n);
                            *dirty = true;
                        }
                        if live && te.lost_focus() {
                            cmds.push(Cmd::RenameSnapshot { index: i as i64, name: n.clone() });
                        }
                    });
                    ui.separator();
                    ui.label(RichText::new(format!("Make snapshot {} the same as", i + 1)).small().color(muted()));
                    for j in (0..names.len()).filter(|j| *j != i) {
                        let from = names.get(j).filter(|s| !s.trim().is_empty()).cloned().unwrap_or_else(|| format!("Snapshot {}", j + 1));
                        if ui.button(format!("{}: {from}", j + 1)).clicked() {
                            if preset.copy_snapshot_states(j, i) {
                                // Copied onto the snapshot on screen: show what it holds now.
                                if !live && i == cur {
                                    preset.show_snapshot(i);
                                }
                                *dirty = true;
                            }
                            // On the live preset the pedal does the copy (its own copy and paste), keeping this name.
                            if live {
                                cmds.push(Cmd::CopySnapshot { from: j as i64, to: i as i64, keep_name: name.clone() });
                            }
                            ui.close();
                        }
                    }
                });
            }
        });
    });
}

/// HXtra's snapshots 4-6 of a pedal preset (HX Stomp), beside the snapshot chips: read only, greyed,
/// with the name, tempo and which blocks are on in the tip. Nothing here edits or sends anything.
pub fn studio_strip_hxtra(ui: &mut egui::Ui, preset: &DevicePreset, bank: &crate::hxtra::BankB, cat: Option<&Catalog>) {
    // The blocks of the (only) path, by wire number: the record's on/off bytes are read by that number.
    let blocks: Vec<(usize, String)> = preset
        .slots()
        .into_iter()
        .filter(|s| s.kind == Kind::Block && s.path == 0)
        .map(|s| {
            let name = match (s.model, cat) {
                (Some(m), Some(c)) => c.model_name(m),
                (Some(m), None) => format!("Model {m}"),
                (None, _) => format!("Block {}", s.position),
            };
            (s.wire_block().max(0) as usize, name)
        })
        .collect();
    egui::Frame::new().stroke(Stroke::new(1.0_f32, line())).corner_radius(CornerRadius::same(7)).inner_margin(egui::Margin::same(2)).show(
        ui,
        |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                ui.label(RichText::new("HXtra").small().color(muted()));
                for (i, snap) in bank.snapshots.iter().enumerate() {
                    let n = i + 4;
                    let label = if snap.name.is_empty() { format!("{n}") } else { format!("{n}  {}", snap.name) };
                    let mut tip = vec![format!("HXtra snapshot {n}: read-only in this version; switch to it on the pedal.")];
                    if !snap.valid {
                        tip.push("Not used yet: the pedal fills it from the current sound the first time it is picked.".into());
                    }
                    if let Some(bpm) = snap.tempo {
                        tip.push(format!("Tempo {bpm:.0} BPM"));
                    }
                    if snap.valid && !blocks.is_empty() {
                        let pick = |want: bool| {
                            blocks
                                .iter()
                                .filter(|(w, _)| snap.block_on(*w) == Some(want))
                                .map(|(_, n)| n.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        };
                        let (on, off) = (pick(true), pick(false));
                        if !on.is_empty() {
                            tip.push(format!("On: {on}"));
                        }
                        if !off.is_empty() {
                            tip.push(format!("Off: {off}"));
                        }
                    }
                    let text = RichText::new(label).monospace().size(12.5).color(muted());
                    ui.add_enabled(
                        false,
                        egui::Button::new(text).fill(Color32::TRANSPARENT).stroke(Stroke::NONE).min_size(Vec2::new(0.0, 24.0)),
                    )
                    .on_disabled_hover_text(tip.join("\n"));
                }
            });
        },
    );
}
