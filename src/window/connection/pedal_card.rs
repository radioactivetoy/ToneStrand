//! The "Presets" card: the pedal's setlists and preset list, backups and what can be done with a slot.

use super::*;

impl App {
    pub(in crate::window) fn pedal_card(&mut self, ui: &mut egui::Ui) {
        side_section(ui, "Presets", |ui| {
            if self.connected.is_none() {
                self.connect_prompt(ui);
                return;
            }
            if !self.setlists.is_empty() {
                // The setlist just asked for is shown while its presets are on their way; until they arrive the list
                // (and every action on it) still belongs to the setlist it was read from.
                let shown = self.setlist_asked.unwrap_or(self.setlist);
                let current = self.setlists.get(shown as usize).cloned().unwrap_or_default();
                egui::ComboBox::from_id_salt("setlist").selected_text(current).width(ui.available_width() - 8.0).show_ui(ui, |ui| {
                    for (i, s) in self.setlists.clone().iter().enumerate() {
                        if ui.selectable_label(i as i64 == shown, s).clicked() {
                            self.setlist_asked = Some(i as i64);
                            self.chosen = None;
                            self.send(Cmd::Presets(i as i64));
                        }
                    }
                });
            }
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("🔍 Filter presets").desired_width(f32::INFINITY));
            ui.horizontal_wrapped(|ui| {
                ui.menu_button("Backups", |ui| {
                    if ui.button("Back up this setlist...").on_hover_text("Save every preset of this setlist as files").clicked() {
                        ui.close_menu();
                        if cfg!(target_os = "android") {
                            self.back_up_setlist_here();
                        } else {
                            let id = crate::platform::FileDialog::new().set_directory(&self.library_dir).pick_folder();
                            self.start_pick(id, picks::Pick::BackupAllFolder(self.setlist, self.presets.len(), self.presets.clone()));
                        }
                    }
                    if ui
                        .button("Back up the whole pedal...")
                        .on_hover_text("Every setlist and all User IRs, into a new folder inside the one you pick")
                        .clicked()
                    {
                        ui.close_menu();
                        if cfg!(target_os = "android") {
                            self.back_up_pedal_here();
                        } else {
                            let id = crate::platform::FileDialog::new().set_directory(&self.library_dir).pick_folder();
                            self.start_pick(id, picks::Pick::FullBackupFolder);
                        }
                    }
                    ui.separator();
                    if ui.button("Restore a backed-up preset...").on_hover_text("Write a backed-up preset back into a slot").clicked() {
                        ui.close_menu();
                        self.open_restore();
                    }
                    if ui
                        .button("Restore the whole pedal...")
                        .on_hover_text("Write back a folder made by \"Back up the whole pedal\": every preset and IR in it, after showing what it holds")
                        .clicked()
                    {
                        ui.close_menu();
                        self.open_restore_all();
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    theme::help(
                        ui,
                        if theme::touch() {
                            "Press, hold and move a preset onto another slot to copy, swap or move it; press and hold without moving for more. Whatever it replaces is backed up first."
                        } else {
                            "Drag a preset onto another slot to copy, swap or move it. Whatever it replaces is backed up first."
                        },
                    );
                });
            });
            ui.add_space(4.0);
            let current_idx = self.current.as_ref().filter(|c| c.0 == self.setlist).map(|c| c.1);
            let filter = self.filter.to_lowercase();
            let row_h = 24.0;
            let presets = self.presets.clone();
            let sl = self.setlist;
            // Leave room under the list for the buttons of the picked preset (their height as
            // last drawn: one row, or two when the panel is narrow).
            let actions_id = egui::Id::new("preset-actions-height");
            let reserve = if self.chosen.is_some() { ui.data(|d| d.get_temp::<f32>(actions_id)).unwrap_or(40.0) + 8.0 } else { 0.0 };
            egui::ScrollArea::vertical()
                .id_salt("presets")
                .max_height((ui.available_height() - 10.0 - reserve).max(160.0))
                .auto_shrink([false, true])
                .drag_to_scroll(!crate::theme::carrying(ui.ctx()))
                .show(ui, |ui| {
                    for (i, name) in presets.iter().enumerate() {
                        if !filter.is_empty() && !name.to_lowercase().contains(&filter) {
                            continue;
                        }
                        let is_current = current_idx == Some(i as i64);
                        let is_chosen = self.chosen == Some(i);
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), crate::theme::list_row_sense());
                        crate::theme::focus_ring(ui, &resp, 5);
                        resp.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                true,
                                format!("{} {name}{}", slot_label(i), if is_current { ", loaded" } else { "" }),
                            )
                        });
                        let fill = if is_chosen {
                            accent().linear_multiply(0.22)
                        } else if resp.hovered() {
                            card_hi()
                        } else {
                            Color32::TRANSPARENT
                        };
                        let p = ui.painter();
                        p.rect_filled(rect, CornerRadius::same(5), fill);
                        if is_current {
                            p.rect_filled(egui::Rect::from_min_size(rect.min, Vec2::new(3.0, row_h)), CornerRadius::same(2), accent());
                        }
                        p.text(
                            rect.left_center() + Vec2::new(10.0, 0.0),
                            egui::Align2::LEFT_CENTER,
                            slot_label(i),
                            egui::FontId::monospace(12.5),
                            if is_current { accent() } else { muted() },
                        );
                        let shown = if name.trim().is_empty() { "<empty>" } else { name.as_str() };
                        p.text(
                            rect.left_center() + Vec2::new(52.0, 0.0),
                            egui::Align2::LEFT_CENTER,
                            shown,
                            egui::FontId::proportional(14.0),
                            ink(),
                        );
                        // Drag a preset onto another slot to copy, swap or move it.
                        if !presets[i].trim().is_empty() {
                            crate::theme::row_payload(&resp, PresetDrag(i));
                        }
                        if resp.dnd_hover_payload::<PresetDrag>().is_some_and(|d| d.0 != i) {
                            ui.painter().rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.5_f32, accent()), egui::StrokeKind::Inside);
                        }
                        if let Some(from) = resp.dnd_release_payload::<PresetDrag>() {
                            if from.0 != i {
                                self.slot_drop = Some((from.0, i));
                            }
                        }
                        if resp.clicked() {
                            self.chosen = Some(i);
                        }
                        if resp.double_clicked() {
                            self.send(Cmd::Select(sl, i as i64));
                        }
                        crate::theme::row_menu(&resp, |ui| {
                            if ui.button("Load on the pedal").clicked() {
                                self.send(Cmd::Select(sl, i as i64));
                                ui.close_menu();
                            }
                            if ui.button("Open in editor").clicked() {
                                self.send(Cmd::FetchSlot { setlist: sl, index: i as i64, purpose: Purpose::Edit });
                                ui.close_menu();
                            }
                            if ui.button("Save to a file...").clicked() {
                                self.send(Cmd::FetchSlot { setlist: sl, index: i as i64, purpose: Purpose::SaveToFile });
                                ui.close_menu();
                            }
                            if ui.button("Rename...").clicked() {
                                self.rename = Some((sl, i, name.clone()));
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button(RichText::new("Clear slot").color(bad())).clicked() {
                                self.confirm = Some((
                                    format!(
                                        "Clear {} \"{}\"? This empties the slot on the pedal. The preset is backed up first.",
                                        slot_label(i),
                                        name
                                    ),
                                    Cmd::Clear { setlist: sl, index: i as i64, backup: self.backup_dir() },
                                ));
                                ui.close_menu();
                            }
                        });
                    }
                });
            if let Some(i) = self.chosen {
                ui.add_space(4.0);
                let row = ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(slot_label(i)).monospace().color(accent()));
                    if theme::primary_button(ui, "Load").clicked() {
                        self.send(Cmd::Select(sl, i as i64));
                    }
                    if ui.button("Edit").clicked() {
                        self.send(Cmd::FetchSlot { setlist: sl, index: i as i64, purpose: Purpose::Edit });
                    }
                    if ui.button("Rename").clicked() {
                        self.rename = Some((sl, i, self.presets.get(i).cloned().unwrap_or_default()));
                    }
                    if ui.button("To file").clicked() {
                        self.send(Cmd::FetchSlot { setlist: sl, index: i as i64, purpose: Purpose::SaveToFile });
                    }
                });
                ui.data_mut(|d| d.insert_temp(actions_id, row.response.rect.height()));
            }
        });
    }
}

/// What is being dragged in the pedal's preset list: the slot it came from.
struct PresetDrag(usize);
