//! Listening through a ToneStrand Box: the Box records the pedal's USB audio while the pedal stays connected to it, and
//! ToneStrand fetches the clip in small pieces over Wi-Fi (protocol: `firmware/docs/audio-capture-protocol.md` in the
//! tonestrand-box repository, version 1). The clip is only measured, exactly as over USB; nothing is kept.
//! The test signal through the Box is not built yet (the protocol reserves `signal` for it).

use std::time::{Duration, Instant};

use serde_json::Value;

use super::progress::{self, Update, CANCELLED};
use super::session::{listen_played_pair, listen_signal_pair, NoRoute, Pair, PairIo};
use super::signal::{sweep, with_padding, MAX_LEVEL_DBFS};

/// Frames asked for per piece: half a second (144 KB stereo, 72 KB mono) on firmware that streams a long piece, so a 10 s
/// clip is about 40 requests on one connection. Older firmware answers `bad_request` above 4096 frames; then the pieces
/// are that size.
const PIECE_FRAMES: usize = 24_000;
const OLD_PIECE_FRAMES: usize = 4096;
const REPEATS: usize = 3;
/// How long one request for a piece may take, and how long fetching a whole clip may take before it is given up.
const PIECE_TIMEOUT: Duration = Duration::from_secs(30);
const FETCH_LIMIT: Duration = Duration::from_secs(90);
/// Why a fetched clip cannot be trusted, or `None`: nothing real is loud (rms -30 dBFS or more) and as rough as white noise.
/// Real playing is smooth sample to sample: the mean absolute difference between neighbouring samples over the rms is 0.04 for
/// processed music, 0.15 for a dry guitar and 0.23 for the test sweep, against 1.08 for the damaged live clip and 1.24 for a quiet
/// room, which is rightly that rough but at -63 dBFS. A quiet clip decoded 256 times too loud keeps its roughness and is caught
/// by the level. So only both together count as damage; roughness alone is a normal noise floor.
const NOISE_RATIO: f64 = 0.6;
const LOUD_DBFS: f64 = -30.0;
fn damaged(wet: &[f32], dry: Option<&[f32]>) -> Option<&'static str> {
    let loud_noise = |x: &[f32]| {
        let rms = (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt();
        if 20.0 * rms.max(1e-9).log10() < LOUD_DBFS {
            return false;
        }
        let rough = x.windows(2).map(|w| (w[1] - w[0]).abs() as f64).sum::<f64>() / x.len().saturating_sub(1).max(1) as f64;
        rough / rms.max(1e-9) > NOISE_RATIO
    };
    if loud_noise(wet) {
        return Some("the processed sound is loud and noise-like, not playing");
    }
    if dry.is_some_and(loud_noise) {
        return Some("the dry guitar is loud and noise-like, not playing");
    }
    None
}

/// Frames per piece fetched while the Box is still recording (half a second).
const LIVE_PIECE_FRAMES: usize = 24_000;
/// More audio than this missing from a clip makes it unusable (the bench lost 0 to 2 slots of 125 microseconds in 10 s).
const MAX_MISSING_MS: f64 = 50.0;
/// From this much lost audio on, the answer says so is worth mentioning (real live takes lose 1 to 7 ms).
const LOST_AUDIO_MATTERS_MS: f64 = 10.0;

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
        let agent =
            ureq::AgentBuilder::new().resolver(crate::offline::BoxResolver).redirects(0).timeout_connect(Duration::from_secs(3)).build();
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

pub(super) fn json(r: &Reply) -> Value {
    serde_json::from_slice(&r.body).unwrap_or(Value::Null)
}

/// A plain message for an error answer or a failed recording.
pub(super) fn explain(status: u16, v: &Value) -> String {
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

/// The audio revision of ToneStrand Box 1.4.0: correct sample bytes in every fetch (live pieces and whole clip alike, quiet
/// clips too), the sweep, live fetching and 24000-frame pieces. The Box reports no firmware version, so this decides: older
/// test builds have audio but no `revision` and decode some clips wrongly.
const MIN_AUDIO_REVISION: u64 = 2;

/// What the Box's firmware can do, from `GET /api/relay` (`audio` missing, or without the needed revision, means it cannot
/// be used to listen: the Box needs an update).
pub struct Capability {
    /// The test signals it can play into the pedal ("sweep"); recording is always possible.
    pub signals: Vec<String>,
    /// Pieces of the clip can be fetched while it is still being recorded (the part recorded so far).
    pub live_fetch: bool,
    /// Audio revision 3: a recording can keep only the channels asked for (`channels=`), and can leave out the Box's own
    /// measurement of the whole clip (`levels=0`), which ToneStrand never reads. Both make the clip ready sooner.
    pub channel_select: bool,
    pub levels_optional: bool,
    /// Audio revision 3: the live level meter (`/api/audio/meter`).
    pub meter: bool,
}

pub fn capability(http: &mut dyn BoxHttp) -> Result<Option<Capability>, String> {
    let r = http.call("GET", "/api/relay")?;
    let v = json(&r);
    if v["audio"]["version"].as_u64() != Some(1) || v["audio"]["revision"].as_u64().unwrap_or(0) < MIN_AUDIO_REVISION {
        return Ok(None);
    }
    let signals =
        v["audio"]["signals"].as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect()).unwrap_or_default();
    let a = &v["audio"];
    Ok(Some(Capability {
        signals,
        live_fetch: a["live_fetch"] == true,
        channel_select: a["channel_select"] == true,
        levels_optional: a["levels_optional"] == true,
        meter: a["meter"] == true,
    }))
}

