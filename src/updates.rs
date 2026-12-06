//! Looking for a newer ToneStrand on GitHub, and installing it from inside the app (Windows).
//!
//! The web request goes through `curl` (Windows 10 and later ship it), so the program needs no
//! TLS library of its own. Nothing is sent but the request itself; it is made once at start
//! (unless switched off in Settings) and whenever "Check now" is pressed.

use std::path::PathBuf;
use std::process::Command;

const LATEST: &str = "https://api.github.com/repos/radioactivetoy/ToneStrand/releases/latest";
const DOWNLOADS: &str = "https://github.com/radioactivetoy/ToneStrand/releases/download/";
pub const RELEASES_PAGE: &str = "https://github.com/radioactivetoy/ToneStrand/releases/latest";

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    /// The version, e.g. `1.0.0-beta.13`.
    pub version: String,
    /// The Windows installer to download, when the release has one.
    pub installer: Option<String>,
    /// What is new in it, as plain lines (empty when the release says nothing).
    pub notes: Vec<Note>,
}

/// A line of a release's notes.
#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    Heading(String),
    Item(String),
    Text(String),
}

/// What a check found.
#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    /// This is the newest.
    Current,
    Newer(Release),
    Failed(String),
}

/// `1.0.0-beta.12` as something comparable: the numbers, then the pre-release part. A release
/// is newer than any of its pre-releases, and `beta.12` than `beta.9`.
fn parse(v: &str) -> (Vec<u64>, Option<(String, u64)>) {
    let v = v.trim().trim_start_matches('v');
    let (num, pre) = match v.split_once('-') {
        Some((n, p)) => (n, Some(p)),
        None => (v, None),
    };
    let nums = num.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    let pre = pre.map(|p| {
        let (name, n) = p.split_once('.').unwrap_or((p, "0"));
        (name.to_string(), n.parse().unwrap_or(0))
    });
    (nums, pre)
}

/// Whether `latest` is a newer version than `current`.
pub fn is_newer(latest: &str, current: &str) -> bool {
    let (ln, lp) = parse(latest);
    let (cn, cp) = parse(current);
    if ln != cn {
        return ln > cn;
    }
    match (lp, cp) {
        (None, Some(_)) => true,
        (Some(_), None) => false,
        (Some(a), Some(b)) => a > b,
        (None, None) => false,
    }
}

/// Reads GitHub's answer for the latest release.
pub fn read_release(json: &str, current: &str) -> Found {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return Found::Failed("GitHub's answer could not be read".into());
    };
    let Some(tag) = v.get("tag_name").and_then(|t| t.as_str()) else {
        return Found::Failed("GitHub's answer has no version".into());
    };
    let version = tag.trim_start_matches('v').to_string();
    if !is_newer(&version, current) {
        return Found::Current;
    }
    let installer = v.get("assets").and_then(|a| a.as_array()).and_then(|a| {
        a.iter().find_map(|x| {
            let name = x.get("name")?.as_str()?;
            (name.starts_with("ToneStrand-Setup-") && name.ends_with(".exe"))
                .then(|| x.get("browser_download_url")?.as_str().map(String::from))?
        })
    });
    let notes = read_notes(v.get("body").and_then(|b| b.as_str()).unwrap_or(""));
    Found::Newer(Release { version, installer, notes })
}

/// The release's text up to its install instructions (the release workflow puts the changelog
/// section first), with the Markdown marks taken out.
fn read_notes(body: &str) -> Vec<Note> {
    let mut out = Vec::new();
    for line in body.lines().map(str::trim) {
        if line.starts_with("### Install") || line.starts_with("### Android (work in progress)") {
            break;
        }
        if line.is_empty() {
            continue;
        }
        if let Some(h) = line.strip_prefix('#') {
            out.push(Note::Heading(plain(h.trim_start_matches('#').trim())));
        } else if let Some(i) = line.strip_prefix("- ") {
            out.push(Note::Item(plain(i)));
        } else {
            out.push(Note::Text(plain(line)));
        }
    }
    out
}

/// Bold and code marks dropped, `[text](address)` reduced to its text.
fn plain(s: &str) -> String {
    let s = s.replace("**", "").replace('`', "");
    let mut out = String::new();
    let mut rest = s.as_str();
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        let link = after.find("](").and_then(|mid| after[mid + 2..].find(')').map(|end| (mid, mid + 2 + end)));
        let Some((mid, end)) = link else { break };
        out.push_str(&rest[..open]);
        out.push_str(&after[..mid]);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

fn curl() -> Command {
    let mut c = Command::new("curl");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // no console window
    }
    c.args(["-sS", "-L", "--fail", "--max-time", "20", "-H", "User-Agent: ToneStrand"]);
    c
}

