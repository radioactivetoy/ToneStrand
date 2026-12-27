//! The call log: one line per call, so the person can see what an LLM asked and what happened.

use std::path::{Path, PathBuf};

use super::protocol::Call;

const MAX_LINES: usize = 500;

pub struct Audit {
    path: Option<PathBuf>,
    lines: Vec<String>,
}

/// A short, secret-free description of a call: the tool and what it names, never file paths or long text.
pub fn summarize(call: &Call) -> String {
    let short = |s: &str| s.chars().take(40).collect::<String>();
    match call {
        Call::GetLoadedPreset => "get_loaded_preset".into(),
        Call::CreateVariations { name, variants, .. } => format!("create_variations \"{}\" x{}", short(name), variants.len()),
        Call::CheckPreset(_) => "check_preset".into(),
        Call::PlanLevels(l) => format!("plan_snapshot_levels slot {} \"{}\"", l.slot, short(&l.param)),
        Call::GetRig => "get_rig".into(),
        Call::SelectPreset { target } => match target {
            super::protocol::PresetTarget::List => "select_preset list".into(),
            super::protocol::PresetTarget::Slot(n) => format!("select_preset {n}"),
            super::protocol::PresetTarget::Named(n) => format!("select_preset {}", short(n)),
            super::protocol::PresetTarget::Back => "select_preset back".into(),
        },
        Call::SelectSnapshot { snapshot } => match snapshot {
            Some(n) => format!("select_snapshot {n}"),
            None => "select_snapshot back".into(),
        },
        Call::Listen { test_signal, seconds, level_dbfs } => {
            let at = level_dbfs.filter(|_| *test_signal).map(|l| format!(" at {l:.0} dBFS")).unwrap_or_default();
            format!("listen_to_pedal {} {seconds}s{at}", if *test_signal { "test_signal" } else { "played" })
        }
        Call::MatchReference { new_file } => format!("match_reference{}", if *new_file { " new_file" } else { "" }),
        Call::SearchCaptures { query, .. } => format!("search_captures \"{}\"", short(query)),
        Call::SuggestCapture { title } => format!("suggest_capture \"{}\"", short(title)),
        Call::ListSavedPresets => "list_saved_presets".into(),
        Call::ReadSavedPreset { name } => format!("read_saved_preset \"{}\"", short(name)),
        Call::RememberTaste { note } => format!("remember_taste \"{}\"", short(note)),
        Call::GetToneGuide { topic } => format!("get_tone_guide {}", topic.as_deref().map(short).unwrap_or_default()),
        Call::SearchEffects { query, .. } => format!("search_effects \"{}\"", short(query)),
        Call::DescribeEffect { model } => format!("describe_effect \"{}\"", short(model)),
        Call::Audition { from } => format!("audition_preset \"{}\"", short(from)),
        Call::ListHlxFiles => "list_hlx_files".into(),
        Call::OpenHlx { name } => format!("open_hlx \"{}\"", short(name)),
        Call::SaveHlx { from, name } => format!(
            "save_hlx {} as {}",
            from.as_deref().map(short).unwrap_or_else(|| "the working draft".into()),
            name.as_deref().map(short).unwrap_or_else(|| "its own name".into())
        ),
        Call::SaveToSlot { slot, from, .. } => {
            format!("save_to_slot {} from {}", short(slot), from.as_deref().map(short).unwrap_or_else(|| "the loaded preset".into()))
        }
        Call::ChangeSlots { op, slot, to, name } => format!(
            "change_slots {op:?} {}{}{}",
            short(slot),
            to.as_deref().map(|t| format!(" and {}", short(t))).unwrap_or_default(),
            name.as_deref().map(|n| format!(" as \"{}\"", short(n))).unwrap_or_default()
        ),
        Call::Edit { summary, ops, sources } => {
            format!("edit_preset {} steps, {} sources \"{}\"", ops.len(), sources.len(), short(summary))
        }
        Call::CreateDraft { name, blocks, .. } => format!("create_draft \"{}\" ({} effects)", short(name), blocks.len()),
    }
}

impl Audit {
    /// `path`: the log file (None keeps lines in memory only, for tests).
    pub fn new(path: Option<PathBuf>) -> Audit {
        // Earlier sessions stay visible: the newest lines of the file are read back.
        let lines = path.as_deref().map(recent).unwrap_or_default();
        Audit { path, lines }
    }

    pub fn record(&mut self, call: &Call, outcome: &str) {
        self.push(format!("{}  ->  {}", summarize(call), outcome));
    }

    /// Something the person did (approved, declined, undid), so the log shows what happened and not only what was asked.
    pub fn event(&mut self, text: &str) {
        let clean: String = text.chars().filter(|c| !c.is_control()).take(120).collect();
        self.push(format!("you: {clean}"));
    }

    fn push(&mut self, body: String) {
        let line = format!("{}  {}", crate::support::stamp(std::time::SystemTime::now()), body);
        if let Some(p) = &self.path {
            append(p, &line);
        }
        self.lines.push(line);
        if self.lines.len() > MAX_LINES {
            self.lines.remove(0);
        }
    }

    /// Forget every line, in memory and in the file.
    pub fn clear(&mut self) {
        self.lines.clear();
        if let Some(p) = &self.path {
            let _ = std::fs::remove_file(p);
        }
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }
}

/// The newest lines of the log file (none when it is missing or unreadable).
fn recent(path: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let all: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    all[all.len().saturating_sub(MAX_LINES)..].iter().map(|l| (*l).to_owned()).collect()
}

fn append(path: &Path, line: &str) {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // A log that grows without end is trimmed: past 256 KB it starts again.
    if std::fs::metadata(path).is_ok_and(|m| m.len() > 256 * 1024) {
        let _ = std::fs::remove_file(path);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_names_the_tool_and_outcome_and_nothing_long() {
        let mut a = Audit::new(None);
        let long = "x".repeat(500);
        a.record(&Call::DescribeEffect { model: long }, "ok");
        let l = &a.lines()[0];
        assert!(l.contains("describe_effect") && l.ends_with("ok"));
        assert!(l.len() < 200);
    }

    #[test]
    fn events_are_logged_and_earlier_sessions_are_read_back() {
        let dir = std::env::temp_dir().join(format!("tonestrand-audit-{}", std::process::id()));
        let file = dir.join("log.txt");
        let _ = std::fs::remove_dir_all(&dir);
        let mut a = Audit::new(Some(file.clone()));
        a.record(&Call::GetRig, "ok");
        a.event("approved: move the delay\nsecond line");
        let b = Audit::new(Some(file.clone()));
        assert_eq!(b.lines().len(), 2);
        assert!(b.lines()[1].contains("you: approved: move the delay"), "{:?}", b.lines());
        assert!(!b.lines()[1].contains('\n'));
        a.clear();
        assert!(a.lines().is_empty() && !file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