/// Ends a signal and a recording at once (the app calls it when the assistant is switched off).
pub fn stop(http: &mut dyn BoxHttp) {
    let _ = http.call("POST", "/api/audio/stop");
}

/// What the assistant is told when the Box's firmware cannot play the test signal.
pub const NO_SIGNAL: &str = "the Box's firmware cannot play the test signal yet. Recording the player (how='played') works through the Box. For the test signal the pedal must be plugged into the computer by USB: ask the player to move the pedal's USB cable from the Box to the computer, connect ToneStrand by USB, and try again. Do not ask them to check drivers.";

pub struct BoxRecorder<'a> {
    http: &'a mut dyn BoxHttp,
    /// Which stereo pair of the pedal's USB audio carries the dry guitar: "56" on a Stomp, "78" on a Helix.
    dry_pair: &'static str,
    /// The test signals the firmware can play.
    signals: Vec<String>,
    pause: Duration,
    /// What the Box said about the last clip (levels, lost audio), for the answer.
    pub quality: Option<Value>,
    /// Frames per request (see `PIECE_FRAMES`), and the progress of the fetch over both channels.
    piece: usize,
    fetched: u64,
    fetch_total: u64,
    deadline: Instant,
    /// Which test sweep this recorder has asked for (shown as "sweep 1 of 2").
    sweeps: u32,
    /// The firmware serves pieces while recording; `live_failures` counts failed live pieces of this clip.
    pub live: bool,
    live_failures: u32,
    /// The firmware keeps only the channels asked for and can skip its own level measurement (see `Capability`).
    pub fast: bool,
}

impl<'a> BoxRecorder<'a> {
    pub fn new(http: &'a mut dyn BoxHttp, dry_pair: &'static str, signals: Vec<String>) -> BoxRecorder<'a> {
        BoxRecorder {
            http,
            dry_pair,
            signals,
            pause: Duration::from_millis(25),
            quality: None,
            piece: PIECE_FRAMES,
            fetched: 0,
            fetch_total: 0,
            deadline: Instant::now() + FETCH_LIMIT,
            sweeps: 0,
            live: false,
            live_failures: 0,
            fast: false,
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
        let mut out = Vec::with_capacity(total);
        self.fetch_into(id, pair, total, &mut out)?;
        Ok(out)
    }

