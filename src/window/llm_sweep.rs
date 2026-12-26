//! The assistant's test sweep in the window: reads the pedal's Input block, switches it to the re-amp input where that is
//! allowed, runs the listening in the helper and puts the Input block back. The decisions are in `ears::switch`
//! (tested there); this file only does what they say. Also the "Allow for 5 minutes" choice.

use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use serde_json::Value;
use tonestrand_core::ears::switch::{Action, Sweep};
use tonestrand_core::llmbridge::channel::Reply;

use super::llm::ListenAsk;
use super::*;

/// How long one answer from the pedal may take, and how long the listening itself may take.
const PEDAL_WAIT: Duration = Duration::from_secs(8);
const LISTEN_WAIT: Duration = Duration::from_secs(90);
/// How long "Allow for 5 minutes" lasts.
pub(super) const ALLOW_FOR: Duration = Duration::from_secs(5 * 60);

pub(super) struct SweepRun {
    sm: Sweep,
    reply: Sender<Reply>,
    seconds: u32,
    level_dbfs: Option<f64>,
    /// When the last step began (for the time limits).
    wave: Instant,
    result: Option<Receiver<Result<Value, String>>>,
}

/// An Input block that was switched for a test and could not be put back because the pedal went out of reach (the USB
/// cable, the Box's Wi-Fi). It is put back when the pedal is reachable again, only if the same preset is still loaded
/// (loading another one already drops the edit buffer) and the Input block still reads the re-amp input.
pub(super) struct PendingRestore {
    block: i64,
    orig: i64,
    preset: Option<(i64, i64)>,
    since: Instant,
    step: RestoreStep,
}

#[cfg(test)]
impl PendingRestore {
    pub(super) fn new(block: i64, orig: i64, preset: Option<(i64, i64)>) -> PendingRestore {
        PendingRestore { block, orig, preset, since: Instant::now(), step: RestoreStep::Waiting }
    }
}

#[derive(PartialEq)]
enum RestoreStep {
    /// Waiting for a connection.
    Waiting,
    /// Asked the pedal what the Input block is set to.
    Reading(Instant),
    /// Set the original back and asked again.
    Verifying(Instant),
}

/// How long ToneStrand keeps trying to put the Input block back.
const RESTORE_FOR: Duration = Duration::from_secs(10 * 60);

/// "Allow for 5 minutes": until when, and for which preset (another preset loaded ends it).
pub(super) struct Allowance {
    until: Instant,
    preset: Option<(i64, i64)>,
}

impl App {
    pub(super) fn llm_start_sweep(&mut self, a: ListenAsk) {
        let (sm, actions) = Sweep::start(self.unit, crate::snapshots::family_of_device(self.unit));
        self.llm_listening_for_sweep(a.seconds);
        self.llm.sweep =
            Some(SweepRun { sm, reply: a.reply, seconds: a.seconds, level_dbfs: a.level_dbfs, wave: Instant::now(), result: None });
        self.llm_sweep_do(actions);
    }

    /// The pedal's answer about its Input block.
    pub(super) fn llm_input_read(&mut self, read: Result<Option<(i64, i64)>, String>) {
        let Some(run) = self.llm.sweep.as_mut() else {
            self.llm_restore_read(read);
            return;
        };
        run.wave = Instant::now();
        let actions = run.sm.on_read(read);
        self.llm_sweep_do(actions);
    }

