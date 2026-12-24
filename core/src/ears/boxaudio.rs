//! Listening through a ToneStrand Box: the Box records the pedal's USB audio while the pedal stays connected to it, and
//! ToneStrand fetches the clip in small pieces over Wi-Fi (protocol: `firmware/docs/audio-capture-protocol.md` in the
//! tonestrand-box repository, version 1). The clip is only measured, exactly as over USB; nothing is kept.
//! The test signal through the Box is not built yet (the protocol reserves `signal` for it).

use std::time::{Duration, Instant};

use serde_json::Value;

use super::progress::{self, Update, CANCELLED};
use super::session::{listen_played_pair, Pair, PairIo};

/// Frames asked for per piece: half a second (144 KB stereo, 72 KB mono) on firmware that streams a long piece, so a 10 s
/// clip is about 40 requests on one connection. Older firmware answers `bad_request` above 4096 frames; then the pieces
/// are that size.
const PIECE_FRAMES: usize = 24_000;
const OLD_PIECE_FRAMES: usize = 4096;
const REPEATS: usize = 3;
/// How long one request for a piece may take, and how long fetching a whole clip may take before it is given up.
const PIECE_TIMEOUT: Duration = Duration::from_secs(30);
const FETCH_LIMIT: Duration = Duration::from_secs(90);
/// More audio than this missing from a clip makes it unusable (the bench lost 0 to 2 slots of 125 microseconds in 10 s).
const MAX_MISSING_MS: f64 = 50.0;

pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

/// The Box's HTTP, so the protocol can be tested against a fake.
pub trait BoxHttp {
    fn call_timeout(&mut self, method: &str, path: &str, timeout: Duration) -> Result<Reply, String>;

    fn call(&mut self, method: &str, path: &str) -> Result<Reply, String> {
        self.call_timeout(method, path, Duration::from_secs(5))
    }
}

/// The real thing: plain HTTP with the pairing token, on one connection that is kept open between requests.
pub struct UreqBox {
    pub host: String,
    pub token: String,
    agent: ureq::Agent,
}

impl UreqBox {
    pub fn new(host: String, token: String) -> UreqBox {
        // A box never redirects; one that does is not the box (and would be sent the token along).
        let agent = ureq::AgentBuilder::new().redirects(0).timeout_connect(Duration::from_secs(3)).build();
        UreqBox { host, token, agent }
    }
}

impl BoxHttp for UreqBox {
    fn call_timeout(&mut self, method: &str, path: &str, timeout: Duration) -> Result<Reply, String> {
        use std::io::Read;
        let url = format!("http://{}{path}", crate::boxes::url_host(&self.host));
        let req = self.agent.request(method, &url).timeout(timeout).set("Authorization", &format!("Bearer {}", self.token));
        let (status, resp) = match req.call() {
            Ok(r) => (r.status(), r),
            Err(ureq::Error::Status(code, r)) => (code, r),
            Err(e) => return Err(format!("the Box did not answer: {e}")),
        };
        let mut body = Vec::new();
        resp.into_reader().take(8 << 20).read_to_end(&mut body).map_err(|e| format!("the Box's answer was cut off: {e}"))?;
        Ok(Reply { status, body })
    }
}

fn json(r: &Reply) -> Value {
    serde_json::from_slice(&r.body).unwrap_or(Value::Null)
}

/// A plain message for an error answer or a failed recording.
fn explain(status: u16, v: &Value) -> String {
    let code = v["error"]["code"].as_str().or_else(|| v["error"].as_str()).unwrap_or("");
    let says = v["message"].as_str().or_else(|| v["error"]["message"].as_str()).unwrap_or("");
    let why = match (status, code) {
        (401, _) => "the Box did not accept this computer's pairing; pair again in ToneStrand".to_owned(),
        (_, "no_pedal") => "the Box sees no pedal on its USB port".to_owned(),
        (_, "pedal_no_audio") => "the pedal sent no audio to the Box".to_owned(),
        (_, "busy") => "the Box is already recording".to_owned(),
        (_, "restart_needed") => "the Box needs to be restarted (unplug it and plug it back in) before it can record again".to_owned(),
        (_, "no_memory") => "the Box ran out of memory for the clip".to_owned(),
        (_, "device_gone") | (_, "usb_failed") => "the Box lost its USB connection to the pedal while recording".to_owned(),
        _ if !says.is_empty() => says.to_owned(),
        _ => format!("the Box answered {status}"),
    };
    format!("the Box could not record: {why}")
}

