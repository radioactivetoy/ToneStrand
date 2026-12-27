//! Updating the ToneStrand Box over Wi-Fi: what the newest Box release offers, whether this Box needs it, and sending it.
//!
//! The Box's own firmware does the checking that matters (token, signature, chip, version, room, and going back to the old version if
//! the new one does not start): see the Box repository, `docs/dev/ota.md`. This side makes sure the file is the one the release names
//! (SHA-256), sends it, and then watches the Box come back. Nothing here talks to the pedal.
//!
//! A release has `update.json` (`version`, `file`, `size`, `sha256`, `signature`) and the image it names; both are assets of the release.

use std::io::Read;
use std::time::{Duration, Instant};

use serde_json::Value;

/// Where the newest Box release is announced.
pub const LATEST: &str = "https://api.github.com/repos/radioactivetoy/tonestrand-box/releases/latest";
/// The image is about 6 MB; much more is not it.
pub const MAX_IMAGE: u64 = 8 << 20;

/// What the newest release offers.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub version: String,
    pub size: u64,
    pub sha256: String,
    /// ECDSA signature of the image's SHA-256, hex (the Box checks it; ToneStrand only passes it on).
    pub signature: String,
    pub image_url: String,
}

/// The two files of a release that carry an update: (`update.json` URL, image file name as `update.json` names it is checked later).
pub fn find_update_json(release: &str) -> Option<String> {
    let v: Value = serde_json::from_str(release).ok()?;
    v.get("assets")?.as_array()?.iter().find_map(|a| {
        (a.get("name")?.as_str()? == "update.json").then(|| a.get("browser_download_url")?.as_str().map(str::to_owned)).flatten()
    })
}

/// The version a release announces (its tag without the `v`).
pub fn release_version(release: &str) -> Option<String> {
    let v: Value = serde_json::from_str(release).ok()?;
    Some(v.get("tag_name")?.as_str()?.trim_start_matches('v').to_owned())
}

/// Reads `update.json` against the release's asset list.
pub fn read_offer(release: &str, update_json: &str) -> Result<Offer, String> {
    let r: Value = serde_json::from_str(release).map_err(|_| "GitHub's answer could not be read".to_string())?;
    let u: Value = serde_json::from_str(update_json).map_err(|_| "the release's update.json could not be read".to_string())?;
    let s = |k: &str| u.get(k).and_then(Value::as_str).map(str::to_owned);
    let version = s("version").ok_or("update.json has no version")?;
    let file = s("file").ok_or("update.json names no file")?;
    let sha256 = s("sha256").ok_or("update.json has no checksum")?.to_ascii_lowercase();
    let signature = s("signature").ok_or("update.json has no signature")?.to_ascii_lowercase();
    let size = u.get("size").and_then(Value::as_u64).ok_or("update.json has no size")?;
    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("update.json has a checksum that is not a SHA-256".into());
    }
    if signature.len() < 16 || signature.len() > 160 || signature.len() % 2 != 0 || !signature.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("update.json has a signature that is not hex".into());
    }
    if !(1024..=MAX_IMAGE).contains(&size) {
        return Err("update.json gives an image size that cannot be right".into());
    }
    if file.contains('/') || file.contains('\\') {
        return Err("update.json names a file with a path".into());
    }
    let image_url = r
        .get("assets")
        .and_then(Value::as_array)
        .and_then(|a| {
            a.iter().find_map(|x| {
                (x.get("name")?.as_str()? == file).then(|| x.get("browser_download_url")?.as_str().map(str::to_owned)).flatten()
            })
        })
        .ok_or("the release does not have the image update.json names")?;
    if !image_url.starts_with("https://github.com/radioactivetoy/tonestrand-box/releases/download/") {
        return Err("the image is not from the Box's releases".into());
    }
    Ok(Offer { version, size, sha256, signature, image_url })
}

/// What a Box says about its software (`GET /api/relay`).
#[derive(Clone, Debug, PartialEq)]
pub struct BoxSoftware {
    /// Its version; none on 1.4.x and older, which do not report one.
    pub fw: Option<String>,
    /// It can take an update over Wi-Fi (`"update":1`).
    pub can_update: bool,
    /// ToneStrand has the pedal through this Box right now.
    pub client: bool,
}

