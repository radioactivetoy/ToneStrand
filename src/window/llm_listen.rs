//! The listening panel: what a listening is doing, in the ToneStrand window, from the moment the player allows it until it
//! has ended. "Recording" is shown only while the Box or the audio driver really reports it, never from a timer. The player
//! can cancel at any point; a listening that takes too long is stopped with an error instead of hanging.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tonestrand_core::ears::progress::{self, Update};
use tonestrand_core::llmbridge::channel::Reply;

use super::llm::ListenAsk;
use super::*;

/// Time to get to the guitar after clicking Start (recordings of the player only).
const COUNTDOWN: Duration = Duration::from_secs(3);
/// A listening that has not ended after this long is stopped (the Box's limits add up to less).
pub(super) const LISTEN_LIMIT: Duration = Duration::from_secs(150);
/// How long the result stays up after the end.
const RESULT_UP: Duration = Duration::from_secs(5);
const ERROR_UP: Duration = Duration::from_secs(10);

/// Which preset, slot and snapshot were active when the listening began, the latest seen, and whether they changed.
#[derive(Default)]
pub(super) struct PedalTrack {
    pub(super) start: Option<serde_json::Value>,
    pub(super) last: Option<serde_json::Value>,
    pub(super) changed: bool,
}

impl PedalTrack {
    /// What goes into the assistant's answer: the state during the listening, and a plain warning if it changed.
    pub(super) fn to_json(&self) -> serde_json::Value {
        let Some(start) = &self.start else {
            return serde_json::json!({"known": false, "note": "ToneStrand is not connected to the pedal, so it does not know which preset or snapshot was active. Ask the player."});
        };
        let mut v = start.clone();
        v["known"] = true.into();
        v["changed_during_listening"] = self.changed.into();
        if self.changed {
            v["at_end"] = self.last.clone().unwrap_or_default();
            v["note"] = "the preset or snapshot changed while it was listening, so this measurement mixes two sounds. Do not rely on it; ask the player to try again without switching.".into();
        }
        v
    }

    pub(super) fn see(&mut self, now: Option<serde_json::Value>) {
        if now.is_some() && now != self.last {
            self.changed |= self.last.is_some();
            self.last = now;
        }
    }
}

pub(super) type Outcome = Arc<Mutex<Option<Result<(), String>>>>;

pub(super) struct Listening {
    pub(super) latest: Arc<Mutex<Option<Update>>>,
    pub(super) outcome: Outcome,
    pub(super) track: Arc<Mutex<PedalTrack>>,
    /// A test sweep (the player does not play) or a recording of the player.
    pub(super) sweep: bool,
    pub(super) via_box: bool,
    /// The player's click is done; recording starts when the countdown ends (not for sweeps).
    countdown_until: Option<Instant>,
    /// Held while counting down, then started.
    held: Option<ListenAsk>,
    began: Instant,
    ended: Option<Instant>,
}

impl Listening {
    pub(super) fn new(sweep: bool, via_box: bool, _seconds: u32) -> Listening {
        Listening {
            latest: Arc::new(Mutex::new(None)),
            outcome: Arc::new(Mutex::new(None)),
            track: Arc::new(Mutex::new(PedalTrack::default())),
            sweep,
            via_box,
            countdown_until: None,
            held: None,
            began: Instant::now(),
            ended: None,
        }
    }

    /// Whether it is still going (the result may still be on the screen when it is not).
    pub(super) fn busy(&self) -> bool {
        self.ended.is_none() && self.outcome.lock().unwrap_or_else(|e| e.into_inner()).is_none()
    }
}

/// Words for the player, from the latest report.
fn lines(l: &Listening, left_to_start: Option<f64>) -> (String, String, Option<f32>) {
    if let Some(s) = left_to_start {
        return (format!("Get ready: recording starts in {}", s.ceil() as u32), "Pick up your guitar. Don't play yet.".into(), None);
    }
    let latest = l.latest.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match latest {
        None | Some(Update::Starting) => (
            if l.via_box { "Waiting for the Box to start recording…" } else { "Waiting for the pedal's audio to start…" }.into(),
            "Don't play yet.".into(),
            None,
        ),
        Some(Update::Recording { seconds, left, run, runs }) => {
            let frac = if seconds > 0.0 { (1.0 - left / seconds) as f32 } else { 0.0 };
            if l.sweep {
                let which = if runs > 0 { format!("Playing the test sweep {run} of {runs}") } else { "Playing the test sweep".into() };
                (which, format!("You don't need to play. {left:.0} s left."), Some(frac))
            } else {
                ("Recording: play now".into(), format!("{left:.0} s left"), Some(frac))
            }
        }
        Some(Update::Fetching { done, total }) => {
            let frac = if total > 0 { (done as f64 / total as f64) as f32 } else { 0.0 };
            ("You can stop playing".into(), format!("Fetching the recording from the Box over Wi-Fi: {:.0}%", frac * 100.0), Some(frac))
        }
        Some(Update::Measuring) => (if l.sweep { "The sweeps are done" } else { "You can stop playing" }.into(), "Measuring…".into(), None),
    }
}