/// Whether the Box's firmware can record, from `GET /api/relay` (`audio` missing means it cannot).
pub fn can_record(http: &mut dyn BoxHttp) -> Result<bool, String> {
    let r = http.call("GET", "/api/relay")?;
    let v = json(&r);
    Ok(v["audio"]["version"].as_u64() == Some(1))
}

pub struct BoxRecorder<'a> {
    http: &'a mut dyn BoxHttp,
    /// Which stereo pair of the pedal's USB audio carries the dry guitar: "56" on a Stomp, "78" on a Helix.
    dry_pair: &'static str,
    pause: Duration,
    /// What the Box said about the last clip (levels, lost audio), for the answer.
    pub quality: Option<Value>,
    /// Frames per request (see `PIECE_FRAMES`), and the progress of the fetch over both channels.
    piece: usize,
    fetched: u64,
    fetch_total: u64,
    deadline: Instant,
}

impl<'a> BoxRecorder<'a> {
    pub fn new(http: &'a mut dyn BoxHttp, dry_pair: &'static str) -> BoxRecorder<'a> {
        BoxRecorder {
            http,
            dry_pair,
            pause: Duration::ZERO,
            quality: None,
            piece: PIECE_FRAMES,
            fetched: 0,
            fetch_total: 0,
            deadline: Instant::now() + FETCH_LIMIT,
        }
    }

    fn status(&mut self) -> Result<Value, String> {
        let r = self.http.call("GET", "/api/audio/status")?;
        let v = json(&r);
        if r.status != 200 {
            return Err(explain(r.status, &v));
        }
        Ok(v)
    }

    /// One channel (`"5"`, mono) or stereo pair (`"12"`) of the clip, fetched in pieces (each repeated if it fails) and given
    /// as mono. Reports the progress and stops at once when cancelled or when the time limit has passed.
    fn fetch(&mut self, id: u64, pair: &str, total: usize) -> Result<Vec<f32>, String> {
        let width = if pair.len() == 1 { 3 } else { 6 };
        let mut out = Vec::with_capacity(total);
        let mut offset = 0;
        while offset < total {
            if progress::cancelled() {
                return Err(CANCELLED.into());
            }
            if Instant::now() > self.deadline {
                return Err("fetching the recording from the Box took too long, so it was stopped. Try again, closer to the router.".into());
            }
            let want = self.piece.min(total - offset);
            let path = format!("/api/audio/chunk?id={id}&pair={pair}&offset={offset}&frames={want}");
            let mut last = String::new();
            let mut got = None;
            for _ in 0..REPEATS {
                match self.http.call_timeout("GET", &path, PIECE_TIMEOUT) {
                    Ok(r) if r.status == 200 && !r.body.is_empty() && r.body.len() % width == 0 => {
                        got = Some(r.body);
                        break;
                    }
                    // Older firmware refuses long pieces: from now on ask for the size it allows, at this same offset.
                    Ok(r) if r.status == 400 && self.piece > OLD_PIECE_FRAMES => {
                        self.piece = OLD_PIECE_FRAMES;
                        last = "long pieces refused".into();
                        break;
                    }
                    Ok(r) => last = explain(r.status, &json(&r)),
                    Err(e) => last = e,
                }
                if progress::cancelled() {
                    return Err(CANCELLED.into());
                }
                std::thread::sleep(self.pause * 8);
            }
            let Some(body) = got else {
                if self.piece == OLD_PIECE_FRAMES && last == "long pieces refused" {
                    continue;
                }
                return Err(format!("a piece of the recording could not be fetched from the Box ({last})"));
            };
            let s = |b: &[u8]| (((b[0] as i32) | ((b[1] as i32) << 8) | ((b[2] as i32) << 16)) << 8 >> 8) as f32 / 8_388_608.0;
            if width == 3 {
                out.extend(body.chunks_exact(3).map(s));
            } else {
                out.extend(body.chunks_exact(6).map(|f| (s(&f[0..3]) + s(&f[3..6])) * 0.5));
            }
            let frames = body.len() / width;
            offset += frames;
            self.fetched += frames as u64;
            progress::report(Update::Fetching { done: self.fetched, total: self.fetch_total });
            std::thread::sleep(self.pause);
        }
        Ok(out)
    }

    /// The dry guitar: its own channel (mono) if the firmware gives single channels, else its stereo pair.
    fn fetch_dry(&mut self, id: u64, total: usize) -> Result<Vec<f32>, String> {
        let channel = &self.dry_pair[..1].to_owned();
        match self.fetch(id, channel, total) {
            Err(e) if e.contains("bad_request") || e.contains("answered 400") || e.contains("out of range") => {
                self.fetched = self.fetched.saturating_sub(0);
                self.fetch(id, self.dry_pair, total)
            }
            other => other,
        }
    }

    /// Ends the Box's recording and frees its clip (best effort).
    fn abandon(&mut self, id: u64) {
        let _ = self.http.call("POST", "/api/audio/stop");
        let _ = self.http.call("POST", &format!("/api/audio/discard?id={id}"));
    }
}

