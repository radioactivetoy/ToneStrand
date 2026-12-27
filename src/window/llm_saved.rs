//! The saved pedal presets the assistant can name: the library's `.hxpreset` files (folders included) and the copies in
//! the pedal backups. Every one has an id that is unique even when names repeat (its place in the library, or
//! "Pedal backups/<file>"), so `list_saved_presets`, `read_saved_preset` and `save_to_slot` can all be given exactly
//! the preset the player means. A name that fits several different presets is never picked: the choices go back to the
//! assistant, who shows them to the player and asks.

use serde_json::json;

use super::*;

pub(super) struct Saved {
    /// Unique: "Library/" and the path inside the library without its extension, or "Pedal backups/<file name without
    /// extension>". Never the same as a tab's title.
    pub id: String,
    /// The preset's name (the name kept next to the file, else the file name).
    pub name: String,
    pub path: PathBuf,
    pub backup: bool,
    /// The folder inside the library (empty at the top), or "Pedal backups".
    pub folder: String,
    pub when: Option<u64>,
}

pub(super) enum Found {
    /// One preset, and a note when several identical copies had that name and the first was used.
    One(Saved, Option<String>),
    /// Several different presets fit; none was chosen.
    Several(Vec<Saved>),
    Nothing,
}

const MAX_SAVED: usize = 400;
const MAX_DEPTH: usize = 6;

impl App {
    /// Every saved preset the assistant may name: library files in every folder (not the pedal backups' own folder,
    /// which is listed apart), then the pedal backups, newest first.
    pub(super) fn llm_saved_all(&self) -> Vec<Saved> {
        let mut out: Vec<Saved> = Vec::new();
        let mut folders = vec![(self.library_dir.clone(), String::new(), 0usize)];
        while let Some((dir, rel, depth)) = folders.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
            entries.sort();
            for path in entries {
                let leaf = path.file_name().and_then(|s| s.to_str()).unwrap_or("").to_owned();
                if path.is_dir() {
                    if leaf != "Pedal backups" && depth < MAX_DEPTH {
                        folders.push((path, if rel.is_empty() { leaf } else { format!("{rel}/{leaf}") }, depth + 1));
                    }
                } else if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("hxpreset")) {
                    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_owned();
                    let name = crate::files::read_name_sidecar(&path).unwrap_or_else(|| stem.clone());
                    let id = if rel.is_empty() { format!("Library/{stem}") } else { format!("Library/{rel}/{stem}") };
                    let when = std::fs::metadata(&path)
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs());
                    out.push(Saved { id, name, path, backup: false, folder: rel.clone(), when });
                }
            }
        }
        for b in backups::scan_backup_dirs(&self.backup_dirs()) {
            let stem = b.path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_owned();
            out.push(Saved {
                id: format!("Pedal backups/{stem}"),
                name: b.name,
                path: b.path,
                backup: true,
                folder: "Pedal backups".into(),
                when: b.when,
            });
        }
        out.truncate(MAX_SAVED);
        out
    }

    /// The saved preset with exactly this id.
    pub(super) fn llm_saved_by_id(&self, want: &str) -> Option<Saved> {
        let want = want.trim().to_lowercase();
        self.llm_saved_all().into_iter().find(|s| s.id.to_lowercase() == want)
    }

    /// The saved preset a name or an id points to. An id is exact. A name fits every preset called that, in the
    /// library or the backups, and when they are not all the same document nothing is chosen.
    pub(super) fn llm_saved_find(&self, want: &str) -> Found {
        let all = self.llm_saved_all();
        let want = want.trim().to_lowercase();
        if want.is_empty() {
            return Found::Nothing;
        }
        if let Some(i) = all.iter().position(|s| s.id.to_lowercase() == want) {
            return Found::One(all.into_iter().nth(i).expect("position is in range"), None);
        }
        let stem = |s: &Saved| s.path.file_stem().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
        let mut hits: Vec<Saved> = Vec::new();
        let mut rest: Vec<Saved> = Vec::new();
        for s in all {
            if s.name.to_lowercase() == want || stem(&s) == want {
                hits.push(s);
            } else {
                rest.push(s);
            }
        }
        if hits.is_empty() {
            // A part of one name, when only one preset has it.
            let mut part: Vec<Saved> = rest.into_iter().filter(|s| s.name.to_lowercase().contains(&want)).collect();
            if part.len() == 1 {
                return Found::One(part.remove(0), None);
            }
            return if part.is_empty() { Found::Nothing } else { Found::Several(part) };
        }
        if hits.len() == 1 {
            return Found::One(hits.remove(0), None);
        }
        // Several copies: when they are all the same document there is nothing to choose.
        let docs: Vec<Option<Vec<u8>>> = hits
            .iter()
            .map(|s| crate::files::read_capped(&s.path, 4 << 20).ok().and_then(|b| DevicePreset::parse(&b).ok()).map(|p| p.encode()))
            .collect();
        if docs[0].is_some() && docs.iter().all(|d| *d == docs[0]) {
            let n = hits.len();
            let first = hits.remove(0);
            let note = format!("{n} saved copies called \"{}\" are the same preset; the one at \"{}\" was used.", first.name, first.id);
            return Found::One(first, Some(note));
        }
        Found::Several(hits)
    }

    /// One saved preset as the assistant is shown a choice: what to pass back as `from`, where it is and what is in it.
    pub(super) fn llm_saved_json(&self, s: &Saved) -> serde_json::Value {
        let (snaps, effects) = crate::files::read_capped(&s.path, 4 << 20)
            .ok()
            .and_then(|b| DevicePreset::parse(&b).ok())
            .map(|p| {
                (
                    p.snapshot_names().len(),
                    p.slots().iter().filter(|x| x.kind == tonestrand_core::devpreset::Kind::Block && x.model.is_some()).count(),
                )
            })
            .unwrap_or((0, 0));
        let mut e = json!({
            "from": s.id,
            "name": s.name,
            "where": if s.backup { "pedal backup".to_owned() } else if s.folder.is_empty() { "library".to_owned() } else { format!("library folder \"{}\"", s.folder) },
            "snapshots": snaps,
            "effects": effects,
        });
        if let Some(w) = s.when {
            e["saved"] = json!(backups::when_text(w));
        }
        e
    }

    /// The refusal that gives the choices back, for a name that fits several different presets.
    pub(super) fn llm_saved_choice(&self, want: &str, several: &[Saved], extra: Vec<serde_json::Value>, nothing_done: &str) -> String {
        let mut list = extra;
        list.extend(several.iter().take(12).map(|s| self.llm_saved_json(s)));
        format!(
            "'{}' fits {} different presets, so nothing was chosen and {nothing_done}. Do not pick one yourself: show the player this list (where it is, when it was saved, how many snapshots and effects) and ask which one they mean, then call again with that entry's \"from\" value exactly as given: {}",
            want.trim().chars().take(30).collect::<String>(),
            list.len(),
            serde_json::Value::Array(list)
        )
    }
}
