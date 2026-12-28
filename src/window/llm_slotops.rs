//! The assistant renaming, copying, moving or swapping preset slots (`change_slots`). Off until the player allows it in
//! Settings > Assistant. Every call shows a card naming each slot involved, what it holds now and what it will hold, and
//! waits for the click (there is no level that skips it). It uses the app's own commands (`Cmd::Rename`, `Cmd::SlotOp`):
//! each slot that is overwritten or emptied is backed up first, and `slot_op` reads each written slot back, and says which slot holds what if a step fails. It reads the first write back before it touches
//! anything else. Afterwards the pedal's list is compared with what was asked, and the answer says what it shows.

use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use serde_json::json;
use tonestrand_core::device::SlotOp;
use tonestrand_core::llmbridge::channel::{self, Reply};
use tonestrand_core::llmbridge::protocol::SlotChange;
use tonestrand_core::llmbridge::settings::Access;
use tonestrand_core::proto::{slot_index_for, slot_label_for};
use tonestrand_core::session::{pedal_name, PRESET_NAME_MAX};

use super::*;

/// Two writes and their read-backs take a while on a Box: wait this long for the pedal's list to show the result.
const CONFIRM_WAIT: Duration = Duration::from_secs(60);
/// When the names asked for are the ones already there the list cannot show the change: answer after this long without an error.
const SAME_NAME_WAIT: Duration = Duration::from_secs(5);

pub(super) struct SlotOpsAsk {
    cmd: Cmd,
    /// One line per slot involved, for the card and the log.
    pub(super) lines: Vec<String>,
    /// What the list should show afterwards: (slot index, name; empty for an empty slot).
    expect: Vec<(usize, String)>,
    /// What those slots show now.
    before: Vec<String>,
    what: String,
    reply: Sender<Reply>,
    since: Instant,
}

pub(super) struct SlotOpsWait {
    /// The pedal's own error message, when the operation failed.
    failed: Option<String>,
    expect: Vec<(usize, String)>,
    before: Vec<String>,
    what: String,
    reply: Sender<Reply>,
    since: Instant,
}

#[derive(Default)]
pub(super) struct SlotOpsState {
    pub(super) ask: Option<SlotOpsAsk>,
    pub(super) wait: Option<SlotOpsWait>,
}

fn shown(name: &str) -> String {
    if name.trim().is_empty() {
        "empty".to_owned()
    } else {
        format!("\"{name}\"")
    }
}

