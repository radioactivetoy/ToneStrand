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

pub(super) type Outcome = Arc<Mutex<Option<Result<(), String>>>>;

pub(super) struct Listening {
    pub(super) latest: Arc<Mutex<Option<Update>>>,
    pub(super) outcome: Outcome,
    /// A test sweep (the player does not play) or a recording of the player.
    pub(super) sweep: bool,
    pub(super) via_box: bool,
    seconds: u32,
    /// The player's click is done; recording starts when the countdown ends (not for sweeps).
    countdown_until: Option<Instant>,
    /// Held while counting down, then started.
    held: Option<ListenAsk>,
    began: Instant,
    ended: Option<Instant>,
}

impl Listening {
    pub(super) fn new(sweep: bool, via_box: bool, seconds: u32) -> Listening {
        Listening {
            latest: Arc::new(Mutex::new(None)),
            outcome: Arc::new(Mutex::new(None)),
            sweep,
            via_box,
            seconds,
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

impl App {
    /// A recording of the player was allowed: count down, then record. A test sweep starts at once (see `llm_start_sweep`).
    pub(super) fn llm_listen_begin(&mut self, a: ListenAsk) {
        let mut l = Listening::new(false, self.llm_via_box(), a.seconds);
        l.countdown_until = Some(Instant::now() + COUNTDOWN);
        l.held = Some(a);
        self.llm.listening = Some(l);
    }

    /// A test sweep began (preparing the pedal; the sink is set when the listening itself starts).
    pub(super) fn llm_listening_for_sweep(&mut self, seconds: u32) {
        let via_box = self.llm_box_target().is_some();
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
        let Some(l) = self.llm.listening.as_mut() else { return };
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
        let _ = l.seconds;
        let failed = matches!(outcome, Some(Err(_)));
        let mut cancel = false;
        egui::Window::new("Listening")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_TOP, [0.0, 56.0])
            .show(ctx, |ui| {
                ui.set_min_width(380.0);
                ui.set_max_width(520.0);
                ui.label(RichText::new(head).size(22.0).strong().color(if failed { orange() } else { ui.visuals().strong_text_color() }));
                ui.label(sub);
                if let Some(f) = frac {
                    ui.add(egui::ProgressBar::new(f.clamp(0.0, 1.0)));
                }
                if busy
                    && ui
                        .button("Cancel")
                        .on_hover_text("Stops now. Anything recorded on the Box is thrown away; nothing is measured.")
                        .clicked()
                {
                    cancel = true;
                }
            });
        if cancel {
            self.llm_listen_cancel();
        }
        ctx.request_repaint_after(Duration::from_millis(200));
    }
}
