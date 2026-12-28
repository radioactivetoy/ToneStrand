//! The assistant: an AI model working with ToneStrand through MCP (`tonestrand --mcp`).
//!
//! The window listens on this computer only while the person has the assistant switched on (Settings > Assistant).
//! What a call may do is decided in `tonestrand_core::llmbridge` (a closed tool list, every change checked against
//! the effects list and the unit, level raises past a cap asking first). This file holds the rest: finding the
//! preset being worked on, waiting for the person's click, applying through the same commands the editor uses, and
//! undoing or flipping between before and after.

use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use tonestrand_core::llmbridge::{
    audit::Audit,
    channel::{self, Reply, Request, Server},
    checkup,
    engine::{self, Change, Ctx, Plan},
    knowledge, levels,
    protocol::{BlockSpec, Call, Op, Source},
    settings::Access,
    Mode,
};

use super::*;

/// One applied edit, kept so it can be undone and flipped.
struct Batch {
    doc_id: u64,
    summary: String,
    lines: Vec<String>,
    sources: Vec<Source>,
    forward: Vec<Change>,
    inverse: Vec<Change>,
    before: Arc<DocKind>,
    after: Arc<DocKind>,
    live: bool,
    /// For a live batch: the pedal's loaded preset (setlist, slot) when it was applied. Flipping or undoing it works on
    /// slot positions, so it only goes ahead while that same preset is still loaded.
    preset: Option<(i64, i64)>,
    applied: bool,
    /// What the preset looked like right after the edit (`fingerprint`), to tell later hand edits from the assistant's.
    after_print: String,
    /// Whether the tab was already marked as changed before this edit: undoing the last live edit brings the mark back to
    /// this, so a preset the player had changed by hand stays marked.
    dirty_before: bool,
}

/// What matters about a preset, as text: effects, their settings (rounded, so the pedal's echo does not count as a
/// change), snapshot names and per-snapshot values. Two presets with the same print read the same to the player.
fn fingerprint(kind: &DocKind) -> String {
    use std::fmt::Write;
    let num = |v: &crate::msgpack::Value| v.as_f64().map_or_else(|| format!("{v:?}"), |x| format!("{x:.4}"));
    match kind {
        DocKind::Hlx { json } => json.to_string(),
        DocKind::Device { preset, .. } => {
            let mut out = String::new();
            for s in preset.slots() {
                let vals: Vec<String> = s.values.iter().map(num).collect();
                let _ =
                    write!(out, "{}/{} {:?} {:?} {:?} {:?} {};", s.path, s.position, s.kind, s.model, s.paired, s.enabled, vals.join(","));
            }
            let _ = write!(out, "{:?};", preset.snapshot_names());
            for (k, v) in preset.snapshot_controlled() {
                let vals: Vec<String> = v.iter().map(|x| x.as_ref().map_or("-".to_owned(), num)).collect();
                let _ = write!(out, "{k:?}={};", vals.join(","));
            }
            out
        }
    }
}

fn is_snapshot_op(op: &Op) -> bool {
    matches!(op, Op::SnapshotOn { .. } | Op::SnapshotSet { .. })
}

fn is_midi_cc_op(op: &Op) -> bool {
    matches!(op, Op::OnOffCc { .. } | Op::AssignCc { .. } | Op::UnassignCc { .. })
}

fn is_controller_op(op: &Op) -> bool {
    matches!(op, Op::AssignExp { .. } | Op::UnassignExp { .. })
}

/// The answer to a live edit, held until the pedal has confirmed it (or said what it holds instead).
pub(super) struct KnobCcWait {
    reply: Sender<Reply>,
    ok: Reply,
    since: Instant,
}

/// An edit waiting for the person's click.
struct Pending {
    summary: String,
    ops: Vec<Op>,
    sources: Vec<Source>,
    plan: Plan,
    live: bool,
    /// The loaded preset the edit was planned for (live edits).
    preset: Option<(i64, i64)>,
    reply: Sender<Reply>,
    since: Instant,
}

/// A request to listen to the pedal, waiting for the person's click.
pub(super) struct ListenAsk {
    pub(super) test_signal: bool,
    pub(super) seconds: u32,
    /// Test signal only: the sweep's peak level (already limited to the cap); `None` is the default level.
    pub(super) level_dbfs: Option<f64>,
    pub(super) reply: Sender<Reply>,
    pub(super) since: Instant,
}

/// A request to switch the pedal's snapshot, waiting for the person's click (once per session).
struct SnapAsk {
    /// 0-based; `None`: back to where the player started.
    target: Option<usize>,
    reply: Sender<Reply>,
    since: Instant,
}

/// A switch that was sent, waiting for the pedal to confirm which snapshot is active.
struct SnapWait {
    target: usize,
    was: usize,
    reply: Sender<Reply>,
    since: Instant,
}

/// Records the player through the Box (the pedal stays connected to it) and measures it. A Box whose firmware cannot record
/// gets the plain "needs USB" answer.
fn listen_via_box(host: String, token: String, paths: usize, seconds: u32) -> Result<serde_json::Value, String> {
    use tonestrand_core::ears::boxaudio;
    let dry_pair = if paths == 1 { "56" } else { "78" };
    let mut http = boxaudio::UreqBox::new(host, token);
    boxaudio::listen_played(&mut http, dry_pair, seconds as f64)?.ok_or_else(|| VIA_BOX.to_owned())
}

/// The test sweep through the Box (the Input block is switched by the window, over the same Box). A Box whose firmware
/// cannot record gets the plain "needs USB" answer; one that cannot play the signal says so.
pub(super) fn listen_signal_via_box(host: String, token: String, level_dbfs: Option<f64>) -> Result<serde_json::Value, String> {
    use tonestrand_core::ears::boxaudio;
    let mut http = boxaudio::UreqBox::new(host, token);
    boxaudio::listen_signal(&mut http, level_dbfs, std::time::Duration::from_millis(25))?.ok_or_else(|| VIA_BOX.to_owned())
}

/// What the assistant is told when listening is asked for while the pedal is connected through the Box.
const VIA_BOX: &str = "cannot listen now: the pedal is connected through a ToneStrand Box whose firmware is too old to listen through. Ask the player to update the ToneStrand Box to 1.4.0 or newer to listen through it, or to plug the pedal into this computer by USB and connect ToneStrand to it, and try again. Do not ask them to check drivers.";

#[derive(Default)]
pub(super) struct Llm {
    pub(super) preset: super::llm_preset::PresetState,
    pub(super) slot: super::llm_slot::SlotState,
    pub(super) slotops: super::llm_slotops::SlotOpsState,
    /// A live edit with a knob's MIDI CC waits here for the pedal's read-back before the assistant is answered.
    pub(super) knob_cc: Option<KnobCcWait>,
    /// Set by `llm_apply` when it sent such a command: the caller then holds the answer back instead of sending it.
    knob_cc_sent: bool,
    pub(super) hlx: super::llm_hlx::HlxState,
    pub(super) audition: super::llm_audition::AuditionState,
    snap_ask: Option<SnapAsk>,
    snap_wait: Option<SnapWait>,
    /// The person allowed the assistant to switch snapshots for this session.
    snap_ok: bool,
    /// The snapshot (0-based) the player was on before the assistant's first switch of this round.
    snap_home: Option<usize>,
    /// The preset (setlist, index) the snapshot above belongs to.
    snap_home_preset: Option<(i64, i64)>,
    /// The pedal preset (setlist, index) the assistant last read or edited. Edits go by slot position, so a live edit is only
    /// accepted while this is still the loaded preset.
    read_preset: Option<(i64, i64)>,
    pub(super) listen_ask: Option<ListenAsk>,
    /// The listening panel: countdown, recording, fetching, measuring, and how it ended.
    pub(super) listening: Option<super::llm_listen::Listening>,
    /// What the player last played through the pedal (seconds, frequency curve), for the tone match.
    pub(super) heard: super::llm_match::Heard,
    /// The last `played` answer and when it came, so the next one can say what changed.
    pub(super) last_take: std::sync::Arc<std::sync::Mutex<Option<(Instant, serde_json::Value)>>>,
    pub(super) match_ask: Option<super::llm_match::MatchAsk>,
    pub(super) match_run: Option<super::llm_match::MatchRun>,
    /// The reference recording, measured (numbers only), kept for the session.
    pub(super) reference: Option<tonestrand_core::ears::tonematch::Reference>,
    /// The test sweep that is under way (the Input block is read, switched, listened through and put back).
    pub(super) sweep: Option<super::llm_sweep::SweepRun>,
    /// An Input block that could not be put back because the pedal was out of reach; done when it is back.
    pub(super) restore_later: Option<super::llm_sweep::PendingRestore>,
    /// "Allow for 5 minutes": test signals need no click until then.
    pub(super) allow: Option<super::llm_sweep::Allowance>,
    pub(super) server: Option<Server>,
    pending: Vec<Pending>,
    batches: Vec<Batch>,
    /// The person allowed live editing of the pedal for this session.
    live_ok: bool,
    /// The tab the assistant is editing in drafts mode.
    pub(super) work_doc: Option<u64>,
    audit: Option<Audit>,
    /// "Undo all" was pressed while the preset holds changes of the player's own: the names of those tabs, waiting for
    /// the answer to the warning.
    pub(super) undo_warn: Option<Vec<String>>,
    /// How many dB the assistant has raised the levels by since the take (when it was made) its measurement rests on.
    raised_since: Option<(Instant, f64)>,
    pub(super) error: Option<String>,
    /// What the last "Add to ..." click did, per app.
    pub(super) connect_notes: Vec<(String, String)>,
    /// To wake the window when a background answer is ready.
    pub(super) ctx: Option<egui::Context>,
    /// Drafts made for another unit than the connected one (tab id, unit): never sent to the connected pedal.
    pub(super) foreign: std::collections::HashMap<u64, i64>,
    /// A measurement of the preset on the pedal, started by the player's own click (Settings > Assistant > reference).
    pub(super) level_measure: Option<std::sync::mpsc::Receiver<Result<serde_json::Value, String>>>,
    /// What it was started on: the preset's name and snapshot.
    pub(super) level_from: String,
    pub(super) level_note: String,
}

impl Llm {
    #[cfg(test)]
    pub(super) fn preset_idle(&self) -> bool {
        self.preset.is_idle()
    }

    /// A switch of preset makes the snapshot we remembered meaningless.
    pub(super) fn snap_forget(&mut self) {
        self.snap_home = None;
        self.snap_home_preset = None;
        self.snap_wait = None;
    }
}

#[cfg(any(windows, target_os = "macos", feature = "linux-audio"))]
pub(super) use crate::listen::listen_now;

#[cfg(not(any(windows, target_os = "macos", feature = "linux-audio")))]
pub(super) fn listen_now(_: bool, _: u32, _: Option<f64>) -> Result<serde_json::Value, String> {
    Err("this build of ToneStrand cannot listen to the pedal's audio".into())
}

/// The unit the assistant plans an edit for on a tab: the unit a draft was made for when that is not the connected one,
/// else the one the document fits. Planning and applying must use the same, or the card and the edit can disagree.
fn unit_of(foreign: &std::collections::HashMap<u64, i64>, doc_id: u64, preset: &DevicePreset, connected: i64, live: bool) -> i64 {
    foreign.get(&doc_id).copied().unwrap_or_else(|| preset.unit_for(connected, live))
}

fn audit_path() -> Option<std::path::PathBuf> {
    // The tests keep the log in memory: they would otherwise append hundreds of lines to the real log of whoever runs
    // them, and read each other's lines back.
    if cfg!(test) {
        return None;
    }
    Some(channel::config_dir()?.join("assistant-log.txt"))
}

impl App {
    /// Start or stop listening to match the setting; answer what the assistant has asked.
    pub(super) fn poll_llm(&mut self, ctx: &egui::Context) {
        self.llm.ctx.get_or_insert_with(|| ctx.clone());
        if let Some(rx) = &self.llm.level_measure {
            if let Ok(out) = rx.try_recv() {
                self.llm.level_measure = None;
                match out.map(|v| v.pointer("/heard/lufs").and_then(|x| x.as_f64())) {
                    Ok(Some(l)) => {
                        let l = (l * 10.0).round() / 10.0;
                        self.settings.llm.levels.target_lufs = l;
                        self.settings.llm.levels.from =
                            format!("measured from you playing: {}, played, processed channel", self.llm.level_from);
                        self.settings.save();
                        self.llm.level_note = format!("Reference set to {l} LUFS.");
                    }
                    Ok(None) => {
                        self.llm.level_note =
                            "It could not measure a loudness (too quiet or too short). Play steadily and try again.".into()
                    }
                    Err(e) => self.llm.level_note = e,
                }
            }
        }
        let on = self.settings.llm.enabled && !crate::offline::is_offline();
        if on && self.llm.server.is_none() && self.llm.error.is_none() {
            match channel::config_dir().ok_or_else(|| "no settings folder".to_owned()).and_then(|d| Server::start(&d)) {
                Ok(s) => {
                    self.llm.server = Some(s);
                    self.llm.audit.get_or_insert_with(|| Audit::new(audit_path()));
                }
                Err(e) => self.llm.error = Some(e),
            }
        }
        if !on {
            self.llm_stop();
        }
        let mut requests = Vec::new();
        if let Some(s) = &self.llm.server {
            while let Ok(r) = s.rx.try_recv() {
                requests.push(r);
            }
        }
        for r in requests {
            self.llm_handle(r);
        }
        // Asked and not answered for too long: the assistant is told, and the card goes away.
        let now = Instant::now();
        let mut i = 0;
        while i < self.llm.pending.len() {
            if now.duration_since(self.llm.pending[i].since) > channel::ANSWER_WAIT {
                let p = self.llm.pending.remove(i);
                let what: String = if p.summary.is_empty() { p.plan.lines.first().cloned().unwrap_or_default() } else { p.summary.clone() };
                self.llm_event(&format!("no answer in time: {what} (nothing was changed)"));
                let _ = p.reply.send(Reply::err("timed out: the player did not answer. Nothing was changed."));
            } else {
                i += 1;
            }
        }
        if self.llm.snap_ask.as_ref().is_some_and(|a| now.duration_since(a.since) > channel::ANSWER_WAIT) {
            if let Some(a) = self.llm.snap_ask.take() {
                self.llm_event("no answer in time: switching the pedal's snapshot (nothing was changed)");
                let _ = a.reply.send(Reply::err("timed out: the player did not answer. The pedal was not switched."));
            }
        }
        self.llm_snapshot_confirm(now);
        self.llm_preset_poll(now);
        self.llm_slot_poll(now);
        self.llm_slotops_poll(now);
        self.llm_knob_cc_poll(now);
        self.llm_hlx_poll(now);
        self.llm_audition_poll(now);
        self.llm_sweep_poll();
        self.llm_restore_poll();
        self.llm_listen_poll();
        self.llm_match_poll();
        if self.llm.listen_ask.as_ref().is_some_and(|a| now.duration_since(a.since) > channel::ANSWER_WAIT) {
            if let Some(a) = self.llm.listen_ask.take() {
                self.llm_event("no answer in time: listening to the pedal (nothing was played or recorded)");
                let _ = a.reply.send(Reply::err("timed out: the player did not answer. Nothing was played or recorded."));
            }
        }
        if self.llm.server.is_some() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    /// The pedal's link ended: approvals given for this session and what was remembered about the pedal do not carry
    /// over to whatever is connected next (a different pedal, or the same one after a power cycle).
    pub(super) fn llm_pedal_lost(&mut self) {
        self.llm.live_ok = false;
        self.llm.snap_ok = false;
        if let Some(a) = self.llm.snap_ask.take() {
            let _ = a.reply.send(Reply::err("the pedal was disconnected. The pedal was not switched."));
        }
        self.llm.snap_forget();
        self.llm.preset.forget_pedal();
        self.llm_slot_stop("the pedal was disconnected.");
        self.llm_slotops_stop("the pedal was disconnected.");
        self.llm_audition_stop("the pedal was disconnected.");
    }

    /// Switch the assistant off now: pending asks are declined, the listener closes. Applied changes stay (and can be undone).
    pub(super) fn llm_stop(&mut self) {
        for p in self.llm.pending.drain(..) {
            let _ = p.reply.send(Reply::err("declined: the player switched the assistant off. Nothing was changed."));
        }
        self.llm_sweep_stop();
        self.llm.allow = None;
        self.llm_match_stop();
        if let Some(a) = self.llm.listen_ask.take() {
            let _ = a.reply.send(Reply::err("declined: the player switched the assistant off. Nothing was played or recorded."));
        }
        if let Some(a) = self.llm.snap_ask.take() {
            let _ = a.reply.send(Reply::err("declined: the player switched the assistant off. The pedal was not switched."));
        }
        // Back to the snapshot the player was on, if the assistant moved it.
        let home = self.llm.snap_home.take();
        if let Some(h) = home.filter(|_| self.llm.snap_home_preset == self.llm_preset_id()) {
            if self.link.is_some() {
                self.send(Cmd::Snapshot(h as i64));
            }
        }
        self.llm.snap_home_preset = None;
        self.llm.snap_wait = None;
        self.llm.snap_ok = false;
        self.llm_preset_stop();
        self.llm_slot_stop("declined: the player switched the assistant off.");
        self.llm_slotops_stop("declined: the player switched the assistant off.");
        self.llm_hlx_stop();
        self.llm_audition_stop("declined: the player switched the assistant off.");
        self.llm.server = None;
        self.llm.live_ok = false;
        self.llm.error = None;
    }

    /// Reads the log file in if it has not been yet, so earlier sessions show even while the assistant is off.
    pub(super) fn llm_audit_open(&mut self) {
        self.llm.audit.get_or_insert_with(|| Audit::new(audit_path()));
    }

    pub(super) fn llm_audit_lines(&self) -> Vec<String> {
        self.llm.audit.as_ref().map(|a| a.lines().to_vec()).unwrap_or_default()
    }

    /// What the pedal last measured for the preset and snapshot that are loaded now, from the player's own playing: only
    /// for live edits, only while fresh, and carrying what the assistant has raised since. Never used to skip an ask.
    fn llm_measured(&self, live: bool) -> Option<tonestrand_core::llmbridge::limits::Measured> {
        if !live {
            return None;
        }
        let guard = self.llm.last_take.lock().unwrap_or_else(|e| e.into_inner());
        let (at, answer) = guard.as_ref()?;
        let raised = self.llm.raised_since.filter(|(t, _)| t == at).map_or(0.0, |(_, db)| db);
        let r = &self.settings.llm.levels;
        tonestrand_core::llmbridge::limits::measured_from(
            answer,
            self.llm_pedal_state().as_ref(),
            at.elapsed().as_secs(),
            raised,
            r.target_lufs + r.solo_db,
        )
    }

    /// The assistant raised levels by `db`: the measurement no longer describes the sound, so the raise is added to it.
    fn llm_note_raised(&mut self, db: f64) {
        let at = self.llm.last_take.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(t, _)| *t);
        if let Some(at) = at {
            let before = self.llm.raised_since.filter(|(t, _)| *t == at).map_or(0.0, |(_, d)| d);
            self.llm.raised_since = Some((at, before + db));
        }
    }