pub fn read_software(relay_json: &str) -> Option<BoxSoftware> {
    let v: Value = serde_json::from_str(relay_json).ok()?;
    v.get("ok")?;
    Some(BoxSoftware {
        fw: v.get("fw").and_then(Value::as_str).map(str::to_owned),
        can_update: v.get("update").and_then(Value::as_u64) == Some(1),
        client: v.get("client").and_then(Value::as_bool).unwrap_or(false),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The Box has this version.
    Current,
    /// The release is newer (or replaces a test build).
    Available,
    /// The Box's firmware cannot take updates over Wi-Fi yet: one update by cable first.
    NeedsCable,
    /// The release is older than what the Box runs. Going back is done by cable.
    Older,
}

fn nums(v: &str) -> [u32; 3] {
    let v = v.trim().trim_start_matches('v');
    let core = v.split('-').next().unwrap_or("");
    let mut out = [0u32; 3];
    for (i, p) in core.split('.').take(3).enumerate() {
        out[i] = p.parse().unwrap_or(0);
    }
    out
}

pub fn verdict(b: &BoxSoftware, offer: &Offer) -> Verdict {
    if !b.can_update {
        return Verdict::NeedsCable;
    }
    let Some(fw) = b.fw.as_deref() else { return Verdict::NeedsCable };
    match nums(&offer.version).cmp(&nums(fw)) {
        std::cmp::Ordering::Greater => Verdict::Available,
        std::cmp::Ordering::Less => Verdict::Older,
        // The same numbers: a test build ("1.5.0-t1") is replaced by the release, nothing else.
        std::cmp::Ordering::Equal => {
            if fw.contains('-') && !offer.version.contains('-') {
                Verdict::Available
            } else {
                Verdict::Current
            }
        }
    }
}

/// The Box's refusal in everyday words.
pub fn explain(error: &str) -> String {
    match error {
        "unauthorized" => "The Box did not accept ToneStrand's pairing. Pair again, then retry.",
        "busy" => "The Box is already taking an update.",
        "busy_pedal" => {
            "ToneStrand or a recording is using the pedal through this Box. Disconnect first, wait for a recording to end, then retry."
        }
        "restarting" => "The Box is restarting. Wait a moment and look again.",
        "low_memory" => "The Box is short of memory. Restart it (power off and on) and retry.",
        "older_version" => "The Box runs a newer version than this one. Going back to an older version is done with the cable.",
        "other_app" | "wrong_chip" | "not_an_image" => "The Box did not take this file as its software. Nothing was changed.",
        "too_large" => "The file is bigger than the Box has room for. Nothing was changed.",
        "hash_mismatch" => "The file arrived changed, so the Box did not use it. Nothing was changed. Try again.",
        "bad_signature" => "The Box does not trust this file's signature, so it did not use it. Nothing was changed.",
        "image_invalid" | "bad_size" | "no_hash" | "no_signature" => "The Box found the file damaged or incomplete. Nothing was changed.",
        "write_failed" | "begin_failed" | "switch_failed" | "no_slot" => {
            "The Box could not write the update. It keeps running its old version."
        }
        "origin_not_allowed" => "The Box refused the request.",
        other => return format!("The Box refused the update ({other}). It keeps running its old version."),
    }
    .to_owned()
}

/// A reader that tells how far it has come.
struct Progress<R, F: FnMut(u64)> {
    inner: R,
    done: u64,
    report: F,
}

impl<R: Read, F: FnMut(u64)> Read for Progress<R, F> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.done += n as u64;
        (self.report)(self.done);
        Ok(n)
    }
}

/// Sends the image (blocks). `report` gets the bytes sent so far. Ok means the Box has accepted it and is restarting.
pub fn send(host: &str, token: &str, image: &[u8], offer: &Offer, report: impl FnMut(u64)) -> Result<(), String> {
    let url = format!("http://{}/api/update", crate::boxes::url_host(host));
    let agent = ureq::AgentBuilder::new()
        .resolver(crate::offline::BoxResolver)
        .redirects(0)
        .timeout_connect(Duration::from_secs(5))
        // The Box writes while it receives (about 0.5 MB/s over Wi-Fi), then checks the whole image.
        .timeout(Duration::from_secs(180))
        .build();
    let body = Progress { inner: std::io::Cursor::new(image), done: 0, report };
    let resp = agent
        .post(&url)
        .set("Authorization", &format!("Bearer {token}"))
        .set("Content-Type", "application/octet-stream")
        .set("Content-Length", &image.len().to_string())
        .set("X-Image-Sha256", &offer.sha256)
        .set("X-Signature", &offer.signature)
        .send(body);
    match resp {
        Ok(_) => Ok(()),
        Err(ureq::Error::Status(_, r)) => {
            let v: Value = r.into_json().unwrap_or(Value::Null);
            Err(explain(v.get("error").and_then(Value::as_str).unwrap_or("no reason given")))
        }
        Err(e) => Err(format!("the Box stopped answering while the update was sent ({e}). It keeps running its old version unless it had received everything.")),
    }
}