impl Listening {
    /// For pictures only (`TONESTRAND_LISTEN_DEMO=<stage>`): the panel in one of its states, with made-up progress.
    pub(super) fn demo(stage: &str) -> Option<Listening> {
        let mut l = Listening::new(stage.starts_with("sweep"), stage.ends_with("-box") || stage.contains("fetch"), 10);
        let set = |l: &Listening, u: Update| *l.latest.lock().unwrap() = Some(u);
        let end = |l: &Listening, r: Result<(), String>| *l.outcome.lock().unwrap() = Some(r);
        match stage.trim_end_matches("-box") {
            "countdown" => l.countdown_until = Some(Instant::now() + Duration::from_secs(600)),
            "starting" => set(&l, Update::Starting),
            "recording" => set(&l, Update::Recording { seconds: 10.0, left: 6.0, run: 0, runs: 0 }),
            "sweep" => set(&l, Update::Recording { seconds: 7.0, left: 4.0, run: 1, runs: 2 }),
            "fetching" => set(&l, Update::Fetching { done: 380_000, total: 960_000 }),
            "measuring" => set(&l, Update::Measuring),
            "done" => end(&l, Ok(())),
            "error" => end(
                &l,
                Err(
                    "a piece of the recording could not be fetched from the Box (the Box did not answer). Try again, closer to the router."
                        .into(),
                ),
            ),
            "cancelled" => end(&l, Err("Cancelled. Nothing was measured.".into())),
            _ => return None,
        }
        Some(l)
    }
}

impl App {
    /// The preset (name and slot) and snapshot the pedal has loaded now, as far as ToneStrand knows.
    pub(super) fn llm_pedal_state(&self) -> Option<serde_json::Value> {
        self.link.as_ref()?;
        let c = self.current.as_ref()?;
        let snapshot = self.docs.iter().find(|d| d.is_live()).and_then(|d| match &d.kind {
            DocKind::Device { preset, .. } => Some(preset.current_snapshot() + 1),
            _ => None,
        });
        Some(serde_json::json!({"preset": c.2, "slot": slot_label(c.1 as usize), "snapshot": snapshot}))
    }

    /// Starts watching which preset and snapshot are active (call when the recording starts).
    pub(super) fn llm_track_start(&mut self) -> Option<Arc<Mutex<PedalTrack>>> {
        let now = self.llm_pedal_state();
        let l = self.llm.listening.as_mut()?;
        *l.track.lock().unwrap_or_else(|e| e.into_inner()) = PedalTrack { start: now.clone(), last: now, changed: false };
        Some(l.track.clone())
    }

    /// A recording of the player was allowed: count down, then record. A test sweep starts at once (see `llm_start_sweep`).
    pub(super) fn llm_listen_begin(&mut self, a: ListenAsk) {
        self.stop_meter(); // the Box measures for one thing at a time
        let mut l = Listening::new(false, self.llm_via_box(), a.seconds);
        l.countdown_until = Some(Instant::now() + COUNTDOWN);
        l.held = Some(a);
        self.llm.listening = Some(l);
    }

    /// A test sweep began (preparing the pedal; the sink is set when the listening itself starts).
    pub(super) fn llm_listening_for_sweep(&mut self, seconds: u32) {
        let via_box = self.llm_box_target().is_some();
        self.stop_meter();
        self.llm.listening = Some(Listening::new(true, via_box, seconds));
    }

    /// Routes the listening's reports to the panel. Call on the main thread right before starting it (it clears an old cancel).
    pub(super) fn llm_listening_sink(&mut self) -> Option<Outcome> {
        let l = self.llm.listening.as_mut()?;
        let (latest, ctx) = (l.latest.clone(), self.llm.ctx.clone());
        *latest.lock().unwrap_or_else(|e| e.into_inner()) = None;
        progress::set_sink(move |u| {
            *latest.lock().unwrap_or_else(|e| e.into_inner()) = Some(u);
            if let Some(c) = &ctx {
                c.request_repaint();
            }
        });
        Some(l.outcome.clone())
    }

    /// The test sweep's answer is known: the panel shows how it ended.
    pub(super) fn llm_listening_done(&mut self, r: Result<(), String>) {
        if let Some(l) = self.llm.listening.as_mut() {
            l.ended.get_or_insert_with(Instant::now);
            l.outcome.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(r);
        }
    }

    /// The player pressed Cancel.
    pub(super) fn llm_listen_cancel(&mut self) {
        let Some(l) = self.llm.listening.as_mut() else { return };
        if let Some(a) = l.held.take() {
            // Still counting down: nothing has started, so there is nothing to stop.
            let _ = a.reply.send(Reply::err("the player cancelled the listening before it started. Nothing was recorded."));
            self.llm_listening_done(Err("Cancelled.".into()));
        } else {
            // The listening stops by itself, cleans up (the Box's clip, the helper) and answers; the panel then says so.
            progress::request_cancel();
        }
    }

