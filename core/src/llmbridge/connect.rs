//! "Add ToneStrand to this AI app": writes the MCP server entry into the app's own config file.
//!
//! The rules (the files belong to other programs): nothing is written unless the person clicked; the old file is
//! copied aside first; everything already in the file is kept; a file that does not parse is left alone and the
//! reason is told; only the `tonestrand` entry is added (or its program path refreshed). The apps and where each keeps
//! its file were taken from their documentation (see `docs/LLM_BRIDGE.md`).

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// The AI apps ToneStrand knows how to set up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum App {
    ClaudeDesktop,
    Antigravity,
    /// OpenAI's Codex (CLI, IDE extension and the ChatGPT desktop app share this one file).
    Codex,
}

impl App {
    pub const ALL: [App; 3] = [App::ClaudeDesktop, App::Antigravity, App::Codex];

    pub fn label(self) -> &'static str {
        match self {
            App::ClaudeDesktop => "Claude Desktop",
            App::Antigravity => "Google Antigravity",
            App::Codex => "OpenAI Codex / ChatGPT desktop",
        }
    }
}

/// Where the folders that matter live; passed in so tests can use a temporary home.
#[derive(Clone, Debug)]
pub struct Env {
    pub home: PathBuf,
    /// The per-user config folder (`%APPDATA%`, `~/Library/Application Support`, `~/.config`).
    pub config: PathBuf,
    /// `%LOCALAPPDATA%` (where Microsoft Store apps keep their files); `None` off Windows.
    pub local: Option<PathBuf>,
}

impl Env {
    pub fn current() -> Option<Env> {
        let home = dirs::home_dir()?;
        let config = dirs::config_dir()?;
        let local = cfg!(windows).then(dirs::data_local_dir).flatten();
        Some(Env { home, config, local })
    }
}

/// The config files of an app on this computer: those whose folder exists, i.e. the app is there.
pub fn files(app: App, env: &Env) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = Vec::new();
    match app {
        App::ClaudeDesktop => {
            all.push(env.config.join("Claude").join("claude_desktop_config.json"));
            // The Microsoft Store (MSIX) build keeps its own copy under Packages\Claude_<id>.
            if let Some(local) = &env.local {
                if let Ok(rd) = std::fs::read_dir(local.join("Packages")) {
                    for e in rd.flatten() {
                        if e.file_name().to_string_lossy().starts_with("Claude_") {
                            all.push(e.path().join("LocalCache").join("Roaming").join("Claude").join("claude_desktop_config.json"));
                        }
                    }
                }
            }
        }
        App::Antigravity => all.push(env.home.join(".gemini").join("config").join("mcp_config.json")),
        App::Codex => all.push(env.home.join(".codex").join("config.toml")),
    }
    all.retain(|f| match app {
        // Antigravity's folder is made on demand when the app's own ~/.gemini is there.
        App::Antigravity => f.exists() || env.home.join(".gemini").is_dir(),
        _ => f.exists() || f.parent().is_some_and(Path::is_dir),
    });
    all
}

/// What setting up one file did (or would do).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Added,
    /// The entry was there with another program path; it now points at this one.
    Updated,
    AlreadySet,
    /// Left untouched, with the reason.
    Refused(String),
}

const NAME: &str = "tonestrand";
const MAX_FILE: usize = 4 << 20;

/// Set one config file up. `exe` is this program's path. `now` names the backup.
pub fn setup(app: App, file: &Path, exe: &str, now: std::time::SystemTime) -> Result<Outcome, String> {
    let old = match std::fs::metadata(file) {
        Ok(m) if m.len() as usize > MAX_FILE => return Ok(Outcome::Refused("the file is unusually large".into())),
        Ok(_) => Some(std::fs::read(file).map_err(|e| format!("could not read {}: {e}", file.display()))?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("could not open {}: {e}", file.display())),
    };
    let text = match &old {
        Some(b) => match std::str::from_utf8(b) {
            Ok(t) => t.to_owned(),
            Err(_) => return Ok(Outcome::Refused("the file is not plain text".into())),
        },
        None => String::new(),
    };
    let (new_text, outcome) = match app {
        App::Codex => edit_toml(&text, exe),
        _ => edit_json(&text, exe),
    }?;
    if outcome == Outcome::AlreadySet || matches!(outcome, Outcome::Refused(_)) {
        return Ok(outcome);
    }
    if let Some(b) = &old {
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let backup = file.with_file_name(format!("{name}.tonestrand-backup-{}", crate::support::stamp(now)));
        crate::files::write_atomic(&backup, b).map_err(|e| format!("could not back up {}: {e}", file.display()))?;
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    }
    crate::files::write_atomic(file, new_text.as_bytes()).map_err(|e| format!("could not write {}: {e}", file.display()))?;
    Ok(outcome)
}

fn edit_json(text: &str, exe: &str) -> Result<(String, Outcome), String> {
    let mut root: Value = if text.trim().is_empty() {
        json!({})
    } else {
        match serde_json::from_str(text) {
            Ok(v) => v,
            Err(e) => return Ok((String::new(), Outcome::Refused(format!("the file is not valid JSON ({e}); fix or remove it first")))),
        }
    };
    let Some(obj) = root.as_object_mut() else {
        return Ok((String::new(), Outcome::Refused("the file does not hold a JSON object".into())));
    };
    let servers = obj.entry("mcpServers").or_insert_with(|| json!({}));
    let Some(servers) = servers.as_object_mut() else {
        return Ok((String::new(), Outcome::Refused("\"mcpServers\" in the file is not an object".into())));
    };
    let entry = json!({"command": exe, "args": ["--mcp"]});
    let outcome = match servers.get(NAME) {
        Some(e) if e == &entry => return Ok((String::new(), Outcome::AlreadySet)),
        Some(_) => Outcome::Updated,
        None => Outcome::Added,
    };
    servers.insert(NAME.into(), entry);
    let mut out = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    out.push('\n');
    Ok((out, outcome))
}

