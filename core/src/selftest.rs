//! A careful self-test of every pedal operation the app uses, for the hidden
//! Tests page. It backs up first, works only on one preset slot and one IR slot
//! the person picks, checks each step by reading back, and always puts both
//! slots (and the loaded preset) back the way they were, checking that too.

use std::path::PathBuf;

use crate::device::{sanitize, Event};
use crate::devpreset::DevicePreset;
use crate::proto::slot_label;
use crate::session::{Session, SessionError, IR_AUDIO_BYTES};

#[derive(Clone, Debug)]
pub struct Plan {
    pub setlist: i64,
    /// The preset slot to test writes on (never the loaded one).
    pub preset_slot: i64,
    /// The User IR slot to test writes on (from 0).
    pub ir_slot: i64,
    pub folder: PathBuf,
    /// Write, rename and restore the preset slot.
    pub preset_writes: bool,
    /// Change one knob of the loaded preset to the value it already has, put one block's on/off on a MIDI CC and take it off
    /// again (both in the edit buffer only), and reload the preset.
    pub live_edit: bool,
    /// Write, rename and restore the IR slot.
    pub ir_writes: bool,
}

const TEST_NAME: &str = "RS SELFTEST";
const TEST_NAME_2: &str = "RS SELFTEST 2";
const TEST_IR_NAME: &str = "RS SELFTEST IR";
const TEST_IR_NAME_2: &str = "RS SELFTEST IR 2";

struct Run<'a> {
    send: &'a dyn Fn(Event),
    failures: usize,
    /// The link to the pedal dropped: nothing more is sent (more writes can leave the pedal stuck).
    lost: bool,
    /// A group of tests was cut short: the run is not a clean one, even with no failed step.
    cut_short: bool,
}

/// Why a step failed: the words for the report, and whether the connection itself is gone (not just a refused step).
struct StepErr {
    msg: String,
    lost: bool,
}

impl std::fmt::Display for StepErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.msg)
    }
}

impl From<String> for StepErr {
    fn from(msg: String) -> Self {
        StepErr { msg, lost: false }
    }
}

impl From<&str> for StepErr {
    fn from(msg: &str) -> Self {
        StepErr { msg: msg.into(), lost: false }
    }
}

/// The kind of the error says whether the link is gone (`SessionError::is_link_lost`), not its words.
impl From<SessionError> for StepErr {
    fn from(e: SessionError) -> Self {
        StepErr { lost: e.is_link_lost(), msg: e.to_string() }
    }
}

impl Run<'_> {
    /// A step whose failure is a check or a file problem, never a lost link.
    fn step(&mut self, name: &str, r: Result<String, String>) -> bool {
        self.record(name, r.map_err(StepErr::from))
    }
    /// A step that asked the pedal: a failure of the link stops the self-test.
    fn step_pedal(&mut self, name: &str, r: Result<String, SessionError>) -> bool {
        self.record(name, r.map_err(StepErr::from))
    }
    /// A step with a mixed result (see `StepErr`).
    fn step_with(&mut self, name: &str, r: Result<String, StepErr>) -> bool {
        self.record(name, r)
    }
    fn record(&mut self, name: &str, r: Result<String, StepErr>) -> bool {
        match r {
            Ok(detail) => {
                (self.send)(Event::TestStep { name: name.into(), ok: Some(true), detail });
                true
            }
            Err(e) => {
                self.failures += 1;
                if e.lost {
                    self.lost = true;
                }
                (self.send)(Event::TestStep { name: name.into(), ok: Some(false), detail: e.msg });
                false
            }
        }
    }
    fn info(&self, name: &str, detail: impl Into<String>) {
        (self.send)(Event::TestStep { name: name.into(), ok: None, detail: detail.into() });
    }
    fn busy(&self, what: &str) {
        (self.send)(Event::Busy(format!("Self-test: {what}...")));
    }
}

fn canon(b: &[u8]) -> Result<Vec<u8>, String> {
    DevicePreset::parse(b).map(|d| d.encode())
}

/// A made-up IR to write: an impulse with a short decaying tail (deterministic).
fn test_ir() -> Vec<u8> {
    let mut seed: u32 = 0x1234_5678;
    let mut out = Vec::with_capacity(IR_AUDIO_BYTES);
    for i in 0..IR_AUDIO_BYTES / 4 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let noise = (seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0;
        let v = if i == 0 {
            0.9
        } else if i == 2047 {
            0.0
        } else {
            noise * 0.3 * (-(i as f32) / 180.0).exp()
        };
        out.extend(v.to_le_bytes());
    }
    out
}

