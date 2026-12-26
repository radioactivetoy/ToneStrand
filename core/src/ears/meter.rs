//! A live level meter through the ToneStrand Box: while the player plays, the Box measures the pedal's USB audio in 100 ms
//! blocks (peak and RMS per channel, in integers on its side) and the app reads the finished blocks every 150 ms or so.
//! Nothing is recorded or kept, no clip is fetched; the editing connection is not touched. Protocol: audio revision 3 in
//! `firmware/docs/audio-capture-protocol.md` of the tonestrand-box repository.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;

use super::boxaudio::{capability, explain, json, BoxHttp};

/// One finished block of the Box's meter: a level per measured channel, in dBFS (-200 is silence).
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub seq: u64,
    pub peak_db: Vec<f64>,
    pub rms_db: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Which pedal channels the numbers of the blocks belong to (1 to 8), in order. Sent first, and again if it changes.
    Channels(Vec<u8>),
    Block(Block),
}

/// Failed reads in a row before the meter gives up (the Box stops it itself after 6 s of silence from the app).
const MAX_FAILS: u32 = 8;
/// How long one request may take: well under the Box's 6 s without a request.
const CALL_TIMEOUT: Duration = Duration::from_millis(2500);

fn level_list(v: &Value) -> Vec<f64> {
    v.as_array().map(|a| a.iter().map(|x| x.as_f64().unwrap_or(-200.0)).collect()).unwrap_or_default()
}

/// Runs the meter until `stop` is set or it fails, reporting channels and blocks to `on`. `dry_channel` is the pedal's dry
/// guitar channel (5 on an HX Stomp); the processed sound is channels 1 and 2. `Ok(false)`: the Box's firmware has no meter
/// (it needs an update). `Ok(true)`: stopped on request.
pub fn run(http: &mut dyn BoxHttp, dry_channel: u8, stop: &AtomicBool, poll: Duration, mut on: impl FnMut(Event)) -> Result<bool, String> {
    match capability(http)? {
        Some(c) if c.meter => {}
        _ => return Ok(false),
    }
    let r = http.call_timeout("POST", &format!("/api/audio/meter?channels=12{dry_channel}"), CALL_TIMEOUT)?;
    let v = json(&r);
    if r.status != 200 || v["ok"] != true {
        return Err(match v["error"].as_str() {
            Some("busy") => "the Box is busy recording for the assistant or measuring; try again in a moment".to_owned(),
            _ => explain(r.status, &v).replace("could not record", "could not start the meter"),
        });
    }
    let id = v["id"].as_u64().ok_or("the Box gave no meter number")?;
    let (mut since, mut fails, mut channels) = (0u64, 0u32, Vec::<u8>::new());
    let result = loop {
        if stop.load(Ordering::SeqCst) {
            break Ok(true);
        }
        std::thread::sleep(poll);
        if stop.load(Ordering::SeqCst) {
            break Ok(true);
        }
        let r = match http.call_timeout("GET", &format!("/api/audio/meter?id={id}&since={since}"), CALL_TIMEOUT) {
            Ok(r) if r.status == 200 => r,
            Ok(r) if r.status == 404 => break Err("the Box ended the meter".to_owned()),
            Ok(r) if r.status == 401 => break Err(explain(401, &json(&r)).replace("could not record", "could not measure")),
            Ok(_) | Err(_) => {
                fails += 1;
                if fails >= MAX_FAILS {
                    break Err("the Box stopped answering, so the meter stopped".to_owned());
                }
                continue;
            }
        };
        fails = 0;
        let v = json(&r);
        if v["error"].is_object() {
            break Err(explain(500, &v).replace("could not record", "the meter stopped"));
        }
        let ch: Vec<u8> =
            v["channels"].as_array().map(|a| a.iter().filter_map(|c| c.as_u64().map(|c| c as u8)).collect()).unwrap_or_default();
        if !ch.is_empty() && ch != channels {
            channels = ch;
            on(Event::Channels(channels.clone()));
        }
        for b in v["blocks"].as_array().into_iter().flatten() {
            let Some(seq) = b["seq"].as_u64() else { continue };
            let (peak_db, rms_db) = (level_list(&b["peak"]), level_list(&b["rms"]));
            if peak_db.len() == channels.len() && rms_db.len() == channels.len() {
                on(Event::Block(Block { seq, peak_db, rms_db }));
            }
            since = since.max(seq + 1);
        }
        if v["running"] == false {
            break Err("the Box stopped the meter (it does that when it hears nothing from the app for a few seconds)".to_owned());
        }
    };
    // Whatever ended it, ask the Box to stop measuring (a stopped meter ignores this).
    let _ = http.call_timeout("POST", "/api/audio/stop", CALL_TIMEOUT);
    result
}

/// What the window shows, worked out from the blocks (time is counted in blocks of 100 ms, so it needs no clock).
#[derive(Debug, Clone, Default)]
pub struct Display {
    pub channels: Vec<u8>,
    /// The newest block's peak per channel, and the highest peak of the last 2 s.
    pub peak_db: Vec<f64>,
    pub peak_hold_db: Vec<f64>,
    /// RMS over the last 400 ms (the mean of the last four blocks' energy), per channel. Not weighted: it is not LUFS.
    pub rms_db: Vec<f64>,
    /// A peak within 0.5 dB of full scale in the last 3 s, per channel.
    pub clipped: Vec<bool>,
    recent: VecDeque<Block>,
}