impl PairIo for BoxRecorder<'_> {
    fn sample_rate(&self) -> u32 {
        48_000
    }

    fn record_pair(&mut self, seconds: f64) -> Result<Pair, String> {
        let secs = seconds.ceil().clamp(1.0, 10.0) as u32;
        let r = self.http.call("POST", &format!("/api/audio/record?seconds={secs}"))?;
        let v = json(&r);
        if r.status != 200 || v["ok"] != true {
            return Err(explain(r.status, &v));
        }
        let id = v["id"].as_u64().ok_or("the Box gave no recording number")?;
        progress::report(Update::Starting);
        let t0 = Instant::now();
        let status = loop {
            std::thread::sleep(Duration::from_millis(300).min(self.pause * 12));
            if progress::cancelled() {
                self.abandon(id);
                return Err(CANCELLED.into());
            }
            let s = self.status()?;
            match s["state"].as_str() {
                Some("ready") => break s,
                Some("error") => return Err(explain(500, &json_from(&s["error"]))),
                Some("recording") => {
                    // What the Box says it has recorded so far, not a timer.
                    let got = s["frames"].as_f64().unwrap_or(0.0) / 48_000.0;
                    if got > 0.0 {
                        progress::report(Update::Recording { seconds: secs as f64, left: (secs as f64 - got).max(0.0), run: 0, runs: 0 });
                    }
                }
                _ => {}
            }
            if t0.elapsed() > Duration::from_secs(secs as u64 + 12) {
                self.abandon(id);
                return Err("the Box did not finish the recording in time".into());
            }
        };
        let total = status["frames"].as_u64().unwrap_or(0) as usize;
        if total < 48_000 {
            return Err("the Box's recording was too short to measure".into());
        }
        let missing = status["quality"]["missing_ms"].as_f64().unwrap_or(0.0);
        if missing > MAX_MISSING_MS {
            let _ = self.http.call("POST", &format!("/api/audio/discard?id={id}"));
            return Err(format!(
                "the Box lost {missing:.0} ms of the audio over Wi-Fi or USB, too much to measure fairly. Try again, with less other traffic on the Wi-Fi."
            ));
        }
        self.quality = Some(serde_json::json!({
            "recorded_seconds": status["seconds"], "lost_audio_ms": missing,
            "dropouts": status["quality"]["dropouts"], "editing_session_open": status["quality"]["editing_session_open"],
        }));
        (self.fetched, self.fetch_total, self.deadline) = (0, total as u64 * 2, Instant::now() + FETCH_LIMIT);
        progress::report(Update::Fetching { done: 0, total: self.fetch_total });
        let wet = self.fetch(id, "12", total);
        let dry = wet.as_ref().ok().map(|_| self.fetch_dry(id, total));
        if progress::cancelled() {
            self.abandon(id);
            return Err(CANCELLED.into());
        }
        let _ = self.http.call("POST", &format!("/api/audio/discard?id={id}"));
        let wet = wet?;
        // A dry side that cannot be fetched is left out: the processed sound alone still measures.
        let dry = dry.and_then(Result::ok);
        progress::report(Update::Measuring);
        Ok(Pair {
            wet,
            dry,
            sample_rate: 48_000,
            wet_from: "the Box: pedal USB 1/2 (processed)".into(),
            dry_from: format!("the Box: pedal USB {}/{} (dry guitar)", &self.dry_pair[..1], &self.dry_pair[1..]),
            played_to: String::new(),
        })
    }

    fn play_and_record_pair(&mut self, _signal: &[f32]) -> Result<Pair, String> {
        Err("the test signal through the Box is not available yet: use the pedal on the computer's USB for that".into())
    }
}