    /// Like `fetch`, carrying on after what `out` already holds (pieces fetched while the Box was recording).
    fn fetch_into(&mut self, id: u64, pair: &str, total: usize, out: &mut Vec<f32>) -> Result<(), String> {
        let width = if pair.len() == 1 { 3 } else { 6 };
        out.reserve(total.saturating_sub(out.len()));
        let mut offset = out.len();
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
                out.extend(body.as_chunks::<3>().0.iter().map(|c| s(c)));
            } else {
                out.extend(body.as_chunks::<6>().0.iter().map(|f| (s(&f[0..3]) + s(&f[3..6])) * 0.5));
            }
            let frames = body.len() / width;
            offset += frames;
            self.fetched += frames as u64;
            progress::report(Update::Fetching { done: self.fetched, total: self.fetch_total });
        }
        Ok(())
    }

    /// The dry guitar: its own channel (mono) if the firmware gives single channels, else its stereo pair.
    fn fetch_dry_into(&mut self, id: u64, total: usize, out: &mut Vec<f32>) -> Result<(), String> {
        let channel = &self.dry_pair[..1].to_owned();
        match self.fetch_into(id, channel, total, out) {
            Err(e) if e.contains("bad_request") || e.contains("answered 400") || e.contains("out of range") => {
                self.fetched = self.fetched.saturating_sub(out.len() as u64);
                out.clear();
                self.fetch_into(id, self.dry_pair, total, out)
            }
            other => other,
        }
    }

    /// One piece while the Box is still recording: `Ok(true)` it was fetched, `Ok(false)` the Box said it is not there yet.
    fn live_piece(&mut self, id: u64, pair: &str, out: &mut Vec<f32>) -> Result<bool, String> {
        let width = if pair.len() == 1 { 3 } else { 6 };
        let path = format!("/api/audio/chunk?id={id}&pair={pair}&offset={}&frames={LIVE_PIECE_FRAMES}", out.len());
        let r = self.http.call_timeout("GET", &path, PIECE_TIMEOUT)?;
        if r.status == 409 {
            return Ok(false);
        }
        if r.status != 200 || r.body.len() != LIVE_PIECE_FRAMES * width {
            return Err(explain(r.status, &json(&r)));
        }
        let s = |b: &[u8]| (((b[0] as i32) | ((b[1] as i32) << 8) | ((b[2] as i32) << 16)) << 8 >> 8) as f32 / 8_388_608.0;
        if width == 3 {
            out.extend(r.body.as_chunks::<3>().0.iter().map(|c| s(c)));
        } else {
            out.extend(r.body.as_chunks::<6>().0.iter().map(|f| (s(&f[0..3]) + s(&f[3..6])) * 0.5));
        }
        self.fetched += LIVE_PIECE_FRAMES as u64;
        Ok(true)
    }

    /// While recording: fetches the whole half-seconds that exist so far (at most two rounds, so the status is asked again
    /// soon). Two failed pieces end the live fetching for this clip; what was fetched stays, and the rest comes after the
    /// recording like before. Falling behind needs no special case for the same reason.
    fn live_step(&mut self, id: u64, recorded: usize, with_dry: bool, wet: &mut Vec<f32>, dry: &mut Vec<f32>) {
        let channel = self.dry_pair[..1].to_owned();
        for _ in 0..2 {
            let mut any = false;
            for dry_side in [false, true] {
                if dry_side && !with_dry {
                    continue;
                }
                let (pair, out) = if dry_side { (channel.as_str(), &mut *dry) } else { ("12", &mut *wet) };
                if out.len() + LIVE_PIECE_FRAMES > recorded || progress::cancelled() || self.live_failures >= 2 {
                    continue;
                }
                match self.live_piece(id, pair, out) {
                    Ok(got) => any |= got,
                    Err(_) => self.live_failures += 1,
                }
            }
            if !any {
                return;
            }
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
        self.record_clip(seconds, None)
    }

    fn play_and_record_pair(&mut self, signal: &[f32]) -> Result<Pair, String> {
        if !self.signals.iter().any(|s| s == "sweep") {
            return Err(NO_SIGNAL.into());
        }
        // The Box plays its own copy of the standard sweep (the formula is in the protocol), so only that is accepted:
        // anything else could not be lined up with what was played.
        let fs = 48_000;
        let peak = signal.iter().fold(0f32, |m, v| m.max(v.abs())) as f64;
        let level = (20.0 * peak.max(1e-9).log10() * 10.0).round() / 10.0;
        if signal.len() != with_padding(&sweep(fs, MAX_LEVEL_DBFS), fs, 1.0).len() || level > MAX_LEVEL_DBFS + 0.05 {
            return Err("the Box can play only the standard test sweep at or below its level limit".into());
        }
        let seconds = signal.len() as f64 / fs as f64 + 1.0;
        let mut pair = self.record_clip(seconds, Some(level))?;
        pair.dry = None;
        pair.played_to = "the Box: pedal USB 5/6 (the re-amp input)".into();
        Ok(pair)
    }
}