fn edit_toml(text: &str, exe: &str) -> Result<(String, Outcome), String> {
    use toml_edit::{value, Array, DocumentMut, Item, Table};
    let mut doc: DocumentMut = match text.parse() {
        Ok(d) => d,
        Err(e) => {
            return Ok((String::new(), Outcome::Refused(format!("the file is not valid TOML ({}); fix or remove it first", e.message()))))
        }
    };
    let mut args = Array::new();
    args.push("--mcp");
    let servers = doc.entry("mcp_servers").or_insert_with(|| {
        let mut t = Table::new();
        t.set_implicit(true);
        Item::Table(t)
    });
    let Some(servers) = servers.as_table_mut() else {
        return Ok((String::new(), Outcome::Refused("\"mcp_servers\" in the file is not a table".into())));
    };
    let outcome = match servers.get(NAME) {
        Some(Item::Table(t)) if t.get("command").and_then(Item::as_str) == Some(exe) && t.len() >= 2 => {
            return Ok((String::new(), Outcome::AlreadySet))
        }
        Some(Item::Table(_)) => Outcome::Updated,
        Some(_) => return Ok((String::new(), Outcome::Refused("\"tonestrand\" in the file is not a table".into()))),
        None => Outcome::Added,
    };
    if let Some(Item::Table(t)) = servers.get_mut(NAME) {
        t.insert("command", value(exe));
        t.insert("args", value(args));
    } else {
        let mut t = Table::new();
        t.insert("command", value(exe));
        t.insert("args", value(args));
        servers.insert(NAME, Item::Table(t));
    }
    Ok((doc.to_string(), outcome))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ts-connect-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn json_keeps_everything_and_backs_the_old_file_up() {
        let d = tmp("json");
        let f = d.join("claude_desktop_config.json");
        let old = r#"{"theme":"dark","mcpServers":{"other":{"command":"x","args":["a"]}}}"#;
        std::fs::write(&f, old).unwrap();
        assert_eq!(setup(App::ClaudeDesktop, &f, "/bin/ts", SystemTime::now()).unwrap(), Outcome::Added);
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
        assert_eq!(v["theme"], "dark");
        assert_eq!(v["mcpServers"]["other"]["command"], "x");
        assert_eq!(v["mcpServers"]["tonestrand"]["args"][0], "--mcp");
        let backups: Vec<_> =
            std::fs::read_dir(&d).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("backup")).collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(std::fs::read_to_string(backups[0].path()).unwrap(), old);
        // Again: nothing to do, and no second backup.
        assert_eq!(setup(App::ClaudeDesktop, &f, "/bin/ts", SystemTime::now()).unwrap(), Outcome::AlreadySet);
        // A moved program is refreshed.
        assert_eq!(setup(App::ClaudeDesktop, &f, "/bin/ts2", SystemTime::now()).unwrap(), Outcome::Updated);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_file_that_does_not_parse_is_left_untouched() {
        let d = tmp("bad");
        for (app, name, body) in
            [(App::ClaudeDesktop, "a.json", "{ not json"), (App::Antigravity, "b.json", "[1,2]"), (App::Codex, "c.toml", "key = = 1")]
        {
            let f = d.join(name);
            std::fs::write(&f, body).unwrap();
            let r = setup(app, &f, "/bin/ts", SystemTime::now()).unwrap();
            assert!(matches!(r, Outcome::Refused(_)), "{r:?}");
            assert_eq!(std::fs::read_to_string(&f).unwrap(), body);
        }
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 3, "no backups or temp files left");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_missing_file_is_created_and_toml_keeps_comments() {
        let d = tmp("new");
        let f = d.join("sub").join("mcp_config.json");
        assert_eq!(setup(App::Antigravity, &f, "C:\\Program Files\\ts.exe", SystemTime::now()).unwrap(), Outcome::Added);
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
        assert_eq!(v["mcpServers"]["tonestrand"]["command"], "C:\\Program Files\\ts.exe");
        let t = d.join("config.toml");
        std::fs::write(&t, "# my settings\nmodel = \"x\"\n\n[mcp_servers.other]\ncommand = \"y\"\n").unwrap();
        assert_eq!(setup(App::Codex, &t, "C:\\ts.exe", SystemTime::now()).unwrap(), Outcome::Added);
        let s = std::fs::read_to_string(&t).unwrap();
        assert!(s.contains("# my settings") && s.contains("[mcp_servers.other]") && s.contains("[mcp_servers.tonestrand]"), "{s}");
        let doc: toml_edit::DocumentMut = s.parse().unwrap();
        assert_eq!(doc["mcp_servers"]["tonestrand"]["command"].as_str(), Some("C:\\ts.exe"));
        assert_eq!(setup(App::Codex, &t, "C:\\ts.exe", SystemTime::now()).unwrap(), Outcome::AlreadySet);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn only_apps_that_are_there_are_offered() {
        let d = tmp("env");
        let env = Env { home: d.join("home"), config: d.join("cfg"), local: Some(d.join("local")) };
        for a in App::ALL {
            assert!(files(a, &env).is_empty());
        }
        std::fs::create_dir_all(env.home.join(".codex")).unwrap();
        std::fs::create_dir_all(env.config.join("Claude")).unwrap();
        std::fs::create_dir_all(env.local.as_ref().unwrap().join("Packages/Claude_abc/LocalCache/Roaming/Claude")).unwrap();
        assert_eq!(files(App::Codex, &env), vec![env.home.join(".codex/config.toml")]);
        assert_eq!(files(App::ClaudeDesktop, &env).len(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }
}