    /// Edits that touch expression pedal assignments need the player's setting to allow them.
    fn llm_controllers_allowed(&self, ops: &[Op], live: bool) -> Result<(), String> {
        if self.settings.llm.controllers == Access::Off && ops.iter().any(is_controller_op) {
            return Err("not allowed: the player has not let the assistant assign expression pedals (Settings > Assistant > What the assistant may do). Nothing was changed. Tell them which knob and pedal you would have set up.".into());
        }
        if self.settings.llm.midi_cc == Access::Off && ops.iter().any(is_midi_cc_op) {
            return Err("not allowed: the player has not let the assistant put a block's on and off on a MIDI CC (Settings > Assistant > What the assistant may do). Nothing was changed. Tell them which block and CC number you would have used.".into());
        }
        if live && self.settings.llm.snapshot_edits == Access::Off && ops.iter().any(is_snapshot_op) {
            return Err("not allowed: the player has not let the assistant change a snapshot's own settings on the pedal's loaded preset (Settings > Assistant > What the assistant may do). Nothing was changed. Make a draft instead (drafts can change any snapshot), or tell the player what you would have set.".into());
        }
        Ok(())
    }

    /// Something the player did, for the log.
    pub(super) fn llm_event(&mut self, text: &str) {
        self.llm.audit.get_or_insert_with(|| Audit::new(audit_path())).event(text);
    }

    pub(super) fn llm_audit_clear(&mut self) {
        if let Some(a) = &mut self.llm.audit {
            a.clear();
        } else {
            Audit::new(audit_path()).clear();
        }
    }

    pub(super) fn llm_audit_file(&self) -> Option<std::path::PathBuf> {
        audit_path()
    }

    fn llm_record(&mut self, call: &Call, outcome: &str) {
        self.llm.audit.get_or_insert_with(|| Audit::new(audit_path())).record(call, outcome);
    }

    fn llm_handle(&mut self, r: Request) {
        let Request { call, reply } = r;
        let answer = match &call {
            Call::GetRig => Some(Reply::ok(self.settings.llm.rig_json().to_string())),
            Call::RememberTaste { note } => Some(match self.settings.llm.add_taste(note) {
                Ok(n) => {
                    self.settings.save();
                    Reply::ok(json!({"saved": true, "notes_kept": n, "next": "Saved in the player's settings, where they can edit or remove it."}).to_string())
                }
                Err(e) => Reply::err(e),
            }),
            Call::Audition { from } => self.llm_audition(from, &reply),
            Call::ListHlxFiles => Some(self.llm_list_hlx()),
            Call::OpenHlx { name } => Some(self.llm_open_hlx(name)),
            Call::SaveHlx { from, name } => self.llm_save_hlx(from.as_deref(), name.as_deref(), &reply),
            Call::ChangeSlots { op, slot, to, name } => self.llm_change_slots(*op, slot, to.as_deref(), name.as_deref(), &reply),
            Call::SaveToSlot { slot, from, name } => self.llm_save_to_slot(slot, from.as_deref(), name.as_deref(), &reply),
            Call::SelectPreset { target } => self.llm_select_preset(target.clone(), &reply),
            Call::SelectSnapshot { snapshot } => self.llm_select_snapshot(snapshot.map(|n| n.saturating_sub(1)), snapshot.is_some_and(|n| n == 0), &reply),
            Call::Listen { test_signal, seconds, level_dbfs } => self.llm_listen_ask(*test_signal, *seconds, *level_dbfs, &reply),
            Call::MatchReference { new_file } => self.llm_match_ask(*new_file, &reply),
            Call::SearchCaptures { query, gear, limit } => {
                if let Err(r) = self.llm_captures_allowed() {
                    Some(r)
                } else {
                    let ctx = self.llm.ctx.clone();
                    match self.t3k_assistant_search(ctx, query.clone(), gear.clone(), *limit, reply.clone()) {
                        Ok(()) => None,
                        Err(e) => Some(Reply::err(e)),
                    }
                }
            }
            Call::SuggestCapture { title } => Some(match self.llm_captures_allowed() {
                Err(r) => r,
                Ok(()) => match self.llm.ctx.clone() {
                    Some(ctx) => match self.t3k_assistant_show(&ctx, title) {
                        Ok(()) => Reply::ok(json!({"shown": title, "next": "TONE3000 is open in ToneStrand with that search. The player decides about the download."}).to_string()),
                        Err(e) => Reply::err(e),
                    },
                    None => Reply::err("ToneStrand's window is not ready"),
                },
            }),
            Call::ListSavedPresets => Some(self.llm_list_saved()),
            Call::ReadSavedPreset { name } => Some(self.llm_read_saved(name)),
            Call::GetToneGuide { topic } => Some(Reply::ok(knowledge::tone_guide(topic.as_deref()))),
            Call::SearchEffects { query, category, limit } => {
                Some(self.llm_with_catalog(|cat, unit| Ok(knowledge::search(cat, unit, query, category.as_deref(), *limit).to_string())))
            }
            Call::DescribeEffect { model } => {
                Some(self.llm_with_catalog(|cat, unit| knowledge::describe(cat, unit, model).map(|v| v.to_string())))
            }
            Call::GetLoadedPreset => Some(self.llm_read_preset()),
            Call::PlanLevels(l) => Some(self.llm_plan_levels(l)),
            Call::CreateVariations { name, summary, variants, tempo_bpm, unit, sources } => {
                Some(self.llm_variations(name, summary, variants, *tempo_bpm, unit.as_deref(), sources))
            }
            Call::CheckPreset(c) => Some(self.llm_check_preset(c)),
            Call::Edit { summary, ops, sources } => self.llm_edit(summary, ops, sources, &reply),
            Call::CreateDraft { name, summary, blocks, snapshot_names, tempo_bpm, unit, sources } => {
                Some(self.llm_draft(name, summary, blocks, snapshot_names, *tempo_bpm, unit.as_deref(), sources))
            }
        };
        if let Some(a) = answer {
            let outcome = if a.is_error { format!("refused: {}", a.text.chars().take(80).collect::<String>()) } else { "ok".to_owned() };
            self.llm_record(&call, &outcome);
            let _ = reply.send(a);
        } else {
            self.llm_record(&call, "waiting for the player");
        }
    }

    fn llm_with_catalog(&self, f: impl FnOnce(&Catalog, i64) -> Result<String, String>) -> Reply {
        let Some(cat) = self.catalog.as_deref() else { return Reply::err("the effects list is not loaded yet in ToneStrand") };
        match f(cat, self.unit) {
            Ok(t) => Reply::ok(t),
            Err(e) => Reply::err(e),
        }
    }

    /// The tab a read or an edit works on, and whether it is the pedal's loaded preset.
    fn llm_target(&self) -> Result<(usize, bool), String> {
        match self.settings.llm.mode {
            Mode::Live => {
                let live = self.docs.iter().position(|d| d.is_live());
                match (live, self.link.is_some()) {
                    (Some(i), true) => Ok((i, true)),
                    _ => {
                        Err("live editing needs a connected pedal; connect it, or ask the player to switch the assistant to drafts".into())
                    }
                }
            }
            Mode::Drafts => {
                if let Some(i) = self.llm.work_doc.and_then(|id| self.docs.iter().position(|d| d.id == id)) {
                    return Ok((i, false));
                }
                let device = |d: &Doc| matches!(d.kind, DocKind::Device { .. });
                let active = self.docs.get(self.active).filter(|d| device(d)).and(Some(self.active));
                active.or_else(|| self.docs.iter().position(device)).map(|i| (i, false)).ok_or_else(|| {
                    "open a pedal preset in ToneStrand first (or connect the pedal), so there is something to start from".into()
                })
            }
        }
    }

    /// The live preset's tab and its snapshot count and current snapshot (0-based), when the pedal is connected.
    fn llm_live_snapshots(&self) -> Result<(usize, usize, usize), String> {
        let live = self.docs.iter().position(|d| d.is_live());
        match (live, self.link.is_some()) {
            (Some(i), true) => match &self.docs[i].kind {
                DocKind::Device { preset, .. } => Ok((i, preset.snapshot_names().len(), preset.current_snapshot())),
                _ => Err("the pedal's loaded preset is not readable".into()),
            },
            _ => Err("switching snapshots needs a connected pedal with its preset loaded in ToneStrand".into()),
        }
    }

    /// The assistant asks to switch snapshots: checked, then it needs the player's click once per session.
    fn llm_select_snapshot(&mut self, target: Option<usize>, zero: bool, reply: &Sender<Reply>) -> Option<Reply> {
        if zero {
            return Some(Reply::err("snapshots count from 1"));
        }
        let (_, count, _) = match self.llm_live_snapshots() {
            Ok(t) => t,
            Err(e) => return Some(Reply::err(e)),
        };
        let target = match target {
            Some(t) if t >= count => return Some(Reply::err(format!("the preset has {count} snapshots (1 to {count})"))),
            Some(t) => Some(t),
            None => {
                if self.llm.snap_home.is_none() {
                    return Some(Reply::err("nothing to go back to: the assistant has not switched snapshots in this round"));
                }
                if self.llm.snap_home_preset != self.llm_preset_id() {
                    self.llm.snap_forget();
                    return Some(Reply::err("nothing to go back to: the pedal has loaded another preset since the snapshot was switched"));
                }
                None
            }
        };
        if self.llm.snap_ask.is_some() || self.llm.snap_wait.is_some() {
            return Some(Reply::err("a snapshot switch is already in progress"));
        }
        if self.llm.snap_ok {
            return self.llm_snapshot_go(target, reply);
        }
        self.llm.snap_ask = Some(SnapAsk { target, reply: reply.clone(), since: Instant::now() });
        None
    }

    /// Send the switch and wait for the pedal to say which snapshot is active.
    fn llm_snapshot_go(&mut self, target: Option<usize>, reply: &Sender<Reply>) -> Option<Reply> {
        let (_, _, was) = match self.llm_live_snapshots() {
            Ok(t) => t,
            Err(e) => return Some(Reply::err(e)),
        };
        let to = match target {
            Some(t) => {
                if self.llm.snap_home.is_none() {
                    self.llm.snap_home = Some(was);
                    self.llm.snap_home_preset = self.llm_preset_id();
                }
                t
            }
            None => self.llm.snap_home.take().unwrap_or(was),
        };
        if to == was {
            return Some(Reply::ok(json!({"active_snapshot": to + 1, "already": true}).to_string()));
        }
        self.send(Cmd::Snapshot(to as i64));
        self.llm.snap_wait = Some(SnapWait { target: to, was, reply: reply.clone(), since: Instant::now() });
        None
    }

    /// Answer a sent switch once the pedal's snapshot is read back, or say it could not be confirmed.
    fn llm_snapshot_confirm(&mut self, now: Instant) {
        let Some(w) = &self.llm.snap_wait else { return };
        let active = self.llm_live_snapshots().ok();
        let done = active.is_some_and(|(_, _, cur)| cur == w.target);
        if !done && now.duration_since(w.since) < Duration::from_secs(6) {
            return;
        }
        let w = self.llm.snap_wait.take().expect("checked above");
        let names = active.and_then(|(i, _, _)| match &self.docs[i].kind {
            DocKind::Device { preset, .. } => Some(preset.snapshot_names()),
            _ => None,
        });
        let name = names.as_ref().and_then(|n| n.get(w.target).cloned()).unwrap_or_default();
        let home = self.llm.snap_home.map(|h| h + 1);
        let _ = w.reply.send(if done {
            Reply::ok(
                json!({"active_snapshot": w.target + 1, "name": name, "was": w.was + 1, "players_starting_snapshot": home,
                    "next": "Confirmed from the pedal. Nothing was edited or saved. When you finish, call select_snapshot with back=true."})
                .to_string(),
            )
        } else {
            Reply::err(format!(
                "the pedal did not confirm snapshot {} within 6 seconds; check which snapshot is active with get_loaded_preset before measuring",
                w.target + 1
            ))
        });
    }

    /// The player's answer to the snapshot card: allow for this session, or decline.
    fn llm_snapshot_decide(&mut self, accept: bool) {
        let Some(a) = self.llm.snap_ask.take() else { return };
        if !accept {
            let _ = a
                .reply
                .send(Reply::err("declined: the player chose not to let the assistant switch snapshots. The pedal was not switched."));
            return;
        }
        self.llm.snap_ok = true;
        if let Some(r) = self.llm_snapshot_go(a.target, &a.reply) {
            let _ = a.reply.send(r);
        }
    }

    /// The assistant asks to listen: only if the player allowed it, then it waits for their click on the card.
    fn llm_listen_ask(&mut self, test_signal: bool, seconds: u32, level_dbfs: Option<f64>, reply: &Sender<Reply>) -> Option<Reply> {
        if !self.settings.llm.listen {
            return Some(Reply::err(
                "the player has not allowed listening (Settings > Assistant). Ask them to switch it on, or ask them how it sounds.",
            ));
        }
        if !cfg!(any(windows, target_os = "macos", feature = "linux-audio")) {
            return Some(Reply::err("this build of ToneStrand cannot listen to the pedal's audio. Ask the player how it sounds."));
        }
        if self.llm.listen_ask.is_some() || self.llm.sweep.is_some() || self.llm.listening.as_ref().is_some_and(|l| l.busy()) {
            return Some(Reply::err("a listening request is already waiting for the player"));
        }
        let level_dbfs = level_dbfs.map(|l| l.min(tonestrand_core::ears::signal::MAX_LEVEL_DBFS));
        let ask = ListenAsk { test_signal, seconds, level_dbfs, reply: reply.clone(), since: Instant::now() };
        // "Allow for 5 minutes" was given and still holds: no new click.
        if test_signal && self.llm_allowance_ok() {
            self.llm_listen_go(ask);
            return None;
        }
        self.llm.listen_ask = Some(ask);
        None
    }

    /// The Box the pedal is connected through (address, pairing token, the unit's number of paths), if it is.
    pub(super) fn llm_box_target(&self) -> Option<(String, String, usize)> {
        match (&self.last_target, self.llm_via_box()) {
            (Some(Target::Box { host, token, .. }), true) => {
                Some((host.clone(), token.clone(), crate::snapshots::family_of_device(self.unit).paths))
            }
            _ => None,
        }
    }

    /// Whether the connected pedal is reached through a ToneStrand Box.
    pub(super) fn llm_via_box(&self) -> bool {
        self.link.is_some() && matches!(self.last_target, Some(Target::Box { .. }))
    }

    /// The player's answer to the listening card.
    /// `allow5`: also let test signals through without a click for 5 minutes.
    pub(super) fn llm_listen_decide_with(&mut self, accept: bool, allow5: bool) {
        let Some(a) = self.llm.listen_ask.take() else { return };
        if !accept {
            let _ =
                a.reply.send(Reply::err("declined: the player chose not to let ToneStrand listen now. Nothing was played or recorded."));
            return;
        }
        if allow5 && a.test_signal {
            self.llm_allow_five_minutes();
        }
        if a.test_signal {
            self.llm_listen_go(a);
        } else {
            self.llm_listen_begin(a);
        }
    }

    /// Plays or records now: a test signal goes through the Input block check and switch when a pedal is connected.
    pub(super) fn llm_listen_go(&mut self, a: ListenAsk) {
        if a.test_signal && self.link.is_some() {
            self.llm_start_sweep(a);
            return;
        }
        let ctx = self.llm.ctx.clone();
        let heard = self.llm.heard.clone();
        let last_take = self.llm.last_take.clone();
        let via_box = self.llm_box_target();
        if self.llm.listening.is_none() {
            self.llm.listening = Some(super::llm_listen::Listening::new(a.test_signal, via_box.is_some(), a.seconds));
        }
        let outcome = self.llm_listening_sink();
        let track = self.llm_track_start();
        std::thread::spawn(move || {
            let mut out = match via_box {
                Some((host, token, paths)) => listen_via_box(host, token, paths, a.seconds),
                None => listen_now(a.test_signal, a.seconds, a.level_dbfs),
            };
            // Which preset and snapshot this was, so the assistant need not guess, and whether they changed midway.
            if let (Ok(v), Some(t)) = (out.as_mut(), &track) {
                v["pedal"] = t.lock().unwrap_or_else(|e| e.into_inner()).to_json();
            }
            if let (false, Ok(v)) = (a.test_signal, &mut out) {
                super::llm_match::remember_heard(&heard, v);
                // What changed since the take before (the pedal entry above is already in), then this becomes the take before.
                let mut slot = last_take.lock().unwrap_or_else(|e| e.into_inner());
                if let Some((at, prev)) = slot.as_ref() {
                    v["change_since_previous_take"] = tonestrand_core::ears::compare::compare_takes(prev, v, at.elapsed().as_secs());
                }
                *slot = Some((Instant::now(), v.clone()));
            }
            let shown = match &out {
                Ok(_) => Ok(()),
                Err(e) if e == tonestrand_core::ears::progress::CANCELLED => Err("Cancelled. Nothing was measured.".to_owned()),
                Err(e) => Err(e.clone()),
            };
            if let Some(o) = outcome {
                o.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(shown);
            }
            let _ = a.reply.send(match out {
                Ok(v) => Reply::ok(v.to_string()),
                Err(e) if e == tonestrand_core::ears::progress::CANCELLED => {
                    Reply::err("the player cancelled the listening. Nothing was recorded or measured.")
                }
                Err(e) => Reply::err(e),
            });
            if let Some(c) = ctx {
                c.request_repaint();
            }
        });
    }

    fn llm_captures_allowed(&self) -> Result<(), Reply> {
        if self.settings.llm.captures {
            Ok(())
        } else {
            Err(Reply::err(
                "the player has not switched on TONE3000 capture search (Settings > Assistant). Describe the amp and its settings instead.",
            ))
        }
    }

    fn llm_saved_allowed(&self) -> Result<(), Reply> {
        if self.settings.llm.read_saved {
            Ok(())
        } else {
            Err(Reply::err("the player has not allowed reading their saved presets (Settings > Assistant). Ask them to switch it on, or describe the sound you want."))
        }
    }