/// Asks GitHub whether a newer version exists (blocks; run it on a thread).
pub fn check(current: &str) -> Found {
    match curl().args(["-H", "Accept: application/vnd.github+json", LATEST]).output() {
        Ok(o) if o.status.success() => read_release(&String::from_utf8_lossy(&o.stdout), current),
        Ok(o) => Found::Failed(String::from_utf8_lossy(&o.stderr).trim().to_string()),
        Err(_) => Found::Failed("could not reach GitHub (curl is missing)".into()),
    }
}

/// Whether this copy was put in place by the installer (so running a newer installer replaces
/// it); a copy unpacked from the zip is updated by hand.
pub fn installed_copy() -> bool {
    cfg!(windows) && std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("unins000.exe").exists())).unwrap_or(false)
}

/// Downloads the installer and starts it quietly; the caller then closes the app, and the
/// installer starts the new one when it is done (blocks while downloading; run it on a thread).
pub fn install(r: &Release) -> Result<(), String> {
    let url = r.installer.as_ref().ok_or("this release has no Windows installer")?;
    // What the release data says is not trusted blindly: the file comes from this project's releases over https, and
    // the version is only ever a file name part.
    if !url.starts_with(DOWNLOADS) {
        return Err("the installer is not on this project's releases page".into());
    }
    if r.version.is_empty() || !r.version.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') {
        return Err("the release has an odd version name".into());
    }
    let dir: PathBuf = std::env::temp_dir().join(format!("tonestrand-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("could not make a folder for the download: {e}"))?;
    let file = dir.join(format!("ToneStrand-Setup-{}.exe", r.version));
    let o = curl()
        .args(["--proto", "=https", "--proto-redir", "=https", "--max-time", "300", "-o"])
        .arg(&file)
        .arg(url)
        .output()
        .map_err(|_| "could not run curl".to_string())?;
    if !o.status.success() {
        let _ = std::fs::remove_file(&file);
        return Err(format!("the download failed: {}", String::from_utf8_lossy(&o.stderr).trim()));
    }
    // A cut-off download is far smaller than the real installer.
    if std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0) < 1_000_000 {
        let _ = std::fs::remove_file(&file);
        return Err("the download was incomplete".into());
    }
    Command::new(&file)
        .args(["/SILENT", "/CLOSEAPPLICATIONS", "/relaunch=1"])
        .spawn()
        .map_err(|e| format!("could not start the installer: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number_and_beta() {
        assert!(is_newer("1.0.0-beta.13", "1.0.0-beta.12"));
        assert!(is_newer("1.0.0-beta.10", "1.0.0-beta.9"));
        assert!(!is_newer("1.0.0-beta.12", "1.0.0-beta.12"));
        assert!(!is_newer("1.0.0-beta.11", "1.0.0-beta.12"));
        assert!(is_newer("1.0.0", "1.0.0-beta.12"));
        assert!(!is_newer("1.0.0-beta.12", "1.0.0"));
        assert!(is_newer("1.1.0-beta.1", "1.0.0"));
        assert!(!is_newer("1.0.0", "1.0.0"));
    }

    #[test]
    fn the_notes_stop_before_the_install_instructions() {
        let body = "
### Fixed ([#3](https://x/3))
- **Opening** a `.hlx` keeps its blocks.

### Install
- the exe";
        assert_eq!(read_notes(body), vec![Note::Heading("Fixed (#3)".into()), Note::Item("Opening a .hlx keeps its blocks.".into())]);
        assert_eq!(read_notes("No changes."), vec![Note::Text("No changes.".into())]);
        assert!(read_notes("").is_empty());
    }

    #[test]
    fn a_release_answer_names_the_installer() {
        let json = r#"{"tag_name":"v1.0.0-beta.13","assets":[
            {"name":"ToneStrand-1.0.0-beta.13-windows.zip","browser_download_url":"https://x/zip"},
            {"name":"ToneStrand-Setup-1.0.0-beta.13.exe","browser_download_url":"https://x/setup.exe"}]}"#;
        match read_release(json, "1.0.0-beta.12") {
            Found::Newer(r) => {
                assert_eq!(r.version, "1.0.0-beta.13");
                assert_eq!(r.installer.as_deref(), Some("https://x/setup.exe"));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(read_release(json, "1.0.0-beta.13"), Found::Current);
        assert!(matches!(read_release("nope", "1.0.0"), Found::Failed(_)));
    }
}
