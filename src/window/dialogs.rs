//! Modal dialogs of the window.

use super::*;

impl App {
    pub(super) fn dialogs(&mut self, ctx: &egui::Context) {
        // What converting presets to the unit did, or why it could not.
        if let Some((title, lines, refusal)) = self.unit_report.clone() {
            let mut close = false;
            let mut undo = false;
            // The title is the first line of the card, not a bar across its top.
            egui::Window::new("unit-report")
                .title_bar(false)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_max_width(520.0);
                    ui.label(RichText::new(&title).size(17.0).strong().color(if refusal { bad() } else { ink() }));
                    ui.add_space(6.0);
                    for l in &lines {
                        ui.label(l);
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if theme::primary_button(ui, "OK").clicked() {
                            close = true;
                        }
                        if !refusal
                            && self.unit_undo.is_some()
                            && ui.button("Undo").on_hover_text("Put the unit and the converted presets back").clicked()
                        {
                            undo = true;
                        }
                    });
                });
            if undo {
                self.undo_unit_change();
            } else if close {
                self.unit_report = None;
                self.unit_undo = None;
            }
        }
        if let Some((sl, idx, mut name)) = self.rename.take() {
            let mut keep = true;
            let mut go = false;
            egui::Window::new("Rename preset").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(
                ctx,
                |ui| {
                    ui.label(format!("New name for {}:", slot_label(idx)));
                    let r = ui.add(egui::TextEdit::singleline(&mut name).char_limit(crate::session::PRESET_NAME_MAX));
                    ui.horizontal(|ui| theme::name_hint(ui, &name, crate::session::PRESET_NAME_MAX));
                    ui.horizontal(|ui| {
                        if theme::primary_button(ui, "Rename").clicked()
                            || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                        {
                            go = true;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                },
            );
            if go {
                self.send(Cmd::Rename { setlist: sl, index: idx as i64, name });
            } else if keep {
                self.rename = Some((sl, idx, name));
            }
        }
        if !self.settings.confirm_pedal {
            if let Some((_, cmd)) = self.confirm.take() {
                self.send_confirmed(cmd);
            }
        }
        self.unsaved_window(ctx);
        self.ir_plan_window(ctx);
        self.restore_window(ctx);
        self.restore_all_window(ctx);
        self.restore_all_list_window(ctx);
        self.compare_window(ctx);
        self.gig_window(ctx);
        self.meter_window(ctx);
        self.box_update_window(ctx);
        self.ir_usage_window(ctx);
        if let Some((text, cmd)) = self.confirm.take() {
            let mut result = None;
            egui::Window::new("Please confirm").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(
                ctx,
                |ui| {
                    ui.label(&text);
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if theme::primary_button(ui, "Yes, go ahead").clicked() {
                            result = Some(true);
                        }
                        if ui.button("Cancel").clicked() {
                            result = Some(false);
                        }
                    });
                },
            );
            match result {
                Some(true) => self.send_confirmed(cmd),
                Some(false) => {}
                None => self.confirm = Some((text, cmd)),
            }
        }
    }
}