impl BoxRecorder<'_> {
    /// Records `seconds` (at most 10) and, when `signal_level` is given, plays the standard sweep at that level.
    fn record_clip(&mut self, seconds: f64, signal_level: Option<f64>) -> Result<Pair, String> {
        let first = self.record_clip_once(seconds, signal_level);
        // Straight after a Box restart its first recording can say the pedal sent no audio and work a moment later.
        match first {
            Err(e) if e == explain(500, &json_from(&serde_json::json!({"code": "pedal_no_audio"}))) && !progress::cancelled() => {
                std::thread::sleep(self.pause * 120);
                self.record_clip_once(seconds, signal_level)
            }
            other => other,
        }
    }

    fn record_clip_once(&mut self, seconds: f64, signal_level: Option<f64>) -> Result<Pair, String> {
        let secs = seconds.ceil().clamp(1.0, 10.0) as u32;
        let mut query = match signal_level {
            Some(l) => format!("seconds={secs}&signal=sweep&level_db={l:.1}"),
            None => format!("seconds={secs}"),
        };
        if self.fast {
            // Only what is measured: the processed pair, and for a riff the dry guitar's first channel (the pedal's dry channels
            // are identical). A sweep is measured from the processed side alone.
            let dry = if signal_level.is_none() { &self.dry_pair[..1] } else { "" };
            query.push_str(&format!("&channels=12{dry}&levels=0"));
        }
        let r = self.http.call("POST", &format!("/api/audio/record?{query}"))?;
        let v = json(&r);
        if r.status != 200 || v["ok"] != true {
            return Err(explain(r.status, &v));
        }
        let id = v["id"].as_u64().ok_or("the Box gave no recording number")?;
        progress::report(Update::Starting);
        self.sweeps += u32::from(signal_level.is_some());
        let (run, runs) = if signal_level.is_some() { (self.sweeps, 2) } else { (0, 0) };
        let t0 = Instant::now();
        // Pieces fetched while it records (firmware with `live_fetch`); the panel keeps saying "Recording" meanwhile.
        let (mut wet_live, mut dry_live) = (Vec::<f32>::new(), Vec::<f32>::new());
        let channels = if signal_level.is_some() { 1 } else { 2 };
        self.live_failures = 0;
        (self.fetched, self.fetch_total, self.deadline) =
            (0, secs as u64 * 48_000 * channels, Instant::now() + FETCH_LIMIT + Duration::from_secs(secs as u64));
        let ready_after;
        let status = loop {
            std::thread::sleep(Duration::from_millis(300).min(self.pause * 12));
            if progress::cancelled() {
                self.abandon(id);
                return Err(CANCELLED.into());
            }
            let s = self.status()?;
            match s["state"].as_str() {
                Some("ready") => {
                    ready_after = t0.elapsed();
                    break s;
                }
                Some("error") => return Err(explain(500, &json_from(&s["error"]))),
                Some("recording") => {
                    // What the Box says it has recorded so far, not a timer.
                    let got = s["frames"].as_f64().unwrap_or(0.0) / 48_000.0;
                    if got > 0.0 {
                        progress::report(Update::Recording { seconds: secs as f64, left: (secs as f64 - got).max(0.0), run, runs });
                        // Not for a sweep: the Box mutes its signal when it hears nothing for 6 s, so nothing may hold up the polling.
                        if self.live && signal_level.is_none() {
                            self.live_step(id, (got * 48_000.0) as usize, signal_level.is_none(), &mut wet_live, &mut dry_live);
                        }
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
        // The count sizes the buffers below: a Box that reports far more than was asked for (a fault, or not a Box) is refused
        // before anything is reserved. The 12 seconds are the same slack the wait above allows.
        if total > (secs as usize + 12) * 48_000 {
            self.abandon(id);
            return Err("the Box reported far more audio than was asked for; nothing was measured".into());
        }
        if let Some(asked) = signal_level {
            // The Box's own limit is the last line of defence; the app checks what really played.
            let played = status["signal"]["level_db"].as_f64();
            if status["signal"]["played"] != true || !played.is_some_and(|l| l <= MAX_LEVEL_DBFS + 0.05 && l <= asked + 0.5) {
                let _ = self.http.call("POST", &format!("/api/audio/discard?id={id}"));
                return Err(format!(
                    "the Box did not play the test signal as asked (asked {asked:.1} dB, it reports {}). Nothing was measured.",
                    played.map_or("no level".to_owned(), |l| format!("{l:.1} dB"))
                ));
            }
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
            "lost_audio_matters": missing > LOST_AUDIO_MATTERS_MS,
            "note": "The Box counts a hundred or more tiny dropouts per clip when it is fetched while recording; that is normal. Only lost_audio_ms matters, and below 10 ms it is inaudible.",
            "editing_session_open": status["quality"]["editing_session_open"],
            // How long the Box took, for finding what is slow: from the request until the clip was ready (about the clip's length plus
            // this), and the Box's own phases around the recording.
            "ready_after_s": (ready_after.as_secs_f64() * 10.0).round() / 10.0,
            "box_ms": {"setup": status["quality"]["setup_ms"], "stop": status["quality"]["stop_ms"], "levels": status["quality"]["levels_ms"]},
        }));
        // A sweep is measured from the processed side alone; the dry guitar is fetched only for a riff.
        (self.fetch_total, self.deadline) = (total as u64 * channels, Instant::now() + FETCH_LIMIT);
        wet_live.truncate(total);
        dry_live.truncate(total);
        progress::report(Update::Fetching { done: self.fetched, total: self.fetch_total });
        let wet = self.fetch_into(id, "12", total, &mut wet_live).map(|_| wet_live);
        let dry =
            wet.as_ref().ok().filter(|_| signal_level.is_none()).map(|_| self.fetch_dry_into(id, total, &mut dry_live).map(|_| dry_live));
        if progress::cancelled() {
            self.abandon(id);
            return Err(CANCELLED.into());
        }
        let (mut wet, mut dry) = (wet, dry.and_then(Result::ok));
        // A clip that looks like noise at full scale is fetched again in full, after the recording, before it is thrown away.
        // Pieces fetched while recording are the first suspect. The dropout count is not a trigger: live fetching makes the
        // Box count over a hundred of them for a few milliseconds, and lost audio itself is limited by `MAX_MISSING_MS`.
        let dropouts = status["quality"]["dropouts"].as_u64().unwrap_or(0);
        let looks_broken =
            |w: &Result<Vec<f32>, String>, d: &Option<Vec<f32>>| w.as_ref().ok().and_then(|w| damaged(w, d.as_deref())).is_some();
        if looks_broken(&wet, &dry) {
            self.live = false;
            self.fetched = 0;
            self.deadline = Instant::now() + FETCH_LIMIT;
            progress::report(Update::Fetching { done: 0, total: self.fetch_total });
            let wet2 = self.fetch(id, "12", total);
            let dry2 = wet2.as_ref().ok().filter(|_| signal_level.is_none()).map(|_| {
                let mut d = Vec::new();
                self.fetch_dry_into(id, total, &mut d).map(|_| d)
            });
            if progress::cancelled() {
                self.abandon(id);
                return Err(CANCELLED.into());
            }
            let dry2 = dry2.and_then(Result::ok);
            if let Some(why) = wet2.as_ref().ok().and_then(|w| damaged(w, dry2.as_deref())) {
                let _ = self.http.call("POST", &format!("/api/audio/discard?id={id}"));
                return Err(format!(
                    "the recording from the Box is damaged even when fetched again after it ended ({why}; the Box counted {dropouts} dropouts), so no measurements are given. Try again; if it keeps happening, move the Box closer to the router and check the pedal's USB cable."
                ));
            }
            // The second fetch is the one to trust: the first one may have been damaged while it was fetched during the recording.
            (wet, dry) = (wet2, dry2);
        }
        let _ = self.http.call("POST", &format!("/api/audio/discard?id={id}"));
        let wet = wet?;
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
}

fn json_from(error: &Value) -> Value {
    serde_json::json!({"error": error})
}

/// The test sweep through the Box (two sweeps that must agree, as over USB). The Input block is not touched here: the app
/// switches it over the editing connection. `Ok(None)`: the Box's firmware cannot record at all.
pub fn listen_signal(http: &mut dyn BoxHttp, level_dbfs: Option<f64>, pause: Duration) -> Result<Option<Value>, String> {
    let Some(cap) = capability(http)? else { return Ok(None) };
    if !cap.signals.iter().any(|s| s == "sweep") {
        return Err(NO_SIGNAL.into());
    }
    let (live, fast) = (cap.live_fetch, cap.channel_select && cap.levels_optional);
    let mut rec = BoxRecorder::new(http, "56", cap.signals);
    rec.live = live;
    rec.fast = fast;
    rec.pause = pause;
    let heard = listen_signal_pair(&mut rec, &mut NoRoute, level_dbfs)?;
    let mut out = heard.to_json();
    out["path"] = "the ToneStrand Box (it played the sweep into the pedal and recorded the answer; the audio went over Wi-Fi)".into();
    if let Some(q) = rec.quality.take() {
        out["box_recording"] = q;
    }
    Ok(Some(out))
}

/// Records `seconds` of the player through the Box and measures it, like over USB. `Ok(None)`: the Box's firmware cannot record.
pub fn listen_played(http: &mut dyn BoxHttp, dry_pair: &'static str, seconds: f64) -> Result<Option<Value>, String> {
    listen_played_with(http, dry_pair, seconds, Duration::from_millis(25))
}

/// The same with the pause between requests chosen (tests use none).
pub fn listen_played_with(http: &mut dyn BoxHttp, dry_pair: &'static str, seconds: f64, pause: Duration) -> Result<Option<Value>, String> {
    let Some(cap) = capability(http)? else { return Ok(None) };
    let (live, fast) = (cap.live_fetch, cap.channel_select && cap.levels_optional);
    let mut rec = BoxRecorder::new(http, dry_pair, cap.signals);
    rec.live = live;
    rec.fast = fast;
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
        /// What the firmware can play, what it says it played, and the wave it records back (set by a sweep request).
        signals: Vec<&'static str>,
        report_level: Option<f64>,
        report_played: bool,
        wave: Option<Vec<f32>>,
        /// Firmware from before long pieces and single channels: at most 4096 frames, stereo pairs only.
        old_firmware: bool,
        /// Firmware with `live_fetch`: pieces are served while recording, up to the frames recorded so far.
        live: bool,
        revision: u64,
        /// Fail every piece asked for while recording (500).
        live_fails: bool,
        /// Pieces served while recording are full-scale noise (damaged), or all pieces are.
        corrupt_live: bool,
        corrupt_all: bool,
        dropouts: u64,
        /// After this many chunk requests the player presses Cancel.
        cancel_after: Option<usize>,
        /// Revision 3: channel choice and optional levels.
        fast: bool,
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
                signals: vec!["none", "sweep"],
                report_level: None,
                report_played: true,
                wave: None,
                old_firmware: false,
                live: false,
                revision: 2,
                live_fails: false,
                corrupt_live: false,
                corrupt_all: false,
                dropouts: 0,
                cancel_after: None,
                fast: false,
            }
        }
        fn sample(&self, pair: &str, i: usize) -> (f32, f32) {
            let t = i as f64 / 48_000.0;
            let v: f64 = [110.0, 196.0, 247.0, 392.0].iter().map(|f| (2.0 * std::f64::consts::PI * f * t).sin() / (1.0 + f / 400.0)).sum();
            if let Some(w) = &self.wave {
                // The sweep as the pedal returns it: half as loud, 30 ms late.
                let v = if pair == "12" { i.checked_sub(1440).and_then(|k| w.get(k)).map_or(0.0, |s| *s * 0.5) } else { 0.0 };
                return (v, v);
            }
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
                        serde_json::json!({"audio": {"version": 1, "revision": self.revision, "max_seconds": 10, "signals": self.signals, "live_fetch": self.live,
                            "channel_select": self.fast, "levels_optional": self.fast}})
                    } else {
                        serde_json::json!({"relay_only": true})
                    },
                );
            }
            if path.starts_with("/api/audio/record") {
                if let Some((st, code)) = self.record_error {
                    return reply(st, serde_json::json!({"ok": false, "error": code, "message": "text"}));
                }
                if let Some(level) = path.split("level_db=").nth(1).and_then(|l| l.split('&').next()).and_then(|l| l.parse::<f64>().ok()) {
                    let level = level.min(-24.0);
                    self.wave = Some(with_padding(&sweep(48_000, level), 48_000, 1.0));
                    self.frames = 7 * 48_000;
                    self.report_level.get_or_insert(level);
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
                    let so_far = if self.live { self.frames * self.polls / (self.polls_until_ready + 1) } else { 1000 };
                    return reply(200, serde_json::json!({"ok": true, "state": "recording", "frames": so_far}));
                }
                return reply(
                    200,
                    serde_json::json!({"ok": true, "state": "ready", "id": 7, "seconds": 2, "frames": self.frames,
                    "quality": {"missing_ms": self.missing_ms, "dropouts": self.dropouts, "editing_session_open": true},
                    "signal": {"kind": "sweep", "level_db": self.report_level, "played": self.report_played}}),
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
                let recording = self.polls > 0 && self.polls <= self.polls_until_ready;
                if recording {
                    if self.live_fails {
                        return reply(500, serde_json::json!({"ok": false, "error": "usb_failed"}));
                    }
                    let so_far = self.frames * self.polls / (self.polls_until_ready + 1);
                    if !self.live || offset + frames > so_far {
                        return reply(409, serde_json::json!({"ok": false, "error": "not_yet"}));
                    }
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
                if self.corrupt_all || (recording && self.corrupt_live) {
                    // Full-scale square noise, as the damaged pieces came back from the real Box.
                    let w = if mono { 3 } else { 6 };
                    body = (0..frames * w)
                        .map(|i| if (i / w) % 2 == 0 { [0xFF, 0xFF, 0x7F][i % 3] } else { [0x00, 0x00, 0x80][i % 3] })
                        .collect();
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
    fn a_box_that_can_choose_channels_is_asked_for_only_the_ones_measured_and_no_levels() {
        let _g = serial();
        let mut f = Fake::new();
        f.fast = true;
        f.revision = 3;
        let v = run(&mut f).unwrap().unwrap();
        let rec = f.calls.iter().find(|c| c.contains("/api/audio/record")).unwrap();
        assert!(rec.contains("channels=125&levels=0"), "processed pair and one dry channel: {rec}");
        assert!(v["loudness_vs_dry_lu"].is_number(), "{v}");
        assert!(v["box_recording"]["ready_after_s"].is_number(), "the time to ready is reported: {v}");
        // Without the flags in /api/relay (revision 2) nothing new is asked for.
        let mut old = Fake::new();
        run(&mut old).unwrap().unwrap();
        let rec = old.calls.iter().find(|c| c.contains("/api/audio/record")).unwrap();
        assert!(!rec.contains("channels=") && !rec.contains("levels="), "{rec}");
    }

    #[test]
    fn a_sweep_asks_only_for_the_processed_pair() {
        let _g = serial();
        let mut f = Fake::new();
        f.fast = true;
        f.revision = 3;
        let _ = signal(&mut f);
        let rec = f.calls.iter().find(|c| c.contains("/api/audio/record")).unwrap();
        assert!(rec.contains("channels=12&levels=0") && !rec.contains("channels=125"), "{rec}");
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

    /// How many chunk requests came while the Box was still recording (before its third status answer).
    fn live_requests(f: &Fake) -> usize {
        let mut polls = 0;
        let mut n = 0;
        for c in &f.calls {
            if c.contains("/api/audio/status") {
                polls += 1;
            }
            if c.contains("/chunk") && polls <= f.polls_until_ready {
                n += 1;
            }
        }
        n
    }

    #[test]
    fn pieces_fetched_while_it_records_give_the_same_answer_as_fetching_after() {
        let _g = serial();
        let mut after = Fake::new();
        let a = run(&mut after).unwrap().unwrap();
        assert_eq!(live_requests(&after), 0);
        let mut live = Fake::new();
        live.live = true;
        let b = run(&mut live).unwrap().unwrap();
        assert!(live_requests(&live) >= 4, "wet and dry pieces were fetched during the recording: {:?}", live.calls);
        assert_eq!(
            (a["heard"]["lufs"].clone(), a["loudness_vs_dry_lu"].clone()),
            (b["heard"]["lufs"].clone(), b["loudness_vs_dry_lu"].clone())
        );
        assert_eq!(a["heard"]["curve"], b["heard"]["curve"]);
    }

    #[test]
    fn a_quieter_sweep_is_asked_for_by_its_level_and_a_sweep_is_never_fetched_live() {
        let _g = serial();
        let mut f = Fake::new();
        f.live = true;
        let v = listen_signal(&mut f, Some(-40.0), Duration::ZERO).unwrap().unwrap();
        assert_eq!(v["how"], "test_signal");
        let records: Vec<&String> = f.calls.iter().filter(|c| c.contains("/api/audio/record")).collect();
        assert!(
            records.iter().all(|r| r.contains("signal=sweep") && r.contains("level_db=-40.0") && r.contains("seconds=7")),
            "{records:?}"
        );
        assert_eq!(live_requests(&f), 0, "nothing is fetched until the Box says ready: {:?}", f.calls);
    }

    #[test]
    fn pieces_damaged_during_the_recording_are_fetched_again_after_it_and_the_answer_is_the_clean_one() {
        let _g = serial();
        let mut clean = Fake::new();
        let want = run(&mut clean).unwrap().unwrap();
        let mut f = Fake::new();
        f.live = true;
        f.corrupt_live = true;
        f.dropouts = 108;
        f.missing_ms = 5.0;
        let v = run(&mut f).unwrap().unwrap();
        assert_eq!(v["heard"]["lufs"], want["heard"]["lufs"], "the clean second fetch is what is measured");
        assert!(v["heard"]["peak_dbfs"].as_f64().unwrap() < -3.0, "{v}");
        let after_ready: Vec<&String> = f.calls.iter().skip_while(|c| !c.contains("/discard")).collect();
        assert!(after_ready.len() <= 1, "discarded only once, after the second fetch: {:?}", f.calls);
        assert_eq!(v["box_recording"]["lost_audio_matters"], false, "5 ms lost is not worth a warning");
    }

    #[test]
    fn many_dropouts_of_a_few_milliseconds_with_clean_audio_do_not_cause_a_second_fetch() {
        let _g = serial();
        let mut f = Fake::new();
        f.live = true;
        f.dropouts = 150;
        f.missing_ms = 6.0;
        let v = run(&mut f).unwrap().unwrap();
        assert_eq!(v["box_recording"]["lost_audio_matters"], false);
        assert!(v["box_recording"].get("dropouts").is_none(), "{v}");
        let after_ready = f.calls.iter().skip_while(|c| !c.contains("/api/audio/status")).filter(|c| c.contains("/chunk")).count();
        let all = f.calls.iter().filter(|c| c.contains("/chunk")).count();
        assert!(all <= 2 * 96_000_usize.div_ceil(24_000) && after_ready <= all, "each piece fetched once: {:?}", f.calls);
    }

    #[test]
    fn a_clip_that_is_still_damaged_after_the_second_fetch_gives_a_plain_error_not_numbers() {
        let _g = serial();
        let mut f = Fake::new();
        f.corrupt_all = true;
        let e = run(&mut f).unwrap_err();
        assert!(e.contains("damaged") && e.contains("no measurements") && e.contains("closer to the router"), "{e}");
        assert!(f.calls.last().unwrap().contains("/discard"), "{:?}", f.calls);
    }

    #[test]
    fn a_normal_loud_clip_is_not_taken_for_damage() {
        let loud: Vec<f32> = (0..48_000).map(|i| 0.9 * (i as f32 * 0.05).sin() * (if i % 4000 < 200 { 1.0 } else { 0.1 })).collect();
        assert_eq!(damaged(&loud, Some(&loud)), None);
        // A hot, clipped but smooth preset (full scale, rms about -3 dBFS) is not noise.
        let hot: Vec<f32> = (0..48_000).map(|i| ((i as f32 * 0.05).sin() * 3.0).clamp(-1.0, 1.0)).collect();
        assert_eq!(damaged(&hot, Some(&hot)), None);
        // The same noise a quiet room makes, read 256 times too loud (-15 dBFS): damaged. At its true level (-63 dBFS): fine.
        let room = |gain: f32| -> Vec<f32> {
            let mut x = 12345u32;
            (0..48_000)
                .map(|_| {
                    x = x.wrapping_mul(1664525).wrapping_add(1013904223);
                    ((x >> 8) as f32 / 8_388_608.0 - 1.0) * gain
                })
                .collect()
        };
        assert!(damaged(&room(0.2), None).is_some());
        assert_eq!(damaged(&room(0.2 / 256.0), None), None);
        // The test sweep itself (60 to 14000 Hz, -24 dBFS) is smooth enough.
        let sweep: Vec<f32> = (0..48_000 * 4)
            .map(|i| {
                let t = i as f64 / 48_000.0;
                let k = (14000f64 / 60.0).ln() / 4.0;
                (0.063 * (2.0 * std::f64::consts::PI * 60.0 * ((k * t).exp() - 1.0) / k).sin()) as f32
            })
            .collect();
        assert_eq!(damaged(&sweep, None), None);
        let noise: Vec<f32> = (0..48_000).map(|i| if i % 2 == 0 { 1.0 } else { -1.0 }).collect();
        assert!(damaged(&noise, None).is_some() && damaged(&loud, Some(&noise)).is_some());
    }

    #[test]
    fn live_fetching_that_fails_twice_stops_and_the_rest_comes_after_the_recording() {
        let _g = serial();
        let mut f = Fake::new();
        f.live = true;
        f.live_fails = true;
        let v = run(&mut f).unwrap().unwrap();
        assert!(v["heard"]["lufs"].is_number(), "{v}");
        assert!(live_requests(&f) <= 2, "gave up after two failed pieces: {:?}", f.calls);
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
        let mut rec = BoxRecorder::new(&mut f, "56", vec![]);
        rec.deadline = Instant::now() - Duration::from_secs(1);
        let e = rec.fetch(7, "12", 96_000).unwrap_err();
        assert!(e.contains("took too long"), "{e}");
    }

    #[test]
    fn samples_are_decoded_with_their_sign() {
        let _g = serial();
        let mut f = Fake::new();
        f.frames = 48_000;
        let mut rec = BoxRecorder::new(&mut f, "56", vec![]);
        rec.pause = Duration::ZERO;
        let wet = rec.fetch(7, "12", 48_000).unwrap();
        assert!(wet.iter().any(|s| *s < -0.05) && wet.iter().any(|s| *s > 0.05));
        let want = Fake::new().sample("12", 1000);
        assert!((wet[1000] - (want.0 + want.1) * 0.5).abs() < 1e-4);
    }

    #[test]
    fn only_audio_revision_two_or_newer_counts_older_test_builds_need_an_update() {
        let _g = serial();
        for (revision, usable) in [(0, false), (1, false), (2, true), (3, true)] {
            let mut f = Fake::new();
            f.revision = revision;
            assert_eq!(capability(&mut f).unwrap().is_some(), usable, "revision {revision}");
            assert_eq!(run(&mut f).unwrap().is_some(), usable, "revision {revision}");
            assert_eq!(f.calls.iter().any(|c| c.contains("/record")), usable, "an old Box is not asked to record");
        }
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

    fn signal(f: &mut Fake) -> Result<Option<Value>, String> {
        listen_signal(f, None, Duration::ZERO)
    }

    #[test]
    fn the_test_sweep_through_the_box_is_played_twice_aligned_and_measured_like_over_usb() {
        let _g = serial();
        let mut f = Fake::new();
        let v = signal(&mut f).unwrap().expect("the firmware can record");
        assert_eq!(v["how"], "test_signal");
        let delay = v["response"]["delay_ms"].as_f64().unwrap();
        assert!((delay - 30.0).abs() < 1.0, "the 30 ms the fake adds: {delay}");
        let change = v["response"]["level_change_db"].as_f64().unwrap();
        assert!((change + 6.0).abs() < 0.6, "half as loud is 6 dB less: {change}");
        assert!(v["played_to"].as_str().unwrap().contains("USB 5/6"));
        assert!(v["path"].as_str().unwrap().contains("Box"));
        let records: Vec<&String> = f.calls.iter().filter(|c| c.contains("/record")).collect();
        assert_eq!(records.len(), 2, "two sweeps, two recordings");
        assert!(
            records[0].contains("signal=sweep") && records[0].contains("level_db=-34.0") && records[0].contains("seconds=7"),
            "{records:?}"
        );
    }

    #[test]
    fn a_firmware_that_cannot_play_the_signal_says_to_use_usb() {
        let mut f = Fake::new();
        f.signals = vec!["none"];
        let e = signal(&mut f).unwrap_err();
        assert!(
            e.contains("cannot play the test signal") && e.contains("USB cable") && e.contains("Do not ask them to check drivers"),
            "{e}"
        );
        assert!(!f.calls.iter().any(|c| c.contains("/record")), "nothing was started");
        let mut f = Fake::new();
        f.audio = false;
        assert_eq!(signal(&mut f).unwrap(), None);
    }

    #[test]
    fn a_box_that_played_louder_than_asked_or_did_not_play_gets_no_figures() {
        let mut f = Fake::new();
        f.report_level = Some(-10.0);
        let e = signal(&mut f).unwrap_err();
        assert!(e.contains("did not play the test signal as asked") && e.contains("-10.0"), "{e}");
        assert!(f.calls.last().unwrap().contains("/discard"));
        let mut f = Fake::new();
        f.report_played = false;
        assert!(signal(&mut f).unwrap_err().contains("did not play"));
    }

    #[test]
    fn only_the_standard_sweep_at_or_below_the_limit_is_sent_to_the_box() {
        let mut f = Fake::new();
        let mut rec = BoxRecorder::new(&mut f, "56", vec!["sweep".into()]);
        assert!(rec.play_and_record_pair(&[0.1; 1000]).unwrap_err().contains("standard test sweep"));
        let loud = with_padding(&sweep(48_000, 0.0), 48_000, 1.0).iter().map(|s| s * 100.0).collect::<Vec<f32>>();
        assert!(rec.play_and_record_pair(&loud).unwrap_err().contains("standard test sweep"));
    }

    #[test]
    fn stopping_asks_the_box_to_end_the_signal() {
        let mut f = Fake::new();
        stop(&mut f);
        assert_eq!(f.calls, vec!["POST /api/audio/stop"]);
    }
}
