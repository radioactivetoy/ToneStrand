//! The assistant and the player's `.hlx` files (`list_hlx_files`, `open_hlx`, `save_hlx`). Off until the player allows it.
//! It only sees file names in the library, never paths; opening makes a draft tab (the file is never changed); saving
//! writes a NEW file into "Assistant presets" in the library and never overwrites. Ask each time confirms each write.

use std::sync::mpsc::Sender;
use std::time::Instant;

use serde_json::json;
use tonestrand_core::llmbridge::channel::{self, Reply};
use tonestrand_core::llmbridge::engine::{self, Ctx};
use tonestrand_core::llmbridge::settings::Access;

use super::*;

pub(super) const ASSISTANT_FOLDER: &str = "Assistant presets";

pub(super) struct HlxAsk {
    path: PathBuf,
    bytes: Vec<u8>,
    notes: Vec<String>,
    reply: Sender<Reply>,
    since: Instant,
}

#[derive(Default)]
pub(super) struct HlxState {
    pub(super) ask: Option<HlxAsk>,
}

const OFF: &str = "not allowed: the player has not let the assistant use .hlx files (Settings > Assistant > What the assistant may do). Nothing was read or written. Tell them what you wanted to do and that they can switch it on.";

/// A file name from the assistant: plain letters, digits, spaces, dashes and underscores only.
fn safe_stem(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || " -_".contains(c) { c } else { ' ' }).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect::<String>().trim().to_owned()
}