const HOLD_BLOCKS: usize = 20;
const CLIP_BLOCKS: usize = 30;
/// Peak at or above this is full scale for practical purposes.
pub const CLIP_DB: f64 = -0.5;

fn db_of_energy(e: f64) -> f64 {
    if e > 0.0 {
        10.0 * e.log10()
    } else {
        -200.0
    }
}

impl Display {
    pub fn set_channels(&mut self, channels: Vec<u8>) {
        *self = Display { channels, ..Display::default() };
    }

    pub fn push(&mut self, b: Block) {
        let n = self.channels.len();
        if b.peak_db.len() != n || b.rms_db.len() != n {
            return;
        }
        self.recent.push_back(b);
        while self.recent.len() > CLIP_BLOCKS.max(HOLD_BLOCKS) {
            self.recent.pop_front();
        }
        let last = self.recent.len();
        let newest = &self.recent[last - 1];
        self.peak_db = newest.peak_db.clone();
        self.peak_hold_db =
            (0..n).map(|k| self.recent.iter().rev().take(HOLD_BLOCKS).map(|b| b.peak_db[k]).fold(-200.0, f64::max)).collect();
        self.rms_db = (0..n)
            .map(|k| {
                let blocks: Vec<&Block> = self.recent.iter().rev().take(4).collect();
                db_of_energy(blocks.iter().map(|b| 10f64.powf(b.rms_db[k] / 10.0)).sum::<f64>() / blocks.len() as f64)
            })
            .collect();
        self.clipped = (0..n).map(|k| self.recent.iter().rev().take(CLIP_BLOCKS).any(|b| b.peak_db[k] >= CLIP_DB)).collect();
    }

