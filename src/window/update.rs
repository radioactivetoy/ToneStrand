//! Telling the person a newer ToneStrand exists, and installing it from inside the app.

use super::*;
use crate::updates::{self, Found, Note};

#[derive(Default)]
pub(super) struct UpdateState {
    started: bool,
    checking: Option<Receiver<Found>>,
    pub found: Option<Found>,
    installing: Option<Receiver<Result<(), String>>>,
    error: Option<String>,
    dismissed: bool,
    /// The "What's new" window is open.
    pub show_notes: bool,
}

impl App {
    fn updates_enabled(&self) -> bool {
        !cfg!(target_os = "android") && self.screenshot.is_none() && std::env::var_os("TONESTRAND_NO_UPDATE_CHECK").is_none()
    }

    pub(super) fn check_for_updates(&mut self, ctx: &egui::Context) {
        if self.update.checking.is_some() || self.update.installing.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(updates::check(env!("CARGO_PKG_VERSION")));
            ctx.request_repaint();
        });
        self.update.checking = Some(rx);
    }

    /// Once per frame: start the check at launch, and collect answers.
    pub(super) fn poll_updates(&mut self, ctx: &egui::Context) {
        if !self.update.started && self.updates_enabled() && self.settings.check_updates {
            self.update.started = true;
            self.check_for_updates(ctx);
        }
        if let Some(rx) = &self.update.checking {
            if let Ok(f) = rx.try_recv() {
                self.update.checking = None;
                self.update.dismissed = false;
                self.update.found = Some(f);
            }
        }
        if let Some(rx) = &self.update.installing {
            if let Ok(r) = rx.try_recv() {
                self.update.installing = None;
                match r {
                    // The installer is running and will start the new version: step aside.
                    Ok(()) => self.close_requested = true,
                    Err(e) => self.update.error = Some(e),
                }
            }
        }
    }

    /// What the waiting release changes, in a window of its own.
    pub(super) fn update_notes_window(&mut self, ctx: &egui::Context) {
        if !self.update.show_notes {
            return;
        }
        let Some(Found::Newer(r)) = &self.update.found else { return };
        let mut open = true;
        egui::Window::new(format!("What's new in {}", r.version))
            .open(&mut open)
            .collapsible(false)
            .default_width(520.0)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    ui.set_width(520.0_f32.min(ui.available_width()));
                    for note in &r.notes {
                        match note {
                            Note::Heading(t) => {
                                ui.add_space(6.0);
                                ui.label(RichText::new(t).strong());
                            }
                            Note::Item(t) => {
                                ui.horizontal_top(|ui| {
                                    ui.label("•");
                                    ui.add(egui::Label::new(t).wrap());
                                });
                            }
                            Note::Text(t) => {
                                ui.label(t);
                            }
                        }
                    }
                });
            });
        self.update.show_notes = open;
    }

    fn start_install(&mut self, ctx: &egui::Context) {
        let Some(Found::Newer(r)) = self.update.found.clone() else { return };
        // The installer closes this window: unsaved work is dealt with first, not after the installer has started.
        if self.docs.iter().any(Doc::needs_save) {
            self.update.error = Some("save or close the presets you have changed first".into());
            return;
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        self.update.error = None;
        std::thread::spawn(move || {
            let _ = tx.send(updates::install(&r));
            ctx.request_repaint();
        });
        self.update.installing = Some(rx);
    }

    /// What to show for an update, with its button. Shared by the banner and Settings.
    fn update_line(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if self.update.installing.is_some() {
            ui.spinner();
            ui.label("Downloading the update. ToneStrand closes and reopens when it is installed.");
            return;
        }
        if let Some(Found::Newer(r)) = self.update.found.clone() {
            ui.label(RichText::new(format!("ToneStrand {} is available.", r.version)).strong());
            if !r.notes.is_empty() && ui.button("What's new").clicked() {
                self.update.show_notes = true;
            }
            if updates::installed_copy() && r.installer.is_some() {
                if ui.button("Update now").on_hover_text("Downloads the installer and restarts ToneStrand").clicked() {
                    self.start_install(&ctx);
                }
            } else if let Some((url, label)) = r.linux_download(updates::installed_from_deb()).filter(|_| cfg!(target_os = "linux")) {
                if ui.button(label).on_hover_text("Opens the file in your browser; install it over this version").clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(url));
                }
                if ui.small_button("All downloads").clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(updates::RELEASES_PAGE));
                }
            } else if ui.button("Open the download page").clicked() {
                ctx.open_url(egui::OpenUrl::new_tab(updates::RELEASES_PAGE));
            }
        }
        if let Some(e) = &self.update.error {
            ui.label(RichText::new(format!("The update did not work: {e}")).color(theme::bad()));
        }
    }

    /// A slim bar at the top while a newer version is waiting.
    pub(super) fn update_banner(&mut self, ctx: &egui::Context) {
        if self.update.dismissed || !matches!(self.update.found, Some(Found::Newer(_))) {
            return;
        }
        egui::TopBottomPanel::top("update-banner")
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(bg()).inner_margin(egui::Margin { left: 14, right: 14, top: 10, bottom: 0 }))
            .show(ctx, |ui| {
                theme::card(ui, |ui| {
                    ui.horizontal(|ui| {
                        self.update_line(ui);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if self.update.installing.is_none() && ui.small_button("Later").clicked() {
                                self.update.dismissed = true;
                            }
                        });
                    });
                });
            });
    }

    /// The "Updates" part of Settings.
    pub(super) fn update_settings(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed = false;
        if cfg!(target_os = "android") {
            return false;
        }
        theme::card(ui, |ui| {
            theme::section_help(ui, "Updates", "ToneStrand asks GitHub for the newest version when it starts. Nothing else is sent.");
            changed |=
                crate::theme::checkbox(ui, &mut self.settings.check_updates, "Look for a newer version when ToneStrand starts").changed();
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let busy = self.update.checking.is_some();
                if ui.add_enabled(!busy && self.update.installing.is_none(), egui::Button::new("Check now")).clicked() {
                    let ctx = ui.ctx().clone();
                    self.check_for_updates(&ctx);
                }
                if busy {
                    ui.spinner();
                } else {
                    match &self.update.found {
                        Some(Found::Current) => {
                            ui.label(RichText::new("This is the newest version.").color(muted()));
                        }
                        Some(Found::Failed(e)) => {
                            ui.label(RichText::new(format!("Could not check: {e}")).color(muted()));
                        }
                        _ => {}
                    }
                }
                self.update_line(ui);
            });
        });
        changed
    }
}