impl App {
    fn llm_hlx_files(&self) -> Vec<(String, PathBuf)> {
        let mut out = Vec::new();
        for dir in [self.library_dir.clone(), self.library_dir.join(ASSISTANT_FOLDER)] {
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for p in rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("hlx")))
            {
                if let Some(n) = p.file_stem().map(|s| s.to_string_lossy().into_owned()) {
                    if !out.iter().any(|(o, _): &(String, PathBuf)| o.eq_ignore_ascii_case(&n)) {
                        out.push((n, p));
                    }
                }
            }
        }
        out.sort_by_key(|a| a.0.to_lowercase());
        out.truncate(200);
        out
    }

    pub(super) fn llm_list_hlx(&self) -> Reply {
        if self.settings.llm.hlx_files == Access::Off {
            return Reply::err(OFF);
        }
        let names: Vec<String> = self.llm_hlx_files().into_iter().map(|(n, _)| n).collect();
        Reply::ok(
            json!({"hlx_files": names, "next": "Open one with open_hlx: it becomes a draft tab; the file is not changed."}).to_string(),
        )
    }

    pub(super) fn llm_open_hlx(&mut self, name: &str) -> Reply {
        if self.settings.llm.hlx_files == Access::Off {
            return Reply::err(OFF);
        }
        let Some(cat) = self.catalog.clone() else { return Reply::err("the effects list is not loaded yet in ToneStrand") };
        let files = self.llm_hlx_files();
        let want = name.to_ascii_lowercase();
        let found = files.iter().find(|(n, _)| n.to_ascii_lowercase() == want).or_else(|| {
            let hits: Vec<_> = files.iter().filter(|(n, _)| n.to_ascii_lowercase().contains(&want)).collect();
            (hits.len() == 1).then(|| hits[0])
        });
        let Some((n, path)) = found else {
            return Reply::err("no .hlx file by that name (or several match): use a name from list_hlx_files");
        };
        let json: serde_json::Value = match crate::files::read_capped(path, 4 << 20).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
            Some(j) => j,
            None => return Reply::err("that file could not be read as a .hlx"),
        };
        let unit = self.unit;
        let fits = |p: &DevicePreset| p.unit_for(unit, false) == unit;
        let open = self
            .docs
            .iter()
            .filter_map(|d| match &d.kind {
                DocKind::Device { preset, .. } => Some(preset),
                _ => None,
            })
            .find(|p| fits(p))
            .cloned();
        let Some(template) = open.or_else(|| self.llm_template_from_files(&fits).map(|t| t.0)) else {
            return Reply::err("no starting layout for this unit is open or saved (the conversion needs a preset made for the unit): ask the player to open a pedal preset or connect the pedal");
        };
        let (preset, notes) = match DevicePreset::from_hlx(&template, &json, &cat) {
            Ok(r) => r,
            Err(e) => return Reply::err(format!("this .hlx cannot be opened for the player's unit: {e}")),
        };
        let i = self.push_llm_draft(preset, n);
        self.llm_event(&format!("opened the .hlx \"{n}\" as a draft"));
        let DocKind::Device { preset, .. } = &self.docs[i].kind else { return Reply::err("could not open the draft") };
        let ctx = Ctx { cat: &cat, unit, live: false, measured: None };
        let mut j = engine::preset_json(preset, &ctx, n, false);
        j["draft_opened"] = json!(self.docs[i].name);
        j["not_carried_over"] = json!(notes);
        j["next"] = json!("A draft tab holds the converted preset; the .hlx file is untouched. Edit it with edit_preset; tell the player what was not carried over. save_hlx writes a new file.");
        Reply::ok(j.to_string())
    }

    pub(super) fn llm_save_hlx(&mut self, from: Option<&str>, name: Option<&str>, reply: &Sender<Reply>) -> Option<Reply> {
        let access = self.settings.llm.hlx_files;
        if access == Access::Off {
            return Some(Reply::err(OFF));
        }
        let Some(cat) = self.catalog.clone() else { return Some(Reply::err("the effects list is not loaded yet in ToneStrand")) };
        if self.llm.hlx.ask.is_some() {
            return Some(Reply::err("another file is waiting for the player's answer"));
        }
        let i = match from {
            Some(n) => {
                let w = n.trim().to_lowercase();
                self.docs
                    .iter()
                    .position(|d| matches!(d.kind, DocKind::Device { .. }) && (d.name.to_lowercase() == w || d.title.to_lowercase() == w))
            }
            None => self
                .llm
                .work_doc
                .and_then(|id| self.docs.iter().position(|d| d.id == id))
                .or_else(|| self.docs.get(self.active).filter(|d| matches!(d.kind, DocKind::Device { .. })).map(|_| self.active)),
        };
        let Some(i) = i else { return Some(Reply::err("no open pedal preset or draft by that name: pass 'from' with a draft's name")) };
        let DocKind::Device { preset, .. } = &self.docs[i].kind else {
            return Some(Reply::err("only a pedal preset can be saved as a .hlx"));
        };
        let title = name.map(str::to_owned).unwrap_or_else(|| self.docs[i].name.clone());
        let stem = safe_stem(&title);
        if stem.is_empty() {
            return Some(Reply::err("the file needs a name of plain letters or digits"));
        }
        let (mut json, notes) = match preset.to_hlx(&cat, preset.guess_device(), &stem) {
            Ok(r) => r,
            Err(e) => return Some(Reply::err(format!("could not make a .hlx: {e}"))),
        };
        crate::hlx::set_name(&mut json, &stem);
        self.llm_hlx_queue(&json, notes, &stem, reply)
    }

    /// Choose a free file name in the assistant's folder and write the file now (Allowed) or after the player's click.
    pub(super) fn llm_hlx_queue(
        &mut self,
        json: &serde_json::Value,
        notes: Vec<String>,
        stem: &str,
        reply: &Sender<Reply>,
    ) -> Option<Reply> {
        let dir = self.library_dir.join(ASSISTANT_FOLDER);
        let mut path = dir.join(format!("{stem}.hlx"));
        let mut n = 2;
        while path.exists() {
            path = dir.join(format!("{stem} {n}.hlx"));
            n += 1;
        }
        let bytes = serde_json::to_vec_pretty(json).unwrap_or_default();
        let a = HlxAsk {
            path,
            bytes,
            notes: notes.into_iter().filter(|l| !l.trim().is_empty()).collect(),
            reply: reply.clone(),
            since: Instant::now(),
        };
        if self.settings.llm.hlx_files == Access::Allowed {
            self.llm_hlx_write(a);
        } else {
            self.llm.hlx.ask = Some(a);
        }
        None
    }

    fn llm_hlx_write(&mut self, mut a: HlxAsk) {
        // The name was free when the file was queued; the player may have taken a while. Nothing existing is replaced.
        if a.path.exists() {
            let (dir, stem) = (
                a.path.parent().map(Path::to_path_buf).unwrap_or_default(),
                a.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
            );
            let mut n = 2;
            while a.path.exists() {
                a.path = dir.join(format!("{stem} {n}.hlx"));
                n += 1;
            }
        }
        let file = a.path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        let done = std::fs::create_dir_all(a.path.parent().unwrap_or(&self.library_dir))
            .and_then(|_| crate::files::write_atomic(&a.path, &a.bytes));
        let _ = a.reply.send(match done {
            Ok(()) => {
                self.llm_event(&format!("saved the .hlx \"{file}\""));
                Reply::ok(
                    json!({"saved": file, "folder": ASSISTANT_FOLDER, "left_out_or_changed": a.notes,
                        "next": "A new file in the player's library (Assistant presets); nothing was overwritten. Tell them what the conversion left out."})
                    .to_string(),
                )
            }
            Err(e) => Reply::err(format!("the file could not be written: {e}")),
        });
    }

    pub(super) fn llm_hlx_decide(&mut self, accept: bool) {
        let Some(a) = self.llm.hlx.ask.take() else { return };
        if accept {
            self.llm_hlx_write(a);
        } else {
            self.llm_event("declined saving a .hlx");
            let _ = a.reply.send(Reply::err("declined: the player chose not to save the file. Nothing was written."));
        }
    }

    pub(super) fn llm_hlx_poll(&mut self, now: Instant) {
        if self.llm.hlx.ask.as_ref().is_some_and(|a| now.duration_since(a.since) > channel::ANSWER_WAIT) {
            if let Some(a) = self.llm.hlx.ask.take() {
                let _ = a.reply.send(Reply::err("timed out: the player did not answer. Nothing was written."));
            }
        }
    }

    pub(super) fn llm_hlx_stop(&mut self) {
        if let Some(a) = self.llm.hlx.ask.take() {
            let _ = a.reply.send(Reply::err("declined: the player switched the assistant off. Nothing was written."));
        }
    }

    pub(super) fn llm_hlx_card(&mut self, ctx: &egui::Context) {
        let Some(a) = &self.llm.hlx.ask else { return };
        let file = a.path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        let mut choice = None;
        egui::Window::new("The assistant wants to save a .hlx file")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_max_width(520.0);
                ui.label(format!("New file \"{file}\" in your library, in the folder \"{ASSISTANT_FOLDER}\"."));
                ui.label(RichText::new("It is a new file: nothing existing is replaced.").color(muted()));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if theme::primary_button(ui, "Save the file").clicked() {
                        choice = Some(true);
                    }
                    if ui.button("Decline").clicked() {
                        choice = Some(false);
                    }
                });
            });
        if let Some(c) = choice {
            self.llm_hlx_decide(c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::safe_stem;

    #[test]
    fn file_names_cannot_leave_the_folder() {
        assert_eq!(safe_stem("../../Evil/name.hlx"), "Evil name hlx");
        assert_eq!(safe_stem("  A:B\\C  "), "A B C");
        assert_eq!(safe_stem("...."), "");
    }
}