impl App {
    pub(super) fn llm_change_slots(
        &mut self,
        op: SlotChange,
        slot: &str,
        to: Option<&str>,
        name: Option<&str>,
        reply: &Sender<Reply>,
    ) -> Option<Reply> {
        if self.settings.llm.slot_changes == Access::Off {
            return Some(Reply::err(
                "not allowed: the player has not let the assistant rename, copy, move or swap slots (Settings > Assistant > What the assistant may do). Nothing was changed. Tell them which slots and what you would have done.",
            ));
        }
        if self.link.is_none() {
            return Some(Reply::err("changing slots needs a connected pedal"));
        }
        if self.llm.slotops.ask.is_some() || self.llm.slotops.wait.is_some() || self.llm.slot.ask.is_some() || self.llm.slot.wait.is_some()
        {
            return Some(Reply::err("another change to the slots is in progress"));
        }
        if self.long_op || self.tests.running {
            return Some(Reply::err("the pedal is busy with a backup, a restore or a test: try again when it has finished"));
        }
        let (unit, count) = (self.unit, self.presets.len());
        let index = |label: &str| {
            slot_index_for(unit, label, count).ok_or_else(|| {
                format!(
                    "'{}' is not a slot of this unit (it has {count} in this list, from 01A). Nothing was changed; use select_preset list=true.",
                    label.chars().take(10).collect::<String>()
                )
            })
        };
        let from = match index(slot) {
            Ok(i) => i,
            Err(e) => return Some(Reply::err(e)),
        };
        let name_of = |i: usize| self.presets.get(i).cloned().unwrap_or_default();
        let label = |i: usize| slot_label_for(unit, i);
        if name_of(from).trim().is_empty() {
            return Some(Reply::err(format!("slot {} is empty: there is nothing to change in it. Nothing was changed.", label(from))));
        }
        let loaded = self.llm_preset_id();
        let is_loaded = |i: usize| loaded == Some((self.setlist, i as i64));
        let refuse_loaded = |i: usize| {
            Reply::err(format!(
                "slot {} holds the preset that is loaded on the pedal. It is not overwritten or emptied by the assistant: tell the player to load another preset on the pedal themselves first, or pick other slots. Do not load a preset yourself just for this (select_preset shows the player a permission card, and copy, move and swap read the slots without loading anything). Nothing was changed.",
                label(i)
            ))
        };
        let a = name_of(from);
        let (cmd, lines, expect, what) = match op {
            SlotChange::Rename => {
                let new = pedal_name(name.unwrap_or_default(), PRESET_NAME_MAX);
                if new.trim().is_empty() {
                    return Some(Reply::err("the new name needs plain letters or digits"));
                }
                (
                    Cmd::Rename { setlist: self.setlist, index: from as i64, name: new.clone() },
                    vec![format!("Slot {}: {} is renamed \"{new}\". The preset itself is not touched.", label(from), shown(&a))],
                    vec![(from, new.clone())],
                    format!("renamed slot {} to \"{new}\"", label(from)),
                )
            }
            SlotChange::Copy | SlotChange::Move | SlotChange::Swap => {
                let Some(target) = to else { return Some(Reply::err("copy, move and swap need 'to', the other slot")) };
                let dest = match index(target) {
                    Ok(i) => i,
                    Err(e) => return Some(Reply::err(e)),
                };
                if dest == from {
                    return Some(Reply::err("pick two different slots. Nothing was changed."));
                }
                let b = name_of(dest);
                let overwritten = if op == SlotChange::Copy { vec![dest] } else { vec![dest, from] };
                if let Some(i) = overwritten.into_iter().find(|i| is_loaded(*i)) {
                    return Some(refuse_loaded(i));
                }
                let (src_l, dst_l) = (label(from), label(dest));
                match op {
                    SlotChange::Copy => (
                        Cmd::SlotOp {
                            setlist: self.setlist,
                            from: from as i64,
                            to: dest as i64,
                            op: SlotOp::Copy,
                            backup: self.backup_dir(),
                        },
                        vec![
                            format!("Slot {src_l}: {} stays as it is.", shown(&a)),
                            format!("Slot {dst_l}: {} is replaced by a copy of {}.", shown(&b), shown(&a)),
                        ],
                        vec![(dest, a.clone())],
                        format!("copied slot {src_l} to {dst_l}"),
                    ),
                    SlotChange::Move => (
                        Cmd::SlotOp {
                            setlist: self.setlist,
                            from: from as i64,
                            to: dest as i64,
                            op: SlotOp::Move,
                            backup: self.backup_dir(),
                        },
                        vec![
                            format!("Slot {dst_l}: {} is replaced by {}.", shown(&b), shown(&a)),
                            format!("Slot {src_l}: {} is emptied.", shown(&a)),
                        ],
                        vec![(dest, a.clone()), (from, String::new())],
                        format!("moved slot {src_l} to {dst_l}"),
                    ),
                    _ => (
                        Cmd::SlotOp {
                            setlist: self.setlist,
                            from: from as i64,
                            to: dest as i64,
                            op: SlotOp::Swap,
                            backup: self.backup_dir(),
                        },
                        vec![
                            format!("Slot {src_l}: {} is replaced by {}.", shown(&a), shown(&b)),
                            format!("Slot {dst_l}: {} is replaced by {}.", shown(&b), shown(&a)),
                        ],
                        vec![(dest, a.clone()), (from, b.clone())],
                        format!("swapped slots {src_l} and {dst_l}"),
                    ),
                }
            }
        };
        let before: Vec<String> = expect.iter().map(|(i, _)| name_of(*i)).collect();
        self.llm.slotops.ask = Some(SlotOpsAsk { cmd, lines, expect, before, what, reply: reply.clone(), since: Instant::now() });
        None
    }

    pub(super) fn llm_slotops_decide(&mut self, accept: bool) {
        let Some(a) = self.llm.slotops.ask.take() else { return };
        if !accept {
            self.llm_event(&format!("declined: {}", a.what));
            let _ = a.reply.send(Reply::err("declined: the player chose not to. Nothing was changed."));
            return;
        }
        // The setting may have been switched off while the card was open.
        if self.settings.llm.slot_changes == Access::Off {
            let _ = a.reply.send(Reply::err("not allowed: the player switched this ability off. Nothing was changed."));
            return;
        }
        if self.link.is_none() {
            let _ = a.reply.send(Reply::err("the pedal was disconnected. Nothing was changed."));
            return;
        }
        self.llm_event(&format!("approved: {} (slots backed up first)", a.what));
        self.send(a.cmd);
        self.llm.slotops.wait =
            Some(SlotOpsWait { failed: None, expect: a.expect, before: a.before, what: a.what, reply: a.reply, since: Instant::now() });
    }