fn same_names(a: &[String], b: &[String]) -> Result<String, String> {
    let diffs: Vec<String> = a
        .iter()
        .zip(b.iter())
        .enumerate()
        .filter(|(_, (x, y))| x != y)
        .map(|(i, (x, y))| format!("{}: \"{x}\" -> \"{y}\"", slot_label(i)))
        .collect();
    if a.len() != b.len() {
        return Err(format!("the list had {} names, now {}", a.len(), b.len()));
    }
    if diffs.is_empty() {
        Ok(format!("all {} names as before", a.len()))
    } else {
        Err(diffs.join("; "))
    }
}

/// Shared state of one self-test: the session, the report, the plan and the slot under test.
struct Ctx<'a> {
    s: &'a mut Session,
    r: Run<'a>,
    plan: Plan,
    sl: i64,
    ps: i64,
    label: String,
}

/// What the backup phase found out: the preset loaded at the start and the names in the setlist.
struct Backed {
    start: (i64, i64, String),
    names: Vec<String>,
}

type IrList = Vec<(i64, String)>;
type IrBackup = (String, Vec<u8>);

pub fn run(s: &mut Session, plan: Plan, send: &dyn Fn(Event)) {
    let (sl, ps) = (plan.setlist, plan.preset_slot);
    let label = slot_label(ps.max(0) as usize);
    let mut t = Ctx { s, r: Run { send, failures: 0, lost: false, cut_short: false }, plan, sl, ps, label };
    t.announce();
    let Some(Backed { start, names }) = t.back_up() else { return finish(&mut t.r) };
    let Some(original) = t.read_test_slot() else { return finish(&mut t.r) };
    let original_name = names.get(ps as usize).cloned().unwrap_or_default();
    t.check_original(&original);
    let Some((irs_before, ir_original)) = t.read_irs() else { return finish(&mut t.r) };
    t.download_other_ir(&irs_before);
    if t.plan.live_edit {
        t.live_edit(&start);
    }
    if t.r.lost {
        return stop_lost(&mut t.r, &t.plan);
    }
    if t.plan.preset_writes && !t.preset_writes(&original, &original_name) {
        return stop_lost(&mut t.r, &t.plan);
    }
    if !t.ir_writes(&irs_before, &ir_original) {
        return stop_lost(&mut t.r, &t.plan);
    }
    t.final_state(&names, &start);
    // Only after a clean run: an interrupted run's backup may be the only copy of what it changed.
    if t.r.failures == 0 && !t.r.lost && !t.r.cut_short {
        clear_old_runs(&t.r, &t.plan);
    }
    finish(&mut t.r);
}

/// Move this self-test's older run folders to the Recycle Bin, keeping the newest few. Never changes the result.
fn clear_old_runs(r: &Run, plan: &Plan) {
    let (gone, failed) =
        crate::device::prune_self_test_runs(&plan.folder, crate::files::HAS_RECYCLE_BIN, &crate::files::recycle_folder_automatic);
    let name = "Old self-test backups";
    if gone > 0 {
        r.info(name, format!("{gone} moved to the Recycle Bin (the last {} runs are kept)", crate::device::SELF_TEST_RUNS_KEPT));
    }
    if let Some(why) = failed.first() {
        r.info(name, format!("{} could not be moved and stay: {why}", failed.len()));
    }
}