/// How the update ended, seen from outside.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// The Box runs the new version and stayed up for the whole watch.
    Updated(String),
    /// The Box answered with the new version, then went back to the old one (the new one did not stay up).
    WentBack(String),
    /// Like `WentBack`, but the Box says the chip restarted by itself at the new version's first start (a rare start-up fault, not a problem
    /// with the update): sending the same update again is fine.
    WentBackAtStart(String),
    /// The Box did not come back in time.
    Silent,
}

/// What the Box says about its last update trial (`GET /api/update`): is it a start-up fault of the chip, and the Box's own words.
#[derive(Clone, Debug, PartialEq)]
pub struct TrialReport {
    pub startup_fault: bool,
    pub text: String,
}

pub fn read_trial(update_json: &str) -> Option<TrialReport> {
    let v: Value = serde_json::from_str(update_json).ok()?;
    if v.get("ok").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    Some(TrialReport {
        startup_fault: v.get("startup_fault").and_then(Value::as_bool).unwrap_or(false),
        text: v.get("last_trial").and_then(Value::as_str).unwrap_or_default().to_owned(),
    })
}

/// After the Box went back: was it a start-up fault? (The Box's answer decides; no answer means an ordinary "went back".)
pub fn classify_back(version: String, report: Option<TrialReport>) -> Outcome {
    match report {
        Some(r) if r.startup_fault => Outcome::WentBackAtStart(version),
        _ => Outcome::WentBack(version),
    }
}

/// How many start-up faults in a row ToneStrand offers to try again after.
pub const MAX_STARTUP_RETRIES: u32 = 2;

/// How often the Box is asked while it restarts, and how long the new version must stay up before the update counts as done (it confirms
/// itself after 45 s; before that, a fault sends the Box back to the old version).
pub const POLL: Duration = Duration::from_secs(2);
pub const STAY_UP: Duration = Duration::from_secs(60);
pub const PATIENCE: Duration = Duration::from_secs(150);

