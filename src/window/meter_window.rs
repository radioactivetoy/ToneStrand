//! "Level meter": a live meter of what the pedal sends to the ToneStrand Box, for watching the level change while you play
//! and turn knobs, without making a recording (`core/src/ears/meter.rs`). The Box measures; nothing is kept.

use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use tonestrand_core::ears::boxaudio::UreqBox;
use tonestrand_core::ears::meter::{self, Block, Display, Event};

enum Msg {
    Event(Event),
    /// The meter ended: `Ok(false)` the Box has no meter, `Ok(true)` stopped on request, `Err` why not.
    Ended(Result<bool, String>),
}

pub(super) struct MeterState {
    name: String,
    host: String,
    token: String,
    /// The pedal's dry guitar channel: 5 on an HX Stomp, 7 on a Helix (USB 7/8).
    dry_channel: u8,
    rx: Option<Receiver<Msg>>,
    stop: Arc<AtomicBool>,
    display: Display,
    ended: Option<Result<bool, String>>,
    started: bool,
}

impl Drop for MeterState {
    /// Closing the window (or the assistant starting to listen) stops the Box's meter.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl MeterState {
    /// Made-up levels, for a picture (`TONESTRAND_METER_DEMO`).
    pub(super) fn demo() -> MeterState {
        let mut display = Display::default();
        display.set_channels(vec![1, 2, 5]);
        for i in 0..40u64 {
            let wave = ((i as f64) / 5.0).sin().abs();
            let (p, r) = (-24.0 + 18.0 * wave, -34.0 + 14.0 * wave);
            display.push(Block { seq: i, peak_db: vec![p, p - 0.6, p - 8.0], rms_db: vec![r, r - 0.4, r - 9.0] });
        }
        display.push(Block { seq: 40, peak_db: vec![-0.2, -1.0, -20.0], rms_db: vec![-12.0, -13.0, -30.0] });
        MeterState {
            name: "ToneStrand Box".into(),
            host: "192.168.1.20".into(),
            token: String::new(),
            dry_channel: 5,
            rx: None,
            stop: Arc::new(AtomicBool::new(false)),
            display,
            ended: None,
            started: true,
        }
    }
}

fn channel_name(c: u8, dry: u8) -> String {
    match c {
        1 => "Pedal output, left".into(),
        2 => "Pedal output, right".into(),
        c if c == dry => "Guitar, before the pedal".into(),
        c => format!("USB channel {c}"),
    }
}

/// -60 dB at the left edge, 0 dB at the right.
fn at(db: f64) -> f32 {
    (((db + 60.0) / 60.0).clamp(0.0, 1.0)) as f32
}

fn bar(ui: &mut egui::Ui, rms: f64, peak_hold: f64, clipped: bool) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().max(120.0), 16.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 4.0, wash(30));
    let x = |db: f64| rect.left() + rect.width() * at(db);
    let col = if clipped {
        bad()
    } else if rms > -12.0 {
        orange()
    } else {
        accent()
    };
    if rms > -60.0 {
        p.rect_filled(egui::Rect::from_min_max(rect.min, egui::pos2(x(rms), rect.bottom())), 4.0, col);
    }
    for mark in [-48.0, -36.0, -24.0, -12.0] {
        p.line_segment([egui::pos2(x(mark), rect.top() + 11.0), egui::pos2(x(mark), rect.bottom())], egui::Stroke::new(1.0_f32, line()));
    }
    if peak_hold > -60.0 {
        let px = x(peak_hold);
        p.line_segment(
            [egui::pos2(px, rect.top()), egui::pos2(px, rect.bottom())],
            egui::Stroke::new(2.0_f32, if clipped { bad() } else { ink() }),
        );
    }
}

fn db_text(db: f64) -> String {
    if db <= -100.0 {
        "silent".into()
    } else {
        let r = db.round();
        format!("{} dB", if r == 0.0 { 0.0 } else { r })
    }
}

impl App {
    /// Opens the window for a box; the meter starts with its first frame.
    pub(super) fn open_meter(&mut self, name: String, host: String, token: String) {
        let paths = match &self.last_target {
            Some(crate::device::Target::Box { host: h, .. }) if *h == host && self.link.is_some() => {
                crate::snapshots::family_of_device(self.unit).paths
            }
            _ => 1,
        };
        self.meter = Some(MeterState {
            name,
            host,
            token,
            dry_channel: if paths == 1 { 5 } else { 7 },
            rx: None,
            stop: Arc::new(AtomicBool::new(false)),
            display: Display::default(),
            ended: None,
            started: false,
        });
    }

    /// The assistant is about to listen through the Box, which a running meter would block: stop the meter.
    pub(super) fn stop_meter(&mut self) {
        self.meter = None;
    }