impl Ctx<'_> {
    /// Say what the test is about to do.
    fn announce(&self) {
        let (sl, label) = (self.sl, &self.label);
        self.r.info(
            "Plan",
            format!(
                "Setlist {}, preset slot {label}, IR slot {}. Writes: presets {}, live edit {}, IRs {}. Backups in {}.",
                sl + 1,
                self.plan.ir_slot + 1,
                yes(self.plan.preset_writes),
                yes(self.plan.live_edit),
                yes(self.plan.ir_writes),
                self.plan.folder.display()
            ),
        );
    }

    /// Read the loaded preset and back up the whole setlist; None when nothing safe can be done.
    fn back_up(&mut self) -> Option<Backed> {
        let (sl, ps) = (self.sl, self.ps);
        let label = self.label.clone();
        self.r.busy("backing up");
        if let Err(e) = std::fs::create_dir_all(&self.plan.folder) {
            self.r.step("Backup folder", Err(format!("can't make it: {e}")));
            return None;
        }
        let start = match self.s.preset_info() {
            // Some units report no setlist (-1): it is the first one. Without a preset number nothing is safe to touch.
            Ok((_, ps, _)) if ps < 0 => {
                self.r.step("Read the loaded preset", Err("the pedal did not say which preset is loaded".into()));
                return None;
            }
            Ok((sl, ps, name)) => (sl.max(0), ps, name),
            Err(e) => {
                self.r.step_pedal("Read the loaded preset", Err(e));
                return None;
            }
        };
        self.r.step(
            "Read the loaded preset",
            Ok(format!("{} \"{}\" (setlist {})", slot_label(start.1.max(0) as usize), start.2, start.0 + 1)),
        );
        if start.0 == sl && start.1 == ps && (self.plan.preset_writes) {
            self.r.step("Safety", Err(format!("{label} is the loaded preset; pick another slot so the pedal's sound isn't touched")));
            return None;
        }
        let names = match self.s.presets(sl) {
            Ok(n) => n,
            Err(e) => {
                self.r.step_pedal("Read the preset list", Err(e));
                return None;
            }
        };
        self.r.step("Read the preset list", Ok(format!("{} slots", names.len())));
        // Back up the whole setlist, so anything can be put back by hand too.
        let mut saved = 0;
        let mut backup_ok = true;
        for (i, n) in names.iter().enumerate() {
            self.r.busy(&format!("backing up {}/{}", i + 1, names.len()));
            match self.s.fetch_slot(sl, i as i64) {
                Ok(Some(blob)) => {
                    let file = self.plan.folder.join(format!("{} {}.hxpreset", slot_label(i), sanitize(n)));
                    if crate::files::write_atomic(&file, &blob).is_ok() {
                        let _ = crate::files::write_name_sidecar(&file, n);
                        saved += 1;
                    } else {
                        backup_ok = false;
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    backup_ok = false;
                    self.r.info("Backup", format!("{} could not be read: {e}", slot_label(i)));
                }
            }
        }
        if !self.r.step(
            "Back up the setlist",
            if backup_ok { Ok(format!("{saved} presets saved")) } else { Err(format!("only {saved} saved; stopping before any write")) },
        ) {
            return None;
        }
        Some(Backed { start, names })
    }

    /// The test slot itself, read twice: reads must be stable. None when it can't be read.
    fn read_test_slot(&mut self) -> Option<Option<Vec<u8>>> {
        let (sl, ps) = (self.sl, self.ps);
        let original = match (self.s.fetch_slot(sl, ps), self.s.fetch_slot(sl, ps)) {
            (Ok(a), Ok(b)) => {
                self.r.step(
                    "Read the test slot twice",
                    if a == b {
                        Ok(match &a {
                            Some(x) => format!("{} bytes, both reads the same", x.len()),
                            None => "empty, both reads".into(),
                        })
                    } else {
                        Err("the two reads differ".into())
                    },
                );
                a
            }
            (Err(e), _) | (_, Err(e)) => {
                self.r.step_pedal("Read the test slot", Err(e));
                return None;
            }
        };
        Some(original)
    }

    /// A test slot whose preset can't be written back exactly is not written to.
    fn check_original(&mut self, original: &Option<Vec<u8>>) {
        if let Some(b) = &original {
            let ok =
                self.r.step("Test slot document parses", canon(b).map(|_| "it reads as a pedal preset, so it can be written back".into()));
            if !ok && self.plan.preset_writes {
                self.plan.preset_writes = false;
                self.r.info("Preset writes", "skipped: the slot's preset couldn't be written back exactly; pick another slot");
            }
        }
    }

    /// The IR list and the test IR slot, backed up (the slot read twice). None when a backup file can't be written: the
    /// self-test stops before anything is overwritten on the pedal.
    fn read_irs(&mut self) -> Option<(Option<IrList>, Option<IrBackup>)> {
        let irs_before = match self.s.list_irs() {
            Ok(l) => {
                let file = self.plan.folder.join("ir-list.txt");
                let text = l.iter().map(|(s, n)| format!("{:03} {n}\n", s + 1)).collect::<String>();
                if let Err(e) = crate::files::write_atomic(&file, text.as_bytes()) {
                    self.r.step("Back up the IR list", Err(format!("can't write {}: {e}; stopping before any write", file.display())));
                    return None;
                }
                self.r.step("Read the IR list", Ok(format!("{} slots in use", l.len())));
                Some(l)
            }
            Err(e) => {
                self.r.step_pedal("Read the IR list", Err(e));
                None
            }
        };
        let ir_original: Option<(String, Vec<u8>)> = match irs_before
            .as_ref()
            .and_then(|l| l.iter().find(|(s, _)| *s == self.plan.ir_slot).cloned())
        {
            Some((_, name)) => match (self.s.ir_audio(self.plan.ir_slot), self.s.ir_audio(self.plan.ir_slot)) {
                (Ok(a), Ok(b)) => {
                    let file = self.plan.folder.join(crate::irs::file_name(self.plan.ir_slot, &name));
                    if let Err(e) = crate::files::write_atomic(&file, &crate::irs::audio_to_wav(&a)) {
                        self.r.step("Back up the test IR", Err(format!("can't write {}: {e}; stopping before any write", file.display())));
                        return None;
                    }
                    self.r.step(
                        "Back up the test IR (read twice)",
                        if a == b { Ok(format!("\"{name}\" saved, both reads the same")) } else { Err("the two reads differ".into()) },
                    );
                    Some((name, a))
                }
                (Err(e), _) | (_, Err(e)) => {
                    self.r.step_pedal("Back up the test IR", Err(e));
                    if self.plan.ir_writes {
                        self.r.info("IR tests", "skipped: its IR couldn't be backed up");
                    }
                    None
                }
            },
            None => {
                self.r.info("Test IR slot", "empty");
                None
            }
        };
        Some((irs_before, ir_original))
    }

    /// Read another IR, to test downloads even when the test slot is empty.
    fn download_other_ir(&mut self, irs_before: &Option<IrList>) {
        if let Some((slot, name)) = irs_before.as_ref().and_then(|l| l.iter().find(|(s, _)| *s != self.plan.ir_slot).cloned()) {
            self.r.busy("downloading an IR");
            self.r.step_pedal(
                "Download another IR",
                self.s.ir_audio(slot).map(|a| {
                    format!(
                        "slot {} \"{name}\": {} bytes{}",
                        slot + 1,
                        a.len(),
                        if crate::irs::is_nam_capture(&a) { ", a NAM capture" } else { "" }
                    )
                }),
            );
        }
    }

    /// Change one knob to the value it already has, then load the preset again.
    fn live_edit(&mut self, start: &(i64, i64, String)) {
        self.r.busy("live edit");
        let res = (|| -> Result<String, StepErr> {
            let before = self.s.read_current()?;
            let doc = DevicePreset::parse(&before)?;
            let slot = doc
                .slots()
                .into_iter()
                .find(|x| x.model.is_some() && !x.values.is_empty())
                .ok_or("the loaded preset has no block with knobs")?;
            self.s.set_param(slot.wire_block(), 0, 0, slot.values[0].clone())?;
            let after = self.s.read_current()?;
            let same = canon(&after)? == canon(&before)?;
            if same {
                Ok(format!("knob 1 of block {} set to its own value; the preset reads back unchanged", slot.wire_block()))
            } else {
                Err("the preset reads back different after setting a knob to its own value".into())
            }
        })();
        self.r.step_with("Live edit (no change)", res);
        // The assistant's "on/off from a MIDI CC" rewrites the document in the edit buffer: put one block on a CC, check what the
        // pedal reads back, take it off, check again. Nothing is stored in a slot, and the reload below drops the edit buffer.
        self.r.busy("MIDI CC on a block");
        let res = (|| -> Result<String, StepErr> {
            let before = DevicePreset::parse(&self.s.read_current()?)?;
            let slot = before
                .slots()
                .into_iter()
                .find(|x| x.kind == crate::devpreset::Kind::Block && x.model.is_some())
                .ok_or("the loaded preset has no block")?;
            let wire = slot.wire_block();
            if before.block_cc(wire).is_some() {
                return Ok(format!("skipped: block {wire} is already on a MIDI CC"));
            }
            let others = |p: &DevicePreset| {
                p.controllers()
                    .iter()
                    .filter(|c| !(c.kind == 2 && c.wire == wire))
                    .map(|c| (c.controller, c.kind, c.wire, c.index))
                    .collect::<Vec<_>>()
            };
            let mut doc = before.clone();
            if !doc.set_block_cc(wire, Some(127)) {
                return Err("the preset has no room for another assignment".into());
            }
            self.s.write_edit_buffer(doc.encode_checked()?)?;
            let on = DevicePreset::parse(&self.s.read_current()?)?;
            if on.block_cc(wire) != Some(127) || others(&on) != others(&before) {
                return Err(format!(
                    "with CC 127 the pedal reads back {:?} for block {wire}, or other assignments changed",
                    on.block_cc(wire)
                )
                .into());
            }
            let mut off = on.clone();
            off.set_block_cc(wire, None);
            self.s.write_edit_buffer(off.encode_checked()?)?;
            let gone = DevicePreset::parse(&self.s.read_current()?)?;
            if gone.block_cc(wire).is_some() || others(&gone) != others(&before) {
                return Err("taking the block off its CC left a CC on it, or changed other assignments".into());
            }
            Ok(format!("block {wire}: MIDI CC 127 read back, taken off again, other assignments unchanged (edit buffer only)"))
        })();
        self.r.step_with("Block on/off on a MIDI CC", res);
        // Put the edit buffer back exactly as stored.
        self.r.busy("reloading the loaded preset");
        self.r.step_pedal("Reload the loaded preset", self.s.select_preset(start.0, start.1).map(|_| "edit buffer discarded".into()));
        // Let the pedal finish loading before anything is written.
        let _ = self.s.settle(std::time::Duration::from_millis(1500));
    }

    /// Write, rename and restore the preset slot; false when the connection dropped.
    fn preset_writes(&mut self, original: &Option<Vec<u8>>, original_name: &str) -> bool {
        let (sl, ps) = (self.sl, self.ps);
        let label = self.label.clone();
        let mut touched = false;
        let res = (|| -> Result<(), StepErr> {
            self.r.busy("writing the test preset");
            // The test document: the loaded preset, under a test name.
            let doc = self.s.read_current()?;
            let expect = canon(&doc)?;
            touched = true;
            let ok = self.r.step_pedal(
                "Write a test preset",
                self.s.write_slot(sl, ps, TEST_NAME, doc.clone()).map(|_| format!("the loaded preset, as \"{TEST_NAME}\", into {label}")),
            );
            if !ok {
                return Err("write failed".into());
            }
            let back = self.s.fetch_slot(sl, ps)?.ok_or("the slot reads back empty")?;
            if !self.r.step(
                "Verify it reads back the same",
                if canon(&back)? == expect {
                    Ok(format!("{} bytes match", back.len()))
                } else {
                    Err("the document read back differs from what was written".into())
                },
            ) {
                return Err("verify failed".into());
            }
            let n = self.s.presets(sl)?;
            self.r.step(
                "Verify its name",
                if n.get(ps as usize).map(String::as_str) == Some(TEST_NAME) {
                    Ok(format!("\"{TEST_NAME}\""))
                } else {
                    Err(format!("the list shows \"{}\"", n.get(ps as usize).cloned().unwrap_or_default()))
                },
            );
            self.r.busy("renaming");
            self.r.step_pedal("Rename", self.s.rename_slot(sl, ps, TEST_NAME_2).map(|_| String::new()));
            let n = self.s.presets(sl)?;
            self.r.step(
                "Verify the new name",
                if n.get(ps as usize).map(String::as_str) == Some(TEST_NAME_2) {
                    Ok(format!("\"{TEST_NAME_2}\""))
                } else {
                    Err(format!("the list shows \"{}\"", n.get(ps as usize).cloned().unwrap_or_default()))
                },
            );
            Ok(())
        })();
        if res.as_ref().is_err_and(|e| e.lost) {
            self.r.lost = true;
        }
        if self.r.lost {
            return false;
        }
        if let Err(e) = res {
            self.r.cut_short = true;
            self.r.info("Preset tests", format!("stopped ({e}); restoring now"));
        }
        if touched {
            restore_preset(self.s, &mut self.r, &self.plan, original, original_name);
        }
        !self.r.lost
    }

    /// Write, rename and restore the IR slot; false when the connection dropped.
    fn ir_writes(&mut self, irs_before: &Option<IrList>, ir_original: &Option<IrBackup>) -> bool {
        let ir_backup_ok = irs_before.is_some()
            && (ir_original.is_some() || !irs_before.as_ref().is_some_and(|l| l.iter().any(|(x, _)| *x == self.plan.ir_slot)));
        if self.plan.ir_writes && ir_backup_ok {
            let mut touched = false;
            let res = (|| -> Result<(), StepErr> {
                let audio = test_ir();
                self.r.busy("writing the test IR");
                touched = true;
                if !self.r.step_pedal(
                    "Upload a test IR",
                    self.s.import_ir(self.plan.ir_slot, TEST_IR_NAME, &audio).map(|_| format!("into IR slot {}", self.plan.ir_slot + 1)),
                ) {
                    return Err("upload failed".into());
                }
                let l = self.s.list_irs()?;
                self.r.step(
                    "Verify the IR's name",
                    match l.iter().find(|(x, _)| *x == self.plan.ir_slot) {
                        Some((_, n)) if n == TEST_IR_NAME => Ok(format!("\"{n}\"")),
                        Some((_, n)) => Err(format!("the list shows \"{n}\"")),
                        None => Err("the slot shows empty".into()),
                    },
                );
                let back = self.s.ir_audio(self.plan.ir_slot)?;
                if !self.r.step(
                    "Verify the IR downloads the same",
                    if back == audio {
                        Ok("8,192 bytes match".into())
                    } else {
                        Err(format!("{} of 2,048 samples differ", back.chunks(4).zip(audio.chunks(4)).filter(|(a, b)| a != b).count()))
                    },
                ) {
                    return Err("verify failed".into());
                }
                self.r.busy("renaming the IR");
                self.r.step_pedal("Rename the IR", self.s.rename_ir(self.plan.ir_slot, TEST_IR_NAME_2).map(|_| String::new()));
                let l = self.s.list_irs()?;
                self.r.step(
                    "Verify the IR's new name",
                    match l.iter().find(|(x, _)| *x == self.plan.ir_slot) {
                        Some((_, n)) if n == TEST_IR_NAME_2 => Ok(format!("\"{n}\"")),
                        Some((_, n)) => Err(format!("the list shows \"{n}\"")),
                        None => Err("the slot shows empty".into()),
                    },
                );
                Ok(())
            })();
            if res.as_ref().is_err_and(|e| e.lost) {
                self.r.lost = true;
            }
            if self.r.lost {
                return false;
            }
            if let Err(e) = res {
                self.r.cut_short = true;
                self.r.info("IR tests", format!("stopped ({e}); restoring now"));
            }
            if touched {
                restore_ir(self.s, &mut self.r, &self.plan, ir_original, irs_before.as_deref().unwrap_or(&[]));
            }
            if self.r.lost {
                return false;
            }
        } else if self.plan.ir_writes {
            self.r.info("IR tests", "skipped: the IR slot couldn't be backed up first");
        }
        true
    }

    /// Check the setlist names and the loaded preset are as they were at the start.
    fn final_state(&mut self, names: &[String], start: &(i64, i64, String)) {
        let sl = self.sl;
        self.r.busy("checking the final state");
        match self.s.presets(sl) {
            Ok(after) => {
                self.r.step("Final: preset names", same_names(names, &after));
            }
            Err(e) => {
                self.r.step_pedal("Final: preset names", Err(e));
            }
        }
        match self.s.preset_info() {
            Ok(now) if now.0 == start.0 && now.1 == start.1 => {
                self.r.step("Final: loaded preset", Ok(format!("{} as at the start", slot_label(now.1.max(0) as usize))));
            }
            Ok(_) => {
                let back = self.s.select_preset(start.0, start.1);
                self.r.step_pedal("Final: loaded preset", back.map(|_| "it had changed; the starting preset is loaded again".into()));
            }
            Err(e) => {
                self.r.step_pedal("Final: loaded preset", Err(e));
            }
        }
    }
}

