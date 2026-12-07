//! A preset dropped on another slot of the pedal's list: the "Copy, swap or move" dialog.

use super::*;

impl App {
    /// A preset was dropped on another slot of the pedal's list: copy, swap or move.
    pub(in crate::window) fn slot_drop_dialog(&mut self, ctx: &egui::Context) {
        use crate::device::SlotOp;
        let Some((from, to)) = self.slot_drop else { return };
        let empty = |i: usize| self.presets.get(i).is_none_or(|n| n.trim().is_empty());
        let name = |i: usize| if empty(i) { "<empty>".to_owned() } else { self.presets[i].clone() };
        if empty(from) || from == to {
            self.slot_drop = None;
            return;
        }
        let target_empty = empty(to);
        // None: still asking. Some(None): cancelled. Some(Some(op)): go.
        let mut choice: Option<Option<SlotOp>> = None;
        let (lf, lt) = (slot_label(from), slot_label(to));
        egui::Window::new("Copy, swap or move").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(
            ctx,
            |ui| {
                ui.label(RichText::new(format!("{lf}  \"{}\"   onto   {lt}  \"{}\"", name(from), name(to))).strong());
                ui.add_space(2.0);
                ui.label(
                    RichText::new(if target_empty {
                        format!("{lt} is empty. Copy keeps {lf} as it is; Move empties it. Whatever changes is backed up first.")
                    } else {
                        format!("{lt} is backed up before it is replaced (and {lf} too, if you swap).")
                    })
                    .small()
                    .color(muted()),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if theme::primary_button(ui, &format!("Copy to {lt}")).on_hover_text(format!("{lf} stays as it is")).clicked() {
                        choice = Some(Some(SlotOp::Copy));
                    }
                    if target_empty {
                        if ui.button(format!("Move to {lt}")).on_hover_text(format!("{lf} is emptied")).clicked() {
                            choice = Some(Some(SlotOp::Move));
                        }
                    } else if ui.button(format!("Swap with {lt}")).on_hover_text("The two presets change places").clicked() {
                        choice = Some(Some(SlotOp::Swap));
                    }
                    if ui.button("Cancel").clicked() {
                        choice = Some(None);
                    }
                });
            },
        );
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            choice = Some(None);
        }
        match choice {
            Some(Some(op)) => {
                self.slot_drop = None;
                let (setlist, backup) = (self.setlist, self.backup_dir());
                self.send(Cmd::SlotOp { setlist, from: from as i64, to: to as i64, op, backup });
            }
            Some(None) => self.slot_drop = None,
            None => {}
        }
    }
}