    fn llm_list_saved(&self) -> Reply {
        if let Err(r) = self.llm_saved_allowed() {
            return r;
        }
        let list: Vec<serde_json::Value> = self
            .llm_saved_all()
            .iter()
            .take(200)
            .map(|s| {
                let mut e = json!({"name": s.name, "from": s.id, "where": if s.backup { "pedal backup" } else if s.folder.is_empty() { "library" } else { "library folder" }});
                if !s.backup && !s.folder.is_empty() {
                    e["folder"] = json!(s.folder);
                }
                e
            })
            .collect();
        Reply::ok(
            json!({"saved_presets": list, "next": "Read one with read_saved_preset, or write one with save_to_slot, passing its \"from\" value. Several can share a name: \"from\" is always unique. They are read only."})
                .to_string(),
        )
    }

    fn llm_read_saved(&self, name: &str) -> Reply {
        if let Err(r) = self.llm_saved_allowed() {
            return r;
        }
        let Some(cat) = self.catalog.as_deref() else { return Reply::err("the effects list is not loaded yet in ToneStrand") };
        let saved = match self.llm_saved_find(name) {
            super::llm_saved::Found::One(s, _) => s,
            super::llm_saved::Found::Several(list) => {
                return Reply::err(self.llm_saved_choice(name, &list, Vec::new(), "nothing was read"))
            }
            super::llm_saved::Found::Nothing => {
                return Reply::err("no saved preset by that name: use a \"from\" value or a name from list_saved_presets")
            }
        };
        let preset = match crate::files::read_capped(&saved.path, 4 << 20).map_err(|e| e.to_string()).and_then(|b| DevicePreset::parse(&b))
        {
            Ok(p) => p,
            Err(_) => return Reply::err("that saved preset could not be read"),
        };
        let ctx = Ctx { cat, unit: preset.unit_for(self.unit, false), live: false, measured: None };
        Reply::ok(engine::preset_json(&preset, &ctx, &saved.name, false).to_string())
    }

    fn llm_read_preset(&mut self) -> Reply {
        let Some(cat) = self.catalog.as_deref() else { return Reply::err("the effects list is not loaded yet in ToneStrand") };
        let (i, live) = match self.llm_target() {
            Ok(t) => t,
            Err(e) => return Reply::err(e),
        };
        let DocKind::Device { preset, .. } = &self.docs[i].kind else { return Reply::err("the tab is not a pedal preset") };
        let ctx = Ctx { cat, unit: unit_of(&self.llm.foreign, self.docs[i].id, preset, self.unit, live), live, measured: None };
        let json = engine::preset_json(preset, &ctx, &self.docs[i].name, live).to_string();
        if live {
            self.llm.read_preset = self.llm_preset_id();
        }
        Reply::ok(json)
    }

    /// A live edit goes by slot position, so it is only safe on the preset the assistant has read. The pedal can change preset
    /// at any time (a footswitch, the player), and the one live tab then shows the new one.
    fn llm_read_is_current(&self) -> Result<(), String> {
        let now = self.llm_preset_id();
        if now.is_some() && self.llm.read_preset == now {
            return Ok(());
        }
        let name = self.current.as_ref().map(|c| format!(" (\"{}\")", c.2)).unwrap_or_default();
        Err(format!(
            "nothing was changed: the preset loaded on the pedal now{name} is not the one you last read (the player may have switched presets). \
             Call get_loaded_preset to read what is loaded now, then send the change again."
        ))
    }