/// The connection dropped part way: send nothing more (more transfers into a pedal that's
/// mid-transfer is what leaves it stuck), and say how to recover.
fn stop_lost(r: &mut Run, plan: &Plan) {
    r.info(
        "Stopped",
        format!(
            "the connection to the pedal dropped, so nothing more was sent. If the pedal shows it is transferring, \
             switch it off and on, connect again, and check the test slots: the backups are in {}.",
            plan.folder.display()
        ),
    );
    finish(r);
}

fn restore_preset(s: &mut Session, r: &mut Run, plan: &Plan, original: &Option<Vec<u8>>, name: &str) {
    let (sl, ps) = (plan.setlist, plan.preset_slot);
    r.busy("restoring the test slot");
    match original {
        Some(doc) => {
            let ok =
                r.step_pedal("Restore the test slot", s.write_slot(sl, ps, name, doc.clone()).map(|_| format!("\"{name}\" written back")));
            if ok {
                let res = (|| -> Result<String, StepErr> {
                    let b = s.fetch_slot(sl, ps)?.ok_or("the slot reads back empty")?;
                    if canon(&b)? == canon(doc)? {
                        Ok("the document matches the backup".to_owned())
                    } else {
                        Err("the document differs from the backup; restore it by hand from the backup folder".into())
                    }
                })();
                r.step_with("Verify the restore", res);
            }
        }
        None => {
            let ok = r.step_pedal("Restore the test slot", s.clear_slot(sl, ps).map(|_| "emptied again (it was empty)".into()));
            if ok {
                r.step_with(
                    "Verify the restore",
                    match s.fetch_slot(sl, ps) {
                        Ok(None) => Ok("it reads back empty".into()),
                        Ok(Some(_)) => Err("it still holds a preset".into()),
                        Err(e) => Err(e.into()),
                    },
                );
            }
        }
    }
}