    pub fn has_data(&self) -> bool {
        !self.peak_db.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    use super::super::boxaudio::Reply;

    /// A Box with a meter: each read gives the next scripted answer.
    struct Fake {
        calls: RefCell<Vec<String>>,
        reads: Vec<(u16, String)>,
        meter: bool,
        start: (u16, String),
        stop_after_reads: Option<(usize, &'static AtomicBool)>,
        n: usize,
    }

    impl Fake {
        fn new(reads: Vec<(u16, String)>) -> Fake {
            Fake {
                calls: RefCell::new(vec![]),
                reads,
                meter: true,
                start: (200, r#"{"ok":true,"id":4,"block_ms":100}"#.into()),
                stop_after_reads: None,
                n: 0,
            }
        }
    }

    impl BoxHttp for Fake {
        fn call_timeout(&mut self, method: &str, path: &str, _t: Duration) -> Result<Reply, String> {
            self.calls.borrow_mut().push(format!("{method} {path}"));
            let ok = |s: &str| Ok(Reply { status: 200, body: s.as_bytes().to_vec() });
            if path == "/api/relay" {
                return ok(&format!(r#"{{"audio":{{"version":1,"revision":3,"meter":{}}}}}"#, self.meter));
            }
            if method == "POST" && path.starts_with("/api/audio/meter") {
                return Ok(Reply { status: self.start.0, body: self.start.1.as_bytes().to_vec() });
            }
            if method == "GET" && path.starts_with("/api/audio/meter") {
                let i = self.n;
                self.n += 1;
                if let Some((after, flag)) = self.stop_after_reads {
                    if self.n >= after {
                        flag.store(true, Ordering::SeqCst);
                    }
                }
                return match self.reads.get(i) {
                    Some((s, b)) => Ok(Reply { status: *s, body: b.as_bytes().to_vec() }),
                    None => Err("no more".into()),
                };
            }
            ok(r#"{"ok":true}"#)
        }
    }

    fn read(blocks: &[(u64, f64, f64)], running: bool) -> (u16, String) {
        let b: Vec<String> = blocks.iter().map(|(s, p, r)| format!(r#"{{"seq":{s},"peak":[{p},{p},{p}],"rms":[{r},{r},{r}]}}"#)).collect();
        (
            200,
            format!(
                r#"{{"ok":true,"id":4,"running":{running},"seq":9,"lost":0,"channels":[1,2,5],"blocks":[{}],"error":null}}"#,
                b.join(",")
            ),
        )
    }

    static STOP: AtomicBool = AtomicBool::new(false);

    #[test]
    fn blocks_come_in_order_each_asked_for_once_and_stop_ends_the_meter_on_the_box() {
        STOP.store(false, Ordering::SeqCst);
        let mut f = Fake::new(vec![read(&[(0, -12.0, -24.0), (1, -11.0, -23.0)], true), read(&[], true), read(&[(2, -10.0, -22.0)], true)]);
        f.stop_after_reads = Some((3, &STOP));
        let mut events = vec![];
        assert_eq!(run(&mut f, 5, &STOP, Duration::ZERO, |e| events.push(e)), Ok(true));
        assert_eq!(events[0], Event::Channels(vec![1, 2, 5]));
        let seqs: Vec<u64> = events.iter().filter_map(|e| if let Event::Block(b) = e { Some(b.seq) } else { None }).collect();
        assert_eq!(seqs, vec![0, 1, 2]);
        let calls = f.calls.borrow();
        assert!(calls.contains(&"POST /api/audio/meter?channels=125".to_string()), "{calls:?}");
        assert!(calls.contains(&"GET /api/audio/meter?id=4&since=2".to_string()), "continues after the last block: {calls:?}");
        assert_eq!(calls.last().unwrap(), "POST /api/audio/stop");
    }

    #[test]
    fn a_box_without_a_meter_is_not_asked_to_start_one() {
        let mut f = Fake::new(vec![]);
        f.meter = false;
        assert_eq!(run(&mut f, 5, &AtomicBool::new(false), Duration::ZERO, |_| {}), Ok(false));
        assert!(!f.calls.borrow().iter().any(|c| c.contains("/api/audio/meter")));
    }

    #[test]
    fn a_busy_box_a_failed_box_and_an_ended_meter_each_say_what_happened() {
        let stop = AtomicBool::new(false);
        let mut f = Fake::new(vec![]);
        f.start = (409, r#"{"ok":false,"error":"busy","message":"a recording or the meter is running"}"#.into());
        assert!(run(&mut f, 5, &stop, Duration::ZERO, |_| {}).unwrap_err().contains("busy"));
        let mut f = Fake::new(vec![(
            200,
            r#"{"ok":true,"running":false,"channels":[],"blocks":[],"error":{"code":"pedal_no_audio","message":"x"}}"#.into(),
        )]);
        assert!(run(&mut f, 5, &stop, Duration::ZERO, |_| {}).unwrap_err().contains("pedal sent no audio"));
        let mut f = Fake::new(vec![read(&[(0, -12.0, -24.0)], false)]);
        assert!(run(&mut f, 5, &stop, Duration::ZERO, |_| {}).unwrap_err().contains("hears nothing"));
        let mut f = Fake::new(vec![(404, "{}".into())]);
        assert!(run(&mut f, 5, &stop, Duration::ZERO, |_| {}).unwrap_err().contains("ended the meter"));
    }

    #[test]
    fn a_box_that_stops_answering_ends_the_meter_after_a_few_tries() {
        let mut f = Fake::new(vec![]);
        let e = run(&mut f, 5, &AtomicBool::new(false), Duration::ZERO, |_| {}).unwrap_err();
        assert!(e.contains("stopped answering"), "{e}");
        assert_eq!(f.calls.borrow().iter().filter(|c| c.starts_with("GET /api/audio/meter")).count(), MAX_FAILS as usize);
    }

    fn block(seq: u64, peak: f64, rms: f64) -> Block {
        Block { seq, peak_db: vec![peak, peak], rms_db: vec![rms, rms] }
    }

    #[test]
    fn the_display_shows_the_newest_peak_a_two_second_hold_and_a_400_ms_level() {
        let mut d = Display::default();
        d.set_channels(vec![1, 2]);
        d.push(block(0, -6.0, -20.0));
        for i in 1..=10 {
            d.push(block(i, -30.0, -40.0));
        }
        assert_eq!(d.peak_db[0], -30.0);
        assert_eq!(d.peak_hold_db[0], -6.0, "the -6 dB block is 1 s old: still held");
        // four blocks of -40 dB: -40
        assert!((d.rms_db[0] + 40.0).abs() < 1e-9, "{:?}", d.rms_db);
        for i in 11..=25 {
            d.push(block(i, -30.0, -40.0));
        }
        assert_eq!(d.peak_hold_db[0], -30.0, "after 2 s the hold lets go");
        // the mean is of energy, not of dB: one loud block among four quiet ones
        d.push(block(26, -3.0, -10.0));
        let want = 10.0 * ((10f64.powf(-1.0) + 3.0 * 10f64.powf(-4.0)) / 4.0).log10();
        assert!((d.rms_db[0] - want).abs() < 1e-9, "{} vs {want}", d.rms_db[0]);
    }

    #[test]
    fn clipping_shows_for_three_seconds_and_silence_is_minus_200() {
        let mut d = Display::default();
        d.set_channels(vec![1, 2]);
        d.push(block(0, -0.2, -10.0));
        assert!(d.clipped[0]);
        for i in 1..30 {
            d.push(block(i, -20.0, -30.0));
        }
        assert!(d.clipped[0], "29 blocks later (2.9 s) it still shows");
        d.push(block(30, -20.0, -30.0));
        assert!(!d.clipped[0], "3 s later it is gone");
        d.push(block(31, -200.0, -200.0));
        for i in 32..36 {
            d.push(block(i, -200.0, -200.0));
        }
        assert_eq!(d.rms_db[0], -200.0);
    }

    #[test]
    fn a_block_with_the_wrong_number_of_channels_is_ignored() {
        let mut d = Display::default();
        d.set_channels(vec![1, 2, 5]);
        d.push(block(0, -6.0, -20.0));
        assert!(!d.has_data());
    }
}