    pub(super) fn llm_slotops_poll(&mut self, now: Instant) {
        if self.llm.slotops.ask.as_ref().is_some_and(|a| now.duration_since(a.since) > channel::ANSWER_WAIT) {
            if let Some(a) = self.llm.slotops.ask.take() {
                self.llm_event(&format!("no answer in time: {} (nothing was changed)", a.what));
                let _ = a.reply.send(Reply::err("timed out: the player did not answer. Nothing was changed."));
            }
        }
        let Some(w) = &self.llm.slotops.wait else { return };
        if let Some(why) = &w.failed {
            let msg = format!(
                "the pedal reported: {why} Read it to the player as it is. It says which slot holds what; the old presets are in Pedal backups. Check the pedal's list with select_preset list=true before doing anything else."
            );
            if let Some(w) = self.llm.slotops.wait.take() {
                self.llm_event(&format!("the pedal reported a failure: {} (see the Activity log)", w.what));
                let _ = w.reply.send(Reply::err(msg));
            }
            return;
        }
        let now_names: Vec<String> = w.expect.iter().map(|(i, _)| self.presets.get(*i).cloned().unwrap_or_default()).collect();
        let wanted: Vec<&String> = w.expect.iter().map(|(_, n)| n).collect();
        let matches = now_names.iter().zip(&wanted).all(|(a, b)| a == *b);
        let changed = now_names != w.before;
        let waited = now.duration_since(w.since);
        let done = matches && (changed || waited > SAME_NAME_WAIT);
        if !done && waited < CONFIRM_WAIT {
            return;
        }
        let Some(w) = self.llm.slotops.wait.take() else { return };
        let unit = self.unit;
        let slots: Vec<serde_json::Value> = w
            .expect
            .iter()
            .zip(&now_names)
            .map(|((i, _), n)| json!({"slot": slot_label_for(unit, *i), "now_shows": if n.trim().is_empty() { "empty".to_owned() } else { n.clone() }}))
            .collect();
        self.llm_event(&if done {
            format!("the pedal's list shows it: {}", w.what)
        } else {
            format!("the pedal's list did not show it within {} s: {} (not confirmed, it may have failed)", CONFIRM_WAIT.as_secs(), w.what)
        });
        let _ = w.reply.send(if done {
            Reply::ok(
                json!({"done": w.what, "the_pedals_list_now_shows": slots,
                    "next": "The pedal's list shows what was asked. Every slot that was written was read back and each one that was overwritten or emptied was backed up first (Pedal backups in the player's library; the player can restore it from there). Tell the player what changed."})
                .to_string(),
            )
        } else {
            Reply::err(format!(
                "the pedal's list did not show what was asked within {} seconds: {}. It may have failed part-way (a message is in ToneStrand's log); each slot that was to change was backed up first. Check with select_preset list=true before telling the player it worked.",
                CONFIRM_WAIT.as_secs(),
                json!(slots)
            ))
        });
    }

    /// The pedal reported an error while a slot change was running.
    pub(super) fn llm_slotops_failed(&mut self, why: &str) {
        if let Some(w) = &mut self.llm.slotops.wait {
            w.failed = Some(why.to_owned());
        }
    }

    /// The assistant is switched off or the pedal went away: a waiting ask is declined.
    pub(super) fn llm_slotops_stop(&mut self, why: &str) {
        if let Some(a) = self.llm.slotops.ask.take() {
            let _ = a.reply.send(Reply::err(format!("{why} Nothing was changed.")));
        }
    }

    pub(super) fn llm_slotops_card(&mut self, ctx: &egui::Context) {
        let Some(a) = &self.llm.slotops.ask else { return };
        let lines = a.lines.clone();
        let mut choice = None;
        egui::Window::new("The assistant wants to change preset slots")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_max_width(520.0);
                for l in &lines {
                    ui.label(l);
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Each slot that is replaced or emptied is backed up first (Pedal backups in your library) and can be restored from there.",
                    )
                    .color(muted()),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if theme::primary_button(ui, "Do it").clicked() {
                        choice = Some(true);
                    }
                    if ui.button("Decline").clicked() {
                        choice = Some(false);
                    }
                });
            });
        if let Some(c) = choice {
            self.llm_slotops_decide(c);
        }
    }
}
