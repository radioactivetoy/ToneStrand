//! The assistant writing a preset into a pedal slot (`save_to_slot`). Off until the player allows it in Settings > Assistant.
//! Ask each time shows what the slot holds and what replaces it; Allowed writes at once. Either way the slot is backed up
//! first (`Cmd::WriteSlot`), the document is checked against the unit, and the answer to the assistant says what the pedal
//! confirmed.

use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use serde_json::json;
use tonestrand_core::llmbridge::channel::{self, Reply};
use tonestrand_core::llmbridge::settings::Access;
use tonestrand_core::proto::{slot_index_for, slot_label_for};
use tonestrand_core::session::{pedal_name, PRESET_NAME_MAX};

use super::llm_saved::Found;
use super::*;

const CONFIRM_WAIT: Duration = Duration::from_secs(20);
/// When the new name equals the old one the list cannot show the write: answer after this long without an error.
const SAME_NAME_WAIT: Duration = Duration::from_secs(4);

impl SlotAsk {
    #[cfg(test)]
    pub(super) fn source_text(&self) -> &str {
        &self.source
    }
}

pub(super) struct SlotAsk {
    cmd: Cmd,
    index: usize,
    old: String,
    new: String,
    source: String,
    reply: Sender<Reply>,
    since: Instant,
}

pub(super) struct SlotWait {
    index: usize,
    old: String,
    new: String,
    reply: Sender<Reply>,
    since: Instant,
}

#[derive(Default)]
pub(super) struct SlotState {
    pub(super) ask: Option<SlotAsk>,
    pub(super) wait: Option<SlotWait>,
    /// The settings page is asking the player to confirm "Allowed" for slot writes.
    pub(super) confirm_allowed: bool,
}

impl App {
    pub(super) fn llm_save_to_slot(&mut self, slot: &str, from: Option<&str>, name: Option<&str>, reply: &Sender<Reply>) -> Option<Reply> {
        let access = self.settings.llm.slot_write;
        if access == Access::Off {
            return Some(Reply::err(
                "not allowed: the player has not let the assistant write to slots (Settings > Assistant > What the assistant may do). Nothing was written. Tell them which preset you would have saved and where, and that they can save it themselves (Send to pedal) or switch this ability on.",
            ));
        }
        if self.link.is_none() {
            return Some(Reply::err("writing to a slot needs a connected pedal"));
        }
        if self.llm.slot.ask.is_some() || self.llm.slot.wait.is_some() {
            return Some(Reply::err("another write to a slot is in progress"));
        }
        if self.long_op || self.tests.running {
            return Some(Reply::err("the pedal is busy with a backup, a restore or a test: try again when it has finished"));
        }
        let unit = self.unit;
        let Some(index) = slot_index_for(unit, slot, self.presets.len()) else {
            return Some(Reply::err(format!(
                "'{}' is not a slot of this unit (it has {} in this list, from 01A). Nothing was written; use select_preset list=true.",
                slot.chars().take(10).collect::<String>(),
                self.presets.len()
            )));
        };
        // The preset to write: the loaded preset, an open tab, or (when no tab has that name) a saved copy in the
        // library or in the pedal backups. Saved copies are only read; a name that fits several is listed, never picked.
        let (preset, default_name, source) = match from {
            None => match self.docs.iter().position(|d| d.is_live()) {
                Some(i) => match self.llm_slot_tab(i, unit) {
                    Ok(p) => (
                        p,
                        self.docs[i].name.clone(),
                        format!(
                            "the preset loaded on the pedal (\"{}\") as it is now, with any changes not yet saved on the pedal",
                            self.docs[i].name
                        ),
                    ),
                    Err(e) => return Some(Reply::err(e)),
                },
                None => return Some(Reply::err("the pedal's loaded preset is not open in ToneStrand: name a draft with 'from'")),
            },
            Some(n) => match self.llm_slot_source(n, unit) {
                Ok(x) => x,
                Err(e) => return Some(Reply::err(e)),
            },
        };
        let bytes = match preset.encode_checked() {
            Ok(b) => b,
            Err(e) => return Some(Reply::err(format!("the preset cannot be written: {e}. Nothing was written."))),
        };
        let new = pedal_name(name.unwrap_or(&default_name), PRESET_NAME_MAX);
        if new.trim().is_empty() {
            return Some(Reply::err("the preset needs a name of plain letters or digits"));
        }
        let cmd = Cmd::WriteSlot { setlist: self.setlist, index: index as i64, name: new.clone(), doc: bytes, backup: self.backup_dir() };
        let old = self.presets.get(index).cloned().unwrap_or_default();
        let a = SlotAsk { cmd, index, old, new, source, reply: reply.clone(), since: Instant::now() };
        if access == Access::Allowed {
            self.llm_slot_go(a);
        } else {
            self.llm.slot.ask = Some(a);
        }
        None
    }

