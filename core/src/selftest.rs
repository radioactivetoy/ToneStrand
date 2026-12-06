//! A careful self-test of every pedal operation the app uses, for the hidden
//! Tests page. It backs up first, works only on one preset slot and one IR slot
//! the person picks, checks each step by reading back, and always puts both
//! slots (and the loaded preset) back the way they were, checking that too.

use std::path::PathBuf;

use crate::device::{sanitize, Event};
use crate::devpreset::DevicePreset;
use crate::proto::slot_label;
use crate::session::{Session, IR_AUDIO_BYTES};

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
    /// Change one knob of the loaded preset to the value it already has, and reload it.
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
}

impl Run<'_> {
    fn step(&mut self, name: &str, r: Result<String, String>) -> bool {
        match r {
            Ok(detail) => {
                (self.send)(Event::TestStep { name: name.into(), ok: Some(true), detail });
                true
            }
            Err(detail) => {
                self.failures += 1;
                if link_lost(&detail) {
                    self.lost = true;
                }
                (self.send)(Event::TestStep { name: name.into(), ok: Some(false), detail });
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

/// Whether an error means the connection itself is gone (not just a refused step).
fn link_lost(e: &str) -> bool {
    let e = e.to_lowercase();
    ["lost usb", "lost the box", "usb contact", "closed the link", "forcibly closed", "half way", "power-cycle", "disconnected", "no reply"]
        .iter()
        .any(|w| e.contains(w))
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
    let mut t = Ctx { s, r: Run { send, failures: 0, lost: false }, plan, sl, ps, label };
    t.announce();
    let Some(Backed { start, names }) = t.back_up() else { return finish(&mut t.r) };
    let Some(original) = t.read_test_slot() else { return finish(&mut t.r) };
    let original_name = names.get(ps as usize).cloned().unwrap_or_default();
    t.check_original(&original);
    let (irs_before, ir_original) = t.read_irs();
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
    finish(&mut t.r);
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
                self.r.step("Read the loaded preset", Err(e.to_string()));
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
                self.r.step("Read the preset list", Err(e.to_string()));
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
                self.r.step("Read the test slot", Err(e.to_string()));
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

    /// The IR list and the test IR slot, backed up (the slot read twice).
    fn read_irs(&mut self) -> (Option<IrList>, Option<IrBackup>) {
        let irs_before = match self.s.list_irs() {
            Ok(l) => {
                let _ = std::fs::write(
                    self.plan.folder.join("ir-list.txt"),
                    l.iter().map(|(s, n)| format!("{:03} {n}\n", s + 1)).collect::<String>(),
                );
                self.r.step("Read the IR list", Ok(format!("{} slots in use", l.len())));
                Some(l)
            }
            Err(e) => {
                self.r.step("Read the IR list", Err(e.to_string()));
                None
            }
        };
        let ir_original: Option<(String, Vec<u8>)> =
            match irs_before.as_ref().and_then(|l| l.iter().find(|(s, _)| *s == self.plan.ir_slot).cloned()) {
                Some((_, name)) => match (self.s.ir_audio(self.plan.ir_slot), self.s.ir_audio(self.plan.ir_slot)) {
                    (Ok(a), Ok(b)) => {
                        let _ = std::fs::write(
                            self.plan.folder.join(crate::irs::file_name(self.plan.ir_slot, &name)),
                            crate::irs::audio_to_wav(&a),
                        );
                        self.r.step(
                            "Back up the test IR (read twice)",
                            if a == b { Ok(format!("\"{name}\" saved, both reads the same")) } else { Err("the two reads differ".into()) },
                        );
                        Some((name, a))
                    }
                    (Err(e), _) | (_, Err(e)) => {
                        self.r.step("Back up the test IR", Err(e.to_string()));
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
        (irs_before, ir_original)
    }

    /// Read another IR, to test downloads even when the test slot is empty.
    fn download_other_ir(&mut self, irs_before: &Option<IrList>) {
        if let Some((slot, name)) = irs_before.as_ref().and_then(|l| l.iter().find(|(s, _)| *s != self.plan.ir_slot).cloned()) {
            self.r.busy("downloading an IR");
            self.r.step(
                "Download another IR",
                self.s
                    .ir_audio(slot)
                    .map(|a| {
                        format!(
                            "slot {} \"{name}\": {} bytes{}",
                            slot + 1,
                            a.len(),
                            if crate::irs::is_nam_capture(&a) { ", a NAM capture" } else { "" }
                        )
                    })
                    .map_err(|e| e.to_string()),
            );
        }
    }

    /// Change one knob to the value it already has, then load the preset again.
    fn live_edit(&mut self, start: &(i64, i64, String)) {
        self.r.busy("live edit");
        let res = (|| -> Result<String, String> {
            let before = self.s.read_current().map_err(|e| e.to_string())?;
            let doc = DevicePreset::parse(&before)?;
            let slot = doc
                .slots()
                .into_iter()
                .find(|x| x.model.is_some() && !x.values.is_empty())
                .ok_or("the loaded preset has no block with knobs")?;
            self.s.set_param(slot.wire_block(), 0, 0, slot.values[0].clone()).map_err(|e| e.to_string())?;
            let after = self.s.read_current().map_err(|e| e.to_string())?;
            let same = canon(&after)? == canon(&before)?;
            if same {
                Ok(format!("knob 1 of block {} set to its own value; the preset reads back unchanged", slot.wire_block()))
            } else {
                Err("the preset reads back different after setting a knob to its own value".into())
            }
        })();
        self.r.step("Live edit (no change)", res);
        // Put the edit buffer back exactly as stored.
        self.r.busy("reloading the loaded preset");
        self.r.step(
            "Reload the loaded preset",
            self.s.select_preset(start.0, start.1).map(|_| "edit buffer discarded".into()).map_err(|e| e.to_string()),
        );
        // Let the pedal finish loading before anything is written.
        let _ = self.s.settle(std::time::Duration::from_millis(1500));
    }

    /// Write, rename and restore the preset slot; false when the connection dropped.
    fn preset_writes(&mut self, original: &Option<Vec<u8>>, original_name: &str) -> bool {
        let (sl, ps) = (self.sl, self.ps);
        let label = self.label.clone();
        let mut touched = false;
        let res = (|| -> Result<(), String> {
            self.r.busy("writing the test preset");
            // The test document: the loaded preset, under a test name.
            let doc = self.s.read_current().map_err(|e| e.to_string())?;
            let expect = canon(&doc)?;
            touched = true;
            let ok = self.r.step(
                "Write a test preset",
                self.s
                    .write_slot(sl, ps, TEST_NAME, doc.clone())
                    .map(|_| format!("the loaded preset, as \"{TEST_NAME}\", into {label}"))
                    .map_err(|e| e.to_string()),
            );
            if !ok {
                return Err("write failed".into());
            }
            let back = self.s.fetch_slot(sl, ps).map_err(|e| e.to_string())?.ok_or("the slot reads back empty")?;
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
            let n = self.s.presets(sl).map_err(|e| e.to_string())?;
            self.r.step(
                "Verify its name",
                if n.get(ps as usize).map(String::as_str) == Some(TEST_NAME) {
                    Ok(format!("\"{TEST_NAME}\""))
                } else {
                    Err(format!("the list shows \"{}\"", n.get(ps as usize).cloned().unwrap_or_default()))
                },
            );
            self.r.busy("renaming");
            self.r.step("Rename", self.s.rename_slot(sl, ps, TEST_NAME_2).map(|_| String::new()).map_err(|e| e.to_string()));
            let n = self.s.presets(sl).map_err(|e| e.to_string())?;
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
        if self.r.lost {
            return false;
        }
        if let Err(e) = res {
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
            let res = (|| -> Result<(), String> {
                let audio = test_ir();
                self.r.busy("writing the test IR");
                touched = true;
                if !self.r.step(
                    "Upload a test IR",
                    self.s
                        .import_ir(self.plan.ir_slot, TEST_IR_NAME, &audio)
                        .map(|_| format!("into IR slot {}", self.plan.ir_slot + 1))
                        .map_err(|e| e.to_string()),
                ) {
                    return Err("upload failed".into());
                }
                let l = self.s.list_irs().map_err(|e| e.to_string())?;
                self.r.step(
                    "Verify the IR's name",
                    match l.iter().find(|(x, _)| *x == self.plan.ir_slot) {
                        Some((_, n)) if n == TEST_IR_NAME => Ok(format!("\"{n}\"")),
                        Some((_, n)) => Err(format!("the list shows \"{n}\"")),
                        None => Err("the slot shows empty".into()),
                    },
                );
                let back = self.s.ir_audio(self.plan.ir_slot).map_err(|e| e.to_string())?;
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
                self.r.step(
                    "Rename the IR",
                    self.s.rename_ir(self.plan.ir_slot, TEST_IR_NAME_2).map(|_| String::new()).map_err(|e| e.to_string()),
                );
                let l = self.s.list_irs().map_err(|e| e.to_string())?;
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
            if self.r.lost {
                return false;
            }
            if let Err(e) = res {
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
                self.r.step("Final: preset names", Err(e.to_string()));
            }
        }
        match self.s.preset_info() {
            Ok(now) if now.0 == start.0 && now.1 == start.1 => {
                self.r.step("Final: loaded preset", Ok(format!("{} as at the start", slot_label(now.1.max(0) as usize))));
            }
            Ok(_) => {
                let back = self.s.select_preset(start.0, start.1);
                self.r.step(
                    "Final: loaded preset",
                    back.map(|_| "it had changed; the starting preset is loaded again".into()).map_err(|e| e.to_string()),
                );
            }
            Err(e) => {
                self.r.step("Final: loaded preset", Err(e.to_string()));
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
            let ok = r.step(
                "Restore the test slot",
                s.write_slot(sl, ps, name, doc.clone()).map(|_| format!("\"{name}\" written back")).map_err(|e| e.to_string()),
            );
            if ok {
                let res = s.fetch_slot(sl, ps).map_err(|e| e.to_string()).and_then(|b| {
                    let b = b.ok_or("the slot reads back empty")?;
                    if canon(&b)? == canon(doc)? {
                        Ok("the document matches the backup".to_owned())
                    } else {
                        Err("the document differs from the backup; restore it by hand from the backup folder".to_owned())
                    }
                });
                r.step("Verify the restore", res);
            }
        }
        None => {
            let ok = r.step(
                "Restore the test slot",
                s.clear_slot(sl, ps).map(|_| "emptied again (it was empty)".into()).map_err(|e| e.to_string()),
            );
            if ok {
                r.step(
                    "Verify the restore",
                    match s.fetch_slot(sl, ps) {
                        Ok(None) => Ok("it reads back empty".into()),
                        Ok(Some(_)) => Err("it still holds a preset".into()),
                        Err(e) => Err(e.to_string()),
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
            if r.step(
                "Restore the IR slot",
                s.import_ir(plan.ir_slot, name, audio).map(|_| format!("\"{name}\" written back")).map_err(|e| e.to_string()),
            ) {
                r.step(
                    "Verify the IR restore",
                    match s.ir_audio(plan.ir_slot) {
                        Ok(b) if &b == audio => Ok("the audio matches the backup".into()),
                        Ok(_) => Err("the audio differs from the backup; restore it by hand from the backup folder".into()),
                        Err(e) => Err(e.to_string()),
                    },
                );
            }
        }
        None => {
            if r.step(
                "Restore the IR slot",
                s.delete_ir(plan.ir_slot).map(|_| "emptied again (it was empty)".into()).map_err(|e| e.to_string()),
            ) {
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
            r.step("Final: IR list", Err(e.to_string()));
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