    /// The player asks to measure the preset on the pedal and keep it as their loudness reference.
    pub(super) fn llm_measure_reference(&mut self) {
        if self.llm.level_measure.is_some() {
            return;
        }
        let Some(i) = self.docs.iter().position(|d| d.is_live()).filter(|_| self.link.is_some()) else {
            self.llm.level_note = "Connect the pedal and load the preset you want as the reference first.".into();
            return;
        };
        let snap = match &self.docs[i].kind {
            DocKind::Device { preset, .. } => preset.current_snapshot() + 1,
            _ => 1,
        };
        self.llm.level_from = format!("preset \"{}\", snapshot {snap}", self.docs[i].name.chars().take(40).collect::<String>());
        self.llm.level_note = "Listening for 10 seconds: play your main rhythm part steadily.".into();
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = self.llm.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(listen_now(false, 10, None));
            if let Some(c) = ctx {
                c.request_repaint();
            }
        });
        self.llm.level_measure = Some(rx);
    }

    /// Two or three drafts of one sound, named A, B and C.
    fn llm_variations(
        &mut self,
        name: &str,
        summary: &str,
        variants: &[(String, Vec<BlockSpec>, Vec<String>)],
        tempo_bpm: Option<f64>,
        unit: Option<&str>,
        sources: &[Source],
    ) -> Reply {
        let mut made = Vec::new();
        for (i, (what, blocks, snaps)) in variants.iter().enumerate() {
            let label = ["A", "B", "C"][i.min(2)];
            let one = format!("{name} {label}");
            let r = self.llm_draft(&one, &format!("{summary} (version {label}: {what})"), blocks, snaps, tempo_bpm, unit, sources);
            if r.is_error {
                let done: Vec<String> = made.iter().filter_map(|m: &serde_json::Value| m["draft"].as_str().map(str::to_owned)).collect();
                return Reply::err(format!(
                    "version {label} could not be made: {} (already made and open as tabs: {})",
                    r.text,
                    if done.is_empty() { "none".to_owned() } else { done.join(", ") }
                ));
            }
            let detail = serde_json::from_str::<serde_json::Value>(&r.text).unwrap_or(json!(r.text));
            made.push(json!({"version": label, "draft": one, "what_differs": what, "result": detail}));
        }
        Reply::ok(
            json!({"versions": made,
                "next": "Each version is its own tab; the player flips between them. Loudness is NOT matched: tell them to turn down whichever sounds louder before judging, then ask which they prefer and why. Nothing was sent to the pedal."})
            .to_string(),
        )
    }

    /// A read-only check-up of the loaded preset.
    fn llm_check_preset(&self, c: &checkup::Checkup) -> Reply {
        let Some(cat) = self.catalog.as_deref() else { return Reply::err("the effects list is not loaded yet in ToneStrand") };
        let (i, live) = match self.llm_target() {
            Ok(t) => t,
            Err(e) => return Reply::err(e),
        };
        let DocKind::Device { preset, .. } = &self.docs[i].kind else { return Reply::err("the tab is not a pedal preset") };
        let ctx = Ctx { cat, unit: unit_of(&self.llm.foreign, self.docs[i].id, preset, self.unit, live), live, measured: None };
        Reply::ok(checkup::check(preset, &ctx, c).to_string())
    }

    /// Snapshot levelling arithmetic on the loaded preset (read only).
    fn llm_plan_levels(&self, l: &levels::Levels) -> Reply {
        let Some(cat) = self.catalog.as_deref() else { return Reply::err("the effects list is not loaded yet in ToneStrand") };
        let (i, live) = match self.llm_target() {
            Ok(t) => t,
            Err(e) => return Reply::err(e),
        };
        let DocKind::Device { preset, .. } = &self.docs[i].kind else { return Reply::err("the tab is not a pedal preset") };
        let ctx = Ctx { cat, unit: unit_of(&self.llm.foreign, self.docs[i].id, preset, self.unit, live), live, measured: None };
        match levels::plan(preset, &ctx, l) {
            Ok(j) => Reply::ok(j.to_string()),
            Err(e) => Reply::err(e),
        }
    }

    fn llm_edit(&mut self, summary: &str, ops: &[Op], sources: &[Source], reply: &Sender<Reply>) -> Option<Reply> {
        let Some(cat) = self.catalog.clone() else { return Some(Reply::err("the effects list is not loaded yet in ToneStrand")) };
        let (i, live) = match self.llm_target() {
            Ok(t) => t,
            Err(e) => return Some(Reply::err(e)),
        };
        if live {
            if let Err(e) = self.llm_read_is_current() {
                return Some(Reply::err(e));
            }
        }
        if let Err(e) = self.llm_controllers_allowed(ops, live) {
            return Some(Reply::err(e));
        }
        let measured = self.llm_measured(live);
        let DocKind::Device { preset, .. } = &self.docs[i].kind else { return Some(Reply::err("the tab is not a pedal preset")) };
        let ctx = Ctx { cat: &cat, unit: unit_of(&self.llm.foreign, self.docs[i].id, preset, self.unit, live), live, measured };
        let mut plan = match engine::plan(summary, ops, sources, preset, &ctx) {
            Ok(p) => p,
            Err(e) => return Some(Reply::err(e)),
        };
        if self.settings.llm.controllers == Access::Ask && ops.iter().any(is_controller_op) {
            plan.approvals.push("expression pedal assignments are set to ask each time".into());
        }
        if self.settings.llm.midi_cc == Access::Ask && ops.iter().any(is_midi_cc_op) {
            plan.approvals.push("a block's on and off from a MIDI CC is set to ask each time".into());
        }
        if live && self.settings.llm.snapshot_edits == Access::Ask && ops.iter().any(is_snapshot_op) {
            plan.approvals.push("changes to a snapshot's own settings on the pedal are set to ask each time".into());
        }
        let needs = !plan.approvals.is_empty() || self.settings.llm.approve_each || (live && !self.llm.live_ok);
        if needs {
            self.llm.pending.push(Pending {
                summary: summary.to_owned(),
                ops: ops.to_vec(),
                sources: sources.to_vec(),
                plan,
                live,
                preset: if live { self.llm_preset_id() } else { None },
                reply: reply.clone(),
                since: Instant::now(),
            });
            return None;
        }
        let r = self.llm_apply(summary, ops, sources, &plan.lines);
        self.llm_answer_or_wait(r, reply)
    }

    /// Apply an edit that is allowed to go ahead: planned again on the preset as it is now, and only if it reads the same as what was shown.
    fn llm_apply(&mut self, summary: &str, ops: &[Op], sources: &[Source], shown: &[String]) -> Reply {
        let Some(cat) = self.catalog.clone() else { return Reply::err("the effects list is not loaded yet in ToneStrand") };
        let (mut i, live) = match self.llm_target() {
            Ok(t) => t,
            Err(e) => return Reply::err(e),
        };
        // The settings may have changed while the card was open.
        if let Err(e) = self.llm_controllers_allowed(ops, live) {
            return Reply::err(e);
        }
        // Drafts: the first edit starts a copy in its own tab, so the person's own preset is never touched.
        if !live && self.llm.work_doc != Some(self.docs[i].id) {
            i = self.llm_start_draft(i);
        }
        let doc_id = self.docs[i].id;
        let live_preset = self.llm_preset_id();
        let before = self.docs[i].before_edit();
        let measured = self.llm_measured(live);
        let DocKind::Device { preset, .. } = &mut self.docs[i].kind else { return Reply::err("the tab is not a pedal preset") };
        let ctx = Ctx { cat: &cat, unit: unit_of(&self.llm.foreign, doc_id, preset, self.unit, live), live, measured };
        let plan = match engine::plan(summary, ops, sources, preset, &ctx) {
            Ok(p) => p,
            Err(e) => return Reply::err(e),
        };
        if !shown.is_empty() && plan.lines != shown {
            return Reply::err("the preset changed while the player was deciding, so nothing was applied. Read the preset again and send the change again.");
        }
        // On a copy: a change that fails half way must not leave the tab half changed, with nothing sent and no way back.
        let mut changed = preset.clone();
        let (cmds, inverse) = match engine::apply(&plan, &mut changed, &ctx) {
            Ok(r) => r,
            Err(e) => return Reply::err(e),
        };
        *preset = changed;
        if live && plan.raised_db > 0.0 {
            self.llm_note_raised(plan.raised_db);
        }
        // A live tab is marked as changed like after an edit in the window: the pedal's edit buffer differs from its slot, and
        // loading another preset would drop the edit (`select_preset` and `audition_preset` refuse on that mark).
        let dirty_before = self.docs[i].dirty;
        self.docs[i].dirty = true;
        self.track_history(i, before.clone(), None);
        let after = Arc::new(self.docs[i].kind.clone());
        let after_print = fingerprint(&after);
        self.llm.knob_cc_sent = live && cmds.iter().any(|c| matches!(c, Cmd::AssignKnobCc { .. } | Cmd::AssignExpression { .. }));
        for c in cmds {
            self.send(c);
        }
        let result = json!({
            "applied": true,
            "where": if live { "the pedal's loaded preset (edit buffer, not saved to a slot)" } else { "a draft tab in ToneStrand (nothing sent to the pedal)" },
            "changes": plan.lines, "notes": plan.notes,
            "next": if live {
                "ToneStrand has sent this to the pedal and reads the pedal back. Call get_loaded_preset again and check that every effect you expect is there, in order, with its settings, before you say it worked; if one is missing or moved, say so and do not repeat the edit blindly. Then tell the player what changed, which parts are sourced and which guessed, and ask how it sounds. They can flip between before and after in ToneStrand."
            } else {
                "Tell the player what changed, which parts are sourced and which guessed, and ask how it sounds. They can flip between before and after in ToneStrand."
            },
        });
        self.note(
            LogLevel::Good,
            format!("Assistant: {}", if summary.is_empty() { plan.lines.first().cloned().unwrap_or_default() } else { summary.to_owned() }),
        );
        if live {
            self.llm.read_preset = live_preset;
        }
        self.llm_prune_batches();
        self.llm.batches.push(Batch {
            doc_id,
            summary: summary.to_owned(),
            lines: plan.lines,
            sources: sources.to_vec(),
            forward: plan.changes,
            inverse,
            before,
            after,
            live,
            preset: if live { live_preset } else { None },
            applied: true,
            after_print,
            dirty_before: live && dirty_before,
        });
        Reply::ok(result.to_string())
    }

    /// The assistant has an edit on this live tab that is still in force (not undone).
    pub(super) fn llm_has_live_edit(&self, doc_id: u64) -> bool {
        self.llm.batches.iter().any(|b| b.doc_id == doc_id && b.live && b.applied)
    }

    /// Forget the undo records of tabs that are closed: nothing can be undone there any more, and each record holds two
    /// copies of the whole preset.
    fn llm_prune_batches(&mut self) {
        let open: std::collections::HashSet<u64> = self.docs.iter().map(|d| d.id).collect();
        self.llm.batches.retain(|b| open.contains(&b.doc_id));
        self.llm.foreign.retain(|id, _| open.contains(id));
    }

    /// The answer to an applied edit: sent at once, except for a knob's MIDI CC, which waits for the pedal's read-back.
    fn llm_answer_or_wait(&mut self, r: Reply, reply: &Sender<Reply>) -> Option<Reply> {
        let sent = std::mem::take(&mut self.llm.knob_cc_sent);
        if !sent || r.is_error {
            return Some(r);
        }
        if let Some(old) = self.llm.knob_cc.take() {
            let _ = old.reply.send(Reply::err("another MIDI CC change came before the pedal answered this one: read the preset again"));
        }
        self.llm.knob_cc = Some(KnobCcWait { reply: reply.clone(), ok: r, since: Instant::now() });
        None
    }

    /// The pedal confirmed a knob's MIDI CC (read back and compared): now the assistant hears it.
    pub(super) fn llm_knob_cc_done(&mut self) {
        if let Some(w) = self.llm.knob_cc.take() {
            let _ = w.reply.send(w.ok);
        }
    }

    /// The pedal said it does not hold what was asked (or the command failed): the assistant is told what it says.
    pub(super) fn llm_knob_cc_failed(&mut self, why: &str) {
        if let Some(w) = self.llm.knob_cc.take() {
            let _ = w.reply.send(Reply::err(format!(
                "NOT confirmed: the pedal reported: {why} The change may be only partly on the pedal. ToneStrand now shows the pedal's own copy: call get_loaded_preset, say plainly to the player what the pedal holds, and do not repeat the edit blindly."
            )));
        }
    }

    pub(super) fn llm_knob_cc_poll(&mut self, now: Instant) {
        if self.llm.knob_cc.as_ref().is_some_and(|w| now.duration_since(w.since) > Duration::from_secs(30)) {
            self.llm_knob_cc_failed("it did not answer in 30 seconds.");
        }
    }

    /// A copy of the preset in tab `src` as a new tab for the assistant to work in.
    fn llm_start_draft(&mut self, src: usize) -> usize {
        let DocKind::Device { preset, .. } = &self.docs[src].kind else { return src };
        let name = self.docs[src].name.clone();
        self.push_llm_draft(preset.clone(), &name)
    }

    pub(super) fn push_llm_draft(&mut self, preset: crate::devpreset::DevicePreset, name: &str) -> usize {
        let id = next_doc_id();
        let short: String = name.chars().take(16).collect();
        self.docs.push(Doc {
            id,
            ..Doc::new(format!("{short} (assistant)"), short, None, DocKind::Device { preset, origin: Origin::File }, true)
        });
        self.llm.work_doc = Some(id);
        self.active = self.docs.len() - 1;
        self.view = View::Editor;
        self.active
    }

    /// A pedal-format preset saved in the backups or the library, to start a draft from. Only read; at most a few files are tried.
    pub(super) fn llm_template_from_files(&self, fits: &dyn Fn(&DevicePreset) -> bool) -> Option<(DevicePreset, String)> {
        let mut files: Vec<PathBuf> = self.backup_dirs().iter().flat_map(|d| backups::scan_backups(d)).map(|b| b.path).collect();
        if let Ok(rd) = std::fs::read_dir(&self.library_dir) {
            files.extend(rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("hxpreset"))));
        }
        files.into_iter().take(12).find_map(|p| {
            let bytes = crate::files::read_capped(&p, 4 << 20).ok()?;
            let preset = DevicePreset::parse(&bytes).ok().filter(|p| fits(p))?;
            let name = p.file_stem()?.to_str()?.to_owned();
            Some((preset, name))
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn llm_draft(
        &mut self,
        name: &str,
        summary: &str,
        blocks: &[BlockSpec],
        snapshot_names: &[String],
        tempo_bpm: Option<f64>,
        unit: Option<&str>,
        sources: &[Source],
    ) -> Reply {
        let Some(cat) = self.catalog.clone() else { return Reply::err("the effects list is not loaded yet in ToneStrand") };
        // A pedal document only fits the unit it was made for (the paths, slots and Command Center differ), so the
        // starting layout must be one made for the unit ToneStrand is set to (the connected pedal's).
        let unit = match unit {
            None => self.unit,
            Some(want) => {
                let w = want.to_ascii_lowercase();
                let hits: Vec<i64> = crate::snapshots::UNITS
                    .iter()
                    .filter(|(_, n)| n.to_ascii_lowercase() == w)
                    .chain(crate::snapshots::UNITS.iter().filter(|(_, n)| n.to_ascii_lowercase().contains(&w)).take(1))
                    .map(|(d, _)| *d)
                    .collect();
                match hits.first() {
                    Some(u) => *u,
                    None => {
                        let all: Vec<&str> = crate::snapshots::UNITS.iter().map(|(_, n)| *n).collect();
                        return Reply::err(format!("no unit called '{want}': use one of {}", all.join(", ")));
                    }
                }
            }
        };
        let other_unit = unit != self.unit;
        let fits = |p: &DevicePreset| p.unit_for(unit, false) == unit;
        let device_docs: Vec<&DevicePreset> = self
            .docs
            .get(self.active)
            .into_iter()
            .chain(self.docs.iter())
            .filter_map(|d| match &d.kind {
                DocKind::Device { preset, .. } => Some(preset),
                _ => None,
            })
            .collect();
        let open = device_docs.iter().find(|p| fits(p)).map(|p| (*p).clone());
        let other_unit_open = open.is_none() && !device_docs.is_empty();
        // With no fitting preset open, a copy of one from the backups or the library is the starting layout.
        let (base, from_file) = match open {
            Some(p) => (p, None),
            None => match self.llm_template_from_files(&fits) {
                Some((p, file)) => (p, Some(file)),
                None => {
                    let unit_name = crate::units::unit_name(unit);
                    return Reply::err(if other_unit {
                        format!("ToneStrand has no starting layout for the {unit_name}: a new preset can only start from a saved preset made for that unit, and none is open or in the backups or library. The player can open a {unit_name} preset (a .hxpreset saved from that unit); a .hlx file cannot be the start yet. Offer to make it for the unit ToneStrand is set to instead.")
                    } else if other_unit_open {
                        format!("the open pedal preset was made for another unit than the {unit_name} ToneStrand is set to, and a new preset must start from one made for the {unit_name}: open or load a {unit_name} preset (or connect the pedal) first")
                    } else {
                        format!("no {unit_name} preset is open and none was found in ToneStrand's backups or library: open a pedal preset (or connect the pedal) first; a new preset starts from its layout")
                    });
                }
            },
        };
        let preset = &base;
        let ctx = Ctx { cat: &cat, unit, live: false, measured: None };
        match engine::draft(name, summary, blocks, snapshot_names, tempo_bpm, sources, preset, &ctx) {
            Ok((d, mut plan)) => {
                if let Some(f) = &from_file {
                    plan.notes.push(format!("No pedal preset was open, so the draft started from a copy of the saved preset \"{f}\" (the file itself is untouched)."));
                }
                let i = self.push_llm_draft(d, name);
                let doc_id = self.docs[i].id;
                if other_unit {
                    self.llm.foreign.insert(doc_id, unit);
                    plan.notes.push(format!(
                        "Made for the {}, not the unit ToneStrand is set to: this draft cannot be sent to the connected pedal.",
                        crate::units::unit_name(unit)
                    ));
                }
                let kind = Arc::new(self.docs[i].kind.clone());
                self.note(LogLevel::Good, format!("Assistant made the draft '{name}'"));
                self.llm_prune_batches();
                self.llm.batches.push(Batch {
                    doc_id,
                    summary: summary.to_owned(),
                    lines: plan.lines.clone(),
                    sources: sources.to_vec(),
                    forward: plan.changes,
                    inverse: Vec::new(),
                    before: kind.clone(),
                    after_print: fingerprint(&kind),
                    after: kind,
                    live: false,
                    preset: None,
                    applied: true,
                    dirty_before: false,
                });
                let next = if self.settings.llm.mode == Mode::Live {
                    "The draft is in a new tab; nothing was sent to the pedal. Tell the player what you built, which settings are sourced and which guessed. The assistant is in live mode, so get_loaded_preset and edit_preset still act on the pedal's loaded preset, not on this draft: do not read the draft back or edit it with them. To work on the draft, the player switches the assistant to drafts mode in Settings > Assistant; to hear it, use audition_preset (if allowed)."
                } else {
                    "The draft is in a new tab; nothing was sent to the pedal. Tell the player what you built, which settings are sourced and which guessed, and ask how it sounds once they load it. Further edits with edit_preset apply to this draft."
                };
                Reply::ok(json!({"draft_opened": name, "made_for_unit": knowledge::unit_json(ctx.unit), "changes": plan.lines, "notes": plan.notes, "next": next}).to_string())
            }
            Err(e) => Reply::err(e),
        }
    }

    /// The person's answer to the card.
    pub(super) fn llm_decide(&mut self, accept: bool) {
        if self.llm.pending.is_empty() {
            return;
        }
        let p = self.llm.pending.remove(0);
        let what: String = if p.summary.is_empty() { p.plan.lines.first().cloned().unwrap_or_default() } else { p.summary.clone() };
        self.llm_event(&format!("{}: {what}", if accept { "approved" } else { "declined" }));
        // The card was made for live or for drafts; if the setting changed while it was open, it no longer applies.
        if accept && self.llm_target().map(|(_, live)| live).ok() != Some(p.live) {
            let _ = p.reply.send(Reply::err(
                "the preset or the live/drafts setting changed while the player was deciding, so nothing was applied. Send the change again.",
            ));
            return;
        }
        if !accept {
            let _ = p.reply.send(Reply::err(
                "declined: the player chose not to apply this change. Nothing was changed. Ask what they would prefer instead.",
            ));
            return;
        }
        // The card was made for one preset; if the pedal has loaded another since, the positions mean something else now.
        if p.live && (p.preset != self.llm_preset_id() || self.llm_read_is_current().is_err()) {
            let _ = p.reply.send(Reply::err(
                "nothing was applied: the pedal loaded another preset while the player was deciding. Call get_loaded_preset to read what is loaded now, then send the change again.",
            ));
            return;
        }
        if p.live {
            self.llm.live_ok = true;
        }
        let r = self.llm_apply(&p.summary, &p.ops, &p.sources, &p.plan.lines);
        if let Some(r) = self.llm_answer_or_wait(r, &p.reply) {
            let _ = p.reply.send(r);
        }
    }

    /// Flip the newest edit between before and after (the assistant cannot hear; the person can).
    pub(super) fn llm_flip(&mut self) {
        let Some(b) = self.llm.batches.last() else { return };
        let (doc_id, live, applied) = (b.doc_id, b.live, b.applied);
        let Some(i) = self.docs.iter().position(|d| d.id == doc_id) else {
            self.note(LogLevel::Info, "The tab the assistant worked on is closed.");
            return;
        };
        self.llm_set_state(i, self.llm.batches.len() - 1, live, !applied);
        self.llm_event(if applied {
            "heard the preset before the assistant's change"
        } else {
            "heard the preset after the assistant's change"
        });
    }

    fn llm_set_state(&mut self, i: usize, b: usize, live: bool, apply: bool) {
        let Some(cat) = self.catalog.clone() else { return };
        let changes = if apply { self.llm.batches[b].forward.clone() } else { self.llm.batches[b].inverse.clone() };
        if live {
            if self.link.is_none() {
                self.note(LogLevel::Info, "The pedal is not connected.");
                return;
            }
            // The live tab follows whatever the pedal plays; the stored changes are by slot position, so on another
            // preset they would remove or replace the player's own effects.
            if self.llm.batches[b].preset != self.llm_preset_id() {
                self.note(LogLevel::Info, "The pedal has another preset loaded now, so the assistant's change was left alone there.");
                return;
            }
            let DocKind::Device { preset, .. } = &mut self.docs[i].kind else { return };
            let ctx = Ctx { cat: &cat, unit: preset.unit_for(self.unit, true), live: true, measured: None };
            // On a copy, as in `llm_apply`: a failure half way leaves the tab as it was.
            let mut changed = preset.clone();
            match engine::run(&changes, &mut changed, &ctx) {
                Ok(cmds) => {
                    *preset = changed;
                    cmds.into_iter().for_each(|c| self.send(c));
                    // Back to before the assistant when its last live edit on this tab is undone; marked again when redone.
                    let id = self.docs[i].id;
                    let mut mine = self.llm.batches.iter().enumerate().filter(|(_, x)| x.doc_id == id && x.live && x.applied);
                    let first = mine.next().map(|(_, x)| x.dirty_before);
                    let others = self.llm.batches.iter().enumerate().any(|(n, x)| n != b && x.doc_id == id && x.live && x.applied);
                    self.docs[i].dirty = apply || others || first.unwrap_or(false);
                }
                Err(e) => {
                    self.note(LogLevel::Bad, format!("Assistant: {e}"));
                    return;
                }
            }
        } else {
            let before = self.docs[i].before_edit();
            let kind = if apply { self.llm.batches[b].after.clone() } else { self.llm.batches[b].before.clone() };
            self.docs[i].kind = (*kind).clone();
            self.docs[i].dirty = true;
            self.track_history(i, before, None);
        }
        self.llm.batches[b].applied = apply;
    }

    /// The tabs whose preset has been changed by the player since the assistant's last edit there (their names).
    /// Undo all puts such a preset back to how it was before the assistant, so those changes would go with it.
    pub(super) fn llm_hand_edited(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (n, b) in self.llm.batches.iter().enumerate() {
            let newest = self.llm.batches.iter().rposition(|x| x.doc_id == b.doc_id) == Some(n);
            if !newest || !b.applied {
                continue;
            }
            // Only edits of the player's own are looked for: a batch that was flipped to "before" is not applied.
            if let Some(d) = self.docs.iter().find(|d| d.id == b.doc_id) {
                if fingerprint(&d.kind) != b.after_print {
                    out.push(d.name.clone());
                }
            }
        }
        out
    }

    /// "Undo all" as the player presses it: straight away, unless it would also take away changes of their own.
    pub(super) fn llm_undo_all_ask(&mut self) {
        let edited = self.llm_hand_edited();
        if edited.is_empty() {
            self.llm_undo_all();
        } else {
            self.llm.undo_warn = Some(edited);
        }
    }

    /// Put everything the assistant changed back, newest first.
    pub(super) fn llm_undo_all(&mut self) {
        self.llm_event("undid everything the assistant changed");
        for b in (0..self.llm.batches.len()).rev() {
            if !self.llm.batches[b].applied {
                continue;
            }
            let (doc_id, live) = (self.llm.batches[b].doc_id, self.llm.batches[b].live);
            if let Some(i) = self.docs.iter().position(|d| d.id == doc_id) {
                self.llm_set_state(i, b, live, false);
            }
        }
    }

    /// The review card, and the strip that shows the assistant is on.
    pub(super) fn llm_windows(&mut self, ctx: &egui::Context) {
        // Whatever happens to the assistant, a listening that is under way stays visible until it ends.
        self.llm_listen_panel(ctx);
        if self.llm.server.is_none() && self.llm.batches.is_empty() {
            return;
        }
        self.llm_preset_card(ctx);
        self.llm_slot_card(ctx);
        self.llm_slotops_card(ctx);
        self.llm_hlx_card(ctx);
        self.llm_audition_card(ctx);
        if let Some(a) = &self.llm.snap_ask {
            let mut choice = None;
            let what = match a.target {
                Some(t) => format!("switch your pedal to snapshot {}", t + 1),
                None => "switch your pedal back to the snapshot you started on".to_owned(),
            };
            egui::Window::new("The assistant wants to switch snapshots")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_max_width(520.0);
                    ui.label(format!("It wants to {what}, so it can compare the sound of your snapshots."));
                    ui.label("It only selects a snapshot of the loaded preset: nothing is edited or saved.");
                    ui.label(
                        RichText::new("If your pedal's Snapshot Edits setting is Discard, unsaved changes in the snapshot being left are lost. Save on the pedal first if you have any.")
                            .color(orange()),
                    );
                    ui.label(RichText::new("Allowing this covers the rest of this session, and it goes back to your snapshot when it finishes.").color(muted()));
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
                self.llm_snapshot_decide(c);
            }
        }
        self.llm_match_card(ctx);
        if let Some(a) = &self.llm.listen_ask {
            let mut choice = None;
            let signal = a.test_signal;
            let switches = tonestrand_core::ears::input::can_switch(self.unit) && self.link.is_some();
            let via_box = self.llm_via_box();
            let mut five = false;
            egui::Window::new("The assistant wants to listen to your pedal")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_max_width(520.0);
                    if signal {
                        ui.label("ToneStrand will play a quiet test sweep through your pedal twice (about 14 seconds in all) and measure what comes back. It gives no figures unless both sweeps come back clearly and agree.");
                        ui.label(RichText::new("The sweep comes out of whatever your pedal is connected to (amp, headphones, speakers). It starts very quiet and is capped, but to be safe for your amp and your ears, unplug the amp and headphones from the pedal first, or turn the pedal's VOLUME knob fully down (on the HX Stomp that does not change what is recorded). Unplug anything on the Send output too: the knob may not silence it.").color(orange()));
                        if via_box {
                            ui.label(RichText::new("The sweep is played by your ToneStrand Box into the pedal's USB 5/6 and recorded there, then sent over Wi-Fi. Nothing comes out of the Box itself; the sound goes where your pedal's outputs go.").color(muted()));
                        }
                        if switches {
                            ui.label(RichText::new("ToneStrand switches the preset's Input block to USB 5/6 for the test and puts it back afterwards, so your guitar is silent meanwhile. The preset is not saved.").color(orange()));
                        } else {
                            ui.label(RichText::new("Set the preset's Input block to USB 5/6 first (USB 3/4 on a Helix), or nothing goes through the preset; ToneStrand does not change it on this unit. On Windows this uses the pedal's multichannel driver.").color(muted()));
                        }
                    } else {
                        if via_box {
                            ui.label(format!("ToneStrand will ask your ToneStrand Box to record {} seconds (at most 10) from your pedal while you play, fetch it over Wi-Fi, and measure it.", a.seconds));
                        } else {
                            ui.label(format!("ToneStrand will record {} seconds from your pedal while you play, and measure it.", a.seconds));
                        }
                    }
                    ui.label(RichText::new("The assistant gets numbers (loudness and frequency curve), never the recording. Nothing is saved.").color(muted()));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if theme::primary_button(ui, if signal { "Play the sweep" } else { "Start recording" }).clicked() {
                            choice = Some(true);
                        }
                        if signal
                            && ui
                                .button("Allow for 5 minutes")
                                .on_hover_text("Test signals at this quiet level, with the Input switch, need no click for 5 minutes. Saving and preset changes still ask. Stops early if the pedal disconnects, another preset loads or the assistant is switched off.")
                                .clicked()
                        {
                            choice = Some(true);
                            five = true;
                        }
                        if ui.button("Decline").clicked() {
                            choice = Some(false);
                        }
                    });
                });
            if let Some(c) = choice {
                self.llm_listen_decide_with(c, five);
            }
        }
        if let Some(p) = self.llm.pending.first() {
            let mut choice = None;
            let (live, live_ok) = (p.live, self.llm.live_ok);
            egui::Window::new("The assistant wants to change your preset")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_max_width(520.0);
                    if !p.summary.is_empty() {
                        ui.label(RichText::new(&p.summary).strong());
                    }
                    for l in &p.plan.lines {
                        ui.label(l);
                    }
                    for n in &p.plan.notes {
                        ui.label(RichText::new(n).color(muted()));
                    }
                    if !p.plan.approvals.is_empty() {
                        ui.add_space(6.0);
                        ui.label(RichText::new("Needs your OK because:").color(orange()).strong());
                        for a in &p.plan.approvals {
                            ui.label(RichText::new(format!("• {a}")).color(orange()));
                        }
                    }
                    if !p.sources.is_empty() {
                        ui.add_space(6.0);
                        ui.label(RichText::new("Where the settings come from").strong());
                        for s in &p.sources {
                            let how = match s.confidence {
                                tonestrand_core::llmbridge::protocol::Confidence::High => "sure",
                                tonestrand_core::llmbridge::protocol::Confidence::Medium => "fairly sure",
                                tonestrand_core::llmbridge::protocol::Confidence::Low => "a guess",
                            };
                            ui.label(format!("• {} — {} ({how}){}", s.claim, s.kind, s.url.as_ref().map(|u| format!(" {u}")).unwrap_or_default()));
                        }
                    }
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(if live {
                            if live_ok { "This changes the preset on your pedal (not saved to a slot)." } else { "This changes the preset on your pedal, and allows live editing for this session. It is not saved to a slot." }
                        } else {
                            "This changes a copy in a new tab. Nothing is sent to the pedal."
                        })
                        .color(muted()),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if theme::primary_button(ui, if live && !live_ok { "Allow and apply" } else { "Apply" }).clicked() {
                            choice = Some(true);
                        }
                        if ui.button("Decline").clicked() {
                            choice = Some(false);
                        }
                    });
                });
            if let Some(c) = choice {
                self.llm_decide(c);
            }
        }
        if let Some(names) = &self.llm.undo_warn {
            let mut choice = None;
            egui::Window::new("Undo all will also remove your own changes")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_max_width(480.0);
                    ui.label(format!("You changed {} after the assistant did.", names.join(", ")));
                    ui.label("Undo all puts the preset back the way it was before the assistant started, so those changes of yours would go too.");
                    ui.label(RichText::new("In a draft tab, Ctrl+Z brings them back. On the pedal's loaded preset it does not.").color(muted()));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button("Undo all anyway").clicked() {
                            choice = Some(true);
                        }
                        if theme::primary_button(ui, "Keep my changes").clicked() {
                            choice = Some(false);
                        }
                    });
                });
            if let Some(c) = choice {
                self.llm.undo_warn = None;
                if c {
                    self.llm_undo_all();
                } else {
                    self.llm_event("kept their own changes (did not undo all)");
                }
            }
        }
        let mut act = None;
        let mut guitar_changed = false;
        egui::Window::new("assistant-strip").title_bar(false).resizable(false).anchor(egui::Align2::RIGHT_BOTTOM, [-12.0, -44.0]).show(
            ctx,
            |ui| {
                ui.horizontal(|ui| {
                    theme::pill(ui, "Assistant on", accent());
                    self.llm_allow_ui(ui);
                    if let Some(b) = self.llm.batches.last() {
                        ui.label(
                            RichText::new(if b.summary.is_empty() {
                                b.lines.first().map(String::as_str).unwrap_or("")
                            } else {
                                b.summary.as_str()
                            })
                            .color(muted()),
                        );
                        if ui
                            .button(if b.applied { "Hear before" } else { "Hear after" })
                            .on_hover_text("Flip between the preset as it was and as the assistant changed it")
                            .clicked()
                        {
                            act = Some(0);
                        }
                        if ui.button("Undo all").on_hover_text("Put back everything the assistant changed").clicked() {
                            act = Some(1);
                        }
                    }
                    if self.settings.llm.share_rig && self.settings.llm.rig.guitars.len() > 1 {
                        let rig = &mut self.settings.llm.rig;
                        let now = rig.guitars.get(rig.current).map(|g| g.name.clone()).unwrap_or_default();
                        egui::ComboBox::from_id_salt("llm-guitar").selected_text(format!("Playing: {now}")).show_ui(ui, |ui| {
                            for (i, g) in rig.guitars.iter().enumerate() {
                                if ui.selectable_value(&mut rig.current, i, &g.name).changed() {
                                    guitar_changed = true;
                                }
                            }
                        });
                    }
                    if self.llm.server.is_some() && ui.button("Stop").on_hover_text("Switch the assistant off now").clicked() {
                        act = Some(2);
                    }
                });
                if let Some(b) = self.llm.batches.last().filter(|b| !b.sources.is_empty()) {
                    ui.collapsing("Sources", |ui| {
                        for s in &b.sources {
                            ui.label(format!(
                                "• {} — {} ({:?}){}",
                                s.claim,
                                s.kind,
                                s.confidence,
                                s.url.as_ref().map(|u| format!(" {u}")).unwrap_or_default()
                            ));
                        }
                    });
                }
            },
        );
        if guitar_changed {
            self.settings.save();
        }
        match act {
            Some(0) => self.llm_flip(),
            Some(1) => self.llm_undo_all_ask(),
            Some(2) => {
                self.settings.llm.enabled = false;
                self.settings.save();
                self.llm_stop();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tonestrand_core::device::SlotOp;
    use tonestrand_core::llmbridge::protocol::SlotChange;
    use tonestrand_core::llmbridge::settings::Access;

    fn app() -> App {
        let (tx, rx) = std::sync::mpsc::channel();
        App::bare(Settings::default(), egui::Context::default(), tx, rx, std::env::temp_dir().join("tonestrand-llm-tests-never-created"))
    }

    fn ask(app: &mut App, call: Call) -> Reply {
        let (tx, rx) = std::sync::mpsc::channel();
        app.llm_handle(Request { call, reply: tx });
        rx.try_recv().expect("an immediate answer")
    }

    use crate::devpreset::{block_slot, DevicePreset};

    const MINI_UNIT: i64 = 2162944;

    /// An app with a pedal preset open (an amp, then three empty slots) and the mini effects list.
    fn change(
        a: &mut App,
        op: SlotChange,
        slot: &str,
        to: Option<&str>,
        name: Option<&str>,
    ) -> (Option<Reply>, std::sync::mpsc::Receiver<Reply>) {
        let (tx, rx) = std::sync::mpsc::channel();
        (a.llm_change_slots(op, slot, to, name, &tx), rx)
    }

    #[test]
    fn changing_slots_is_off_by_default_and_sends_nothing() {
        let (mut a, cmds) = live_app_for_slot_tests();
        let r = ask(&mut a, Call::ChangeSlots { op: SlotChange::Copy, slot: "01B".into(), to: Some("01C".into()), name: None });
        assert!(r.is_error && r.text.contains("not allowed"), "{r:?}");
        assert!(cmds.try_recv().is_err());
    }

    #[test]
    fn a_slot_change_always_waits_for_the_click_even_when_allowed_is_stored() {
        let (mut a, cmds) = live_app_for_slot_tests();
        a.settings.llm.slot_changes = Access::Allowed;
        let (now, rx) = change(&mut a, SlotChange::Copy, "01B", Some("01C"), None);
        assert!(now.is_none() && a.llm.slotops.ask.is_some());
        assert!(cmds.try_recv().is_err(), "nothing is sent before the click");
        a.llm_slotops_decide(false);
        assert!(rx.try_recv().unwrap().is_error && cmds.try_recv().is_err());
        let (_, rx) = change(&mut a, SlotChange::Copy, "01B", Some("01C"), None);
        a.llm_slotops_decide(true);
        match cmds.try_recv().unwrap() {
            Cmd::SlotOp { from, to, op, backup, .. } => {
                assert_eq!((from, to), (1, 2));
                assert!(matches!(op, SlotOp::Copy));
                assert!(backup.ends_with("Pedal backups"), "{backup:?}");
            }
            _ => panic!("expected a SlotOp"),
        }
        a.presets[2] = "Old lead".into();
        a.llm_slotops_poll(Instant::now());
        let r = rx.try_recv().unwrap();
        assert!(!r.is_error && r.text.contains("backed up"), "{r:?}");
    }

    #[test]
    fn move_and_swap_name_both_slots_and_rename_sends_the_rename() {
        let (mut a, cmds) = live_app_for_slot_tests();
        a.settings.llm.slot_changes = Access::Ask;
        change(&mut a, SlotChange::Move, "01B", Some("01C"), None);
        let lines = a.llm.slotops.ask.as_ref().unwrap().lines.join(" ");
        assert!(lines.contains("01B") && lines.contains("01C") && lines.contains("emptied"), "{lines}");
        a.llm_slotops_decide(true);
        assert!(matches!(cmds.try_recv().unwrap(), Cmd::SlotOp { op: SlotOp::Move, .. }));
        a.llm.slotops.wait = None;
        change(&mut a, SlotChange::Rename, "01B", None, Some("Clean"));
        a.llm_slotops_decide(true);
        assert!(matches!(cmds.try_recv().unwrap(), Cmd::Rename { index: 1, .. }));
    }

    #[test]
    fn the_loaded_slot_is_never_overwritten_or_emptied_and_an_empty_source_is_refused() {
        let (mut a, cmds) = live_app_for_slot_tests();
        a.settings.llm.slot_changes = Access::Ask;
        for (op, from, to) in [(SlotChange::Copy, "01B", "01A"), (SlotChange::Move, "01A", "01B"), (SlotChange::Swap, "01B", "01A")] {
            let (now, _) = change(&mut a, op, from, Some(to), None);
            assert!(now.unwrap().is_error, "{op:?}");
        }
        let (now, _) = change(&mut a, SlotChange::Copy, "01C", Some("01B"), None);
        assert!(now.unwrap().text.contains("empty"));
        assert!(a.llm.slotops.ask.is_none() && cmds.try_recv().is_err());
        let (now, _) = change(&mut a, SlotChange::Rename, "01A", None, Some("Renamed"));
        assert!(now.is_none(), "renaming the loaded slot only changes its name");
    }

    #[test]
    fn switching_the_assistant_off_declines_a_waiting_slot_change() {
        let (mut a, cmds) = live_app_for_slot_tests();
        a.settings.llm.slot_changes = Access::Ask;
        let (_, rx) = change(&mut a, SlotChange::Copy, "01B", Some("01C"), None);
        a.llm_slotops_stop("declined: the player switched the assistant off.");
        assert!(rx.try_recv().unwrap().is_error && cmds.try_recv().is_err());
    }

    #[test]
    fn a_failure_the_pedal_reports_is_passed_to_the_assistant_at_once() {
        let (mut a, cmds) = live_app_for_slot_tests();
        a.settings.llm.slot_changes = Access::Ask;
        let (_, rx) = change(&mut a, SlotChange::Swap, "01B", Some("01C"), None);
        a.llm_slotops_decide(true);
        cmds.try_recv().unwrap();
        a.on_event(Event::Error("01C now holds \"Old lead\" but 01B could not be written".into()));
        a.llm_slotops_poll(Instant::now());
        let r = rx.try_recv().unwrap();
        assert!(r.is_error && r.text.contains("01C now holds") && r.text.contains("Pedal backups"), "{r:?}");
        assert!(a.llm.slotops.wait.is_none());
    }

    fn app_with_preset() -> App {
        let mut a = app();
        let cat = Catalog::load(&crate::catalog::test_support::mini_hx_edit_dir()).unwrap();
        let amp = cat.number_of_symbol("TS_TestAmp").unwrap();
        let mut p = DevicePreset::path_for_tests((0..4).map(|_| block_slot(&cat, amp, None, true, true)).collect());
        for i in 1..4 {
            p.clear_slot(0, i);
        }
        a.unit = MINI_UNIT;
        a.catalog = Some(Arc::new(cat));
        a.docs.push(Doc::new("Mine", "Mine", None, DocKind::Device { preset: p, origin: Origin::File }, false));
        a.active = 0;
        a
    }

    fn add(model: &str, params: &[(&str, f64)]) -> Call {
        Call::Edit {
            summary: "try it".into(),
            ops: vec![Op::Add {
                spec: BlockSpec {
                    model: model.into(),
                    params: params.iter().map(|(k, v)| ((*k).into(), *v)).collect(),
                    ..BlockSpec::default()
                },
                slot: None,
            }],
            sources: vec![],
        }
    }

    fn encoded(a: &App, i: usize) -> Vec<u8> {
        match &a.docs[i].kind {
            DocKind::Device { preset, .. } => preset.encode(),
            DocKind::Hlx { .. } => unreachable!(),
        }
    }

    #[test]
    fn an_edit_in_drafts_mode_goes_to_a_copy_and_never_to_the_persons_preset() {
        let mut a = app_with_preset();
        a.settings.llm.approve_each = false;
        let before = encoded(&a, 0);
        let r = ask(&mut a, add("Poly Thing", &[("Mix", 0.3)]));
        assert!(!r.is_error, "{r:?}");
        assert_eq!(a.docs.len(), 2, "a draft tab was made");
        assert_eq!(encoded(&a, 0), before, "the original is untouched");
        assert_ne!(encoded(&a, 1), before);
        assert!(a.docs[1].title.contains("assistant"));
    }

    #[test]
    fn with_ask_each_on_nothing_changes_until_the_person_clicks_and_decline_leaves_it() {
        let mut a = app_with_preset();
        let (tx, rx) = std::sync::mpsc::channel();
        a.llm_handle(Request { call: add("Poly Thing", &[]), reply: tx });
        assert!(rx.try_recv().is_err(), "no answer yet");
        assert_eq!(a.llm.pending.len(), 1);
        assert_eq!(a.docs.len(), 1);
        a.llm_decide(false);
        let r = rx.try_recv().unwrap();
        assert!(r.is_error && r.text.contains("declined"), "{r:?}");
        assert_eq!(a.docs.len(), 1, "no draft was made either");
    }

    #[test]
    fn accepting_applies_and_the_before_after_flip_and_undo_all_work() {
        let mut a = app_with_preset();
        let original = encoded(&a, 0);
        let (tx, rx) = std::sync::mpsc::channel();
        a.llm_handle(Request { call: add("Poly Thing", &[("Mix", 0.3)]), reply: tx });
        a.llm_decide(true);
        let r = rx.try_recv().unwrap();
        assert!(!r.is_error, "{r:?}");
        let after = encoded(&a, 1);
        assert_ne!(after, original);
        a.llm_flip();
        assert_eq!(encoded(&a, 1), original, "before");
        a.llm_flip();
        assert_eq!(encoded(&a, 1), after, "after");
        a.llm_undo_all();
        assert_eq!(encoded(&a, 1), original);
    }

    #[test]
    fn undo_all_asks_first_when_the_player_changed_the_preset_after_the_assistant() {
        let mut a = app_with_preset();
        let original = encoded(&a, 0);
        let (tx, _rx) = std::sync::mpsc::channel();
        a.llm_handle(Request { call: add("Poly Thing", &[("Mix", 0.3)]), reply: tx });
        a.llm_decide(true);
        let assistants = encoded(&a, 1);
        // Nothing of the player's own yet: it goes straight through.
        assert!(a.llm_hand_edited().is_empty());
        a.llm_undo_all_ask();
        assert!(a.llm.undo_warn.is_none());
        assert_eq!(encoded(&a, 1), original);
        a.llm_flip();
        assert_eq!(encoded(&a, 1), assistants);
        // The player removes the amp by hand.
        if let DocKind::Device { preset, .. } = &mut a.docs[1].kind {
            preset.clear_slot(0, 0);
        }
        assert_eq!(a.llm_hand_edited().len(), 1);
        let edited = encoded(&a, 1);
        a.llm_undo_all_ask();
        assert!(a.llm.undo_warn.is_some(), "the player is asked first");
        assert_eq!(encoded(&a, 1), edited, "and nothing has been undone yet");
        a.llm_undo_all();
        assert_eq!(encoded(&a, 1), original);
    }

    #[test]
    fn the_players_clicks_are_in_the_log() {
        let mut a = app_with_preset();
        let (tx, _rx) = std::sync::mpsc::channel();
        a.llm_handle(Request { call: add("Poly Thing", &[]), reply: tx });
        a.llm_decide(false);
        let lines = a.llm_audit_lines();
        assert!(lines.iter().any(|l| l.contains("you: declined: try it")), "{lines:?}");
    }

    #[test]
    fn undoing_a_live_edit_never_touches_another_preset_loaded_since() {
        let mut a = app_with_preset();
        let (link, cmds) = Link::for_tests();
        a.link = Some(link);
        a.settings.llm.mode = Mode::Live;
        a.settings.llm.approve_each = false;
        a.llm.live_ok = true;
        if let DocKind::Device { origin, .. } = &mut a.docs[0].kind {
            *origin = Origin::Live { setlist: 0, index: 0 };
        }
        a.current = Some((0, 0, "One".into()));
        assert!(!ask(&mut a, Call::GetLoadedPreset).is_error);
        let r = ask(&mut a, add("Poly Thing", &[]));
        assert!(!r.is_error, "{r:?}");
        cmds.try_iter().for_each(drop);
        // The player steps to another preset: the one live tab now shows that one.
        a.current = Some((0, 1, "Two".into()));
        let two = encoded(&a, 0);
        a.llm_undo_all();
        a.llm_flip();
        assert_eq!(encoded(&a, 0), two, "the other preset was not edited");
        assert!(cmds.try_recv().is_err(), "and nothing was sent to the pedal");
        // Back on the first one, the undo goes ahead.
        a.current = Some((0, 0, "One".into()));
        a.llm_undo_all();
        assert!(cmds.try_recv().is_ok());
    }

    /// A live app on preset (0, 0) "One", the pedal link's command receiver, with live edits allowed.
    fn live_app() -> (App, std::sync::mpsc::Receiver<Cmd>) {
        let mut a = app_with_preset();
        let (link, cmds) = Link::for_tests();
        a.link = Some(link);
        a.settings.llm.mode = Mode::Live;
        a.settings.llm.approve_each = false;
        a.llm.live_ok = true;
        if let DocKind::Device { origin, .. } = &mut a.docs[0].kind {
            *origin = Origin::Live { setlist: 0, index: 0 };
        }
        a.current = Some((0, 0, "One".into()));
        (a, cmds)
    }

    #[test]
    fn a_fresh_measurement_of_this_preset_counts_for_live_edits_only_and_carries_what_was_raised_since() {
        let (mut a, _cmds) = live_app();
        let state = a.llm_pedal_state().expect("a pedal state");
        let take = serde_json::json!({"heard": {"lufs": -24.0, "peak_dbfs": -10.0},
            "pedal": {"preset": state["preset"], "slot": state["slot"], "snapshot": state["snapshot"], "known": true, "changed_during_listening": false}});
        assert!(a.llm_measured(true).is_none(), "nothing measured yet");
        *a.llm.last_take.lock().unwrap() = Some((Instant::now(), take));
        let m = a.llm_measured(true).expect("measured");
        assert_eq!(m.lufs, Some(-24.0));
        assert_eq!(m.reference_loudest_lufs, a.settings.llm.levels.target_lufs + a.settings.llm.levels.solo_db);
        assert!(a.llm_measured(false).is_none(), "a draft makes no sound");
        // The assistant raises the level by 5 dB: the measurement now stands for a louder sound.
        a.llm_note_raised(5.0);
        assert_eq!(a.llm_measured(true).unwrap().lufs, Some(-19.0));
        // Another preset loaded: the measurement is not about it.
        a.current = Some((0, 1, "Two".into()));
        assert!(a.llm_measured(true).is_none());
    }

    #[test]
    fn a_live_edit_is_refused_when_the_pedal_has_loaded_another_preset_since_the_assistant_read_it() {
        let (mut a, cmds) = live_app();
        assert!(!ask(&mut a, Call::GetLoadedPreset).is_error);
        // The player steps to another preset on the pedal; the assistant does not know.
        a.current = Some((0, 1, "Two".into()));
        let two = encoded(&a, 0);
        let r = ask(&mut a, add("Poly Thing", &[]));
        assert!(r.is_error, "{r:?}");
        assert!(r.text.contains("get_loaded_preset"), "it says to read again: {}", r.text);
        assert_eq!(encoded(&a, 0), two, "the other preset was not edited");
        assert!(cmds.try_recv().is_err(), "and nothing was sent to the pedal");
        // After reading the preset that is loaded now, the edit goes ahead.
        assert!(!ask(&mut a, Call::GetLoadedPreset).is_error);
        let r = ask(&mut a, add("Poly Thing", &[]));
        assert!(!r.is_error, "{r:?}");
        assert!(cmds.try_recv().is_ok());
    }

    /// The live tab after an assistant edit is marked as changed, as after an edit in the window, so that loading another
    /// preset is refused (`select_preset`) instead of dropping the edit; the mark goes with a full undo.
    #[test]
    fn an_assistant_edit_on_the_loaded_preset_marks_it_changed_until_undone_saved_or_reloaded() {
        use tonestrand_core::llmbridge::protocol::PresetTarget;
        let (mut a, cmds) = live_app();
        a.docs[0].dirty = false;
        let stored = encoded(&a, 0);
        assert!(!ask(&mut a, Call::GetLoadedPreset).is_error);
        assert!(!ask(&mut a, add("Poly Thing", &[])).is_error);
        assert!(a.docs[0].dirty, "marked changed");
        cmds.try_iter().for_each(drop);
        // Switching is refused and nothing is sent.
        let r = ask(&mut a, Call::SelectPreset { target: PresetTarget::Slot(2) });
        assert!(r.is_error && r.text.contains("not saved"), "{r:?}");
        assert!(cmds.try_recv().is_err());
        // The copy the pedal hands back after the edit keeps the mark.
        let blob = encoded(&a, 0);
        a.on_event(Event::Document { setlist: 0, index: 0, live: true, purpose: Purpose::Edit, blob: Some(blob.clone()) });
        assert!(a.docs[0].dirty, "still changed after the read-back");
        // Reloaded by hand, the preset starts clean.
        a.show_loaded = Some((0, 0));
        a.on_event(Event::Document { setlist: 0, index: 0, live: true, purpose: Purpose::Edit, blob: Some(stored) });
        assert!(!a.docs[0].dirty, "a reload drops the edits and the mark");
        // Undo all brings back the state before the assistant.
        assert!(!ask(&mut a, Call::GetLoadedPreset).is_error);
        let r = ask(&mut a, add("Poly Thing", &[]));
        assert!(!r.is_error, "{r:?}");
        assert!(a.docs[0].dirty);
        a.llm_undo_all();
        assert!(!a.docs[0].dirty, "nothing of the assistant's is left");
        // A preset the player had changed by hand stays marked after the undo.
        a.docs[0].dirty = true;
        assert!(!ask(&mut a, Call::GetLoadedPreset).is_error);
        let r = ask(&mut a, add("Poly Thing", &[]));
        assert!(!r.is_error, "{r:?}");
        a.llm_undo_all();
        assert!(a.docs[0].dirty, "the player's own change is still unsaved");
    }

    #[test]
    fn a_live_edit_with_no_read_first_is_refused() {
        let (mut a, cmds) = live_app();
        let r = ask(&mut a, add("Poly Thing", &[]));
        assert!(r.is_error && r.text.contains("get_loaded_preset"), "{r:?}");
        assert!(cmds.try_recv().is_err());
    }

    #[test]
    fn an_edit_waiting_for_the_player_is_not_applied_after_the_pedal_changed_preset() {
        let (mut a, cmds) = live_app();
        a.settings.llm.approve_each = true;
        assert!(!ask(&mut a, Call::GetLoadedPreset).is_error);
        let (tx, rx) = std::sync::mpsc::channel();
        a.llm_handle(Request { call: add("Poly Thing", &[]), reply: tx });
        assert!(rx.try_recv().is_err(), "the card is open, no answer yet");
        // While the card is open the pedal moves to another preset, and the assistant reads it.
        a.current = Some((0, 1, "Two".into()));
        assert!(!ask(&mut a, Call::GetLoadedPreset).is_error);
        let two = encoded(&a, 0);
        a.llm_decide(true);
        let r = rx.try_recv().expect("the assistant is answered");
        assert!(r.is_error, "{r:?}");
        assert_eq!(encoded(&a, 0), two);
        assert!(cmds.try_recv().is_err(), "nothing was sent to the pedal");
    }

    #[test]
    fn switching_the_assistant_off_only_puts_the_snapshot_back_on_the_same_preset() {
        let snapshot_sent = |cmds: &std::sync::mpsc::Receiver<Cmd>| cmds.try_iter().any(|c| matches!(c, Cmd::Snapshot(_)));
        let mut a = app_with_preset();
        let (link, cmds) = Link::for_tests();
        a.link = Some(link);
        a.current = Some((0, 0, "One".into()));
        a.llm.snap_home = Some(0);
        a.llm.snap_home_preset = a.llm_preset_id();
        // The player stepped to another preset on the pedal since: the snapshot number is about the old one.
        a.current = Some((0, 1, "Two".into()));
        a.llm_stop();
        assert!(!snapshot_sent(&cmds), "a snapshot of another preset must not be switched");
        // Still on the preset it was taken on: it goes back.
        a.llm.snap_home = Some(0);
        a.llm.snap_home_preset = Some((0, 1));
        a.llm_stop();
        assert!(snapshot_sent(&cmds));
    }

    #[test]
    fn a_raise_past_the_cap_asks_even_when_ask_each_is_off() {
        let mut a = app_with_preset();
        a.settings.llm.approve_each = false;
        let (tx, rx) = std::sync::mpsc::channel();
        a.llm_handle(Request { call: add("Poly Thing", &[("Mix", 1.0)]), reply: tx });
        assert!(rx.try_recv().is_err(), "waiting for the person");
        assert!(!a.llm.pending[0].plan.approvals.is_empty());
        assert_eq!(a.docs.len(), 1);
    }

    #[test]
    fn live_editing_needs_a_connected_pedal() {
        let mut a = app_with_preset();
        a.settings.llm.mode = Mode::Live;
        a.settings.llm.approve_each = false;
        let r = ask(&mut a, add("Poly Thing", &[]));
        assert!(r.is_error && r.text.contains("connected pedal"), "{r:?}");
        assert_eq!(a.docs.len(), 1);
    }

    #[test]
    fn a_stale_card_is_not_applied() {
        let mut a = app_with_preset();
        let (tx, rx) = std::sync::mpsc::channel();
        a.llm_handle(Request { call: add("Poly Thing", &[]), reply: tx });
        // The person edits the preset while the card is open: the plan no longer reads the same.
        if let DocKind::Device { preset, .. } = &mut a.docs[0].kind {
            preset.place_model(
                a.catalog.as_ref().unwrap(),
                0,
                1,
                a.catalog.as_ref().unwrap().number_of_symbol("TS_TestAmp").unwrap(),
                None,
            );
        }
        a.llm_decide(true);
        let r = rx.try_recv().unwrap();
        assert!(r.is_error && r.text.contains("changed while"), "{r:?}");
    }

    #[test]
    fn a_card_made_for_drafts_is_not_applied_after_the_setting_moves_to_live() {
        let mut a = app_with_preset();
        let (tx, rx) = std::sync::mpsc::channel();
        a.llm_handle(Request { call: add("Poly Thing", &[]), reply: tx });
        assert_eq!(a.llm.pending.len(), 1);
        a.settings.llm.mode = Mode::Live;
        a.llm_decide(true);
        let r = rx.try_recv().unwrap();
        assert!(r.is_error && r.text.contains("changed while"), "{r:?}");
        assert!(!a.llm.live_ok, "approving a stale card must not allow live editing");
    }

    #[test]
    fn losing_the_pedal_ends_the_session_approvals() {
        let mut a = app();
        a.llm.live_ok = true;
        a.llm.snap_ok = true;
        a.llm.snap_home = Some(2);
        a.llm_pedal_lost();
        assert!(!a.llm.live_ok && !a.llm.snap_ok && a.llm.snap_home.is_none());
        assert!(a.llm.preset_idle());
    }

    #[test]
    fn the_assistant_is_off_until_the_person_turns_it_on() {
        let app = app();
        assert!(!app.settings.llm.enabled);
        assert!(app.llm.server.is_none());
    }

    #[test]
    fn the_rig_stays_private_until_shared() {
        let mut a = app();
        a.settings.llm.rig.guitars.push(tonestrand_core::llmbridge::settings::Guitar { name: "Strat".into(), ..Default::default() });
        let r = ask(&mut a, Call::GetRig);
        assert!(!r.text.contains("Strat"));
        a.settings.llm.share_rig = true;
        assert!(ask(&mut a, Call::GetRig).text.contains("Strat"));
    }

    #[test]
    fn with_nothing_open_an_edit_or_a_draft_says_what_to_do() {
        let mut a = app();
        let r = ask(&mut a, Call::GetLoadedPreset);
        assert!(r.is_error);
        let r = ask(
            &mut a,
            Call::CreateDraft {
                name: "x".into(),
                summary: String::new(),
                blocks: vec![BlockSpec { model: "Plate".into(), ..BlockSpec::default() }],
                snapshot_names: vec![],
                tempo_bpm: None,
                unit: None,
                sources: vec![],
            },
        );
        assert!(r.is_error, "{r:?}");
        assert!(a.docs.is_empty() || a.llm.work_doc.is_none());
    }

    #[test]
    fn with_no_preset_open_a_draft_starts_from_a_saved_one_and_leaves_the_file_alone() {
        let mut a = app_with_preset();
        let dir = std::env::temp_dir().join(format!("ts-llm-lib-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Saved.hxpreset");
        let DocKind::Device { preset, .. } = &a.docs[0].kind else { unreachable!() };
        std::fs::write(&file, preset.encode()).unwrap();
        let before = std::fs::read(&file).unwrap();
        a.docs.clear();
        a.library_dir = dir.clone();
        let r = ask(
            &mut a,
            Call::CreateDraft {
                name: "x".into(),
                summary: String::new(),
                blocks: vec![BlockSpec { model: "Test Amp".into(), ..BlockSpec::default() }],
                snapshot_names: vec![],
                tempo_bpm: Some(84.0),
                unit: None,
                sources: vec![],
            },
        );
        assert!(!r.is_error, "{r:?}");
        assert!(r.text.contains("Saved"), "{}", r.text);
        assert_eq!(a.docs.len(), 1);
        assert_eq!(std::fs::read(&file).unwrap(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_draft_made_in_live_mode_says_that_reads_and_edits_still_go_to_the_pedal() {
        let mut a = app_with_preset();
        a.settings.llm.mode = Mode::Live;
        let r = ask(&mut a, draft_call(None));
        assert!(!r.is_error, "{r:?}");
        assert!(r.text.contains("live mode") && r.text.contains("not on this draft"), "{}", r.text);
        a.settings.llm.mode = Mode::Drafts;
        let r = ask(&mut a, draft_call(None));
        assert!(r.text.contains("Further edits with edit_preset apply to this draft"), "{}", r.text);
    }

    fn draft_call(unit: Option<&str>) -> Call {
        Call::CreateDraft {
            name: "x".into(),
            summary: String::new(),
            blocks: vec![BlockSpec { model: "Test Amp".into(), ..BlockSpec::default() }],
            snapshot_names: vec![],
            tempo_bpm: None,
            unit: unit.map(str::to_owned),
            sources: vec![],
        }
    }

    #[test]
    fn a_draft_for_another_unit_is_asked_for_by_name_and_is_marked_unsendable() {
        let mut a = app_with_preset();
        let r = ask(&mut a, draft_call(Some("Moog Synth")));
        assert!(r.is_error && r.text.contains("no unit called"), "{r:?}");
        // The default is the unit ToneStrand is set to: not marked.
        let r = ask(&mut a, draft_call(None));
        assert!(!r.is_error, "{r:?}");
        assert!(a.llm.foreign.is_empty());
        let r = ask(&mut a, draft_call(Some("helix floor")));
        assert!(!r.is_error, "{r:?}");
        {
            assert!(r.text.contains("cannot be sent"), "{}", r.text);
            let id = a.docs.last().unwrap().id;
            assert_eq!(a.llm.foreign.get(&id), Some(&2162689));
        }
    }

    #[test]
    fn an_edit_of_a_draft_for_another_unit_is_planned_and_applied_for_that_unit() {
        let mut a = app_with_preset();
        a.settings.llm.approve_each = false;
        let r = ask(&mut a, draft_call(Some("helix floor")));
        assert!(!r.is_error, "{r:?}");
        let id = a.docs.last().unwrap().id;
        assert_eq!(a.llm.foreign.get(&id), Some(&2162689));
        let r = ask(&mut a, add("Test Amp", &[]));
        assert!(!r.is_error && r.text.contains("\"applied\":true"), "{r:?}");
        let i = a.docs.iter().position(|d| d.id == id).unwrap();
        let DocKind::Device { preset, .. } = &a.docs[i].kind else { panic!("a device tab") };
        let unit = unit_of(&a.llm.foreign, id, preset, a.unit, false);
        assert_eq!(unit, 2162689, "the same unit is used to plan and to apply");
    }

    #[test]
    fn the_undo_records_of_a_closed_tab_are_dropped_with_the_next_edit() {
        let mut a = app_with_preset();
        a.settings.llm.approve_each = false;
        assert!(!ask(&mut a, add("Test Amp", &[])).is_error);
        assert_eq!(a.llm.batches.len(), 1);
        let draft = a.docs.last().unwrap().id;
        a.docs.retain(|d| d.id != draft);
        a.llm.work_doc = None;
        a.active = 0;
        assert!(!ask(&mut a, add("Test Amp", &[])).is_error);
        assert_eq!(a.llm.batches.len(), 1, "only the open draft keeps a record");
        assert!(a.llm.batches.iter().all(|b| a.docs.iter().any(|d| d.id == b.doc_id)));
    }

    #[test]
    fn saved_presets_are_read_only_and_only_when_allowed() {
        let mut a = app_with_preset();
        let dir = std::env::temp_dir().join(format!("ts-llm-saved-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Pneuma Lead.hxpreset");
        let DocKind::Device { preset, .. } = &a.docs[0].kind else { unreachable!() };
        std::fs::write(&file, preset.encode()).unwrap();
        let before = std::fs::read(&file).unwrap();
        a.library_dir = dir.clone();
        assert!(ask(&mut a, Call::ListSavedPresets).is_error, "off by default");
        assert!(ask(&mut a, Call::ReadSavedPreset { name: "Pneuma".into() }).is_error);
        a.settings.llm.read_saved = true;
        let list = ask(&mut a, Call::ListSavedPresets);
        assert!(list.text.contains("Pneuma Lead") && !list.text.contains(&dir.display().to_string()), "{}", list.text);
        let r = ask(&mut a, Call::ReadSavedPreset { name: "pneuma".into() });
        assert!(!r.is_error && r.text.contains("Test Amp") && !r.text.contains(&dir.display().to_string()), "{r:?}");
        assert!(ask(&mut a, Call::ReadSavedPreset { name: "nothing".into() }).is_error);
        assert_eq!(std::fs::read(&file).unwrap(), before);
        assert_eq!(a.docs.len(), 1, "reading opens no tab");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn taste_notes_are_kept_only_when_allowed_and_come_back_in_get_rig() {
        let mut a = app();
        assert!(ask(&mut a, Call::RememberTaste { note: "too dark".into() }).is_error);
        assert!(a.settings.llm.taste_notes.is_empty());
        a.settings.llm.remember_taste = true;
        assert!(!ask(&mut a, Call::RememberTaste { note: "too dark".into() }).is_error);
        assert_eq!(a.settings.llm.taste_notes, vec!["too dark".to_owned()]);
        assert!(ask(&mut a, Call::GetRig).text.contains("too dark"));
    }

    #[test]
    fn capture_search_is_off_by_default_and_needs_the_sign_in() {
        let mut a = app();
        let r = ask(&mut a, Call::SearchCaptures { query: "plexi".into(), gear: None, limit: 5 });
        assert!(r.is_error && r.text.contains("not switched on"), "{r:?}");
        assert!(ask(&mut a, Call::SuggestCapture { title: "x".into() }).is_error);
        a.settings.llm.captures = true;
        let r = ask(&mut a, Call::SearchCaptures { query: "plexi".into(), gear: None, limit: 5 });
        assert!(r.is_error && r.text.contains("not signed in"), "{r:?}");
        assert!(!a.t3k.page_open, "nothing opens without a sign-in");
    }

    #[test]
    fn listening_is_off_by_default_and_waits_for_the_click() {
        let mut a = app();
        let r = ask(&mut a, Call::Listen { test_signal: false, seconds: 5, level_dbfs: None });
        assert!(r.is_error && r.text.contains("not allowed"), "{r:?}");
        assert!(a.llm.listen_ask.is_none());
        a.settings.llm.listen = true;
        let (tx, rx) = std::sync::mpsc::channel();
        a.llm_handle(Request { call: Call::Listen { test_signal: true, seconds: 5, level_dbfs: None }, reply: tx });
        if cfg!(any(windows, target_os = "macos", feature = "linux-audio")) {
            assert!(rx.try_recv().is_err(), "nothing plays or records before the click");
            assert!(a.llm.listen_ask.is_some());
            a.llm_listen_decide_with(false, false);
            let r = rx.try_recv().unwrap();
            assert!(r.is_error && r.text.contains("declined"), "{r:?}");
        } else {
            assert!(rx.try_recv().unwrap().is_error);
        }
        assert!(a.llm.listen_ask.is_none());
    }

    #[test]
    fn switching_snapshots_needs_the_pedal_and_a_valid_snapshot_and_changes_nothing_without_a_click() {
        let mut a = app_with_preset();
        let r = ask(&mut a, Call::SelectSnapshot { snapshot: Some(0) });
        assert!(r.is_error && r.text.contains("from 1"), "{r:?}");
        let r = ask(&mut a, Call::SelectSnapshot { snapshot: Some(2) });
        assert!(r.is_error && r.text.contains("connected pedal"), "{r:?}");
        assert!(a.llm.snap_ask.is_none() && a.llm.snap_wait.is_none() && !a.llm.snap_ok);
        let r = ask(&mut a, Call::SelectSnapshot { snapshot: None });
        assert!(r.is_error, "{r:?}");
    }

    #[test]
    fn through_a_box_both_kinds_of_listening_wait_for_the_click() {
        let mut a = app();
        a.settings.llm.listen = true;
        a.link = Some(Link::for_tests().0);
        a.last_target = Some(Target::Box { host: "box.invalid".into(), token: "t".into(), label: "Box".into() });
        if cfg!(any(windows, target_os = "macos", feature = "linux-audio")) {
            let (tx, _rx) = std::sync::mpsc::channel();
            assert!(a.llm_listen_ask(true, 5, None, &tx).is_none());
            assert!(a.llm.listen_ask.is_some());
            a.llm_listen_decide_with(false, false);
            assert!(a.llm_listen_ask(false, 5, None, &tx).is_none());
            assert!(a.llm_box_target().is_some());
        }
    }

    #[test]
    fn after_the_click_a_recording_counts_down_first_and_cancel_in_the_countdown_records_nothing() {
        let mut a = app();
        let (tx, rx) = std::sync::mpsc::channel();
        a.llm_listen_begin(ListenAsk { test_signal: false, seconds: 5, level_dbfs: None, reply: tx, since: Instant::now() });
        assert!(rx.try_recv().is_err(), "nothing is recorded during the countdown");
        assert!(a.llm.listening.as_ref().unwrap().busy());
        a.llm_listen_poll();
        assert!(a.llm.listening.as_ref().unwrap().busy(), "three seconds have not passed");
        a.llm_listen_cancel();
        let r = rx.try_recv().unwrap();
        assert!(r.is_error && r.text.contains("cancelled") && r.text.contains("Nothing was recorded"), "{r:?}");
        assert!(!a.llm.listening.as_ref().unwrap().busy(), "the panel shows how it ended");
    }

    #[test]
    fn the_assistant_can_ask_for_a_quieter_sweep_but_never_a_louder_one_than_the_cap() {
        let mut a = app();
        a.settings.llm.listen = true;
        let (tx, _rx) = std::sync::mpsc::channel();
        if cfg!(any(windows, target_os = "macos", feature = "linux-audio")) {
            assert!(a.llm_listen_ask(true, 6, Some(-40.0), &tx).is_none());
            assert_eq!(a.llm.listen_ask.take().unwrap().level_dbfs, Some(-40.0));
            assert!(a.llm_listen_ask(true, 6, Some(-3.0), &tx).is_none());
            assert_eq!(a.llm.listen_ask.take().unwrap().level_dbfs, Some(-24.0), "clamped to the cap");
        }
    }

    #[test]
    fn a_sweep_is_refused_when_the_input_block_is_not_on_the_reamp_input() {
        let mut a = app();
        a.unit = 2162689; // a unit whose Input block is set by hand
        let (tx, rx) = std::sync::mpsc::channel();
        a.llm_start_sweep(ListenAsk { test_signal: true, seconds: 6, level_dbfs: None, reply: tx, since: Instant::now() });
        a.llm_input_read(Ok(Some((0, 1)))); // the guitar input
        let r = rx.try_recv().unwrap();
        assert!(r.is_error && r.text.contains("USB 3/4") && r.text.contains("Nothing was played"), "{r:?}");
        assert!(a.llm.sweep.is_none());
    }

    #[test]
    fn five_minutes_of_allowance_ends_with_its_time_the_pedal_or_another_preset() {
        let mut a = app();
        assert!(!a.llm_allowance_ok());
        a.llm_allow_five_minutes();
        assert!(!a.llm_allowance_ok(), "no pedal link and no assistant running: it does not hold");
        assert!(a.llm.allow.is_none());
    }

    fn guitarish(seconds: f64) -> Vec<f32> {
        (0..(seconds * 48_000.0) as usize)
            .map(|i| {
                let t = i as f64 / 48_000.0;
                let v: f64 = [110.0, 196.0, 247.0]
                    .iter()
                    .flat_map(|f0| (1..=30).map(move |h| (f0 * h as f64, 1.0 / h as f64 / (1.0 + (f0 * h as f64 / 2500.0).powi(2)))))
                    .filter(|(f, _)| *f < 6000.0)
                    .map(|(f, a)| a * (2.0 * std::f64::consts::PI * f * t + f).sin())
                    .sum();
                (0.1 * v) as f32
            })
            .collect()
    }

    #[test]
    fn the_tone_match_needs_a_played_measurement_and_then_a_kept_reference_answers_without_a_file() {
        let mut a = app();
        a.settings.llm.listen = true;
        let (tx, rx) = std::sync::mpsc::channel();
        if !cfg!(target_os = "android") {
            assert!(a.llm_match_ask(false, &tx).unwrap().text.contains("listen_to_pedal"));
        }
        // What `listen_to_pedal how=played` answers is kept for the comparison.
        let reference = tonestrand_core::ears::tonematch::analyse_reference(&guitarish(4.0), 48_000).unwrap();
        let answer = json!({"how": "played", "heard": serde_json::to_value(&reference.report).unwrap()});
        super::super::llm_match::remember_heard(&a.llm.heard, &answer);
        assert!(a.llm.heard.lock().unwrap().is_some());
        // No file kept: a card waits for the player, nothing is read.
        assert!(a.llm_match_ask(false, &tx).is_none());
        assert!(a.llm.match_ask.is_some() && rx.try_recv().is_err());
        a.llm_match_stop();
        assert!(rx.try_recv().unwrap().text.contains("Nothing was read"));
        // A kept reference answers at once, with the caveats.
        let (tx, _rx) = std::sync::mpsc::channel();
        a.llm.reference = Some(reference);
        *a.llm.heard.lock().unwrap() =
            serde_json::from_value::<Vec<tonestrand_core::ears::CurvePoint>>(answer["heard"]["curve"].clone()).ok().map(|c| (4.0, c));
        let r = a.llm_match_ask(false, &tx).unwrap();
        assert!(!r.is_error && r.text.contains("how_far_to_trust_it") && r.text.contains("cannot_be_matched_this_way"), "{r:?}");
    }

    #[test]
    fn variations_without_a_preset_open_are_refused_and_make_nothing() {
        let mut a = app();
        let blocks = vec![BlockSpec { model: "Plate".into(), ..BlockSpec::default() }];
        let before = a.docs.len();
        let r = ask(
            &mut a,
            Call::CreateVariations {
                name: "Lead".into(),
                summary: String::new(),
                variants: vec![("the amp".into(), blocks.clone(), vec![]), ("the drive".into(), blocks, vec![])],
                tempo_bpm: None,
                unit: None,
                sources: vec![],
            },
        );
        assert!(r.is_error, "{r:?}");
        assert_eq!(a.docs.len(), before);
    }

    #[test]
    fn switching_presets_needs_the_pedal_and_asks_nothing_without_it() {
        use tonestrand_core::llmbridge::protocol::PresetTarget;
        let mut a = app_with_preset();
        for t in [PresetTarget::List, PresetTarget::Slot(1), PresetTarget::Named("01B".into()), PresetTarget::Back] {
            let r = ask(&mut a, Call::SelectPreset { target: t });
            assert!(r.is_error && r.text.contains("connected pedal"), "{r:?}");
        }
        assert!(a.llm.preset_idle());
    }

    #[test]
    fn a_preset_is_found_by_slot_name_or_exact_name_and_never_guessed() {
        let mut a = app();
        a.unit = 2162694; // HX Stomp: banks A to C
        a.presets = ["Clean", "Lead", "Lead", "Lead Two", "Ambient", ""].iter().map(|s| s.to_string()).collect();
        assert_eq!(a.llm_resolve_preset("01B").ok(), Some(2), "slot name");
        assert_eq!(a.llm_resolve_preset(" 02a ").ok(), Some(4));
        assert_eq!(a.llm_resolve_preset("ambient").ok(), Some(5), "one exact name");
        for (text, want, slot) in [("Lead", "several presets have this name", "01C"), ("two", "no preset has exactly this name", "02A")] {
            let r = a.llm_resolve_preset(text).expect_err("not picked");
            assert!(r.is_error && r.text.contains(want) && r.text.contains(slot), "{text}: {r:?}");
        }
        let r = a.llm_resolve_preset("01D").expect_err("a Stomp has no D");
        assert!(r.text.contains("not a slot of this unit"), "{r:?}");
        assert!(a.llm_resolve_preset("07A").is_err(), "past the list");
        assert!(a.llm_resolve_preset("").is_err());
        a.unit = 2162689; // Helix: banks A to D
        assert_eq!(a.llm_resolve_preset("01D").ok(), Some(4));
    }

    #[test]
    fn an_input_block_left_on_usb_is_put_back_when_the_pedal_is_reachable_again() {
        use super::super::llm_sweep::PendingRestore;
        let mut a = app();
        a.unit = 2162694;
        let (link, cmds) = Link::for_tests();
        let sent = |cmds: &std::sync::mpsc::Receiver<Cmd>| {
            cmds.try_iter()
                .map(|c| matches!(c, Cmd::ReadInput) as u8 + 2 * matches!(c, Cmd::SetRoute { value: 1, .. }) as u8)
                .collect::<Vec<_>>()
        };
        a.llm.restore_later = Some(PendingRestore::new(0, 1, None));
        a.llm_restore_poll(); // no connection yet: nothing is sent
        assert!(sent(&cmds).is_empty());
        a.link = Some(link);
        a.llm_restore_poll(); // connected: asks what the Input block is
        assert_eq!(sent(&cmds), vec![1]);
        a.llm_input_read(Ok(Some((0, 6)))); // still on USB 5/6: set it back and read again
        assert_eq!(sent(&cmds), vec![2, 1]);
        a.llm_input_read(Ok(Some((0, 1)))); // confirmed
        assert!(a.llm.restore_later.is_none());
        assert!(a.log.iter().any(|(_, m)| m.contains("is back on Main L/R")));
        // Not on the test input any more: left alone, nothing is written.
        a.llm.restore_later = Some(PendingRestore::new(0, 1, None));
        a.llm_restore_poll();
        sent(&cmds);
        a.llm_input_read(Ok(Some((0, 1))));
        assert!(a.llm.restore_later.is_none() && sent(&cmds).is_empty());
    }

    #[test]
    fn the_tone_guide_needs_no_pedal() {
        let mut a = app();
        assert!(ask(&mut a, Call::GetToneGuide { topic: Some("muddy".into()) }).text.contains("Muddy"));
    }

    fn live_app_for_slot_tests() -> (App, std::sync::mpsc::Receiver<Cmd>) {
        let mut a = app_with_preset();
        let (link, cmds) = Link::for_tests();
        a.link = Some(link);
        if let DocKind::Device { origin, .. } = &mut a.docs[0].kind {
            *origin = Origin::Live { setlist: 0, index: 0 };
        }
        a.current = Some((0, 0, "One".into()));
        a.presets = vec!["One".into(), "Old lead".into(), "".into()];
        cmds.try_iter().for_each(drop);
        (a, cmds)
    }

    fn save(a: &mut App, slot: &str) -> (Option<Reply>, std::sync::mpsc::Receiver<Reply>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let now = a.llm_save_to_slot(slot, None, Some("New lead"), &tx);
        (now, rx)
    }

    #[test]
    fn writing_to_a_slot_is_off_by_default_and_writes_nothing() {
        let (mut a, cmds) = live_app_for_slot_tests();
        let r = ask(&mut a, Call::SaveToSlot { slot: "01B".into(), from: None, name: None });
        assert!(r.is_error && r.text.contains("not allowed"), "{r:?}");
        assert!(cmds.try_recv().is_err(), "no command was sent");
    }

    #[test]
    fn with_ask_the_slot_write_waits_for_the_click_and_makes_a_backup() {
        let (mut a, cmds) = live_app_for_slot_tests();
        a.settings.llm.slot_write = Access::Ask;
        let (now, rx) = save(&mut a, "01B");
        assert!(now.is_none() && a.llm.slot.ask.is_some());
        assert!(cmds.try_recv().is_err(), "nothing is sent before the click");
        a.llm_slot_decide(false);
        assert!(rx.try_recv().unwrap().is_error);
        assert!(cmds.try_recv().is_err());
        let (now, rx) = save(&mut a, "01B");
        assert!(now.is_none());
        a.llm_slot_decide(true);
        match cmds.try_recv().unwrap() {
            Cmd::WriteSlot { index, name, backup, .. } => {
                assert_eq!((index, name.as_str()), (1, "New lead"));
                assert!(backup.ends_with("Pedal backups"), "{backup:?}");
            }
            _ => panic!("expected a WriteSlot"),
        }
        // The pedal's list shows it: the assistant is told.
        a.presets[1] = "New lead".into();
        a.llm_slot_poll(Instant::now());
        let r = rx.try_recv().unwrap();
        assert!(!r.is_error && r.text.contains("Old lead"), "{r:?}");
        // The log says "approved" at the click and "written" only once the pedal's list shows it.
        let lines = a.llm_audit_lines();
        assert!(lines.iter().any(|l| l.contains("approved writing \"New lead\" to slot 01B")), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("shows \"New lead\" in slot 01B: written")), "{lines:?}");
        assert!(!lines.iter().any(|l| l.contains("you: wrote")), "{lines:?}");
    }

    #[test]
    fn a_slot_write_the_pedal_never_shows_is_logged_as_not_confirmed_and_an_unanswered_card_as_timed_out() {
        let (mut a, _cmds) = live_app_for_slot_tests();
        a.settings.llm.slot_write = Access::Ask;
        let (_now, rx) = save(&mut a, "01B");
        a.llm_slot_decide(true);
        a.llm_slot_poll(Instant::now() + Duration::from_secs(61));
        assert!(rx.try_recv().unwrap().is_error);
        let (_now, rx) = save(&mut a, "01B");
        a.llm_slot_poll(Instant::now() + channel::ANSWER_WAIT + Duration::from_secs(1));
        assert!(rx.try_recv().unwrap().is_error);
        let lines = a.llm_audit_lines();
        assert!(lines.iter().any(|l| l.contains("not confirmed")), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("no answer in time: writing \"New lead\"")), "{lines:?}");
    }

    #[test]
    fn with_allowed_the_slot_write_goes_out_at_once_and_a_bad_slot_never_does() {
        let (mut a, cmds) = live_app_for_slot_tests();
        a.settings.llm.slot_write = Access::Allowed;
        let (now, _rx) = save(&mut a, "99Z");
        assert!(now.unwrap().is_error);
        assert!(cmds.try_recv().is_err());
        let (now, _rx) = save(&mut a, "01C");
        assert!(now.is_none());
        assert!(matches!(cmds.try_recv().unwrap(), Cmd::WriteSlot { index: 2, .. }));
        let (now, _rx2) = save(&mut a, "01B");
        assert!(now.unwrap().text.contains("in progress"), "one write at a time");
    }

    #[test]
    fn switching_the_assistant_off_declines_a_waiting_slot_write() {
        let (mut a, cmds) = live_app_for_slot_tests();
        a.settings.llm.slot_write = Access::Ask;
        let (_, rx) = save(&mut a, "01B");
        a.llm_stop();
        assert!(rx.try_recv().unwrap().is_error);
        assert!(cmds.try_recv().is_err());
    }

    fn save_from(a: &mut App, from: &str) -> (Option<Reply>, std::sync::mpsc::Receiver<Reply>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let now = a.llm_save_to_slot("01B", Some(from), Some("Pneuma"), &tx);
        (now, rx)
    }

    #[test]
    fn a_saved_preset_in_the_library_or_the_backups_can_be_written_back_with_the_same_card() {
        let (mut a, cmds) = live_app_for_slot_tests();
        let dir = std::env::temp_dir().join(format!("tonestrand-llm-saved-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        a.library_dir = dir.clone();
        a.settings.llm.slot_write = Access::Ask;
        let DocKind::Device { preset, .. } = &a.docs[0].kind else { panic!() };
        let bytes = preset.encode_checked().unwrap();
        std::fs::write(dir.join("Pneuma.hxpreset"), &bytes).unwrap();
        // Nothing by that name anywhere: refused, nothing is sent.
        let (now, _rx) = save_from(&mut a, "Nowhere");
        assert!(now.unwrap().is_error);
        // One library preset: the same card as for a draft, and nothing is sent before the click.
        let (now, _rx) = save_from(&mut a, "pneuma");
        assert!(now.is_none() && a.llm.slot.ask.as_ref().is_some_and(|k| k.source_text().contains("library preset")));
        assert!(cmds.try_recv().is_err());
        a.llm_slot_decide(true);
        assert!(matches!(cmds.try_recv().unwrap(), Cmd::WriteSlot { index: 1, ref name, .. } if name == "Pneuma"));
        a.llm.slot.wait = None;
        // A backup with the same name too: two matches are listed, none is chosen.
        let backups = a.backup_dir();
        std::fs::create_dir_all(&backups).unwrap();
        let DocKind::Device { preset: other, .. } = &a.docs[0].kind else { panic!() };
        let mut other = other.clone();
        other.set_value(0, 0, 0, tonestrand_core::msgpack::Value::F32(0.9));
        std::fs::write(backups.join("42B Pneuma - before overwrite 20261226-2200.hxpreset"), other.encode_checked().unwrap()).unwrap();
        std::fs::write(backups.join("42B Pneuma - before overwrite 20261226-2200.hxpreset.name"), b"Pneuma").ok();
        let (now, _rx) = save_from(&mut a, "Pneuma");
        let r = now.unwrap();
        assert!(
            r.is_error
                && r.text.contains("fits 2 different presets")
                && r.text.contains("before overwrite")
                && r.text.contains("Do not pick one yourself"),
            "{r:?}"
        );
        assert!(cmds.try_recv().is_err());
        // Its exact file name picks one.
        let (now, _rx) = save_from(&mut a, "42B Pneuma - before overwrite 20261226-2200");
        assert!(now.is_none() && a.llm.slot.ask.as_ref().is_some_and(|k| k.source_text().contains("pedal backup")));
    }

    #[test]
    fn a_name_that_is_also_the_loaded_presets_name_writes_the_saved_copy_not_the_edited_loaded_one() {
        let (mut a, cmds) = live_app_for_slot_tests();
        let dir = std::env::temp_dir().join(format!("tonestrand-llm-same-name-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        a.library_dir = dir.clone();
        a.settings.llm.slot_write = Access::Allowed;
        // The saved copy, then the loaded preset with the same name and an edit the saved copy does not have.
        let DocKind::Device { preset, .. } = &a.docs[0].kind else { panic!() };
        let saved = preset.encode_checked().unwrap();
        std::fs::write(dir.join("Pneuma.hxpreset"), &saved).unwrap();
        a.docs[0].name = "Pneuma".into();
        a.docs[0].title = "Pneuma".into();
        let DocKind::Device { preset, .. } = &mut a.docs[0].kind else { panic!() };
        preset.set_value(0, 0, 0, tonestrand_core::msgpack::Value::F32(0.9));
        let edited = preset.encode_checked().unwrap();
        assert_ne!(saved, edited);
        let (now, _rx) = save_from(&mut a, "Pneuma");
        assert!(now.is_none(), "{now:?}");
        match cmds.try_recv().unwrap() {
            Cmd::WriteSlot { doc, .. } => assert_eq!(doc, saved, "the saved copy was written, not the loaded preset's edits"),
            _ => panic!("expected a WriteSlot"),
        }
        // 'from' left out still means the loaded preset as it is now.
        a.llm.slot.wait = None;
        let (tx, _rx2) = std::sync::mpsc::channel();
        assert!(a.llm_save_to_slot("01C", None, None, &tx).is_none());
        match cmds.try_recv().unwrap() {
            Cmd::WriteSlot { doc, .. } => assert_eq!(doc, edited),
            _ => panic!("expected a WriteSlot"),
        }
    }

    #[test]
    fn a_name_that_fits_an_open_tab_and_a_saved_copy_is_not_picked_and_the_card_says_what_it_writes() {
        let (mut a, cmds) = live_app_for_slot_tests();
        let dir = std::env::temp_dir().join(format!("tonestrand-llm-tab-or-file-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        a.library_dir = dir.clone();
        a.settings.llm.slot_write = Access::Ask;
        let DocKind::Device { preset, .. } = &a.docs[0].kind else { panic!() };
        let bytes = preset.encode_checked().unwrap();
        let file = dir.join("Pneuma.hxpreset");
        std::fs::write(&file, &bytes).unwrap();
        // The library file is also open in a tab of its own (and edited).
        let tab = Doc::new(
            "Pneuma",
            "Pneuma",
            Some(file),
            DocKind::Device { preset: DevicePreset::parse(&bytes).unwrap(), origin: Origin::File },
            false,
        );
        a.docs.push(tab);
        let (now, _rx) = save_from(&mut a, "Pneuma");
        let r = now.unwrap();
        assert!(
            r.is_error
                && r.text.contains("different presets (open tabs and saved ones)")
                && r.text.contains("Pneuma (tab 2)")
                && r.text.contains("Library/Pneuma"),
            "{r:?}"
        );
        assert!(cmds.try_recv().is_err(), "nothing was written");
        // With no saved copy of that name, the tab is the answer and the card says it is a tab with its changes.
        std::fs::remove_file(dir.join("Pneuma.hxpreset")).unwrap();
        let (now, _rx) = save_from(&mut a, "Pneuma");
        assert!(now.is_none());
        let src = a.llm.slot.ask.as_ref().unwrap().source_text().to_owned();
        assert!(src.contains("open tab of a file") && src.contains("unsaved changes"), "{src}");
        // The loaded preset says what it is too.
        a.llm.slot.ask = None;
        let (tx, _rx2) = std::sync::mpsc::channel();
        assert!(a.llm_save_to_slot("01C", None, None, &tx).is_none());
        assert!(
            a.llm.slot.ask.as_ref().unwrap().source_text().contains("not yet saved on the pedal")
                || a.llm.slot.ask.as_ref().unwrap().source_text().contains("the preset loaded on the pedal")
        );
    }

    fn two_presets_that_differ() -> (Vec<u8>, Vec<u8>) {
        let a = app_with_preset();
        let DocKind::Device { preset, .. } = &a.docs[0].kind else { panic!() };
        let one = preset.encode_checked().unwrap();
        let mut p = preset.clone();
        p.set_value(0, 0, 0, tonestrand_core::msgpack::Value::F32(0.9));
        (one, p.encode_checked().unwrap())
    }

    fn lib_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tonestrand-llm-{tag}-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn two_saved_presets_with_one_name_in_different_folders_or_one_folder_are_listed_with_ids_and_the_id_picks() {
        let (mut a, cmds) = live_app_for_slot_tests();
        let dir = lib_dir("same-name");
        a.library_dir = dir.clone();
        a.settings.llm.slot_write = Access::Ask;
        a.settings.llm.read_saved = true;
        let (one, two) = two_presets_that_differ();
        std::fs::create_dir_all(dir.join("Old")).unwrap();
        std::fs::create_dir_all(dir.join("New")).unwrap();
        std::fs::write(dir.join("Old/42B Pneuma.hxpreset"), &one).unwrap();
        std::fs::write(dir.join("New/42B Pneuma.hxpreset"), &two).unwrap();
        // The same name from two files in the same folder (the name kept next to each file is the same).
        std::fs::write(dir.join("x1.hxpreset"), &one).unwrap();
        std::fs::write(dir.join("x2.hxpreset"), &two).unwrap();
        std::fs::write(dir.join("x1.hxpreset.name"), b"Twin").unwrap();
        std::fs::write(dir.join("x2.hxpreset.name"), b"Twin").unwrap();
        // The list gives every one its own "from".
        let list = ask(&mut a, Call::ListSavedPresets).text;
        for id in ["Library/Old/42B Pneuma", "Library/New/42B Pneuma", "Library/x1", "Library/x2"] {
            assert!(list.contains(id), "{id} in {list}");
        }
        // A name that fits two different presets is not picked: both come back, nothing is sent.
        for name in ["42B Pneuma", "Twin"] {
            let (now, _rx) = save_from(&mut a, name);
            let r = now.unwrap();
            assert!(r.is_error && r.text.contains("Do not pick one yourself") && r.text.contains("Library/"), "{r:?}");
            assert!(cmds.try_recv().is_err());
            let r = ask(&mut a, Call::ReadSavedPreset { name: name.into() });
            assert!(r.is_error && r.text.contains("Do not pick one yourself"), "{r:?}");
        }
        // The id picks exactly one, in the read tool and in the slot tool, and the card says which.
        assert!(!ask(&mut a, Call::ReadSavedPreset { name: "Library/New/42B Pneuma".into() }).is_error);
        let (now, _rx) = save_from(&mut a, "Library/New/42B Pneuma");
        assert!(now.is_none(), "{now:?}");
        assert!(a.llm.slot.ask.as_ref().unwrap().source_text().contains("Library/New/42B Pneuma"));
        a.llm_slot_decide(true);
        match cmds.try_recv().unwrap() {
            Cmd::WriteSlot { doc, .. } => assert_eq!(doc, two),
            _ => panic!("expected a WriteSlot"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn copies_of_one_name_that_are_the_same_preset_need_no_choice() {
        let (mut a, cmds) = live_app_for_slot_tests();
        let dir = lib_dir("identical");
        a.library_dir = dir.clone();
        a.settings.llm.slot_write = Access::Ask;
        let (one, _) = two_presets_that_differ();
        std::fs::create_dir_all(dir.join("Copy")).unwrap();
        std::fs::write(dir.join("Pneuma.hxpreset"), &one).unwrap();
        std::fs::write(dir.join("Copy/Pneuma.hxpreset"), &one).unwrap();
        let (now, _rx) = save_from(&mut a, "Pneuma");
        assert!(now.is_none(), "{now:?}");
        let src = a.llm.slot.ask.as_ref().unwrap().source_text().to_owned();
        assert!(src.contains("are the same preset"), "{src}");
        a.llm_slot_decide(true);
        assert!(matches!(cmds.try_recv().unwrap(), Cmd::WriteSlot { .. }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_tabs_with_one_title_are_told_apart_by_their_place_in_the_tab_bar() {
        let (mut a, cmds) = live_app_for_slot_tests();
        a.library_dir = lib_dir("tabs");
        a.settings.llm.slot_write = Access::Ask;
        let (one, two) = two_presets_that_differ();
        for bytes in [&one, &two] {
            let tab = Doc::new(
                "Pneuma",
                "Pneuma",
                None,
                DocKind::Device { preset: DevicePreset::parse(bytes).unwrap(), origin: Origin::File },
                false,
            );
            a.docs.push(tab);
        }
        let (now, _rx) = save_from(&mut a, "Pneuma");
        let r = now.unwrap();
        assert!(r.is_error && r.text.contains("Pneuma (tab 2)") && r.text.contains("Pneuma (tab 3)"), "{r:?}");
        assert!(cmds.try_recv().is_err());
        let (now, _rx) = save_from(&mut a, "Pneuma (tab 3)");
        assert!(now.is_none(), "{now:?}");
        a.llm_slot_decide(true);
        match cmds.try_recv().unwrap() {
            Cmd::WriteSlot { doc, .. } => assert_eq!(doc, two),
            _ => panic!("expected a WriteSlot"),
        }
    }

    fn app_with_library() -> App {
        let mut a = app_with_preset();
        let dir = std::env::temp_dir().join(format!("tonestrand-llm-hlx-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        a.library_dir = dir;
        a
    }

    #[test]
    fn hlx_files_are_off_by_default_and_nothing_is_read_or_written() {
        let mut a = app_with_library();
        std::fs::write(a.library_dir.join("Mine.hlx"), b"{}").unwrap();
        for call in [Call::ListHlxFiles, Call::OpenHlx { name: "Mine".into() }, Call::SaveHlx { from: None, name: Some("X".into()) }] {
            let r = ask(&mut a, call);
            assert!(r.is_error && r.text.contains("not allowed"), "{r:?}");
        }
        assert!(!a.library_dir.join(super::super::llm_hlx::ASSISTANT_FOLDER).exists());
    }

    #[test]
    fn a_hlx_is_a_new_file_in_the_assistant_folder_and_never_overwrites() {
        let mut a = app_with_library();
        a.settings.llm.hlx_files = Access::Allowed;
        let json = crate::hlx::blank_for("T", 2162694);
        let (tx, rx) = std::sync::mpsc::channel();
        for _ in 0..2 {
            assert!(a.llm_hlx_queue(&json, vec![], "Evil name", &tx).is_none());
            assert!(!rx.try_recv().unwrap().is_error);
        }
        let dir = a.library_dir.join(super::super::llm_hlx::ASSISTANT_FOLDER);
        let mut names: Vec<String> =
            std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, vec!["Evil name 2.hlx", "Evil name.hlx"], "a second save adds a number");
        let list = ask(&mut a, Call::ListHlxFiles);
        assert!(list.text.contains("Evil name 2") && !list.text.contains(dir.to_string_lossy().as_ref()), "{list:?}");
        assert!(ask(&mut a, Call::OpenHlx { name: "nope".into() }).is_error);
    }

    #[test]
    fn with_ask_a_hlx_waits_for_the_click() {
        let mut a = app_with_library();
        a.settings.llm.hlx_files = Access::Ask;
        let json = crate::hlx::blank_for("T", 2162694);
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(a.llm_hlx_queue(&json, vec![], "Waits", &tx).is_none());
        assert!(!a.library_dir.join(super::super::llm_hlx::ASSISTANT_FOLDER).exists(), "nothing written before the click");
        a.llm_hlx_decide(false);
        assert!(rx.try_recv().unwrap().is_error);
        assert!(a.llm_hlx_queue(&json, vec![], "Waits", &tx).is_none());
        a.llm_hlx_decide(true);
        assert!(!rx.try_recv().unwrap().is_error);
        assert!(a.library_dir.join(super::super::llm_hlx::ASSISTANT_FOLDER).join("Waits.hlx").exists());
    }

    #[test]
    fn a_hlx_whose_name_was_taken_while_the_card_was_open_gets_another_name() {
        let mut a = app_with_library();
        a.settings.llm.hlx_files = Access::Ask;
        let json = crate::hlx::blank_for("T", 2162694);
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(a.llm_hlx_queue(&json, vec![], "Taken", &tx).is_none());
        let dir = a.library_dir.join(super::super::llm_hlx::ASSISTANT_FOLDER);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Taken.hlx"), "the player's own file").unwrap();
        a.llm_hlx_decide(true);
        assert!(!rx.try_recv().unwrap().is_error);
        assert_eq!(std::fs::read_to_string(dir.join("Taken.hlx")).unwrap(), "the player's own file", "not replaced");
        assert!(dir.join("Taken 2.hlx").exists());
    }

    fn assign_edit() -> Call {
        Call::Edit {
            summary: "pedal".into(),
            ops: vec![Op::AssignExp { slot: 0, param: "Drive".into(), cab: false, exp: 1, min: None, max: None }],
            sources: Vec::new(),
        }
    }

    /// The test preset with a table of assignments (a made-up document has none) big enough for any unit.
    fn app_with_assignment_table() -> App {
        let mut a = app_with_preset();
        if let DocKind::Device { preset, .. } = &mut a.docs[0].kind {
            if let Some(t) = preset.tone.get_mut(4) {
                *t = tonestrand_core::msgpack::Value::Array(
                    (0..24).map(|_| tonestrand_core::msgpack::Value::Nil).collect(),
                    tonestrand_core::msgpack::AUTO,
                );
            }
        }
        a
    }

    fn midi_cc_edit() -> Call {
        Call::Edit { summary: "midi".into(), ops: vec![Op::OnOffCc { slot: 0, cc: Some(102) }], sources: Vec::new() }
    }

    #[test]
    fn a_blocks_midi_cc_is_off_by_default_and_ask_waits_for_the_click_even_without_ask_before_each_change() {
        let mut a = app_with_assignment_table();
        a.settings.llm.approve_each = false;
        assert_eq!(a.settings.llm.midi_cc, Access::Off, "off until the player chooses");
        let r = ask(&mut a, midi_cc_edit());
        assert!(r.is_error && r.text.contains("not allowed") && r.text.contains("MIDI CC"), "{r:?}");
        assert!(a.llm.pending.is_empty() && a.docs.len() == 1, "nothing planned, no draft made");
        // The expression pedal setting is a different ability: allowing it does not allow this.
        a.settings.llm.controllers = Access::Allowed;
        assert!(ask(&mut a, midi_cc_edit()).is_error);
        a.settings.llm.midi_cc = Access::Ask;
        let (tx, rx) = std::sync::mpsc::channel();
        a.llm_handle(Request { call: midi_cc_edit(), reply: tx });
        assert!(rx.try_recv().is_err(), "no answer yet");
        assert_eq!(a.llm.pending.len(), 1, "the card waits for the click");
        // The setting goes back to Off while the card is open: the click applies nothing.
        a.settings.llm.midi_cc = Access::Off;
        a.llm_decide(true);
        let r = rx.try_recv().unwrap();
        assert!(r.is_error && r.text.contains("not allowed"), "{r:?}");
        assert_eq!(a.docs.len(), 1);
    }

    #[test]
    fn expression_pedals_are_off_by_default_and_ask_waits_for_the_click_even_without_ask_before_each_change() {
        let mut a = app_with_preset();
        a.settings.llm.approve_each = false;
        let r = ask(&mut a, assign_edit());
        assert!(r.is_error && r.text.contains("not allowed"), "{r:?}");
        assert!(a.llm.pending.is_empty() && a.docs.len() == 1, "nothing planned, no draft made");
        a.settings.llm.controllers = Access::Ask;
        let (tx, rx) = std::sync::mpsc::channel();
        a.llm_handle(Request { call: assign_edit(), reply: tx });
        assert!(rx.try_recv().is_err(), "no answer yet");
        assert_eq!(a.llm.pending.len(), 1, "the card waits for the click");
        // The setting goes back to Off while the card is open: the click applies nothing.
        a.settings.llm.controllers = Access::Off;
        a.llm_decide(true);
        let r = rx.try_recv().unwrap();
        assert!(r.is_error && r.text.contains("not allowed"), "{r:?}");
        assert_eq!(a.docs.len(), 1);
    }

    #[test]
    fn a_snapshots_own_settings_on_the_pedal_are_off_by_default_and_drafts_are_not_affected() {
        let mut a = app_with_preset();
        let (link, _cmds) = Link::for_tests();
        a.link = Some(link);
        a.settings.llm.mode = Mode::Live;
        a.settings.llm.approve_each = false;
        a.llm.live_ok = true;
        if let DocKind::Device { origin, preset } = &mut a.docs[0].kind {
            *origin = Origin::Live { setlist: 0, index: 0 };
            *preset = preset.clone().with_snapshots_for_tests(2);
        }
        a.current = Some((0, 0, "One".into()));
        assert!(!ask(&mut a, Call::GetLoadedPreset).is_error);
        let snap = || Call::Edit {
            summary: "snap".into(),
            ops: vec![Op::SnapshotOn { snapshot: 1, slot: 0, enabled: false }],
            sources: Vec::new(),
        };
        let r = ask(&mut a, snap());
        assert!(r.is_error && r.text.contains("not allowed") && r.text.contains("draft"), "{r:?}");
        a.settings.llm.snapshot_edits = Access::Ask;
        let (tx, rx) = std::sync::mpsc::channel();
        a.llm_handle(Request { call: snap(), reply: tx });
        let early = rx.try_recv();
        assert!(early.is_err() && a.llm.pending.len() == 1, "waits for the click even with live editing allowed: {early:?}");
        // In a draft the setting does not matter.
        a.llm.pending.clear();
        a.settings.llm.mode = Mode::Drafts;
        a.settings.llm.snapshot_edits = Access::Off;
        let r = ask(&mut a, snap());
        assert!(!r.text.contains("not allowed"), "{r:?}");
    }

    fn live_with_draft() -> (App, std::sync::mpsc::Receiver<Cmd>) {
        let mut a = app_with_preset();
        let (link, cmds) = Link::for_tests();
        a.link = Some(link);
        if let DocKind::Device { origin, .. } = &mut a.docs[0].kind {
            *origin = Origin::Live { setlist: 0, index: 0 };
        }
        a.docs[0].dirty = false;
        a.current = Some((0, 0, "One".into()));
        // A draft tab, as the assistant makes them.
        let preset = match &a.docs[0].kind {
            DocKind::Device { preset, .. } => preset.clone(),
            _ => unreachable!(),
        };
        a.push_llm_draft(preset, "Lead idea");
        a.docs.last_mut().unwrap().dirty = false;
        cmds.try_iter().for_each(drop);
        (a, cmds)
    }

    #[test]
    fn trying_a_draft_on_the_pedal_is_off_by_default_waits_for_the_click_and_never_loses_unsaved_changes() {
        let (mut a, cmds) = live_with_draft();
        let r = ask(&mut a, Call::Audition { from: "Lead idea".into() });
        assert!(r.is_error && r.text.contains("not allowed"), "{r:?}");
        a.settings.llm.audition = Access::Ask;
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(a.llm_audition("Lead idea", &tx).is_none());
        assert!(a.llm.audition.ask.is_some() && cmds.try_recv().is_err(), "nothing is sent before the click");
        a.llm_audition_decide(false);
        assert!(rx.try_recv().unwrap().is_error && cmds.try_recv().is_err());
        assert!(a.llm_audition("Lead idea", &tx).is_none());
        a.llm_audition_decide(true);
        assert!(matches!(cmds.try_recv().unwrap(), Cmd::Audition { .. }));
        assert!(!rx.try_recv().unwrap().is_error);
        assert_eq!(a.llm.preset.home_slot(), Some(0), "the player's own preset can be brought back");
        // Unsaved changes in the loaded preset: refused, nothing sent.
        a.docs[0].dirty = true;
        let r = a.llm_audition("Lead idea", &tx).unwrap();
        assert!(r.is_error && r.text.contains("not saved"), "{r:?}");
        assert!(cmds.try_recv().is_err());
        // An unknown draft is refused.
        a.docs[0].dirty = false;
        assert!(a.llm_audition("nothing", &tx).unwrap().is_error);
    }

    #[test]
    fn with_allowed_a_draft_is_loaded_at_once() {
        let (mut a, cmds) = live_with_draft();
        a.settings.llm.audition = Access::Allowed;
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(a.llm_audition("Lead idea", &tx).is_none());
        assert!(matches!(cmds.try_recv().unwrap(), Cmd::Audition { .. }));
        assert!(!rx.try_recv().unwrap().is_error);
    }

    #[test]
    fn taking_a_knob_off_a_midi_cc_follows_the_midi_setting() {
        assert!(is_midi_cc_op(&Op::AssignCc { slot: 0, param: "Drive".into(), cab: false, cc: 11, min: None, max: None }));
        assert!(is_midi_cc_op(&Op::UnassignCc { slot: 0, param: "Drive".into(), cab: false }));
        assert!(!is_controller_op(&Op::UnassignCc { slot: 0, param: "Drive".into(), cab: false }));
    }

    #[test]
    fn a_live_knob_cc_is_answered_only_when_the_pedal_confirms_or_says_what_it_holds() {
        let mut a = app_with_assignment_table();
        let (tx, rx) = std::sync::mpsc::channel();
        // Confirmed: the assistant hears the answer when the pedal's read-back says so.
        a.llm.knob_cc_sent = true;
        assert!(a.llm_answer_or_wait(Reply::ok("applied"), &tx).is_none());
        assert!(rx.try_recv().is_err(), "nothing is said before the pedal has answered");
        a.on_event(Event::Done("Knob on MIDI CC, number and range checked on the pedal".into()));
        assert_eq!(rx.try_recv().unwrap().text, "applied");
        // Not kept: the assistant is told what the pedal holds, as an error.
        a.llm.knob_cc_sent = true;
        assert!(a.llm_answer_or_wait(Reply::ok("applied"), &tx).is_none());
        a.on_event(Event::Error("The pedal did not keep the MIDI assignment as asked: it holds CC 1 from -15.0 to 15.0.".into()));
        let r = rx.try_recv().unwrap();
        assert!(r.is_error && r.text.contains("NOT confirmed") && r.text.contains("holds CC 1"), "{r:?}");
        // No answer from the pedal at all: the assistant is not left waiting.
        a.llm.knob_cc_sent = true;
        assert!(a.llm_answer_or_wait(Reply::ok("applied"), &tx).is_none());
        a.llm_knob_cc_poll(Instant::now() + Duration::from_secs(31));
        assert!(rx.try_recv().unwrap().is_error);
        // Any other edit is answered at once.
        assert!(a.llm_answer_or_wait(Reply::ok("applied"), &tx).is_some());
    }
}