fn restore_ir(s: &mut Session, r: &mut Run, plan: &Plan, original: &Option<(String, Vec<u8>)>, before: &[(i64, String)]) {
    r.busy("restoring the IR slot");
    match original {
        Some((name, audio)) => {
            if r.step_pedal("Restore the IR slot", s.import_ir(plan.ir_slot, name, audio).map(|_| format!("\"{name}\" written back"))) {
                r.step_with(
                    "Verify the IR restore",
                    match s.ir_audio(plan.ir_slot) {
                        Ok(b) if &b == audio => Ok("the audio matches the backup".into()),
                        Ok(_) => Err("the audio differs from the backup; restore it by hand from the backup folder".into()),
                        Err(e) => Err(e.into()),
                    },
                );
            }
        }
        None => {
            if r.step_pedal("Restore the IR slot", s.delete_ir(plan.ir_slot).map(|_| "emptied again (it was empty)".into())) {
                // checked with the whole list below
            }
        }
    }
    match s.list_irs() {
        Ok(after) => {
            let res = if after == before {
                Ok(format!("{} slots, names as before", after.len()))
            } else {
                Err(format!("the IR list differs: {} slots before, {} now", before.len(), after.len()))
            };
            r.step("Final: IR list", res);
        }
        Err(e) => {
            r.step_pedal("Final: IR list", Err(e));
        }
    }
}

