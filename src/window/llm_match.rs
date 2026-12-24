//! Tone match in the window: the player picks a guitar recording on their own computer, ToneStrand measures it and compares
//! its frequency curve with what the player last played through the pedal. The assistant gets numbers only; it never
//! chooses or sees a file, and the file's name and path stay here.

use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde_json::Value;
use tonestrand_core::ears::tonematch::{self, Reference};
use tonestrand_core::ears::CurvePoint;
use tonestrand_core::llmbridge::channel::{self, Reply};

use super::*;

pub(super) struct MatchAsk {
    new_file: bool,
    reply: Sender<Reply>,
    since: Instant,
}

pub(super) struct MatchRun {
    reply: Sender<Reply>,
    rx: Receiver<Result<Reference, String>>,
}

/// What the player last played through the pedal: its length in seconds and its frequency curve.
pub(super) type Heard = Arc<Mutex<Option<(f64, Vec<CurvePoint>)>>>;

/// Keeps the curve of what the player played (from a `played` listening answer) for the tone match.
pub(super) fn remember_heard(slot: &Heard, answer: &Value) {
    let heard = &answer["heard"];
    let curve: Option<Vec<CurvePoint>> = serde_json::from_value(heard["curve"].clone()).ok();
    if let (Some(curve), Some(seconds)) = (curve, heard["seconds"].as_f64()) {
        *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some((seconds, curve));
    }
}

impl App {
    pub(super) fn llm_match_ask(&mut self, new_file: bool, reply: &Sender<Reply>) -> Option<Reply> {
        if !self.settings.llm.listen {
            return Some(Reply::err(
                "the player has not allowed listening (Settings > Assistant), which the tone match needs. Ask them to switch it on.",
            ));
        }
        if cfg!(target_os = "android") {
            return Some(Reply::err("the tone match needs a computer: it cannot open an audio file on this device."));
        }
        if self.llm.match_ask.is_some() || self.llm.match_run.is_some() {
            return Some(Reply::err("a tone match request is already waiting for the player"));
        }
        if self.llm.heard.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
            return Some(Reply::err(
                "there is no measurement of the pedal yet: call listen_to_pedal with how='played' first (the player plays a few seconds), then call this again.",
            ));
        }
        // A file picked earlier is used again: only numbers are kept, so nothing new is read.
        if self.llm.reference.is_some() && !new_file {
            return Some(self.llm_match_answer());
        }
        self.llm.match_ask = Some(MatchAsk { new_file, reply: reply.clone(), since: Instant::now() });
        None
    }

    /// The comparison of the kept reference with the last played measurement.
    fn llm_match_answer(&self) -> Reply {
        let heard = self.llm.heard.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let (Some((seconds, curve)), Some(reference)) = (heard, &self.llm.reference) else {
            return Reply::err("nothing to compare yet");
        };
        match tonematch::compare(&curve, &reference.report.curve) {
            Ok(c) => Reply::ok(tonematch::to_json(seconds, reference, &c).to_string()),
            Err(e) => Reply::err(format!("the two recordings could not be compared: {e}")),
        }
    }

    /// The player's answer to the file card: pick a file now, or decline.
    fn llm_match_decide(&mut self, accept: bool) {
        let Some(a) = self.llm.match_ask.take() else { return };
        if !accept {
            let _ = a.reply.send(Reply::err("declined: the player chose not to share a recording. Nothing was read."));
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.llm.match_run = Some(MatchRun { reply: a.reply, rx });
        let ctx = self.llm.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(pick_and_measure());
            if let Some(c) = ctx {
                c.request_repaint();
            }
        });
    }

    pub(super) fn llm_match_poll(&mut self) {
        if self.llm.match_ask.as_ref().is_some_and(|a| a.since.elapsed() > channel::ANSWER_WAIT) {
            if let Some(a) = self.llm.match_ask.take() {
                let _ = a.reply.send(Reply::err("timed out: the player did not answer. Nothing was read."));
            }
        }
        let Some(run) = &self.llm.match_run else { return };
        let done = match run.rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("reading the recording ended without an answer".into()),
        };
        let Some(run) = self.llm.match_run.take() else { return };
        let reply = match done {
            Ok(r) => {
                self.llm.reference = Some(r);
                self.llm_match_answer()
            }
            Err(e) => Reply::err(e),
        };
        let _ = run.reply.send(reply);
    }

    pub(super) fn llm_match_stop(&mut self) {
        if let Some(a) = self.llm.match_ask.take() {
            let _ = a.reply.send(Reply::err("declined: the player switched the assistant off. Nothing was read."));
        }
        self.llm.match_run = None;
        self.llm.reference = None;
        *self.llm.heard.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub(super) fn llm_match_card(&mut self, ctx: &egui::Context) {
        let Some(a) = &self.llm.match_ask else { return };
        let mut choice = None;
        let again = a.new_file;
        egui::Window::new("The assistant wants a recording to match")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_max_width(520.0);
                ui.label(if again {
                    "The assistant asks for another recording of the guitar sound you want."
                } else {
                    "The assistant wants to compare your pedal with a recording of the guitar sound you want."
                });
                ui.label("Pick a recording of that guitar on its own if you can (WAV, FLAC, MP3, OGG or M4A). A full mix only gives a rough hint.");
                ui.label(RichText::new("The file is read on this computer. The assistant gets numbers (the frequency curve and how it differs from your pedal's), never the audio, the file's name or its folder.").color(muted()));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if theme::primary_button(ui, "Choose a file...").clicked() {
                        choice = Some(true);
                    }
                    if ui.button("Decline").clicked() {
                        choice = Some(false);
                    }
                });
            });
        if let Some(c) = choice {
            self.llm_match_decide(c);
        }
    }
}

/// Opens the file dialog, reads the file and measures it. Runs off the window's thread.
#[cfg(not(target_os = "android"))]
fn pick_and_measure() -> Result<Reference, String> {
    let path = rfd::FileDialog::new()
        .set_title("Pick a recording of the guitar sound to match")
        .add_filter("Audio", &["wav", "flac", "mp3", "ogg", "m4a", "aac"])
        .pick_file()
        .ok_or("the player did not choose a file. Nothing was read.")?;
    let (samples, rate) = crate::refaudio::read_mono(&path, tonematch::MAX_REFERENCE_SECONDS + 5.0)?;
    tonematch::analyse_reference(&samples, rate).map_err(|e| format!("the recording could not be measured: {e}"))
}

#[cfg(target_os = "android")]
fn pick_and_measure() -> Result<Reference, String> {
    Err("the tone match needs a computer".into())
}