/// Watches the Box after it accepted the update: it goes quiet while it restarts, then answers with the new version, and must still show it
/// `stay_up` later. `get` asks the Box (None: no answer); `say` gets a line of progress.
pub fn watch(
    new_version: &str,
    mut get: impl FnMut() -> Option<BoxSoftware>,
    mut say: impl FnMut(&str),
    poll: Duration,
    stay_up: Duration,
    patience: Duration,
) -> Outcome {
    let start = Instant::now();
    let mut restarted = false;
    let mut first_new: Option<Instant> = None;
    loop {
        std::thread::sleep(poll);
        match get() {
            Some(b) => {
                let running = b.fw.unwrap_or_default();
                if running == new_version {
                    let since = *first_new.get_or_insert_with(Instant::now);
                    let up = since.elapsed();
                    if up >= stay_up {
                        return Outcome::Updated(running);
                    }
                    say(&format!("The Box runs {running}. Making sure it stays up ({}s)...", (stay_up - up).as_secs() + 1));
                } else if restarted || first_new.is_some() {
                    // It came back, and it is not the new version: the Box went back to the old one.
                    return Outcome::WentBack(running);
                } else {
                    say("Waiting for the Box to restart...");
                }
            }
            None => {
                restarted = true;
                say("The Box is restarting...");
            }
        }
        if start.elapsed() > patience {
            return Outcome::Silent;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REL: &str = r#"{"tag_name":"v1.5.0","assets":[
        {"name":"update.json","browser_download_url":"https://github.com/radioactivetoy/tonestrand-box/releases/download/v1.5.0/update.json"},
        {"name":"tonestrand-box-app-1.5.0.bin","browser_download_url":"https://github.com/radioactivetoy/tonestrand-box/releases/download/v1.5.0/tonestrand-box-app-1.5.0.bin"}]}"#;

    fn upd(extra: &str) -> String {
        format!(
            r#"{{"version":"1.5.0","file":"tonestrand-box-app-1.5.0.bin","size":5571068,"sha256":"{}","signature":"3045022100aabbccddeeff00112233445566778899"{extra}}}"#,
            "ab".repeat(32)
        )
    }

    fn offer() -> Offer {
        read_offer(REL, &upd("")).unwrap()
    }

    #[test]
    fn a_release_names_its_update_file_and_the_image() {
        assert!(find_update_json(REL).unwrap().ends_with("/v1.5.0/update.json"));
        assert_eq!(find_update_json(r#"{"assets":[]}"#), None);
        let o = offer();
        assert_eq!((o.version.as_str(), o.size), ("1.5.0", 5571068));
        assert!(o.image_url.ends_with("tonestrand-box-app-1.5.0.bin"));
    }

    #[test]
    fn a_release_names_its_version() {
        assert_eq!(release_version(REL).as_deref(), Some("1.5.0"));
        assert_eq!(release_version("{}"), None);
    }

    #[test]
    fn an_update_file_that_cannot_be_trusted_is_refused() {
        let bad = |s: String| read_offer(REL, &s).is_err();
        assert!(bad(upd("").replace("5571068", "12")));
        assert!(bad(upd("").replace("5571068", "99999999")));
        assert!(bad(upd("").replace(&"ab".repeat(32), "zz")));
        assert!(bad(upd("").replace("tonestrand-box-app-1.5.0.bin", "../x.bin")));
        assert!(bad(upd("").replace("tonestrand-box-app-1.5.0.bin", "other.bin")));
        assert!(bad(upd("").replace("3045022100aabbccddeeff00112233445566778899", "30")));
        assert!(read_offer(REL, "{").is_err());
        let elsewhere = REL.replace("radioactivetoy/tonestrand-box", "someone/else");
        assert!(read_offer(&elsewhere, &upd("")).is_err());
    }

    #[test]
    fn what_a_box_says_about_its_software() {
        let b = read_software(r#"{"ok":true,"client":false,"update":1,"fw":"1.4.9"}"#).unwrap();
        assert_eq!(b, BoxSoftware { fw: Some("1.4.9".into()), can_update: true, client: false });
        let old = read_software(r#"{"ok":true,"client":true}"#).unwrap();
        assert_eq!(old, BoxSoftware { fw: None, can_update: false, client: true });
        assert_eq!(read_software("nonsense"), None);
    }

    #[test]
    fn the_verdict_follows_the_versions() {
        let b = |fw: &str, can| BoxSoftware { fw: Some(fw.into()), can_update: can, client: false };
        let o = offer();
        assert_eq!(verdict(&b("1.4.2", true), &o), Verdict::Available);
        assert_eq!(verdict(&b("1.5.0", true), &o), Verdict::Current);
        assert_eq!(verdict(&b("1.6.0", true), &o), Verdict::Older);
        assert_eq!(verdict(&b("1.5.0-t1", true), &o), Verdict::Available);
        assert_eq!(verdict(&b("1.4.2", false), &o), Verdict::NeedsCable);
        assert_eq!(verdict(&BoxSoftware { fw: None, can_update: true, client: false }, &o), Verdict::NeedsCable);
        assert_eq!(verdict(&b("0.0.0-dev", true), &o), Verdict::Available);
    }

    fn software(fw: &str) -> Option<BoxSoftware> {
        Some(BoxSoftware { fw: Some(fw.into()), can_update: true, client: false })
    }

    fn run(mut answers: Vec<Option<BoxSoftware>>, stay: u64) -> Outcome {
        answers.reverse();
        watch(
            "1.5.0",
            move || answers.pop().unwrap_or(None),
            |_| {},
            Duration::from_millis(5),
            Duration::from_millis(stay),
            Duration::from_millis(400),
        )
    }

    #[test]
    fn watching_ends_well_when_the_new_version_stays_up() {
        let a = vec![
            software("1.4.2"),
            None,
            None,
            software("1.5.0"),
            software("1.5.0"),
            software("1.5.0"),
            software("1.5.0"),
            software("1.5.0"),
        ];
        assert_eq!(run(a, 10), Outcome::Updated("1.5.0".into()));
    }

    #[test]
    fn watching_sees_the_box_go_back_to_the_old_version() {
        let went_back_after_a_start = vec![None, software("1.5.0"), None, software("1.4.2")];
        assert_eq!(run(went_back_after_a_start, 1000), Outcome::WentBack("1.4.2".into()));
        let never_started = vec![software("1.4.2"), None, software("1.4.2")];
        assert_eq!(run(never_started, 1000), Outcome::WentBack("1.4.2".into()));
    }

    #[test]
    fn watching_gives_up_when_the_box_stays_silent() {
        assert_eq!(run(vec![software("1.4.2")], 10), Outcome::Silent);
    }

    #[test]
    fn a_start_up_fault_is_told_from_a_failed_version() {
        let fault = r#"{"ok":true,"fw":"1.5.0","last_trial":"1.5.1: restarted by itself before the new software started (reset 4)","startup_fault":true}"#;
        let failed = r#"{"ok":true,"fw":"1.5.0","last_trial":"went back, 1.5.1: web socket not answering at 120s","startup_fault":false}"#;
        let old = r#"{"ok":true,"fw":"1.5.0","last_trial":"x"}"#;
        assert_eq!(classify_back("1.5.0".into(), read_trial(fault)), Outcome::WentBackAtStart("1.5.0".into()));
        assert_eq!(classify_back("1.5.0".into(), read_trial(failed)), Outcome::WentBack("1.5.0".into()));
        assert_eq!(classify_back("1.5.0".into(), read_trial(old)), Outcome::WentBack("1.5.0".into()));
        assert_eq!(classify_back("1.5.0".into(), None), Outcome::WentBack("1.5.0".into()));
        assert_eq!(read_trial("nonsense"), None);
    }

    #[test]
    fn every_reason_the_box_gives_has_plain_words() {
        for e in
            ["unauthorized", "busy_pedal", "older_version", "bad_signature", "hash_mismatch", "low_memory", "image_invalid", "write_failed"]
        {
            assert!(!explain(e).contains('_'), "{e}");
        }
        assert!(explain("something_new").contains("something_new"));
    }

    /// A pretend Box: reads the request, answers with `status` and `body`.
    fn fake_box(status: &str, body: &str) -> (String, std::thread::JoinHandle<Vec<u8>>) {
        use std::io::Write;
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let (status, body) = (status.to_owned(), body.to_owned());
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut got = Vec::new();
            let mut buf = [0u8; 4096];
            let mut want = usize::MAX;
            loop {
                let n = s.read(&mut buf).unwrap();
                got.extend_from_slice(&buf[..n]);
                if want == usize::MAX {
                    if let Some(p) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&got[..p]).to_ascii_lowercase();
                        let len: usize = head
                            .split("content-length:")
                            .nth(1)
                            .and_then(|x| x.split("\r\n").next())
                            .and_then(|x| x.trim().parse().ok())
                            .unwrap_or(0);
                        want = p + 4 + len;
                    }
                }
                if got.len() >= want || n == 0 {
                    break;
                }
            }
            write!(
                s,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            got
        });
        (addr, h)
    }

    #[test]
    fn sending_puts_the_checksum_signature_and_token_in_the_headers_and_the_image_in_the_body() {
        let (addr, h) = fake_box("200 OK", r#"{"ok":true,"restarting":true}"#);
        let img = vec![7u8; 20_000];
        let mut last = 0;
        send(&addr, "tok123", &img, &offer(), |n| last = n).unwrap();
        assert_eq!(last, 20_000);
        let got = h.join().unwrap();
        let head = String::from_utf8_lossy(&got[..got.windows(4).position(|w| w == b"\r\n\r\n").unwrap()]).to_ascii_lowercase();
        assert!(head.starts_with("post /api/update "));
        assert!(head.contains("authorization: bearer tok123"));
        assert!(head.contains(&format!("x-image-sha256: {}", "ab".repeat(32))));
        assert!(head.contains("x-signature: 3045"));
        assert!(head.contains("content-length: 20000"));
        assert!(got.ends_with(&img));
    }

    #[test]
    fn a_refusal_is_explained_not_quoted() {
        let (addr, h) = fake_box("422 Unprocessable Entity", r#"{"ok":false,"error":"bad_signature"}"#);
        let e = send(&addr, "t", &[0u8; 3000], &offer(), |_| {}).unwrap_err();
        h.join().unwrap();
        assert!(e.contains("does not trust"), "{e}");
    }
}