fn finish(r: &mut Run) {
    (r.send)(Event::TestDone { failures: r.failures });
}

fn yes(b: bool) -> &'static str {
    if b {
        "yes"
    } else {
        "no"
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::fakepedal::{FakePedal, Reply};
    use crate::msgpack::{Value, AUTO};
    use crate::proto::{key, op};

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tonestrand-selftest-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A pedal with one User IR in slot 1 whose list or audio read can be made to fail.
    fn pedal(list: fn() -> Reply, audio: fn() -> Reply) -> Session {
        let (fake, _) = FakePedal::new(move |opcode, _| match opcode {
            op::PRESET_INFO => Reply::Ok(Value::map(vec![
                (key::SETLIST, Value::int(0)),
                (key::PRESET_INDEX, Value::int(4)),
                (key::NAME, Value::str("Clean Tone\0")),
            ])),
            op::LIST_IRS => list(),
            op::IR_AUDIO => audio(),
            _ => Reply::Ok(Value::Nil),
        });
        Session::open(Box::new(fake)).unwrap_or_else(|e| panic!("session didn't open: {e}"))
    }

    fn one_ir() -> Reply {
        Reply::Ok(Value::Array(vec![Value::map(vec![(112, Value::int(0)), (key::NAME, Value::str("Cab\0"))])], AUTO))
    }

    fn audio() -> Reply {
        Reply::Ok(Value::Bin(vec![0; IR_AUDIO_BYTES], 0xc4))
    }

    /// Run the IR backup phase; what it returned, the steps (name, ok) and whether the link counts as lost.
    #[allow(clippy::type_complexity)]
    fn read_irs(s: &mut Session, folder: PathBuf) -> (Option<(Option<IrList>, Option<IrBackup>)>, Vec<(String, Option<bool>)>, bool) {
        let steps = Mutex::new(Vec::new());
        let send = |e: Event| {
            if let Event::TestStep { name, ok, .. } = e {
                steps.lock().unwrap().push((name, ok));
            }
        };
        let plan = Plan { setlist: 0, preset_slot: 1, ir_slot: 0, folder, preset_writes: false, live_edit: false, ir_writes: true };
        let mut t = Ctx { s, r: Run { send: &send, failures: 0, lost: false, cut_short: false }, plan, sl: 0, ps: 1, label: "1A".into() };
        let got = t.read_irs();
        let lost = t.r.lost;
        (got, steps.into_inner().unwrap(), lost)
    }

    #[test]
    fn an_ir_backup_that_cannot_be_written_stops_the_self_test() {
        // The list file's name is taken by a folder, so it can't be written.
        let dir = scratch("list");
        std::fs::create_dir_all(dir.join("ir-list.txt")).unwrap();
        let (got, steps, lost) = read_irs(&mut pedal(one_ir, audio), dir);
        assert!(got.is_none(), "stop: nothing may be overwritten without the backup");
        assert!(steps.contains(&("Back up the IR list".to_owned(), Some(false))), "{steps:?}");
        assert!(!lost);

        // The same for the IR's own audio file.
        let dir = scratch("wav");
        std::fs::create_dir_all(dir.join(crate::irs::file_name(0, "Cab"))).unwrap();
        let (got, steps, _) = read_irs(&mut pedal(one_ir, audio), dir);
        assert!(got.is_none());
        assert!(steps.contains(&("Back up the test IR".to_owned(), Some(false))), "{steps:?}");

        // Writable: the backups are made and the phase goes on.
        let dir = scratch("ok");
        let (got, _, lost) = read_irs(&mut pedal(one_ir, audio), dir.clone());
        let (list, original) = got.expect("goes on");
        assert_eq!(list.map(|l| l.len()), Some(1));
        assert!(original.is_some());
        assert!(dir.join("ir-list.txt").is_file() && dir.join(crate::irs::file_name(0, "Cab")).is_file());
        assert!(!lost);
    }

    #[test]
    fn a_lost_link_is_told_from_a_refusal_by_the_kind_of_error() {
        // No answer is a timeout: the link counts as lost, whatever the words say.
        let (got, _, lost) = read_irs(&mut pedal(|| Reply::Silent, audio), scratch("silent"));
        assert!(got.is_some());
        assert!(lost);
        // A refusal is only a failed step.
        let (_, steps, lost) = read_irs(&mut pedal(|| Reply::Refuse(-3), audio), scratch("refused"));
        assert!(steps.contains(&("Read the IR list".to_owned(), Some(false))));
        assert!(!lost);
    }

    #[test]
    fn only_link_failures_count_as_lost() {
        assert!(SessionError::Timeout.is_link_lost());
        assert!(SessionError::Wire("USB write failed: unplugged".into()).is_link_lost());
        assert!(SessionError::Lost("a transfer stopped half way".into()).is_link_lost());
        assert!(!SessionError::Refused(-306).is_link_lost());
        assert!(!SessionError::Protocol("the preset list was not a list".into()).is_link_lost());
        // Words that used to match no longer decide anything.
        assert!(!SessionError::Protocol("lost the box".into()).is_link_lost());
        assert!(!StepErr::from("closed the link; power-cycle").lost);
    }

    /// The live-edit group puts one block on a MIDI CC through the edit buffer only, reads it back, and takes it off again.
    #[test]
    fn the_live_edit_test_puts_a_block_on_a_midi_cc_and_back_in_the_edit_buffer_only() {
        use std::sync::Arc;
        let cat = crate::catalog::Catalog::load(&crate::catalog::test_support::mini_hx_edit_dir()).unwrap();
        let amp = cat.number_of_symbol("TS_TestAmp").unwrap();
        let mut doc =
            DevicePreset::path_for_tests(vec![crate::devpreset::block_slot(&cat, amp, None, true, true)]).with_snapshots_for_tests(2);
        if let Some(t) = doc.tone.get_mut(4) {
            *t = Value::Array((0..24).map(|_| Value::Nil).collect(), AUTO);
        }
        let held = Arc::new(Mutex::new(doc));
        let pedal_doc = held.clone();
        let (fake, shared) = FakePedal::new(move |opcode, args| match opcode {
            op::PRESET_INFO => Reply::Ok(Value::map(vec![
                (key::SETLIST, Value::int(0)),
                (key::PRESET_INDEX, Value::int(4)),
                (key::NAME, Value::str("Clean Tone\0")),
            ])),
            op::READ_PRESET => Reply::Ok(Value::Bin(pedal_doc.lock().unwrap().encode_checked().unwrap(), 0xc4)),
            op::WRITE_EDIT_BUFFER => {
                *pedal_doc.lock().unwrap() = DevicePreset::parse(args.get(key::DOCUMENT).and_then(Value::as_bin).unwrap()).unwrap();
                Reply::Ok(Value::Nil)
            }
            _ => Reply::Ok(Value::Nil),
        });
        let mut s = Session::open(Box::new(fake)).unwrap_or_else(|e| panic!("session didn't open: {e}"));
        let steps = Mutex::new(Vec::new());
        let send = |e: Event| {
            if let Event::TestStep { name, ok, .. } = e {
                steps.lock().unwrap().push((name, ok));
            }
        };
        let plan = Plan {
            setlist: 0,
            preset_slot: 1,
            ir_slot: 0,
            folder: scratch("midi"),
            preset_writes: false,
            live_edit: true,
            ir_writes: false,
        };
        let mut t =
            Ctx { s: &mut s, r: Run { send: &send, failures: 0, lost: false, cut_short: false }, plan, sl: 0, ps: 1, label: "1A".into() };
        t.live_edit(&(0, 4, "Clean Tone".into()));
        let steps = steps.into_inner().unwrap();
        assert!(steps.contains(&("Block on/off on a MIDI CC".to_owned(), Some(true))), "{steps:?}");
        assert_eq!(held.lock().unwrap().block_cc(0), None, "taken off again");
        let reqs = shared.lock().unwrap().requests.clone();
        assert!(!reqs.iter().any(|(o, _)| [op::WRITE_SLOT_NAMED, op::SAVE_PRESET].contains(o)), "nothing is stored or saved");
    }
}
