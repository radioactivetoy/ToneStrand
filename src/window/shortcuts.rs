//! Window-wide keyboard shortcuts and the shortcuts list.

use super::*;

impl App {
    /// Window-wide keys: Ctrl+W closes the tab, Ctrl+O opens a file, Ctrl+N starts a new
    /// preset, Ctrl+Tab / Ctrl+Shift+Tab move between tabs. (Ctrl+S, Ctrl+Z and Ctrl+Y are
    /// handled with the preset's bar.) They are left alone while a text field has the keyboard
    /// or a question is showing.
    pub(super) fn shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() || self.close_ask.is_some() || self.confirm.is_some() || self.unit_report.is_some() {
            return;
        }
        let ctrl = egui::Modifiers::COMMAND;
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F1)) {
            self.show_shortcuts = !self.show_shortcuts;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F2)) {
            self.rename_here(ctx);
        }
        let (close, open, new, prev, next) = ctx.input_mut(|i| {
            (
                i.consume_key(ctrl, egui::Key::W),
                i.consume_key(ctrl, egui::Key::O),
                i.consume_key(ctrl, egui::Key::N),
                // The shifted one first: Ctrl+Tab alone must not match it.
                i.consume_key(ctrl | egui::Modifiers::SHIFT, egui::Key::Tab),
                i.consume_key(ctrl, egui::Key::Tab),
            )
        });
        if open {
            self.view = View::Editor;
            self.open_file_dialog();
        }
        if new {
            self.view = View::Editor;
            self.new_preset();
        }
        if self.view != View::Editor || self.docs.is_empty() {
            return;
        }
        let n = self.docs.len();
        let here = self.active.min(n - 1);
        if close {
            self.request_close_tab(here);
        } else if prev {
            self.active = (here + n - 1) % n;
        } else if next {
            self.active = (here + 1) % n;
        }
    }

    /// The list of keyboard shortcuts (F1, or the Shortcuts button in the status bar).
    pub(super) fn shortcuts_window(&mut self, ctx: &egui::Context) {
        if !self.show_shortcuts {
            return;
        }
        let mut open = true;
        egui::Window::new("Keyboard shortcuts")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                let sections: [(&str, &[(&str, &str)]); 4] = [
                    (
                        "Presets",
                        &[
                            ("Ctrl+O", "Open a preset file"),
                            ("Ctrl+N", "New preset"),
                            ("Ctrl+S", "Save"),
                            ("Ctrl+W", "Close the tab"),
                            ("Ctrl+Tab / Ctrl+Shift+Tab", "Next / previous tab"),
                            ("Ctrl+Z / Ctrl+Y", "Undo / redo (not on the live preset)"),
                            ("F2", "Rename: the preset, or the pedal preset or IR you point at"),
                        ],
                    ),
                    (
                        "The chain (click a block first)",
                        &[
                            ("Arrow keys", "Pick the next block"),
                            ("Space", "Switch the block on or off"),
                            ("Enter", "Change the effect"),
                            ("Delete", "Remove the block"),
                        ],
                    ),
                    (
                        "Only the keyboard",
                        &[
                            ("Tab / Shift+Tab", "Move to the next / previous control; a ring shows where you are"),
                            ("Enter or Space", "Press the control that has the ring (a block, a button, a trigger)"),
                            ("Knobs: arrows", "Change the value (Shift = fine); Page Up / Down big steps"),
                            ("Knobs: Home / End", "Lowest / highest value; Delete or Backspace for the default"),
                        ],
                    ),
                    ("Anywhere", &[("F1", "This list"), ("Ctrl+Shift+T", "The hidden Tests page")]),
                ];
                for (title, rows) in sections {
                    ui.label(RichText::new(title).small().strong().color(muted()));
                    egui::Grid::new(("shortcuts", title)).num_columns(2).min_col_width(210.0).spacing([18.0, 4.0]).show(ui, |ui| {
                        for (keys, what) in rows {
                            ui.label(RichText::new(*keys).monospace().color(accent()));
                            ui.label(*what);
                            ui.end_row();
                        }
                    });
                    ui.add_space(8.0);
                }
            });
        if !open {
            self.show_shortcuts = false;
        }
    }
}
