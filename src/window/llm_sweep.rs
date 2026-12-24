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
    /// When the last step began (for the time limits).
    wave: Instant,
    result: Option<Receiver<Result<Value, String>>>,
}

/// "Allow for 5 minutes": until when, and for which preset (another preset loaded ends it).
pub(super) struct Allowance {
    until: Instant,
    preset: Option<(i64, i64)>,
}

impl App {
    pub(super) fn llm_start_sweep(&mut self, a: ListenAsk) {
        let (sm, actions) = Sweep::start(self.unit, crate::snapshots::family_of_device(self.unit));
        self.llm_listening_for_sweep(a.seconds);
        self.llm.sweep = Some(SweepRun { sm, reply: a.reply, seconds: a.seconds, wave: Instant::now(), result: None });
        self.llm_sweep_do(actions);
    }

    /// The pedal's answer about its Input block.
    pub(super) fn llm_input_read(&mut self, read: Result<Option<(i64, i64)>, String>) {
        let Some(run) = self.llm.sweep.as_mut() else { return };
        run.wave = Instant::now();
        let actions = run.sm.on_read(read);
        self.llm_sweep_do(actions);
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
                    let Some(run) = self.llm.sweep.as_mut() else { return };
                    let (ctx, seconds) = (self.llm.ctx.clone(), run.seconds);
                    std::thread::spawn(move || {
                        let _ = tx.send(super::llm::listen_now(true, seconds));
                        if let Some(c) = ctx {
                            c.request_repaint();
                        }
                    });
                }
                Action::Reply(r) => {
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
        let Some(run) = self.llm.sweep.as_mut() else { return };
        let actions = run.sm.on_stopped();
        self.llm_sweep_do(actions);
        self.llm.sweep = None;
        tonestrand_core::ears::progress::request_cancel();
        self.llm.listening = None;
    }

    fn llm_preset_id(&self) -> Option<(i64, i64)> {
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