    /// The pedal's answer while an Input block is waiting to be put back.
    fn llm_restore_read(&mut self, read: Result<Option<(i64, i64)>, String>) {
        let Some(p) = self.llm.restore_later.as_mut() else { return };
        let fam = crate::snapshots::family_of_device(self.unit);
        let want = tonestrand_core::ears::input::reamp_value(fam);
        let name = |v: i64| tonestrand_core::routes::route_name(fam, true, v).map_or_else(|| format!("source {v}"), str::to_owned);
        let (block, orig) = (p.block, p.orig);
        let now = read.as_ref().ok().and_then(|r| r.map(|(_, v)| v));
        match (&p.step, now) {
            (RestoreStep::Reading(_), Some(v)) if Some(v) == want => {
                p.step = RestoreStep::Verifying(Instant::now());
                self.send(Cmd::SetRoute { block, input: true, value: orig });
                self.send(Cmd::ReadInput);
            }
            (RestoreStep::Reading(_), Some(_)) => {
                // Not on the re-amp input any more (the player or a preset load changed it): nothing to put back.
                self.llm.restore_later = None;
                self.note(LogLevel::Info, "The Input block is no longer on the test input, so it was left alone.");
            }
            (RestoreStep::Verifying(_), Some(v)) if v == orig => {
                self.llm.restore_later = None;
                self.note(LogLevel::Good, format!("The Input block is back on {}.", name(orig)));
            }
            (RestoreStep::Verifying(_), _) => {
                self.llm.restore_later = None;
                self.note(
                    LogLevel::Bad,
                    format!(
                        "ToneStrand could not confirm that the Input block went back. Set it to {} by hand (it was not saved).",
                        name(orig)
                    ),
                );
            }
            _ => {}
        }
    }

    /// Every frame: tries to put an unrestored Input block back once the pedal can be reached.
    pub(super) fn llm_restore_poll(&mut self) {
        let Some(p) = &self.llm.restore_later else { return };
        let (fam, since) = (crate::snapshots::family_of_device(self.unit), p.since);
        let name = |v: i64| tonestrand_core::routes::route_name(fam, true, v).map_or_else(|| format!("source {v}"), str::to_owned);
        if since.elapsed() > RESTORE_FOR {
            let orig = p.orig;
            self.llm.restore_later = None;
            self.note(
                LogLevel::Bad,
                format!("ToneStrand could not put the Input block back. Set it to {} by hand (it was not saved).", name(orig)),
            );
            return;
        }
        if self.llm.sweep.is_some() {
            return;
        }
        let connected = self.link.is_some();
        let same_preset = self.llm_preset_id() == p.preset;
        match p.step {
            RestoreStep::Waiting if connected => {
                if !same_preset {
                    self.llm.restore_later = None;
                    self.note(LogLevel::Info, "Another preset was loaded after the test, which already dropped the test's Input change.");
                    return;
                }
                if let Some(p) = self.llm.restore_later.as_mut() {
                    p.step = RestoreStep::Reading(Instant::now());
                }
                self.send(Cmd::ReadInput);
            }
            RestoreStep::Reading(t) | RestoreStep::Verifying(t) if !connected || t.elapsed() > PEDAL_WAIT => {
                // No answer: wait for the next connection and try again.
                if let Some(p) = self.llm.restore_later.as_mut() {
                    p.step = RestoreStep::Waiting;
                }
            }
            _ => {}
        }
    }

    fn llm_sweep_do(&mut self, actions: Vec<Action>) {
        for a in actions {
            match a {
                Action::SetInput { block, value } => self.send(Cmd::SetRoute { block, input: true, value }),
                Action::ReadInput => self.send(Cmd::ReadInput),
                Action::StartListening => {
                    let Some(run) = self.llm.sweep.as_mut() else { return };
                    run.wave = Instant::now();
                    let (tx, rx) = std::sync::mpsc::channel();
                    run.result = Some(rx);
                    let _ = self.llm_listening_sink();
                    let _ = self.llm_track_start();
                    let Some(run) = self.llm.sweep.as_mut() else { return };
                    let (ctx, seconds, level) = (self.llm.ctx.clone(), run.seconds, run.level_dbfs);
                    let via_box = self.llm_box_target();
                    std::thread::spawn(move || {
                        let _ = tx.send(match via_box {
                            Some((host, token, _)) => super::llm::listen_signal_via_box(host, token, level),
                            None => super::llm::listen_now(true, seconds, level),
                        });
                        if let Some(c) = ctx {
                            c.request_repaint();
                        }
                    });
                }
                Action::RestoreLater { block, orig } => {
                    let preset = self.llm_preset_id();
                    self.llm.restore_later =
                        Some(PendingRestore { block, orig, preset, since: Instant::now(), step: RestoreStep::Waiting });
                    self.note(LogLevel::Bad, "The pedal went out of reach while the assistant's test had its Input block on USB. ToneStrand will put it back when the pedal is connected again.");
                }
                Action::Reply(r) => {
                    let mut r = r;
                    if let (Ok(v), Some(l)) = (r.as_mut(), self.llm.listening.as_ref()) {
                        v["pedal"] = l.track.lock().unwrap_or_else(|e| e.into_inner()).to_json();
                    }
                    if let Some(run) = self.llm.sweep.take() {
                        self.llm_listening_done(r.as_ref().map(|_| ()).map_err(|e| e.clone()));
                        let _ = run.reply.send(match r {
                            Ok(v) => Reply::ok(v.to_string()),
                            Err(e) => Reply::err(e),
                        });
                    }
                }
            }
        }
    }