    /// Every frame the assistant is on: starts the recording when the countdown ends, stops a listening that took too long,
    /// and takes the finished panel down.
    pub(super) fn llm_listen_poll(&mut self) {
        let now = self.llm_pedal_state();
        let Some(l) = self.llm.listening.as_mut() else { return };
        if l.busy() && l.countdown_until.is_none() {
            l.track.lock().unwrap_or_else(|e| e.into_inner()).see(now);
        }
        let busy = l.busy();
        if busy && l.countdown_until.is_some_and(|t| Instant::now() >= t) {
            l.countdown_until = None;
            l.began = Instant::now();
            if let Some(a) = l.held.take() {
                self.llm_listen_go(a);
            }
            return;
        }
        if busy && l.countdown_until.is_none() && l.held.is_none() && l.began.elapsed() > LISTEN_LIMIT {
            progress::request_cancel();
            self.llm_listening_done(Err("It took too long, so it was stopped.".into()));
            return;
        }
        let up = match l.outcome.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            Some(Ok(())) => RESULT_UP,
            Some(Err(_)) => ERROR_UP,
            None => return,
        };
        let ended = *l.ended.get_or_insert_with(Instant::now);
        if ended.elapsed() > up {
            self.llm.listening = None;
        }
    }

    pub(super) fn llm_listen_panel(&mut self, ctx: &egui::Context) {
        let Some(l) = self.llm.listening.as_ref() else { return };
        let busy = l.busy();
        let outcome = l.outcome.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let counting = l.countdown_until.map(|t| t.saturating_duration_since(Instant::now()).as_secs_f64());
        let (head, sub, frac) = match &outcome {
            Some(Ok(())) => ("Done".to_owned(), "The assistant has the measurements.".to_owned(), None),
            Some(Err(e)) => ("It did not work".to_owned(), e.clone(), None),
            None => lines(l, counting),
        };
        let failed = matches!(outcome, Some(Err(_)));
        // Red while the player must play, green once they can stop, orange for a problem: seen from across the room.
        let accent = match (&outcome, &head) {
            (Some(Err(_)), _) => orange(),
            (Some(Ok(())), _) => egui::Color32::from_rgb(60, 180, 150),
            (None, h) if h.starts_with("Recording") => egui::Color32::from_rgb(225, 70, 60),
            (None, h) if h.starts_with("Get ready") || h.starts_with("Playing") => egui::Color32::from_rgb(235, 165, 40),
            _ => egui::Color32::from_rgb(60, 180, 150),
        };
        let _ = failed;
        let (mut cancel, mut dismiss) = (false, false);
        egui::Window::new("Listening")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, -60.0])
            .frame(egui::Frame::window(&ctx.global_style()).stroke(egui::Stroke::new(3.0_f32, accent)).inner_margin(18.0))
            .show(ctx, |ui| {
                ui.set_width(460.0);
                ui.label(RichText::new(head).size(30.0).strong().color(accent));
                ui.add_space(4.0);
                ui.label(RichText::new(sub).size(17.0));
                if let Some(f) = frac {
                    ui.add_space(8.0);
                    ui.add(egui::ProgressBar::new(f.clamp(0.0, 1.0)).desired_height(18.0).fill(accent));
                }
                ui.add_space(8.0);
                if busy {
                    if ui
                        .button(RichText::new("Cancel").size(16.0))
                        .on_hover_text("Stops now. Anything recorded on the Box is thrown away; nothing is measured.")
                        .clicked()
                    {
                        cancel = true;
                    }
                } else if ui.button("Close").clicked() {
                    dismiss = true;
                }
            });
        if dismiss {
            self.llm.listening = None;
        }
        if cancel {
            self.llm_listen_cancel();
        }
        ctx.request_repaint_after(Duration::from_millis(200));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_answer_names_the_preset_and_snapshot_and_warns_when_they_changed_midway() {
        let mut t = PedalTrack::default();
        assert_eq!(t.to_json()["known"], false);
        let a = json!({"preset": "Plexi Juicy", "slot": "01A", "snapshot": 1});
        t.start = Some(a.clone());
        t.see(Some(a.clone()));
        let v = t.to_json();
        assert_eq!((v["preset"].as_str(), v["slot"].as_str(), v["snapshot"].as_i64()), (Some("Plexi Juicy"), Some("01A"), Some(1)));
        assert_eq!(v["changed_during_listening"], false);
        t.see(Some(json!({"preset": "Plexi Juicy", "slot": "01A", "snapshot": 2})));
        let v = t.to_json();
        assert_eq!(v["changed_during_listening"], true);
        assert_eq!(v["at_end"]["snapshot"], 2);
        assert!(v["note"].as_str().unwrap().contains("changed"));
    }
}