    pub(super) fn meter_window(&mut self, ctx: &egui::Context) {
        let Some(m) = self.meter.as_mut() else { return };
        if !m.started {
            m.started = true;
            let (host, token, dry, stop) = (m.host.clone(), m.token.clone(), m.dry_channel, m.stop.clone());
            let (tx, rx) = channel();
            let repaint = ctx.clone();
            std::thread::spawn(move || {
                let mut http = UreqBox::new(host, token);
                let r = meter::run(&mut http, dry, &stop, Duration::from_millis(120), |e| {
                    let _ = tx.send(Msg::Event(e));
                    repaint.request_repaint();
                });
                let _ = tx.send(Msg::Ended(r));
                repaint.request_repaint();
            });
            m.rx = Some(rx);
        }
        // Everything that came in since the last frame.
        if let Some(rx) = &m.rx {
            loop {
                match rx.try_recv() {
                    Ok(Msg::Event(Event::Channels(c))) => m.display.set_channels(c),
                    Ok(Msg::Event(Event::Block(b))) => m.display.push(b),
                    Ok(Msg::Ended(r)) => m.ended = Some(r),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        m.rx = None;
                        break;
                    }
                }
            }
        }
        let live = m.rx.is_some() && m.ended.is_none();
        if live {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        let mut open = true;
        let mut again = false;
        let Some(m) = self.meter.as_ref() else { return };
        egui::Window::new("Level meter")
            .open(&mut open)
            .collapsible(false)
            .default_width(460.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&m.name).strong());
                    ui.label(RichText::new(&m.host).small().color(muted()));
                    theme::help(
                        ui,
                        "Shows how loud the pedal's sound is while you play, as the ToneStrand Box hears it over USB. The bar is the average level over \
                         the last moment (RMS); the thin line is the highest peak of the last two seconds. Full scale is 0 dB; the pedal's own output level and \
                         your amp decide how loud it is in the room. Nothing is recorded, and the editing connection is not used. The meter stops when you close this \
                         window, and while the assistant listens.",
                    );
                });
                ui.add_space(6.0);
                match &m.ended {
                    Some(Ok(false)) => {
                        theme::pill(ui, "UPDATE THE BOX", orange());
                        ui.add_space(4.0);
                        ui.add(egui::Label::new(RichText::new("This ToneStrand Box does not have the level meter yet. Update its firmware to the newest release.").color(muted())).wrap());
                    }
                    Some(Err(e)) => {
                        theme::pill(ui, "STOPPED", bad());
                        ui.add_space(4.0);
                        ui.add(egui::Label::new(RichText::new(e).color(bad())).wrap());
                    }
                    _ if !m.display.has_data() => {
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().size(14.0));
                            ui.label(RichText::new("Waiting for the Box...").color(muted()));
                        });
                    }
                    _ => {}
                }
                if m.display.has_data() {
                    let d = &m.display;
                    theme::card(ui, |ui| {
                        for (k, c) in d.channels.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(channel_name(*c, m.dry_channel)).strong());
                                if d.clipped[k] {
                                    theme::pill(ui, "TOO LOUD", bad());
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format!("average {}   peak {}", db_text(d.rms_db[k]), db_text(d.peak_hold_db[k]))).small().color(muted()),
                                    );
                                });
                            });
                            bar(ui, d.rms_db[k], d.peak_hold_db[k], d.clipped[k]);
                            ui.add_space(6.0);
                        }
                        // The scale, under the last bar, at the same places as the bars' marks.
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().max(120.0), 12.0), egui::Sense::hover());
                        for (db, name) in [(-60.0, "-60"), (-48.0, "-48"), (-36.0, "-36"), (-24.0, "-24"), (-12.0, "-12"), (0.0, "0 dB")] {
                            let x = rect.left() + rect.width() * at(db);
                            let (anchor, x) = if db == 0.0 { (egui::Align2::RIGHT_TOP, rect.right()) } else if db == -60.0 { (egui::Align2::LEFT_TOP, rect.left()) } else { (egui::Align2::CENTER_TOP, x) };
                            ui.painter().text(egui::pos2(x, rect.top()), anchor, name, egui::FontId::proportional(10.0), muted());
                        }
                    });
                }
                ui.add_space(6.0);
                if m.ended.is_some() && ui.button("Start again").clicked() {
                    again = true;
                }
            });
        if !open {
            self.meter = None;
        } else if again {
            if let Some(m) = self.meter.take() {
                let (name, host, token) = (m.name.clone(), m.host.clone(), m.token.clone());
                drop(m);
                self.open_meter(name, host, token);
            }
        }
    }
}
