//! The assistant switching the pedal between the player's presets (to level them against each other). It uses the
//! command the preset list already uses (`Cmd::Select`); it only selects and never saves. Once-per-session approval,
//! a check for unsaved changes ToneStrand can see before every switch, a read-back from the pedal, and a way back.

use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use serde_json::json;
use tonestrand_core::llmbridge::channel::{self, Reply};
use tonestrand_core::llmbridge::protocol::PresetTarget;

use super::*;

const CONFIRM_WAIT: Duration = Duration::from_secs(10);

pub(super) struct PresetAsk {
    target: PresetTarget,
    reply: Sender<Reply>,
    since: Instant,
}

pub(super) struct PresetWait {
    want: (i64, i64),
    name: String,
    reply: Sender<Reply>,
    since: Instant,
}

#[derive(Default)]
pub(super) struct PresetState {
    ask: Option<PresetAsk>,
    wait: Option<PresetWait>,
    /// The player allowed the assistant to switch presets for this session.
    ok: bool,
    /// The preset the player was on before the assistant's first switch of this round: (setlist, index, name).
    home: Option<(i64, i64, String)>,
}

impl PresetState {
    #[cfg(test)]
    pub(super) fn is_idle(&self) -> bool {
        self.ask.is_none() && self.wait.is_none() && !self.ok && self.home.is_none()
    }
}

impl App {
    /// The live tab (its index) and the preset it holds on the pedal, when the pedal is connected.
    fn llm_live_preset(&self) -> Result<(usize, i64, i64), String> {
        let live = self.docs.iter().position(|d| d.is_live());
        match (live, self.link.is_some()) {
            (Some(i), true) => match &self.docs[i].kind {
                DocKind::Device { origin: Origin::Live { setlist, index }, .. } => Ok((i, *setlist, *index)),
                _ => Err("the pedal's loaded preset is not readable".into()),
            },
            _ => Err("switching presets needs a connected pedal with its loaded preset open in ToneStrand".into()),
        }
    }

    /// The assistant asks to list the presets, load one, or go back.
    pub(super) fn llm_select_preset(&mut self, target: PresetTarget, reply: &Sender<Reply>) -> Option<Reply> {
        let (i, sl, idx) = match self.llm_live_preset() {
            Ok(t) => t,
            Err(e) => return Some(Reply::err(e)),
        };
        if target == PresetTarget::List {
            let names: Vec<_> = self.presets.iter().enumerate().take(128).map(|(n, p)| json!({"preset": n + 1, "name": p})).collect();
            return Some(Reply::ok(
                json!({"presets": names, "loaded": {"preset": idx + 1, "name": self.docs[i].name, "setlist": sl},
                    "players_starting_preset": self.llm.preset.home.as_ref().map(|h| h.1 + 1),
                    "note": "Numbered as in this list. select_preset preset=N loads one on the pedal; nothing is saved."})
                .to_string(),
            ));
        }
        if self.docs[i].dirty {
            return Some(Reply::err(
                "the preset loaded on the pedal has changes that are not saved to its slot, and switching would lose them. Ask the player to save or undo them first; do not switch.",
            ));
        }
        if self.llm.sweep.is_some() || self.llm.listen_ask.is_some() {
            return Some(Reply::err("a listening is in progress: switch presets after it ends"));
        }
        if self.llm.preset.ask.is_some() || self.llm.preset.wait.is_some() {
            return Some(Reply::err("a preset switch is already in progress"));
        }
        match target {
            PresetTarget::Slot(n) if n == 0 || n > self.presets.len() => {
                return Some(Reply::err(format!(
                    "the list has {} presets (1 to {}); use list=true",
                    self.presets.len(),
                    self.presets.len()
                )))
            }
            PresetTarget::Slot(n) if self.presets[n - 1].trim().is_empty() => return Some(Reply::err("that slot is empty")),
            PresetTarget::Back if self.llm.preset.home.is_none() => {
                return Some(Reply::err("nothing to go back to: the assistant has not switched presets in this round"))
            }
            _ => {}
        }
        if self.llm.preset.ok {
            return self.llm_preset_go(target, reply);
        }
        self.llm.preset.ask = Some(PresetAsk { target, reply: reply.clone(), since: Instant::now() });
        None
    }

    fn llm_preset_go(&mut self, target: PresetTarget, reply: &Sender<Reply>) -> Option<Reply> {
        let (i, sl, idx) = match self.llm_live_preset() {
            Ok(t) => t,
            Err(e) => return Some(Reply::err(e)),
        };
        let (to_sl, to_idx, name) = match target {
            PresetTarget::Slot(n) => {
                self.llm.preset.home.get_or_insert((sl, idx, self.docs[i].name.clone()));
                (self.setlist, n as i64 - 1, self.presets[n - 1].clone())
            }
            _ => match self.llm.preset.home.take() {
                Some(h) => h,
                None => return Some(Reply::err("nothing to go back to")),
            },
        };
        if (to_sl, to_idx) == (sl, idx) {
            return Some(Reply::ok(json!({"loaded": {"preset": idx + 1, "name": name}, "already": true}).to_string()));
        }
        self.send(Cmd::Select(to_sl, to_idx));
        // The snapshot being on is about the old preset now.
        self.llm.snap_forget();
        self.llm.preset.wait = Some(PresetWait { want: (to_sl, to_idx), name, reply: reply.clone(), since: Instant::now() });
        None
    }

