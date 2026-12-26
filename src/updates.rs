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
    /// The `.sha256` file published beside the installer, when the release has one.
    pub checksum: Option<String>,
    /// The Linux `.deb` and tarball, when the release has them (the app only opens them in the browser).
    pub linux_deb: Option<String>,
    pub linux_tarball: Option<String>,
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
fn parse(v: &str) -> (Vec<u64>, Option<(String, Vec<u64>)>) {
    let v = v.trim().trim_start_matches('v');
    let (num, pre) = match v.split_once('-') {
        Some((n, p)) => (n, Some(p)),
        None => (v, None),
    };
    let nums = num.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    let pre = pre.map(|p| {
        let (name, n) = p.split_once('.').unwrap_or((p, "0"));
        // "beta.1.2" counts as 1, 2: every part is compared, not just the first.
        (name.to_string(), n.split('.').map(|x| x.parse().unwrap_or(0)).collect())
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
    let assets = v.get("assets").and_then(|a| a.as_array()).map(Vec::as_slice).unwrap_or_default();
    let (installer, checksum) = read_assets(assets);
    let notes = read_notes(v.get("body").and_then(|b| b.as_str()).unwrap_or(""));
    let (linux_deb, linux_tarball) = read_linux_assets(assets, &version);
    Found::Newer(Release { version, installer, checksum, notes, linux_deb, linux_tarball })
}

/// The release's Linux `.deb` (`tonestrand_<version>_amd64.deb`, with `~` for the `-` of a pre-release) and tarball
/// (`ToneStrand-<version>-linux-x86_64.tar.gz`), by their exact names, and only on this project's releases page.
fn read_linux_assets(assets: &[serde_json::Value], version: &str) -> (Option<String>, Option<String>) {
    let find = |want: String| {
        assets.iter().find_map(|x| {
            (x.get("name").and_then(|n| n.as_str()) == Some(want.as_str()))
                .then(|| x.get("browser_download_url").and_then(|u| u.as_str()))
                .flatten()
                .filter(|u| u.starts_with(DOWNLOADS))
                .map(String::from)
        })
    };
    (find(format!("tonestrand_{}_amd64.deb", version.replace('-', "~"))), find(format!("ToneStrand-{version}-linux-x86_64.tar.gz")))
}

/// Whether this copy was installed by the `.deb` (it lives under `/usr`), so the `.deb` is the file to fetch.
pub fn installed_from_deb() -> bool {
    cfg!(target_os = "linux") && std::env::current_exe().ok().is_some_and(|p| p.starts_with("/usr"))
}

impl Release {
    /// For Linux: the address to open and what to call it. The `.deb` for a copy installed from one, else the tarball,
    /// else whichever exists.
    pub fn linux_download(&self, from_deb: bool) -> Option<(&str, &'static str)> {
        let deb = self.linux_deb.as_deref().map(|u| (u, "Download the .deb"));
        let tar = self.linux_tarball.as_deref().map(|u| (u, "Download the .tar.gz"));
        if from_deb {
            deb.or(tar)
        } else {
            tar.or(deb)
        }
    }
}

/// The installer's download address and the address of its `<installer>.sha256` file, from the release's asset list.
fn read_assets(assets: &[serde_json::Value]) -> (Option<String>, Option<String>) {
    let url_of = |x: &serde_json::Value| x.get("browser_download_url").and_then(|u| u.as_str()).map(String::from);
    let name_of = |x: &serde_json::Value| x.get("name").and_then(|n| n.as_str()).map(String::from);
    let Some((name, installer)) = assets.iter().find_map(|x| {
        let name = name_of(x)?;
        (name.starts_with("ToneStrand-Setup-") && name.ends_with(".exe")).then(|| url_of(x).map(|u| (name, u)))?
    }) else {
        return (None, None);
    };
    let sum_name = format!("{name}.sha256");
    let checksum = assets.iter().find(|x| name_of(x).as_deref() == Some(sum_name.as_str())).and_then(url_of);
    (Some(installer), checksum)
}

/// The hex digest in a `.sha256` file: `<hex>  <name>` (what `sha256sum` writes) or just `<hex>`.
fn read_checksum(text: &str) -> Option<String> {
    let first = text.split_whitespace().next()?;
    (first.len() == 64 && first.chars().all(|c| c.is_ascii_hexdigit())).then(|| first.to_ascii_lowercase())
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
    // Everything here is https only, redirects included (a release page that sent us elsewhere is not trusted).
    c.args(["-sS", "-L", "--fail", "--max-time", "20", "--proto", "=https", "--proto-redir", "=https", "-H", "User-Agent: ToneStrand"]);
    c
}

/// Downloads a small text file over https (blocks). Used for the Box's release information.
pub fn fetch_text(url: &str, max_bytes: u64) -> Result<String, String> {
    let o = curl()
        .args(["--max-filesize", &max_bytes.to_string(), "-H", "Accept: application/vnd.github+json"])
        .arg(url)
        .output()
        .map_err(|_| "could not reach GitHub (curl is missing)".to_string())?;
    if !o.status.success() {
        return Err(String::from_utf8_lossy(&o.stderr).trim().to_string());
    }
    String::from_utf8(o.stdout).map_err(|_| "GitHub's answer could not be read".to_string())
}

/// Downloads a file over https into memory (blocks), at most `max_bytes`.
pub fn fetch_bytes(url: &str, max_bytes: u64) -> Result<Vec<u8>, String> {
    let o = curl()
        .args(["--max-time", "300", "--max-filesize", &max_bytes.to_string()])
        .arg(url)
        .output()
        .map_err(|_| "could not reach GitHub (curl is missing)".to_string())?;
    if !o.status.success() {
        return Err(format!("the download failed: {}", String::from_utf8_lossy(&o.stderr).trim()));
    }
    Ok(o.stdout)
}

/// Asks GitHub whether a newer version exists (blocks; run it on a thread).
pub fn check(current: &str) -> Found {
    sweep_old_downloads();
    // The answer is a few KB of JSON; a far larger one is not it.
    match curl().args(["--max-filesize", "2097152", "-H", "Accept: application/vnd.github+json", LATEST]).output() {
        Ok(o) if o.status.success() => read_release(&String::from_utf8_lossy(&o.stdout), current),
        Ok(o) => Found::Failed(String::from_utf8_lossy(&o.stderr).trim().to_string()),
        Err(_) => Found::Failed("could not reach GitHub (curl is missing)".into()),
    }
}

/// Remove the download folders of earlier updates (`tonestrand-update-*` in the temp folder) once they are a day old:
/// a started installer keeps its own folder while it runs, and is long finished by then.
fn sweep_old_downloads() {
    let Ok(rd) = std::fs::read_dir(std::env::temp_dir()) else { return };
    let day = std::time::Duration::from_secs(24 * 3600);
    for e in rd.flatten() {
        let name = e.file_name();
        if !name.to_str().is_some_and(|n| n.starts_with("tonestrand-update-")) {
            continue;
        }
        let old = e
            .metadata()
            .ok()
            .filter(|m| m.is_dir() && !m.file_type().is_symlink())
            .and_then(|m| m.modified().ok())
            .is_some_and(|t| t.elapsed().is_ok_and(|age| age > day));
        if old {
            let _ = std::fs::remove_dir_all(e.path());
        }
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
    // The installer is only run when it matches the checksum published with the release; a release without one is refused.
    let sum_url = r.checksum.as_ref().ok_or("this release has no checksum file for the installer, so it is not installed from here")?;
    if !sum_url.starts_with(DOWNLOADS) {
        return Err("the checksum is not on this project's releases page".into());
    }
    // A folder of its own that nobody else can have guessed (time and process), made fresh (never reused).
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let dir: PathBuf = std::env::temp_dir().join(format!("tonestrand-update-{nanos}-{}", std::process::id()));
    std::fs::create_dir(&dir).map_err(|e| format!("could not make a folder for the download: {e}"))?;
    let result = download_and_run(&dir, url, sum_url, &r.version);
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    result
}

fn download_and_run(dir: &std::path::Path, url: &str, sum_url: &str, version: &str) -> Result<(), String> {
    let s = curl().args(["--max-filesize", "1024"]).arg(sum_url).output().map_err(|_| "could not run curl".to_string())?;
    if !s.status.success() || s.stdout.len() > 1024 {
        return Err("the installer's checksum could not be downloaded".into());
    }
    let want = read_checksum(&String::from_utf8_lossy(&s.stdout)).ok_or("the installer's checksum file is not readable")?;
    let file = dir.join(format!("ToneStrand-Setup-{version}.exe"));
    let o = curl().args(["--max-time", "300", "-o"]).arg(&file).arg(url).output().map_err(|_| "could not run curl".to_string())?;
    if !o.status.success() {
        let _ = std::fs::remove_file(&file);
        return Err(format!("the download failed: {}", String::from_utf8_lossy(&o.stderr).trim()));
    }
    // A cut-off download is far smaller than the real installer.
    if std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0) < 1_000_000 {
        let _ = std::fs::remove_file(&file);
        return Err("the download was incomplete".into());
    }
    let got = std::fs::File::open(&file).and_then(crate::sha256::hex_of_reader);
    if got.as_deref().ok() != Some(want.as_str()) {
        let _ = std::fs::remove_file(&file);
        return Err("the downloaded installer does not match its checksum, so it was deleted and not run".into());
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
        // More than one number after the name still counts.
        assert!(is_newer("1.0.0-beta.1.2", "1.0.0-beta.1.1"));
        assert!(!is_newer("1.0.0-beta.1.1", "1.0.0-beta.1.2"));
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

    #[test]
    fn a_release_answer_names_the_checksum_of_that_installer() {
        let json = r#"{"tag_name":"v1.0.0-beta.13","assets":[
            {"name":"ToneStrand-Setup-1.0.0-beta.13.exe.sha256","browser_download_url":"https://x/setup.exe.sha256"},
            {"name":"ToneStrand-Setup-1.0.0-beta.13.exe","browser_download_url":"https://x/setup.exe"},
            {"name":"other.sha256","browser_download_url":"https://x/other"}]}"#;
        match read_release(json, "1.0.0-beta.12") {
            Found::Newer(r) => {
                assert_eq!(r.installer.as_deref(), Some("https://x/setup.exe"));
                assert_eq!(r.checksum.as_deref(), Some("https://x/setup.exe.sha256"));
            }
            other => panic!("{other:?}"),
        }
        // A checksum of some other file does not count; neither does one with no installer.
        let none = r#"{"tag_name":"v1.0.0-beta.13","assets":[
            {"name":"ToneStrand-Setup-1.0.0-beta.13.exe","browser_download_url":"https://x/setup.exe"},
            {"name":"other.sha256","browser_download_url":"https://x/other"}]}"#;
        assert!(matches!(read_release(none, "1.0.0-beta.12"), Found::Newer(r) if r.installer.is_some() && r.checksum.is_none()));
        let lone = r#"{"tag_name":"v1.0.0-beta.13","assets":[{"name":"x.exe.sha256","browser_download_url":"https://x/s"}]}"#;
        assert!(matches!(read_release(lone, "1.0.0-beta.12"), Found::Newer(r) if r.installer.is_none() && r.checksum.is_none()));
    }

    #[test]
    fn a_release_answer_names_the_linux_files() {
        let d = "https://github.com/radioactivetoy/ToneStrand/releases/download/v1.3.0-beta.2/";
        let json = format!(
            r#"{{"tag_name":"v1.3.0-beta.2","assets":[
            {{"name":"tonestrand_1.3.0~beta.2_amd64.deb","browser_download_url":"{d}tonestrand_1.3.0~beta.2_amd64.deb"}},
            {{"name":"ToneStrand-1.3.0-beta.2-linux-x86_64.tar.gz","browser_download_url":"{d}t.tar.gz"}},
            {{"name":"tonestrand_9.9.9_amd64.deb","browser_download_url":"{d}other.deb"}}]}}"#
        );
        let Found::Newer(r) = read_release(&json, "1.2.1") else { panic!() };
        assert!(r.linux_deb.as_deref().is_some_and(|u| u.ends_with("1.3.0~beta.2_amd64.deb")));
        assert!(r.linux_tarball.as_deref().is_some_and(|u| u.ends_with("t.tar.gz")));
        assert_eq!(r.linux_download(true).map(|x| x.1), Some("Download the .deb"));
        assert_eq!(r.linux_download(false).map(|x| x.1), Some("Download the .tar.gz"));
        // A file from anywhere but this project's releases is not offered; nor is a release without Linux files.
        let off = r#"{"tag_name":"v1.3.0","assets":[{"name":"tonestrand_1.3.0_amd64.deb","browser_download_url":"https://evil/x.deb"}]}"#;
        let Found::Newer(r) = read_release(off, "1.2.1") else { panic!() };
        assert!(r.linux_download(true).is_none());
    }

    #[test]
    fn the_checksum_file_is_read_with_or_without_a_name() {
        let hex = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(read_checksum(&format!("{hex}  ToneStrand-Setup-1.0.0.exe\n")).as_deref(), Some(hex));
        assert_eq!(read_checksum(&format!("{hex}\r\n")).as_deref(), Some(hex));
        assert_eq!(read_checksum(&format!("{}  x.exe", hex.to_uppercase())).as_deref(), Some(hex));
        assert_eq!(read_checksum("abc  x.exe"), None);
        assert_eq!(read_checksum(&format!("{}zz", &hex[..62])), None);
        assert_eq!(read_checksum(""), None);
        assert_eq!(read_checksum("<html>Not found</html>"), None);
    }
}
