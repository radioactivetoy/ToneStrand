//! "Gig check": one window that asks the ToneStrand Box whether it is ready to play through (`core/src/gigcheck.rs`).

use super::*;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use tonestrand_core::ears::boxaudio::UreqBox;
use tonestrand_core::gigcheck::{self, Level, Report};

pub(super) struct GigState {
    name: String,
    host: String,
    token: String,
    /// Where the last-seen state of this box is kept in the settings.
    key: String,
    job: Option<Receiver<Report>>,
    report: Option<Report>,
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl GigState {
    /// Made-up findings, for a picture (`TONESTRAND_GIG_DEMO`).
    pub(super) fn demo() -> GigState {
        use tonestrand_core::gigcheck::Line;
        let l = |what, level, says: &str| Line { what, level, says: says.to_owned() };
        let lines = vec![
            l("The Box", Level::Good, "It answers."),
            l("Pedal", Level::Good, "Answers the opening handshake."),
            l("Wi-Fi signal", Level::Warn, "Fair signal (-70 dBm). Move the Box or the router closer if you can."),
            l("Wi-Fi drops", Level::Warn, "Lost the router 3 times since it started; the last was 10 minutes ago: the Box lost the router's signal (too weak, or the router was busy)."),
            l("Restarts", Level::Note, "It was restarted since the last check (power on, 8 seconds ago), not by a fault."),
            l("Memory", Level::Bad, "The Box's memory ran down to 20 KB since it started: it may crash. Restart it before the gig."),
            l("Box software", Level::Unknown, "Could not be checked."),
        ];
        GigState {
            name: "ToneStrand Box".into(),
            host: "192.168.1.20".into(),
            token: String::new(),
            key: "demo".into(),
            job: None,
            report: Some(Report { lines, seen: None }),
        }
    }
}

impl App {
    /// Opens the window for a box and starts the check.
    pub(super) fn open_gig_check(&mut self, name: String, host: String, token: String) {
        let key = self.boxes.iter().find(|b| b.host == host).map(boxes::box_key).unwrap_or_else(|| host.clone());
        self.gig = Some(GigState { name, host, token, key, job: None, report: None });
        self.start_gig_check();
    }

    fn start_gig_check(&mut self) {
        let connected_here = self.link.is_some()
            && self.connected.is_some()
            && match (&self.gig, &self.last_target) {
                (Some(g), Some(crate::device::Target::Box { host, .. })) => *host == g.host,
                _ => false,
            };
        let Some(g) = self.gig.as_mut() else { return };
        let ctx = gigcheck::Context { connected_here, previous: self.settings.gig_seen.get(&g.key).cloned(), now_unix: unix_now() };
        let (host, token) = (g.host.clone(), g.token.clone());
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut http = UreqBox::new(host, token);
            let _ = tx.send(gigcheck::run(&mut http, &ctx));
        });
        g.job = Some(rx);
    }

    pub(super) fn gig_window(&mut self, ctx: &egui::Context) {
        let Some(g) = self.gig.as_mut() else { return };
        // The answer, when it is in.
        let mut finished = None;
        if let Some(rx) = &g.job {
            match rx.try_recv() {
                Ok(r) => finished = Some(r),
                Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
                Err(TryRecvError::Disconnected) => g.job = None,
            }
        }
        if let Some(r) = finished {
            g.job = None;
            if let Some(seen) = r.seen.clone() {
                let key = g.key.clone();
                g.report = Some(r);
                self.settings.gig_seen.insert(key, seen);
                self.settings.save();
            } else {
                g.report = Some(r);
            }
        }
        let Some(g) = self.gig.as_mut() else { return };
        let mut open = true;
        let mut again = false;
        egui::Window::new("Gig check")
            .open(&mut open)
            .collapsible(false)
            .default_width(520.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&g.name).strong());
                    ui.label(RichText::new(&g.host).small().color(muted()));
                    theme::help(
                        ui,
                        "Asks the Box how it is doing: whether the pedal answers, how good the Wi-Fi signal is, how much memory is left and whether the \
                         Box restarted by itself since the last check. It changes nothing on the pedal. When ToneStrand is not connected to the pedal, \
                         the Box makes the same short opening handshake it makes after every session and closes it again.",
                    );
                });
                ui.add_space(6.0);
                match (&g.report, g.job.is_some()) {
                    (_, true) => {
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().size(14.0));
                            ui.label(RichText::new("Checking the Box...").color(muted()));
                        });
                    }
                    (Some(r), false) => {
                        let (text, color) = match r.verdict() {
                            Level::Good | Level::Note => ("READY FOR THE GIG", good()),
                            Level::Unknown => ("NOT FULLY CHECKED", muted()),
                            Level::Warn => ("CHECK THESE", orange()),
                            Level::Bad => ("NOT READY", bad()),
                        };
                        theme::pill(ui, text, color);
                        ui.add_space(6.0);
                        theme::card(ui, |ui| {
                            // Three columns, so the marks are one width and a long text wraps under itself, not under the mark.
                            egui::Grid::new("gig-lines").num_columns(3).spacing([8.0, 6.0]).show(ui, |ui| {
                                for l in &r.lines {
                                    let (mark, col) = match l.level {
                                        Level::Good => ("✔", good()),
                                        Level::Note => ("•", muted()),
                                        Level::Unknown => ("?", muted()),
                                        Level::Warn => ("!", orange()),
                                        Level::Bad => ("✖", bad()),
                                    };
                                    ui.vertical_centered(|ui| {
                                        ui.set_width(16.0);
                                        ui.label(RichText::new(mark).strong().color(col));
                                    });
                                    ui.label(RichText::new(l.what).strong());
                                    ui.add(egui::Label::new(RichText::new(&l.says).color(if l.level >= Level::Warn { col } else { muted() })).wrap());
                                    ui.end_row();
                                }
                            });
                        });
                    }
                    (None, false) => {}
                }
                ui.add_space(6.0);
                if ui.add_enabled(g.job.is_none(), egui::Button::new("Check again")).clicked() {
                    again = true;
                }
            });
        if !open {
            self.gig = None;
        } else if again {
            if let Some(g) = self.gig.as_mut() {
                g.report = None;
            }
            self.start_gig_check();
        }
    }
}