    /// The preset of an open tab, unless that tab was made for another unit than the connected pedal.
    fn llm_slot_tab(&self, di: usize, unit: i64) -> Result<DevicePreset, String> {
        if self.llm.foreign.get(&self.docs[di].id).is_some_and(|u| *u != unit) {
            return Err(
                "that draft was made for another unit than the connected pedal: it cannot be written to this pedal. Nothing was written."
                    .into(),
            );
        }
        let DocKind::Device { preset, .. } = &self.docs[di].kind else {
            return Err("only a pedal preset can be written to a slot".into());
        };
        Ok(preset.clone())
    }

    /// What `from` names: an open tab (never the loaded preset's), or a saved preset in the library or the backups.
    /// A name that fits several different things is not picked: the choices go back to the assistant to ask the player.
    fn llm_slot_source(&self, from: &str, unit: i64) -> Result<(DevicePreset, String, String), String> {
        let want = from.trim().to_lowercase();
        // "Title (tab 2)" names one tab by its place in the tab bar.
        let by_place =
            want.strip_suffix(')').and_then(|w| w.rsplit_once(" (tab ")).and_then(|(t, n)| Some((t.to_owned(), n.parse::<usize>().ok()?)));
        let is_device = |d: &Doc| matches!(d.kind, DocKind::Device { .. }) && !d.is_live();
        let by_id = self.llm_saved_by_id(from);
        let tabs: Vec<usize> = match &by_place {
            _ if by_id.is_some() => Vec::new(),
            Some((t, n)) => self
                .docs
                .get(n.saturating_sub(1))
                .filter(|d| is_device(d) && (d.name.to_lowercase() == *t || d.title.to_lowercase() == *t))
                .map(|_| vec![n - 1])
                .unwrap_or_default(),
            None => (0..self.docs.len())
                .filter(|i| {
                    is_device(&self.docs[*i]) && (self.docs[*i].name.to_lowercase() == want || self.docs[*i].title.to_lowercase() == want)
                })
                .collect(),
        };
        let tab_json = |i: usize| {
            let (snaps, effects) = match &self.docs[i].kind {
                DocKind::Device { preset, .. } => (
                    preset.snapshot_names().len(),
                    preset.slots().iter().filter(|x| x.kind == tonestrand_core::devpreset::Kind::Block && x.model.is_some()).count(),
                ),
                _ => (0, 0),
            };
            json!({"from": format!("{} (tab {})", self.docs[i].title, i + 1), "name": self.docs[i].name,
                "where": if self.docs[i].path.is_some() { "open tab of a file, with its unsaved changes" } else { "open tab, with its unsaved changes" },
                "snapshots": snaps, "effects": effects})
        };
        let saved = if by_place.is_some() { Found::Nothing } else { self.llm_saved_find(from) };
        match (tabs.len(), saved) {
            (0, Found::One(s, note)) => {
                let bytes =
                    crate::files::read_capped(&s.path, 4 << 20).map_err(|e| format!("can't read that file: {e}. Nothing was written."))?;
                let preset =
                    DevicePreset::parse(&bytes).map_err(|e| format!("that file is not a pedal preset ({e}). Nothing was written."))?;
                let kind = if s.backup { "the pedal backup" } else { "the library preset" };
                let mut source = format!("{kind} \"{}\" ({}), as saved", s.name, s.id);
                if let Some(n) = note {
                    source.push_str(&format!("; {n}"));
                }
                Ok((preset, s.name, source))
            }
            (0, Found::Several(list)) => Err(self.llm_saved_choice(from, &list, Vec::new(), "nothing was written")),
            (0, Found::Nothing) => Err(format!(
                "no open preset, library preset or pedal backup is named '{}'. Nothing was written.",
                want.chars().take(30).collect::<String>()
            )),
            (1, Found::Nothing) => {
                let i = tabs[0];
                let what = if self.docs[i].path.is_some() {
                    "the open tab of a file"
                } else if self.docs[i].title.contains("(assistant)") {
                    "the assistant's draft"
                } else {
                    "the open tab"
                };
                let p = self.llm_slot_tab(i, unit)?;
                Ok((p, self.docs[i].name.clone(), format!("{what} \"{}\" as it is now, with its unsaved changes", self.docs[i].title)))
            }
            (_, saved) => {
                // Two tabs, or a tab and saved presets: every one of them is a choice.
                let mut list: Vec<serde_json::Value> = tabs.iter().take(8).map(|i| tab_json(*i)).collect();
                match saved {
                    Found::One(s, _) => list.push(self.llm_saved_json(&s)),
                    Found::Several(v) => list.extend(v.iter().take(8).map(|s| self.llm_saved_json(s))),
                    Found::Nothing => {}
                }
                Err(format!(
                    "'{}' fits {} different presets (open tabs and saved ones), so nothing was chosen and nothing was written. Do not pick one yourself: show the player this list (where it is, how many snapshots and effects) and ask which one they mean, then call again with that entry's \"from\" value exactly as given: {}",
                    want.chars().take(30).collect::<String>(),
                    list.len(),
                    serde_json::Value::Array(list)
                ))
            }
        }
    }

