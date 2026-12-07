//! What stands in the preset list's place while nothing is connected.

use super::*;

impl App {
    /// The pedal list's place while nothing is connected: say so, and offer the pedals and
    /// paired boxes that are there to connect to with one click.
    pub(in crate::window) fn connect_prompt(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if self.link.is_some() {
            ui.label(RichText::new("Connecting...").color(muted()));
            return;
        }
        ui.label(RichText::new("Not connected").strong());
        ui.label(RichText::new("Connect to see and edit the presets on your pedal.").color(muted()));
        ui.add_space(6.0);
        let mut any = false;
        for (i, p) in self.usb.clone().iter().enumerate() {
            any = true;
            if theme::primary_button(ui, &format!("Connect to {} (USB)", p.product)).clicked() {
                self.pick = Some(Pick::Usb(i));
                self.pick_manual = true;
                self.connect(&ctx);
            }
        }
        for (i, b) in self.boxes.clone().iter().enumerate() {
            any = true;
            if self.settings.token_for(b).is_some() {
                if theme::primary_button(ui, &format!("Connect to {} (Wi-Fi)", b.name)).clicked() {
                    self.pick = Some(Pick::Box(i));
                    self.pick_manual = true;
                    self.connect(&ctx);
                }
            } else {
                ui.label(
                    RichText::new(format!("{} is on the network: pair with it from the pedal menu at the top.", b.name))
                        .small()
                        .color(muted()),
                );
            }
        }
        if !any {
            ui.label(
                RichText::new("No pedal found yet. Plug it in by USB, or switch on a ToneStrand Box with its relay mode on.")
                    .small()
                    .color(muted()),
            );
        }
        ui.add_space(4.0);
        ui.label(RichText::new("More options are in the pedal menu at the top.").small().color(muted()));
    }
}
