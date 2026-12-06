//! The central area: the getting-started and effects-list cards, or the open document.

use super::*;

impl App {
    pub(super) fn central(&mut self, ctx: &egui::Context) {
        if self.view == View::Library {
            return self.library_page(ctx);
        }
        if self.view == View::Settings {
            return self.settings_page(ctx);
        }
        if self.view == View::Irs {
            return self.irs_page(ctx);
        }
        if self.view == View::Tests {
            return self.tests_page(ctx);
        }

        self.update_banner(ctx);
        if self.storage_warning() {
            egui::TopBottomPanel::top("storage-warning")
                .show_separator_line(false)
                .frame(egui::Frame::new().fill(bg()).inner_margin(egui::Margin { left: 14, right: 14, top: 10, bottom: 0 }))
                .show(ctx, |ui| self.storage_card(ui));
        }
        self.catalog_card(ctx);
        self.getting_started_card(ctx);
        if !self.docs.is_empty() {
            return self.studio_central(ctx);
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(bg()).inner_margin(egui::Margin::same(14))).show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(80.0);
                if let Some(t) = theme::logo(ui.ctx(), theme::Logo::WithName) {
                    ui.add(egui::Image::new(&t).fit_to_exact_size(Vec2::new(360.0, 145.0)).tint(Color32::from_white_alpha(150)));
                    ui.add_space(16.0);
                }
                ui.label(RichText::new("No preset open").size(22.0).strong());
                ui.label(RichText::new("Open a file, start a new preset, or edit one from the pedal.").color(muted()));
            });
        });
    }

    /// A short "Getting started" card on the editor page until the person has connected a pedal
    /// once (or dismisses it): up to three steps (the HX Edit one only when no effects list is loaded), with what the program can already see.
    fn getting_started_card(&mut self, ctx: &egui::Context) {
        if self.settings.hide_getting_started || self.connected.is_some() || self.screenshot.is_some() {
            return;
        }
        let mut hide = false;
        let found_usb = self.usb.first().map(|p| p.product.clone());
        let found_box = self.boxes.first().map(|b| if b.name.is_empty() { b.host.clone() } else { b.name.clone() });
        egui::TopBottomPanel::top("getting-started")
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(bg()).inner_margin(egui::Margin { left: 14, right: 14, top: 10, bottom: 0 }))
            .show(ctx, |ui| {
                theme::card(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new("Getting started").size(16.0).strong());
                    let step = |ui: &mut egui::Ui, n: &str, text: &str, note: Option<(String, Color32)>| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(n).monospace().color(accent()));
                            ui.label(text);
                            if let Some((t, c)) = note {
                                theme::pill(ui, &t, c);
                            }
                        });
                    };
                    // The HX Edit step only when no effects list is loaded at all (the built-in one counts).
                    let mut n = 0;
                    let mut num = || {
                        n += 1;
                        n.to_string()
                    };
                    if self.catalog.is_none() {
                        step(
                            ui,
                            &num(),
                            "Install Line 6's HX Edit on this computer (ToneStrand reads the effect names from it).",
                            Some(("not found yet".to_owned(), orange())),
                        );
                    }
                    let seen = match (found_usb, found_box) {
                        (Some(p), _) => Some((format!("{p} on USB"), good())),
                        (None, Some(b)) => Some((format!("{b} on the network"), good())),
                        _ => None,
                    };
                    step(
                        ui,
                        &num(),
                        "Plug the pedal into a USB port, or switch on a ToneStrand Box and pair it (Pair, then press BOOT on the box).",
                        seen,
                    );
                    step(ui, &num(), "Click the pedal button at the top (\"not connected\"), then Connect.", None);
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        if ui.button("Got it").on_hover_text("Hide this card for good").clicked() {
                            hide = true;
                        }
                        ui.label(
                            RichText::new("You can also work on preset files without a pedal: New preset or Open.").small().color(muted()),
                        );
                    });
                });
            });
        if hide {
            self.settings.hide_getting_started = true;
            self.settings.save();
        }
    }

    /// Without HX Edit's files there are no effect names, ranges or pictures: say so on the
    /// editor page, with a way to point at its folder.
    fn catalog_card(&mut self, ctx: &egui::Context) {
        if self.catalog.is_some() || self.catalog_card_hidden {
            return;
        }
        let mut choose = false;
        let mut again = false;
        let mut hide = false;
        egui::TopBottomPanel::top("no-catalog")
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(bg()).inner_margin(egui::Margin { left: 14, right: 14, top: 10, bottom: 0 }))
            .show(ctx, |ui| {
                theme::card(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new("HX Edit was not found").size(16.0).strong().color(orange()));
                    ui.label(
                        RichText::new(
                            "ToneStrand takes effect names, knob names and ranges from the HX Edit program on this computer. \
                             Without it most of the editor is empty. Install HX Edit, or choose the folder it is in.",
                        )
                        .color(muted()),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        // Android's picker cannot give a folder path: the built-in list is used there.
                        if !cfg!(target_os = "android") && theme::primary_button(ui, "Choose HX Edit folder...").clicked() {
                            choose = true;
                        }
                        if ui.button("Look again").on_hover_text("Search the usual places again").clicked() {
                            again = true;
                        }
                        ui.hyperlink_to("Get HX Edit from Line 6", "https://line6.com/software/");
                        theme::help(ui, "The folder is the one with HX Edit's \"res\" folder inside it (on Windows, usually C:\\Program Files (x86)\\Line6\\HX Edit). You can change this later in Settings.");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Not now").clicked() {
                                hide = true;
                            }
                        });
                    });
                });
            });
        if choose {
            let id = crate::platform::FileDialog::new().pick_folder();
            self.start_pick(id, picks::Pick::HxEditFolder);
        }
        if again {
            self.reload_catalog();
        }
        if hide {
            self.catalog_card_hidden = true;
        }
    }
}