    fn llm_slot_go(&mut self, a: SlotAsk) {
        let slot = slot_label_for(self.unit, a.index);
        self.llm_event(&format!("approved writing \"{}\" to slot {slot} (backup of \"{}\" first)", a.new, a.old));
        self.send(a.cmd);
        self.llm.slot.wait = Some(SlotWait { index: a.index, old: a.old, new: a.new, reply: a.reply, since: Instant::now() });
    }

    pub(super) fn llm_slot_decide(&mut self, accept: bool) {
        let Some(a) = self.llm.slot.ask.take() else { return };
        if !accept {
            self.llm_event(&format!("declined writing \"{}\" to slot {}", a.new, slot_label_for(self.unit, a.index)));
            let _ = a.reply.send(Reply::err("declined: the player chose not to write it. Nothing was written."));
            return;
        }
        if self.link.is_none() {
            let _ = a.reply.send(Reply::err("the pedal was disconnected. Nothing was written."));
            return;
        }
        self.llm_slot_go(a);
    }

    pub(super) fn llm_slot_poll(&mut self, now: Instant) {
        if self.llm.slot.ask.as_ref().is_some_and(|a| now.duration_since(a.since) > channel::ANSWER_WAIT) {
            if let Some(a) = self.llm.slot.ask.take() {
                self.llm_event(&format!(
                    "no answer in time: writing \"{}\" to slot {} (nothing was written)",
                    a.new,
                    slot_label_for(self.unit, a.index)
                ));
                let _ = a.reply.send(Reply::err("timed out: the player did not answer. Nothing was written."));
            }
        }
        let Some(w) = &self.llm.slot.wait else { return };
        let shown = self.presets.get(w.index).map(|p| p == &w.new).unwrap_or(false);
        let done = shown && (w.new != w.old || now.duration_since(w.since) > SAME_NAME_WAIT);
        if !done && now.duration_since(w.since) < CONFIRM_WAIT {
            return;
        }
        let w = self.llm.slot.wait.take().expect("checked above");
        let slot = slot_label_for(self.unit, w.index);
        self.llm_event(&if done {
            format!("the pedal's list shows \"{}\" in slot {slot}: written", w.new)
        } else {
            format!(
                "the pedal's list did not show \"{}\" in slot {slot} within {} s: not confirmed (it may have failed)",
                w.new,
                CONFIRM_WAIT.as_secs()
            )
        });
        let _ = w.reply.send(if done {
            Reply::ok(
                json!({"written": {"slot": slot, "name": w.new, "replaced": w.old},
                    "next": "The pedal's list shows it. The slot's previous preset was backed up first (Pedal backups in the player's library; the player can restore it from Pedal backups). Tell the player what was written where."})
                .to_string(),
            )
        } else {
            Reply::err(format!(
                "the pedal's list did not show \"{}\" in slot {slot} within {} seconds. It may have failed (a message is in ToneStrand's log): check with select_preset list=true before telling the player it worked. The slot was backed up first.",
                w.new,
                CONFIRM_WAIT.as_secs()
            ))
        });
    }

    /// The assistant is switched off or the pedal went away: a waiting ask is declined.
    pub(super) fn llm_slot_stop(&mut self, why: &str) {
        if let Some(a) = self.llm.slot.ask.take() {
            let _ = a.reply.send(Reply::err(format!("{why} Nothing was written.")));
        }
    }

    pub(super) fn llm_slot_card(&mut self, ctx: &egui::Context) {
        let Some(a) = &self.llm.slot.ask else { return };
        let slot = slot_label_for(self.unit, a.index);
        let (old, new, source) = (a.old.clone(), a.new.clone(), a.source.clone());
        let mut choice = None;
        egui::Window::new("The assistant wants to write to a slot")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_max_width(520.0);
                ui.label(RichText::new(format!("Slot {slot}")).strong());
                let was = if old.trim().is_empty() { "empty".to_owned() } else { format!("\"{old}\"") };
                ui.label(format!("Now: {was}"));
                ui.label(format!("Replaced by: \"{new}\", from {source}"));
                ui.label(
                    RichText::new(
                        "What the slot holds now is backed up first (Pedal backups in your library) and can be restored from there.",
                    )
                    .color(muted()),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if theme::primary_button(ui, "Write it").clicked() {
                        choice = Some(true);
                    }
                    if ui.button("Decline").clicked() {
                        choice = Some(false);
                    }
                });
            });
        if let Some(c) = choice {
            self.llm_slot_decide(c);
        }
    }
}