    /// Answer a sent switch once the pedal's loaded preset is the one asked for, or say it could not be confirmed.
    pub(super) fn llm_preset_poll(&mut self, now: Instant) {
        if self.llm.preset.ask.as_ref().is_some_and(|a| now.duration_since(a.since) > channel::ANSWER_WAIT) {
            if let Some(a) = self.llm.preset.ask.take() {
                let _ = a.reply.send(Reply::err("timed out: the player did not answer. The pedal was not switched."));
            }
        }
        let Some(w) = &self.llm.preset.wait else { return };
        let loaded = self.llm_live_preset().ok().map(|(_, sl, idx)| (sl, idx));
        let done = loaded == Some(w.want);
        if !done && now.duration_since(w.since) < CONFIRM_WAIT {
            return;
        }
        let w = self.llm.preset.wait.take().expect("checked above");
        let _ = w.reply.send(if done {
            Reply::ok(
                json!({"loaded": {"preset": w.want.1 + 1, "name": w.name},
                    "players_starting_preset": self.llm.preset.home.as_ref().map(|h| h.1 + 1),
                    "next": "Confirmed from the pedal. Nothing was edited or saved. get_loaded_preset shows its effects. When you finish, call select_preset with back=true."})
                .to_string(),
            )
        } else {
            Reply::err(format!(
                "the pedal did not confirm preset {} within {} seconds; check which preset is loaded with select_preset list=true before measuring",
                w.want.1 + 1,
                CONFIRM_WAIT.as_secs()
            ))
        });
    }

    pub(super) fn llm_preset_decide(&mut self, accept: bool) {
        let Some(a) = self.llm.preset.ask.take() else { return };
        if !accept {
            let _ =
                a.reply.send(Reply::err("declined: the player chose not to let the assistant switch presets. The pedal was not switched."));
            return;
        }
        self.llm.preset.ok = true;
        // The tab may have changed while the card was open.
        let r = match self.llm_live_preset() {
            Ok((i, ..)) if self.docs[i].dirty => Some(Reply::err("the loaded preset now has unsaved changes: not switched")),
            Err(e) => Some(Reply::err(e)),
            Ok(_) => self.llm_preset_go(a.target, &a.reply),
        };
        if let Some(r) = r {
            let _ = a.reply.send(r);
        }
    }

    /// The assistant is switched off: pending asks are declined and, if nothing unsaved is there to lose, the pedal goes
    /// back to the player's preset.
    pub(super) fn llm_preset_stop(&mut self) {
        if let Some(a) = self.llm.preset.ask.take() {
            let _ = a.reply.send(Reply::err("declined: the player switched the assistant off. The pedal was not switched."));
        }
        if let Some(h) = self.llm.preset.home.take() {
            let unsaved = self.docs.iter().any(|d| d.is_live() && d.dirty);
            if self.link.is_some() && !unsaved {
                self.send(Cmd::Select(h.0, h.1));
            }
        }
        self.llm.preset.wait = None;
        self.llm.preset.ok = false;
    }

    pub(super) fn llm_preset_card(&mut self, ctx: &egui::Context) {
        let Some(a) = &self.llm.preset.ask else { return };
        let what = match a.target {
            PresetTarget::Slot(n) => {
                format!("load preset {} (\"{}\") on your pedal", n, self.presets.get(n - 1).cloned().unwrap_or_default())
            }
            _ => "load the preset you started on again".to_owned(),
        };
        let mut choice = None;
        egui::Window::new("The assistant wants to switch presets")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_max_width(520.0);
                ui.label(format!("It wants to {what}, to compare the loudness of your presets."));
                ui.label("It only loads presets: nothing is edited or saved to a slot.");
                ui.label(
                    RichText::new("Loading another preset loses changes that are not saved. ToneStrand checks its own, but cannot see knobs or switches you changed on the pedal itself: save those on the pedal first.")
                        .color(orange()),
                );
                ui.label(RichText::new("Allowing this covers the rest of this session, and it goes back to your preset when it finishes.").color(muted()));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if theme::primary_button(ui, "Allow for this session").clicked() {
                        choice = Some(true);
                    }
                    if ui.button("Decline").clicked() {
                        choice = Some(false);
                    }
                });
            });
        if let Some(c) = choice {
            self.llm_preset_decide(c);
        }
    }
}
