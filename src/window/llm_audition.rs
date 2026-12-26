//! The assistant loading one of its drafts on the pedal to hear it (`audition_preset`). Off until the player allows it.
//! It goes into the pedal's edit buffer where the loaded preset was, never to a slot; the player's own preset comes back
//! with `select_preset back=true` (or when the assistant is switched off). Refused while the loaded preset has unsaved
//! changes ToneStrand can see.

use std::sync::mpsc::Sender;
use std::time::Instant;

use serde_json::json;
use tonestrand_core::llmbridge::channel::{self, Reply};
use tonestrand_core::llmbridge::settings::Access;
use tonestrand_core::proto::slot_label_for;

use super::*;

pub(super) struct AuditionAsk {
    cmd: Cmd,
    name: String,
    over: String,
    reply: Sender<Reply>,
    since: Instant,
}

#[derive(Default)]
pub(super) struct AuditionState {
    pub(super) ask: Option<AuditionAsk>,
}

impl App {
    pub(super) fn llm_audition(&mut self, from: &str, reply: &Sender<Reply>) -> Option<Reply> {
        let access = self.settings.llm.audition;
        if access == Access::Off {
            return Some(Reply::err(
                "not allowed: the player has not let the assistant load drafts on the pedal (Settings > Assistant > What the assistant may do). Nothing was changed. Tell them the draft is in its tab and they can send it to the pedal themselves.",
            ));
        }
        if self.link.is_none() {
            return Some(Reply::err("loading a preset on the pedal needs a connected pedal"));
        }
        if self.llm.audition.ask.is_some() || self.llm.sweep.is_some() || self.llm.listen_ask.is_some() {
            return Some(Reply::err("another request, or a listening, is in progress"));
        }
        let Some(live) = self.docs.iter().position(|d| d.is_live()) else {
            return Some(Reply::err("the pedal's loaded preset is not open in ToneStrand"));
        };
        if self.docs[live].dirty {
            return Some(Reply::err(
                "the preset loaded on the pedal has changes that are not saved to its slot, and loading a draft would lose them. Ask the player to save or undo them first; do not load.",
            ));
        }
        let want = from.trim().to_lowercase();
        let Some(di) = self.docs.iter().position(|d| {
            !d.is_live() && matches!(d.kind, DocKind::Device { .. }) && (d.name.to_lowercase() == want || d.title.to_lowercase() == want)
        }) else {
            return Some(Reply::err(format!(
                "no open draft is named '{}': use a name from create_draft, create_variations or open_hlx. Nothing was loaded.",
                from.chars().take(30).collect::<String>()
            )));
        };
        if self.llm.foreign.get(&self.docs[di].id).is_some_and(|u| *u != self.unit) {
            return Some(Reply::err("that draft was made for another unit than the connected pedal. Nothing was loaded."));
        }
        let DocKind::Device { preset, .. } = &self.docs[di].kind else { return Some(Reply::err("only a pedal preset can be loaded")) };
        let doc = match preset.encode_checked() {
            Ok(b) => b,
            Err(e) => return Some(Reply::err(format!("the draft cannot be loaded: {e}. Nothing was loaded."))),
        };
        let name = self.docs[di].name.clone();
        let over = self.docs[live].name.clone();
        let a = AuditionAsk { cmd: Cmd::Audition { doc, name: name.clone() }, name, over, reply: reply.clone(), since: Instant::now() };
        if access == Access::Allowed {
            self.llm_audition_go(a);
        } else {
            self.llm.audition.ask = Some(a);
        }
        None
    }

    fn llm_audition_go(&mut self, a: AuditionAsk) {
        // Where the player's own preset is, so "back" and switching the assistant off can bring it back.
        if let Some(i) = self.docs.iter().position(|d| d.is_live()) {
            if let DocKind::Device { origin: Origin::Live { setlist, index }, .. } = &self.docs[i].kind {
                let home = (*setlist, *index, self.docs[i].name.clone());
                self.llm.preset.keep_home(home);
            }
        }
        self.llm.snap_forget();
        self.llm_event(&format!("loaded the draft \"{}\" on the pedal to try (over \"{}\")", a.name, a.over));
        self.send(a.cmd);
        let slot = self.llm.preset.home_slot().map(|i| slot_label_for(self.unit, i));
        let _ = a.reply.send(Reply::ok(
            json!({"loaded_to_try": a.name, "replaced_in_edit_buffer": a.over, "players_slot": slot,
                "next": "Sent to the pedal's edit buffer: nothing is saved to a slot. get_loaded_preset shows it once the pedal has taken it (check the name). Measure it with listen_to_pedal. When done, call select_preset back=true to bring the player's own preset back."})
            .to_string(),
        ));
    }

    pub(super) fn llm_audition_decide(&mut self, accept: bool) {
        let Some(a) = self.llm.audition.ask.take() else { return };
        if !accept {
            self.llm_event(&format!("declined loading \"{}\" on the pedal", a.name));
            let _ = a.reply.send(Reply::err("declined: the player chose not to load it. The pedal was not changed."));
            return;
        }
        // The player may have changed the loaded preset while the card was open.
        if self.link.is_none() || self.docs.iter().any(|d| d.is_live() && d.dirty) {
            let _ = a.reply.send(Reply::err("the pedal or its loaded preset changed while the player was deciding: nothing was loaded"));
            return;
        }
        self.llm_audition_go(a);
    }

    pub(super) fn llm_audition_poll(&mut self, now: Instant) {
        if self.llm.audition.ask.as_ref().is_some_and(|a| now.duration_since(a.since) > channel::ANSWER_WAIT) {
            if let Some(a) = self.llm.audition.ask.take() {
                let _ = a.reply.send(Reply::err("timed out: the player did not answer. The pedal was not changed."));
            }
        }
    }

    pub(super) fn llm_audition_stop(&mut self, why: &str) {
        if let Some(a) = self.llm.audition.ask.take() {
            let _ = a.reply.send(Reply::err(format!("{why} The pedal was not changed.")));
        }
    }

    pub(super) fn llm_audition_card(&mut self, ctx: &egui::Context) {
        let Some(a) = &self.llm.audition.ask else { return };
        let (name, over) = (a.name.clone(), a.over.clone());
        let mut choice = None;
        egui::Window::new("The assistant wants to try a preset on your pedal")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_max_width(520.0);
                ui.label(format!("It wants to load \"{name}\" on the pedal, in place of \"{over}\", to measure it."));
                ui.label("Nothing is saved to a slot. Your own preset comes back when it finishes (or from the pedal's list).");
                ui.label(
                    RichText::new("Loading replaces what is loaded: ToneStrand checks its own unsaved changes, but cannot see knobs or switches you changed on the pedal itself. Save those on the pedal first.")
                        .color(orange()),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if theme::primary_button(ui, "Load it").clicked() {
                        choice = Some(true);
                    }
                    if ui.button("Decline").clicked() {
                        choice = Some(false);
                    }
                });
            });
        if let Some(c) = choice {
            self.llm_audition_decide(c);
        }
    }
}
