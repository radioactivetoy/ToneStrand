//! Asking before something drops the loaded preset's unsaved changes: loading another preset from the list, or writing,
//! clearing or moving over the loaded slot. The loaded preset's edit buffer is on the pedal, so such a command loses
//! whatever was changed since it was loaded. Asked only when the live tab is marked as changed, and only while
//! `Settings::confirm_unsaved_switch` is on. The assistant has its own refusals (`select_preset`, `audition_preset`) and
//! does not come through here. Changes made on the pedal itself (its knobs and footswitches) are not recognised, so they
//! are not counted.

use super::*;

/// What is waiting: the command, and what the loaded preset is called and where it is stored.
pub(in crate::window) struct UnsavedAsk {
    cmd: Cmd,
    name: String,
    setlist: i64,
    index: i64,
}

/// Whether `cmd` replaces what the pedal has loaded at `(setlist, index)`.
fn replaces_loaded(cmd: &Cmd, loaded: (i64, i64)) -> bool {
    match cmd {
        Cmd::Select(..) => true,
        Cmd::WriteSlot { setlist, index, .. } | Cmd::WriteHlx { setlist, index, .. } | Cmd::Clear { setlist, index, .. } => {
            (*setlist, *index) == loaded
        }
        Cmd::SlotOp { setlist, from, to, .. } => *setlist == loaded.0 && (*from == loaded.1 || *to == loaded.1),
        _ => false,
    }
}

impl App {
    /// The loaded preset's place and name, when it has changes that would be lost.
    fn unsaved_live(&self) -> Option<(i64, i64, String)> {
        self.docs.iter().find(|d| d.is_live() && d.dirty).and_then(|d| match &d.kind {
            DocKind::Device { origin: Origin::Live { setlist, index }, .. } => Some((*setlist, *index, d.name.clone())),
            _ => None,
        })
    }

    /// Send a command from the window; if it would drop unsaved changes of the loaded preset, ask first.
    pub(super) fn send_replacing(&mut self, cmd: Cmd) {
        if let Some(cmd) = self.gate_unsaved(cmd) {
            self.send(cmd);
        }
    }

    /// A command the person already confirmed in its own dialog. A reload (Revert) said what is lost, so it is not asked again.
    pub(super) fn send_confirmed(&mut self, cmd: Cmd) {
        if matches!(cmd, Cmd::Select(..)) {
            self.send(cmd);
        } else {
            self.send_replacing(cmd);
        }
    }

    /// The command back when it may go ahead now; `None` when it waits for the answer.
    fn gate_unsaved(&mut self, cmd: Cmd) -> Option<Cmd> {
        if !self.settings.confirm_unsaved_switch || self.link.is_none() {
            return Some(cmd);
        }
        let Some((setlist, index, name)) = self.unsaved_live() else { return Some(cmd) };
        if !replaces_loaded(&cmd, (setlist, index)) {
            return Some(cmd);
        }
        if self.unsaved_ask.is_some() {
            return None;
        }
        self.unsaved_ask = Some(UnsavedAsk { cmd, name, setlist, index });
        None
    }

    /// The answer: save the loaded preset to its slot first (the normal save, which keeps a backup), go on without saving,
    /// or cancel.
    pub(super) fn unsaved_decide(&mut self, save: Option<bool>) {
        let Some(a) = self.unsaved_ask.take() else { return };
        match save {
            None => {}
            Some(save) => {
                if save {
                    let backup = self.backup_dir();
                    self.send(Cmd::SaveCurrent { setlist: a.setlist, index: a.index, name: a.name.clone(), backup });
                }
                if let Some(d) = self.docs.iter_mut().find(|d| d.is_live()) {
                    // Saved, or dropped by what follows: either way nothing is left unsaved. `SaveFailed` marks it again.
                    d.dirty = false;
                }
                self.send(a.cmd);
            }
        }
    }

    pub(super) fn unsaved_window(&mut self, ctx: &egui::Context) {
        let Some(a) = &self.unsaved_ask else { return };
        let text = format!(
            "\"{}\" ({}) has changes that are not saved to its slot. Going on drops them.",
            a.name,
            slot_label(a.index.max(0) as usize)
        );
        let mut answer = None;
        egui::Window::new("Unsaved changes").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(
            ctx,
            |ui| {
                ui.label(text);
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if theme::primary_button(ui, "Save it first").clicked() {
                        answer = Some(Some(true));
                    }
                    if ui.button("Go on without saving").clicked() {
                        answer = Some(Some(false));
                    }
                    if ui.button("Cancel").clicked() {
                        answer = Some(None);
                    }
                });
            },
        );
        if let Some(r) = answer {
            self.unsaved_decide(r);
        }
    }
}