fn json_from(error: &Value) -> Value {
    serde_json::json!({"error": error})
}

/// Records `seconds` of the player through the Box and measures it, like over USB. `Ok(None)`: the Box's firmware cannot record.
pub fn listen_played(http: &mut dyn BoxHttp, dry_pair: &'static str, seconds: f64) -> Result<Option<Value>, String> {
    listen_played_with(http, dry_pair, seconds, Duration::from_millis(25))
}

/// The same with the pause between requests chosen (tests use none).
pub fn listen_played_with(http: &mut dyn BoxHttp, dry_pair: &'static str, seconds: f64, pause: Duration) -> Result<Option<Value>, String> {
    if !can_record(http)? {
        return Ok(None);
    }
    let mut rec = BoxRecorder::new(http, dry_pair);
    rec.pause = pause;
    let heard = listen_played_pair(&mut rec, seconds)?;
    let mut out = heard.to_json();
    out["path"] = "the ToneStrand Box (the pedal stays connected to it; the Box records its USB audio and sends it over Wi-Fi)".into();
    if let Some(q) = rec.quality.take() {
        out["box_recording"] = q;
    }
    if seconds > 10.0 {
        out["box_note"] = "The Box records at most 10 seconds, so the recording is 10 s long.".into();
    }
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// The progress sink and cancel flag are shared by the whole process, so these tests run one at a time.
    fn serial() -> std::sync::MutexGuard<'static, ()> {
        let g = progress::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        progress::set_sink(|_| {}); // also clears a cancel left by another test
        g
    }

    /// A Box that follows the protocol: a recording of harmonics, readable in pieces, with faults to order.
    struct Fake {
        audio: bool,
        frames: usize,
        polls_until_ready: usize,
        polls: usize,
        missing_ms: f64,
        fail_chunks: usize,
        record_error: Option<(u16, &'static str)>,
        state_error: Option<&'static str>,
        status_401: bool,
        calls: Vec<String>,
        /// Firmware from before long pieces and single channels: at most 4096 frames, stereo pairs only.
        old_firmware: bool,
        /// After this many chunk requests the player presses Cancel.
        cancel_after: Option<usize>,
    }

    impl Fake {
        fn new() -> Fake {
            Fake {
                audio: true,
                frames: 96_000,
                polls_until_ready: 2,
                polls: 0,
                missing_ms: 0.0,
                fail_chunks: 0,
                record_error: None,
                state_error: None,
                status_401: false,
                calls: vec![],
                old_firmware: false,
                cancel_after: None,
            }
        }
        fn sample(&self, pair: &str, i: usize) -> (f32, f32) {
            let t = i as f64 / 48_000.0;
            let v: f64 = [110.0, 196.0, 247.0, 392.0].iter().map(|f| (2.0 * std::f64::consts::PI * f * t).sin() / (1.0 + f / 400.0)).sum();
            let g = if pair == "12" { 0.2 } else { 0.1 };
            ((g * v) as f32, (g * v) as f32 * 0.9)
        }
    }

    fn reply(status: u16, v: Value) -> Result<Reply, String> {
        Ok(Reply { status, body: v.to_string().into_bytes() })
    }

    impl BoxHttp for Fake {
        fn call_timeout(&mut self, method: &str, path: &str, _timeout: Duration) -> Result<Reply, String> {
            self.calls.push(format!("{method} {path}"));
            if path.starts_with("/api/relay") {
                return reply(
                    200,
                    if self.audio {
                        serde_json::json!({"audio": {"version": 1, "max_seconds": 10}})
                    } else {
                        serde_json::json!({"relay_only": true})
                    },
                );
            }
            if path.starts_with("/api/audio/record") {
                if let Some((st, code)) = self.record_error {
                    return reply(st, serde_json::json!({"ok": false, "error": code, "message": "text"}));
                }
                return reply(200, serde_json::json!({"ok": true, "id": 7, "seconds": 2}));
            }
            if path.starts_with("/api/audio/status") {
                if self.status_401 {
                    return reply(401, serde_json::json!({"ok": false, "error": "unauthorized"}));
                }
                self.polls += 1;
                if let Some(code) = self.state_error {
                    return reply(200, serde_json::json!({"ok": true, "state": "error", "error": {"code": code, "message": "x"}}));
                }
                if self.polls <= self.polls_until_ready {
                    return reply(200, serde_json::json!({"ok": true, "state": "recording", "frames": 1000}));
                }
                return reply(
                    200,
                    serde_json::json!({"ok": true, "state": "ready", "id": 7, "seconds": 2, "frames": self.frames,
                    "quality": {"missing_ms": self.missing_ms, "dropouts": 0, "editing_session_open": true}}),
                );
            }
            if path.starts_with("/api/audio/chunk") {
                if self.fail_chunks > 0 {
                    self.fail_chunks -= 1;
                    return reply(500, serde_json::json!({"ok": false, "error": "no_memory"}));
                }
                let q: std::collections::HashMap<&str, &str> =
                    path.split_once('?').unwrap().1.split('&').filter_map(|kv| kv.split_once('=')).collect();
                let (offset, frames): (usize, usize) = (q["offset"].parse().unwrap(), q["frames"].parse().unwrap());
                if self.old_firmware && (frames > 4096 || q["pair"].len() == 1) {
                    return reply(400, serde_json::json!({"ok": false, "error": "bad_request", "message": "frames or pair out of range"}));
                }
                let chunks = self.calls.iter().filter(|c| c.contains("/chunk")).count();
                if self.cancel_after == Some(chunks) {
                    progress::request_cancel();
                }
                let frames = frames.min(self.frames - offset);
                let mono = q["pair"].len() == 1;
                let name = match q["pair"] {
                    "5" => "56",
                    "7" => "78",
                    other => other,
                };
                let mut body = Vec::new();
                for i in offset..offset + frames {
                    let (l, r) = self.sample(name, i);
                    for s in if mono { vec![l] } else { vec![l, r] } {
                        let v = (s * 8_388_607.0) as i32;
                        body.extend_from_slice(&v.to_le_bytes()[..3]);
                    }
                }
                return Ok(Reply { status: 200, body });
            }
            if path.starts_with("/api/audio/discard") {
                return reply(200, serde_json::json!({"ok": true}));
            }
            reply(404, Value::Null)
        }
    }

    fn run(f: &mut Fake) -> Result<Option<Value>, String> {
        listen_played_with(f, "56", 2.0, Duration::ZERO)
    }

    #[test]
    fn a_clip_is_fetched_in_pieces_decoded_and_measured_like_over_usb() {
        let _g = serial();
        let mut f = Fake::new();
        let v = run(&mut f).unwrap().expect("the firmware can record");
        assert_eq!(v["how"], "played");
        assert!(v["heard"]["lufs"].is_number() && v["heard"]["curve"].as_array().is_some_and(|c| c.len() == 22), "{v}");
        assert!(v["path"].as_str().unwrap().contains("Box"));
        assert_eq!(v["recorded_from"]["dry_guitar"], "the Box: pedal USB 5/6 (dry guitar)");
        assert!(v["loudness_vs_dry_lu"].is_number(), "the dry side was recorded too: {v}");
        assert_eq!(v["box_recording"]["lost_audio_ms"], 0.0);
        let chunks = f.calls.iter().filter(|c| c.contains("/chunk")).count();
        assert_eq!(chunks, 2 * 96_000_usize.div_ceil(24_000), "processed pair and dry channel, half a second a piece");
        assert!(f.calls.iter().any(|c| c.contains("pair=5&")), "the dry guitar as its own channel");
        assert!(f.calls.last().unwrap().contains("/discard?id=7"), "the clip is freed in the Box");
    }

    #[test]
    fn firmware_that_only_gives_short_pieces_and_pairs_is_still_fetched() {
        let _g = serial();
        let mut f = Fake::new();
        f.old_firmware = true;
        let v = run(&mut f).unwrap().unwrap();
        assert!(v["loudness_vs_dry_lu"].is_number(), "the dry side came through the stereo pair: {v}");
        let chunks: Vec<&String> = f.calls.iter().filter(|c| c.contains("/chunk")).collect();
        assert!(chunks.iter().any(|c| c.contains("pair=56")) && chunks.iter().any(|c| c.contains("frames=4096")), "{chunks:?}");
    }

    #[test]
    fn progress_follows_what_the_box_reports_and_cancel_frees_the_clip() {
        let _g = serial();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s = seen.clone();
        progress::set_sink(move |u| s.lock().unwrap().push(u));
        let mut f = Fake::new();
        run(&mut f).unwrap().unwrap();
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.first(), Some(&Update::Starting));
        assert!(seen.iter().any(|u| matches!(u, Update::Recording { left, .. } if *left < 2.0)), "{seen:?}");
        let fetched: Vec<u64> =
            seen.iter().filter_map(|u| if let Update::Fetching { done, .. } = u { Some(*done) } else { None }).collect();
        assert!(fetched.windows(2).all(|w| w[0] <= w[1]) && *fetched.last().unwrap() == 192_000, "{fetched:?}");
        assert_eq!(seen.last(), Some(&Update::Measuring));
        // Cancel in the middle of the fetch: no more pieces, the Box is told to stop and to free the clip.
        let mut f = Fake::new();
        f.cancel_after = Some(2);
        progress::set_sink(|_| {});
        let e = run(&mut f).unwrap_err();
        assert_eq!(e, CANCELLED);
        assert!(f.calls.iter().filter(|c| c.contains("/chunk")).count() <= 3, "{:?}", f.calls);
        assert!(
            f.calls.iter().any(|c| c.ends_with("/api/audio/stop")) && f.calls.last().unwrap().contains("/discard?id=7"),
            "{:?}",
            f.calls
        );
    }

    #[test]
    fn a_fetch_that_runs_past_its_time_limit_ends_with_an_error_not_a_hang() {
        let _g = serial();
        let mut f = Fake::new();
        let mut rec = BoxRecorder::new(&mut f, "56");
        rec.deadline = Instant::now() - Duration::from_secs(1);
        let e = rec.fetch(7, "12", 96_000).unwrap_err();
        assert!(e.contains("took too long"), "{e}");
    }

    #[test]
    fn samples_are_decoded_with_their_sign() {
        let _g = serial();
        let mut f = Fake::new();
        f.frames = 48_000;
        let mut rec = BoxRecorder::new(&mut f, "56");
        rec.pause = Duration::ZERO;
        let wet = rec.fetch(7, "12", 48_000).unwrap();
        assert!(wet.iter().any(|s| *s < -0.05) && wet.iter().any(|s| *s > 0.05));
        let want = Fake::new().sample("12", 1000);
        assert!((wet[1000] - (want.0 + want.1) * 0.5).abs() < 1e-4);
    }

    #[test]
    fn firmware_that_cannot_record_is_not_asked_to() {
        let _g = serial();
        let mut f = Fake::new();
        f.audio = false;
        assert_eq!(run(&mut f).unwrap(), None);
        assert!(!f.calls.iter().any(|c| c.contains("/record")));
    }

    #[test]
    fn a_piece_that_fails_is_repeated_and_three_failures_end_the_listen_in_plain_words() {
        let _g = serial();
        let mut f = Fake::new();
        f.fail_chunks = 2;
        assert!(run(&mut f).unwrap().is_some(), "repeated, then it works");
        let mut f = Fake::new();
        f.fail_chunks = 99;
        let e = run(&mut f).unwrap_err();
        assert!(e.contains("could not be fetched") && e.contains("memory"), "{e}");
        assert!(f.calls.last().unwrap().contains("/discard"), "freed even after a failure");
    }

    #[test]
    fn lost_audio_a_dead_pedal_and_a_bad_pairing_each_say_what_happened() {
        let _g = serial();
        let mut f = Fake::new();
        f.missing_ms = 400.0;
        let e = run(&mut f).unwrap_err();
        assert!(e.contains("lost 400 ms") && e.contains("Try again"), "{e}");
        assert!(f.calls.last().unwrap().contains("/discard"));
        let mut f = Fake::new();
        f.state_error = Some("pedal_no_audio");
        assert!(run(&mut f).unwrap_err().contains("sent no audio"));
        let mut f = Fake::new();
        f.record_error = Some((409, "no_pedal"));
        assert!(run(&mut f).unwrap_err().contains("no pedal"));
        let mut f = Fake::new();
        f.record_error = Some((409, "restart_needed"));
        assert!(run(&mut f).unwrap_err().contains("restarted"));
        let mut f = Fake::new();
        f.status_401 = true;
        assert!(run(&mut f).unwrap_err().contains("pair again"));
    }

    #[test]
    fn the_test_signal_through_the_box_says_it_is_not_there_yet() {
        let _g = serial();
        let mut f = Fake::new();
        let mut rec = BoxRecorder::new(&mut f, "56");
        assert!(rec.play_and_record_pair(&[0.0; 10]).unwrap_err().contains("not available yet"));
    }
}