    /// Called every frame the assistant is on: the listening's result, time limits, a lost pedal, the allowance.
    pub(super) fn llm_sweep_poll(&mut self) {
        let lost = self.link.is_none();
        let mut actions = Vec::new();
        if let Some(run) = self.llm.sweep.as_mut() {
            let ended = run.result.as_ref().and_then(|rx| match rx.try_recv() {
                Ok(r) => Some(r),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err("the listening ended without an answer".into())),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
            });
            if let Some(r) = ended {
                run.result = None;
                run.wave = Instant::now();
                let r = match r {
                    Err(e) if e == tonestrand_core::ears::progress::CANCELLED => {
                        Err("the player cancelled the test. Nothing was measured.".to_owned())
                    }
                    other => other,
                };
                actions = run.sm.on_listened(r);
            } else if lost && run.sm.input_is_changed() {
                actions = run.sm.on_link_lost();
            } else if run.wave.elapsed() > if run.sm.running() { LISTEN_WAIT } else { PEDAL_WAIT } {
                run.wave = Instant::now();
                // The listening itself must stop too, so it does not go on after the answer.
                tonestrand_core::ears::progress::request_cancel();
                actions = run.sm.on_timeout();
            }
        }
        self.llm_sweep_do(actions);
        // The allowance ends with its time, a lost pedal or another preset.
        let _ = self.llm_allowance_ok();
    }

    /// The assistant was switched off: an unfinished sweep puts the Input block back and is answered.
    pub(super) fn llm_sweep_stop(&mut self) {
        if self.llm.sweep.is_none() {
            return;
        }
        // A sweep the Box is playing ends at once; the Box also stops by itself if it hears nothing from here.
        if let Some((host, token, _)) = self.llm_box_target() {
            std::thread::spawn(move || {
                tonestrand_core::ears::boxaudio::stop(&mut tonestrand_core::ears::boxaudio::UreqBox::new(host, token))
            });
        }
        let actions = self.llm.sweep.as_mut().map(|r| r.sm.on_stopped()).unwrap_or_default();
        self.llm_sweep_do(actions);
        self.llm.sweep = None;
        tonestrand_core::ears::progress::request_cancel();
        self.llm.listening = None;
    }

    pub(super) fn llm_preset_id(&self) -> Option<(i64, i64)> {
        self.current.as_ref().map(|c| (c.0, c.1))
    }

    pub(super) fn llm_allow_five_minutes(&mut self) {
        self.llm.allow = Some(Allowance { until: Instant::now() + ALLOW_FOR, preset: self.llm_preset_id() });
    }

    /// Whether test signals may go without a click now. Ends the allowance when it no longer holds.
    pub(super) fn llm_allowance_ok(&mut self) -> bool {
        let Some(a) = &self.llm.allow else { return false };
        let ok = Instant::now() < a.until && self.link.is_some() && self.llm.server.is_some() && a.preset == self.llm_preset_id();
        if !ok {
            self.llm.allow = None;
        }
        ok
    }

    /// In the strip: that the allowance is on, the time left and a button to end it.
    pub(super) fn llm_allow_ui(&mut self, ui: &mut egui::Ui) {
        let Some(a) = &self.llm.allow else { return };
        let left = a.until.saturating_duration_since(Instant::now()).as_secs();
        theme::pill(ui, &format!("Test signals allowed {}:{:02}", left / 60, left % 60), orange());
        if ui.button("Stop allowing").on_hover_text("Ask for a click again before each test signal").clicked() {
            self.llm.allow = None;
        }
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }
}
