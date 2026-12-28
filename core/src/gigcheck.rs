//! Gig check: is the ToneStrand Box ready to play through? It asks the Box what it knows about itself and says in plain words
//! what is fine and what is not: the pedal answers, the Wi-Fi signal, memory, and whether the Box restarted by itself since the
//! last check. Everything is read-only except the pedal check, which is the same short handshake the Box does after every
//! session (`POST /api/audio/probe`) and which leaves no session open on the pedal.
//!
//! What a Box can tell depends on its firmware: 1.4.3 and newer have `GET /api/diag` (reset reason, boot id); 1.4.0 to 1.4.2 have
//! the same numbers in `GET /api/audio/status` except those two, so a restart is then told by the uptime; older ones only say
//! whether a pedal is attached.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ears::boxaudio::{BoxHttp, Reply};

/// How one line of the check came out. `Note` is information only; `Unknown` is something that could not be checked.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    Good,
    Note,
    Unknown,
    Warn,
    Bad,
}

pub struct Line {
    pub what: &'static str,
    pub level: Level,
    pub says: String,
}

/// What the last check saw of this Box, kept between runs to tell whether it restarted in between.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Seen {
    pub boot_id: Option<String>,
    pub uptime_s: u64,
    /// Seconds since 1970 when it was seen.
    pub at_unix: u64,
}

pub struct Context {
    /// ToneStrand is connected to the pedal through this very Box: the pedal has just answered, and testing it again would
    /// only disturb the session.
    pub connected_here: bool,
    pub previous: Option<Seen>,
    pub now_unix: u64,
}

pub struct Report {
    pub lines: Vec<Line>,
    /// To keep for the next check (none when the Box could not be reached).
    pub seen: Option<Seen>,
}

impl Report {
    /// The worst of the lines (`Note` counts as good).
    pub fn verdict(&self) -> Level {
        self.lines.iter().map(|l| if l.level == Level::Note { Level::Good } else { l.level }).max().unwrap_or(Level::Unknown)
    }
}

/// Lowest free internal memory since start (bytes) from which the Box is worth a warning, and from which it is in danger. The
/// bench saw 61.6 KB at the worst moment of a 10 s recording.
const MEMORY_WARN: u64 = 40_000;
const MEMORY_BAD: u64 = 25_000;
/// Wi-Fi signal (dBm): from -67 on video calls work, below -75 packets start to get lost.
const RSSI_GOOD: i64 = -67;
const RSSI_POOR: i64 = -75;

fn line(what: &'static str, level: Level, says: impl Into<String>) -> Line {
    Line { what, level, says: says.into() }
}

fn json(r: &Reply) -> Value {
    serde_json::from_slice(&r.body).unwrap_or(Value::Null)
}

fn duration_words(s: u64) -> String {
    match s {
        0..=89 => format!("{s} seconds"),
        90..=5399 => format!("{} minutes", (s + 30) / 60),
        5400..=172_799 => format!("{:.0} hours", s as f64 / 3600.0),
        _ => format!("{} days", s / 86_400),
    }
}

/// Why the router link was lost, from the reason code the chip reports (`wifi_err_reason_t`).
fn disconnect_reason(code: i64) -> String {
    match code {
        8 | 3 => "the router sent the Box away (it may have restarted)".into(),
        200 => "the Box lost the router's signal (too weak, or the router was busy)".into(),
        201 => "the Box could not find the router".into(),
        2 | 15 | 202 | 204 => "the password exchange with the router failed".into(),
        _ => format!("reason code {code}"),
    }
}

/// What the Box reported about itself, from `/api/diag` or, on an older firmware, from `/api/audio/status`.
struct Diag {
    uptime_s: u64,
    boot_id: Option<String>,
    /// (name, unexpected)
    reset: Option<(String, bool)>,
    joined: Option<bool>,
    rssi: i64,
    disconnects: u64,
    last_reason: i64,
    last_s_ago: u64,
    internal_min: Option<u64>,
    /// Older arrivals-plus-departures counter of the pedal on the Box's USB port (every Box with /api/diag).
    appeared: Option<u64>,
    /// How often the pedal left the Box's USB port since the Box started (Box 1.6.1 and later).
    gone: Option<u64>,
    /// The last check of the pedal's editing channel: whether it answered, and when (seconds of Box uptime).
    probe: Option<(bool, u64)>,
}

fn read_diag(v: &Value) -> Diag {
    let wifi = &v["wifi"];
    let probe = v["editing_probe"]["last"]["answered"].as_bool().map(|a| (a, v["editing_probe"]["last"]["at_s"].as_u64().unwrap_or(0)));
    Diag {
        uptime_s: v["uptime_s"].as_u64().or_else(|| v["heap"]["uptime_s"].as_u64()).unwrap_or(0),
        boot_id: v["boot_id"].as_str().map(str::to_owned),
        reset: v["reset"]["name"].as_str().map(|n| (n.to_owned(), v["reset"]["unexpected"] == true)),
        joined: wifi["joined"].as_bool(),
        rssi: wifi["rssi"].as_i64().unwrap_or(0),
        disconnects: wifi["disconnects"].as_u64().unwrap_or(0),
        last_reason: wifi["last_reason"].as_i64().unwrap_or(0),
        last_s_ago: wifi["last_s_ago"].as_u64().unwrap_or(0),
        internal_min: v["memory"]["internal_min"].as_u64().or_else(|| v["heap"]["internal_min"].as_u64()),
        appeared: v["pedal"]["appeared"].as_u64(),
        gone: v["pedal"]["gone"].as_u64(),
        probe,
    }
}

/// Asks the Box and judges. Never fails: a Box that does not answer is the first finding.
pub fn run(http: &mut dyn BoxHttp, ctx: &Context) -> Report {
    let mut lines = Vec::new();
    let relay = match http.call("GET", "/api/relay") {
        Ok(r) if r.status == 200 => json(&r),
        Ok(r) if r.status == 401 => {
            lines.push(line("The Box", Level::Bad, "It did not accept this computer's pairing. Pair again in the connection menu."));
            return Report { lines, seen: None };
        }
        Ok(r) => {
            lines.push(line("The Box", Level::Bad, format!("It answered {} instead of its status.", r.status)));
            return Report { lines, seen: None };
        }
        Err(e) => {
            lines.push(line("The Box", Level::Bad, format!("It does not answer ({e}). Is it on, and on the same Wi-Fi as this computer?")));
            return Report { lines, seen: None };
        }
    };
    let has_audio = relay["audio"]["version"].as_u64() == Some(1);
    let has_diag = relay["diag"].as_u64().is_some();
    lines.push(line("The Box", Level::Good, "It answers."));

    // The Box's own numbers.
    let diag = if has_diag {
        match http.call("GET", "/api/diag") {
            Ok(r) if r.status == 200 => Some(read_diag(&json(&r))),
            _ => None,
        }
    } else if has_audio {
        match http.call("GET", "/api/audio/status") {
            Ok(r) if r.status == 200 => Some(read_diag(&json(&r))),
            _ => None,
        }
    } else {
        None
    };

    pedal_line(http, ctx, &relay, has_audio, diag.as_ref(), &mut lines);

    let Some(d) = diag else {
        lines.push(line(
            "Box software",
            Level::Warn,
            "This Box is too old to report its Wi-Fi, memory or restarts. Update it to the newest ToneStrand Box version.",
        ));
        return Report { lines, seen: None };
    };
    wifi_line(&d, &relay, &mut lines);
    restart_line(&d, ctx, has_diag, &mut lines);
    memory_line(&d, &mut lines);
    if !has_diag {
        lines.push(line(
            "Box software",
            Level::Note,
            "A newer Box version also tells why it last restarted. Update it when you have time.",
        ));
    }
    let seen = Seen { boot_id: d.boot_id.clone(), uptime_s: d.uptime_s, at_unix: ctx.now_unix };
    Report { lines, seen: Some(seen) }
}

const STUCK: &str = "The pedal does not answer ToneStrand. Unplug the pedal's USB cable, wait 5 seconds, and plug it back in, or switch the Box off and on.";

fn pedal_line(http: &mut dyn BoxHttp, ctx: &Context, relay: &Value, has_audio: bool, diag: Option<&Diag>, lines: &mut Vec<Line>) {
    if relay["pedal"]["present"] != true {
        lines.push(line("Pedal", Level::Bad, "The Box sees no pedal on its USB port. Check the cable between the pedal and the Box."));
        return;
    }
    let drops = diag.and_then(cable_drops);
    if ctx.connected_here {
        lines.push(line("Pedal", Level::Good, "Connected and answering right now."));
    } else if relay["client"] == true {
        lines.push(line(
            "Pedal",
            Level::Unknown,
            "Another computer is using the Box, so the pedal was not tested. Close ToneStrand there and check again.",
        ));
    } else if has_audio {
        // The same handshake the Box does itself after every session, ending with the close: no session is left open on the pedal.
        match http.call_timeout("POST", "/api/audio/probe", Duration::from_secs(8)) {
            Ok(r) if r.status == 200 => match json(&r)["editing_probe"]["last"]["answered"].as_bool() {
                Some(true) => lines.push(line("Pedal", Level::Good, "Answers the opening handshake.")),
                Some(false) => lines.push(line("Pedal", Level::Bad, STUCK)),
                None => lines.push(line("Pedal", Level::Unknown, "The Box did not say whether the pedal answered.")),
            },
            Ok(r) if r.status == 409 => {
                lines.push(line("Pedal", Level::Unknown, "The Box was busy with the pedal, so it was not tested. Check again in a moment."))
            }
            Ok(r) => lines.push(line("Pedal", Level::Unknown, format!("The pedal test was refused ({}).", r.status))),
            Err(e) => lines.push(line("Pedal", Level::Unknown, format!("The pedal test got no answer ({e})."))),
        }
    } else if let Some((answered, _)) = diag.and_then(|d| d.probe) {
        lines.push(line(
            "Pedal",
            if answered { Level::Good } else { Level::Bad },
            if answered { "It answered when last tried." } else { STUCK },
        ));
    } else {
        lines.push(line("Pedal", Level::Unknown, "Attached, but this Box is too old to test it. Connect to the pedal to find out."));
    }
    if let Some((n, exact)) = drops {
        let times = match (n, exact) {
            (1, true) => "once".to_owned(),
            (n, true) => format!("{n} times"),
            (1, false) => "at least once".to_owned(),
            (n, false) => format!("at least {n} times"),
        };
        lines.push(line(
            "Pedal cable",
            Level::Warn,
            format!("The pedal dropped off the Box's USB port {times} since the Box started. Check the cable and the connectors. Ignore this if you unplugged it on purpose."),
        ));
    }
}

/// How often the pedal left the Box's USB port since the Box started, and whether that number is exact.
/// A Box with the `gone` counter knows. An older one only has `appeared`, which counts an arrival and a departure each as one (so a drop adds 1 or 2,
/// and the pedal reported twice at start-up can add 1 without any drop); all that is certain then is a lower bound.
fn cable_drops(d: &Diag) -> Option<(u64, bool)> {
    let n = match (d.gone, d.appeared) {
        (Some(g), _) => (g, true),
        (None, Some(a)) => (a.saturating_sub(2).div_ceil(2), false),
        _ => return None,
    };
    (n.0 > 0).then_some(n)
}

fn wifi_line(d: &Diag, relay: &Value, lines: &mut Vec<Line>) {
    if d.joined == Some(false) || d.rssi == 0 {
        if relay["direct"] == true {
            lines.push(line("Wi-Fi", Level::Note, "The Box is on its own network (direct mode). Fine for a gig without a router."));
        } else {
            lines.push(line("Wi-Fi", Level::Warn, "The Box is not on your router's Wi-Fi right now."));
        }
        return;
    }
    let (level, text) = if d.rssi >= RSSI_GOOD {
        (Level::Good, format!("Strong signal ({} dBm).", d.rssi))
    } else if d.rssi >= RSSI_POOR {
        (Level::Warn, format!("Fair signal ({} dBm). Move the Box or the router closer if you can.", d.rssi))
    } else {
        (Level::Bad, format!("Weak signal ({} dBm): editing may stall. Move the Box or the router closer.", d.rssi))
    };
    lines.push(line("Wi-Fi signal", level, text));
    if d.disconnects > 0 {
        lines.push(line(
            "Wi-Fi drops",
            Level::Warn,
            format!(
                "Lost the router {} time{} since it started; the last was {} ago: {}.",
                d.disconnects,
                if d.disconnects == 1 { "" } else { "s" },
                duration_words(d.last_s_ago),
                disconnect_reason(d.last_reason)
            ),
        ));
    } else {
        lines.push(line("Wi-Fi drops", Level::Good, format!("None in the {} it has been on.", duration_words(d.uptime_s))));
    }
}

fn restart_line(d: &Diag, ctx: &Context, has_diag: bool, lines: &mut Vec<Line>) {
    let up = duration_words(d.uptime_s);
    let crashed = d.reset.as_ref().filter(|(_, unexpected)| *unexpected);
    let Some(prev) = &ctx.previous else {
        match crashed {
            Some((why, _)) => lines.push(line("Restarts", Level::Warn, format!("Its last start was after a problem ({why}), {up} ago."))),
            None => lines.push(line(
                "Restarts",
                Level::Note,
                format!("First check of this Box: it has been on for {up}. Next time this says whether it restarted."),
            )),
        }
        return;
    };
    let restarted = match (&d.boot_id, &prev.boot_id) {
        (Some(now), Some(before)) => now != before,
        // An older firmware has no boot id: the uptime should have kept growing since the last check.
        _ => d.uptime_s + 60 < prev.uptime_s + ctx.now_unix.saturating_sub(prev.at_unix),
    };
    if !restarted {
        lines.push(line("Restarts", Level::Good, format!("None since the last check; on for {up}.")));
        return;
    }
    let when = format!("{up} ago");
    match (&d.reset, has_diag) {
        (Some((why, true)), _) => {
            lines.push(line("Restarts", Level::Bad, format!("It restarted by itself since the last check ({why}, {when}).",)))
        }
        (Some((why, false)), _) => {
            lines.push(line("Restarts", Level::Note, format!("It was restarted since the last check ({why}, {when}), not by a fault.")))
        }
        (None, _) => lines.push(line(
            "Restarts",
            Level::Warn,
            format!("It restarted since the last check ({when}). This Box cannot say why; a newer version can."),
        )),
    }
}

fn memory_line(d: &Diag, lines: &mut Vec<Line>) {
    let Some(min) = d.internal_min else { return };
    let kb = min / 1000;
    let (level, text) = if min < MEMORY_BAD {
        (Level::Bad, format!("The Box's memory ran down to {kb} KB since it started: it may crash. Restart it before the gig."))
    } else if min < MEMORY_WARN {
        (Level::Warn, format!("The Box's memory got low ({kb} KB at the lowest). Restart it before the gig to be safe."))
    } else {
        (Level::Good, format!("Plenty free (lowest {kb} KB since it started)."))
    };
    lines.push(line("Memory", level, text));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::BTreeMap;

    struct Fake {
        answers: BTreeMap<&'static str, (u16, Value)>,
        calls: Vec<String>,
    }

    impl Fake {
        fn new(answers: Vec<(&'static str, u16, Value)>) -> Fake {
            Fake { answers: answers.into_iter().map(|(p, s, v)| (p, (s, v))).collect(), calls: vec![] }
        }
    }

    impl BoxHttp for Fake {
        fn call_timeout(&mut self, method: &str, path: &str, _t: Duration) -> Result<Reply, String> {
            self.calls.push(format!("{method} {path}"));
            match self.answers.get(path) {
                Some((status, v)) => Ok(Reply { status: *status, body: serde_json::to_vec(v).unwrap() }),
                None => Err("connection refused".into()),
            }
        }
    }

    fn relay_new() -> Value {
        json!({"ok": true, "relay_only": true, "client": false, "direct": false, "diag": 1,
               "pedal": {"present": true}, "audio": {"version": 1, "revision": 2}})
    }

    fn diag_ok() -> Value {
        json!({"ok": true, "version": 1, "uptime_s": 7200, "boot_id": "00000001",
               "reset": {"code": 1, "name": "power on", "unexpected": false},
               "wifi": {"joined": true, "rssi": -55, "channel": 6, "disconnects": 0, "last_reason": 0, "last_s_ago": 0},
               "memory": {"internal_free": 140000, "internal_min": 61000, "psram_free": 1},
               "pedal": {"present": true, "claimed": false, "appeared": 1, "usb_drops": 0}})
    }

    fn probe(answered: bool) -> Value {
        json!({"ok": true, "editing_probe": {"runs": 1, "answered": 1, "last": {"answered": answered, "at_s": 5}}})
    }

    fn ctx(previous: Option<Seen>) -> Context {
        Context { connected_here: false, previous, now_unix: 1_000_000 }
    }

    fn find<'a>(r: &'a Report, what: &str) -> &'a Line {
        r.lines.iter().find(|l| l.what == what).unwrap_or_else(|| panic!("no line {what}"))
    }

    #[test]
    fn healthy_box_is_ready() {
        let mut h =
            Fake::new(vec![("/api/relay", 200, relay_new()), ("/api/diag", 200, diag_ok()), ("/api/audio/probe", 200, probe(true))]);
        let prev = Seen { boot_id: Some("00000001".into()), uptime_s: 3000, at_unix: 1_000_000 - 4200 };
        let r = run(&mut h, &ctx(Some(prev)));
        assert_eq!(r.verdict(), Level::Good, "{:?}", r.lines.iter().map(|l| (&l.what, l.level, &l.says)).collect::<Vec<_>>());
        assert_eq!(find(&r, "Pedal").level, Level::Good);
        assert_eq!(find(&r, "Restarts").level, Level::Good);
        assert_eq!(r.seen.unwrap().boot_id.as_deref(), Some("00000001"));
    }

    #[test]
    fn stuck_pedal_is_bad_and_says_what_to_do() {
        let mut h =
            Fake::new(vec![("/api/relay", 200, relay_new()), ("/api/diag", 200, diag_ok()), ("/api/audio/probe", 200, probe(false))]);
        let r = run(&mut h, &ctx(None));
        assert_eq!(find(&r, "Pedal").level, Level::Bad);
        assert!(find(&r, "Pedal").says.contains("wait 5 seconds"));
        assert_eq!(r.verdict(), Level::Bad);
    }

    #[test]
    fn connected_here_does_not_probe() {
        let mut h = Fake::new(vec![("/api/relay", 200, relay_new()), ("/api/diag", 200, diag_ok())]);
        let c = Context { connected_here: true, previous: None, now_unix: 1 };
        let r = run(&mut h, &c);
        assert_eq!(find(&r, "Pedal").level, Level::Good);
        assert!(!h.calls.iter().any(|c| c.contains("probe")), "{:?}", h.calls);
    }

    #[test]
    fn another_client_is_not_disturbed() {
        let mut relay = relay_new();
        relay["client"] = json!(true);
        let mut h = Fake::new(vec![("/api/relay", 200, relay), ("/api/diag", 200, diag_ok())]);
        let r = run(&mut h, &ctx(None));
        assert_eq!(find(&r, "Pedal").level, Level::Unknown);
        assert!(!h.calls.iter().any(|c| c.contains("probe")));
    }

    #[test]
    fn busy_probe_is_unknown_not_bad() {
        let mut h = Fake::new(vec![
            ("/api/relay", 200, relay_new()),
            ("/api/diag", 200, diag_ok()),
            ("/api/audio/probe", 409, json!({"ok": false, "error": "busy"})),
        ]);
        assert_eq!(find(&run(&mut h, &ctx(None)), "Pedal").level, Level::Unknown);
    }

    #[test]
    fn no_pedal_attached() {
        let mut relay = relay_new();
        relay["pedal"]["present"] = json!(false);
        let mut h = Fake::new(vec![("/api/relay", 200, relay), ("/api/diag", 200, diag_ok())]);
        let r = run(&mut h, &ctx(None));
        assert_eq!(find(&r, "Pedal").level, Level::Bad);
        assert!(!h.calls.iter().any(|c| c.contains("probe")));
    }

    #[test]
    fn restart_by_crash_is_bad_and_a_power_cycle_is_a_note() {
        let prev = Seen { boot_id: Some("aaaaaaaa".into()), uptime_s: 100, at_unix: 900_000 };
        let mut crashed = diag_ok();
        crashed["reset"] = json!({"code": 4, "name": "crash", "unexpected": true});
        let mut h = Fake::new(vec![("/api/relay", 200, relay_new()), ("/api/diag", 200, crashed), ("/api/audio/probe", 200, probe(true))]);
        let r = run(&mut h, &ctx(Some(prev.clone())));
        assert_eq!(find(&r, "Restarts").level, Level::Bad);
        assert!(find(&r, "Restarts").says.contains("by itself"));
        let mut h =
            Fake::new(vec![("/api/relay", 200, relay_new()), ("/api/diag", 200, diag_ok()), ("/api/audio/probe", 200, probe(true))]);
        let r = run(&mut h, &ctx(Some(prev)));
        assert_eq!(find(&r, "Restarts").level, Level::Note);
        assert_eq!(r.verdict(), Level::Good);
    }

    #[test]
    fn first_check_after_a_crash_is_a_warning() {
        let mut crashed = diag_ok();
        crashed["reset"] = json!({"code": 6, "name": "watchdog (task)", "unexpected": true});
        let mut h = Fake::new(vec![("/api/relay", 200, relay_new()), ("/api/diag", 200, crashed), ("/api/audio/probe", 200, probe(true))]);
        assert_eq!(find(&run(&mut h, &ctx(None)), "Restarts").level, Level::Warn);
    }

    #[test]
    fn wifi_levels() {
        for (rssi, want) in [(-50, Level::Good), (-70, Level::Warn), (-80, Level::Bad)] {
            let mut d = diag_ok();
            d["wifi"]["rssi"] = json!(rssi);
            let mut h = Fake::new(vec![("/api/relay", 200, relay_new()), ("/api/diag", 200, d), ("/api/audio/probe", 200, probe(true))]);
            assert_eq!(find(&run(&mut h, &ctx(None)), "Wi-Fi signal").level, want, "{rssi}");
        }
        let mut d = diag_ok();
        d["wifi"]["disconnects"] = json!(3);
        d["wifi"]["last_reason"] = json!(200);
        d["wifi"]["last_s_ago"] = json!(600);
        let mut h = Fake::new(vec![("/api/relay", 200, relay_new()), ("/api/diag", 200, d), ("/api/audio/probe", 200, probe(true))]);
        let r = run(&mut h, &ctx(None));
        let l = find(&r, "Wi-Fi drops");
        assert_eq!(l.level, Level::Warn);
        assert!(l.says.contains("3 times") && l.says.contains("10 minutes") && l.says.contains("signal"), "{}", l.says);
    }

    #[test]
    fn low_memory() {
        for (min, want) in [(61_000, Level::Good), (30_000, Level::Warn), (10_000, Level::Bad)] {
            let mut d = diag_ok();
            d["memory"]["internal_min"] = json!(min);
            let mut h = Fake::new(vec![("/api/relay", 200, relay_new()), ("/api/diag", 200, d), ("/api/audio/probe", 200, probe(true))]);
            assert_eq!(find(&run(&mut h, &ctx(None)), "Memory").level, want, "{min}");
        }
    }

    fn cable_line(pedal: Value) -> Option<String> {
        let mut d = diag_ok();
        d["pedal"] = pedal;
        let mut h = Fake::new(vec![("/api/relay", 200, relay_new()), ("/api/diag", 200, d), ("/api/audio/probe", 200, probe(true))]);
        let r = run(&mut h, &ctx(None));
        r.lines.iter().find(|l| l.what == "Pedal cable").map(|l| {
            assert_eq!(l.level, Level::Warn);
            l.says.clone()
        })
    }

    #[test]
    fn pedal_dropping_off_the_port_is_reported_exactly_with_the_gone_counter() {
        // appeared would say 3 (one drop = departure + arrival); the exact counters say once, and twice.
        let once = cable_line(json!({"present": true, "claimed": false, "appeared": 3, "attached": 2, "gone": 1, "usb_drops": 0})).unwrap();
        assert!(once.contains("USB port once since"), "{once}");
        assert!(!once.contains("at least"));
        let twice =
            cable_line(json!({"present": true, "claimed": false, "appeared": 5, "attached": 3, "gone": 2, "usb_drops": 0})).unwrap();
        assert!(twice.contains("2 times"), "{twice}");
        assert!(twice.contains("on purpose"));
        assert!(cable_line(json!({"present": true, "claimed": false, "appeared": 1, "attached": 1, "gone": 0, "usb_drops": 0})).is_none());
    }

    #[test]
    fn older_box_only_gives_a_lower_bound() {
        // appeared 1: normal. 2: could be the pedal reported twice at start-up, so nothing is said.
        for a in [1, 2] {
            assert!(cable_line(json!({"present": true, "appeared": a, "usb_drops": 0})).is_none(), "{a}");
        }
        // 3: one drop with a session open (departure + arrival), or an idle drop plus the start-up repeat: at least once.
        assert!(cable_line(json!({"present": true, "appeared": 3, "usb_drops": 0})).unwrap().contains("at least once"));
        // 5: two drops with a session (4) + start-up repeat, at least 2 (never 4).
        assert!(cable_line(json!({"present": true, "appeared": 5, "usb_drops": 0})).unwrap().contains("at least 2 times"));
        assert!(cable_line(json!({"present": true, "appeared": 7, "usb_drops": 0})).unwrap().contains("at least 3 times"));
    }

    // A Box 1.4.0 to 1.4.2: no /api/diag, the numbers are in the audio status, no reset reason and no boot id.
    fn relay_old() -> Value {
        let mut r = relay_new();
        r.as_object_mut().unwrap().remove("diag");
        r
    }

    fn status_old(uptime: u64) -> Value {
        json!({"ok": true, "state": "idle",
               "wifi": {"disconnects": 0, "last_reason": 0, "last_s_ago": 0, "rssi": -60, "channel": 1},
               "heap": {"internal_free": 90000, "internal_min": 50000, "uptime_s": uptime},
               "editing_probe": {"runs": 1, "answered": 1, "last": {"answered": true, "at_s": 12}}})
    }

    #[test]
    fn box_without_diag_still_gets_a_check_and_notices_a_restart_by_uptime() {
        let prev = Seen { boot_id: None, uptime_s: 50_000, at_unix: 1_000_000 - 3600 };
        let mut h = Fake::new(vec![
            ("/api/relay", 200, relay_old()),
            ("/api/audio/status", 200, status_old(900)),
            ("/api/audio/probe", 200, probe(true)),
        ]);
        let r = run(&mut h, &ctx(Some(prev.clone())));
        assert!(!h.calls.iter().any(|c| c.contains("/api/diag")));
        assert_eq!(find(&r, "Restarts").level, Level::Warn);
        assert!(find(&r, "Restarts").says.contains("cannot say why"));
        assert_eq!(find(&r, "Wi-Fi signal").level, Level::Good);
        assert_eq!(find(&r, "Memory").level, Level::Good);
        // The same Box, up since before the last check: no restart.
        let mut h = Fake::new(vec![
            ("/api/relay", 200, relay_old()),
            ("/api/audio/status", 200, status_old(50_000 + 3600)),
            ("/api/audio/probe", 200, probe(true)),
        ]);
        assert_eq!(find(&run(&mut h, &ctx(Some(prev))), "Restarts").level, Level::Good);
    }

    #[test]
    fn box_before_audio_says_it_is_too_old() {
        let relay = json!({"ok": true, "relay_only": true, "client": false, "pedal": {"present": true}});
        let mut h = Fake::new(vec![("/api/relay", 200, relay)]);
        let r = run(&mut h, &ctx(None));
        assert_eq!(find(&r, "Box software").level, Level::Warn);
        assert_eq!(find(&r, "Pedal").level, Level::Unknown);
        assert!(r.seen.is_none());
    }

    #[test]
    fn unreachable_or_unpaired_box() {
        let mut h = Fake::new(vec![]);
        let r = run(&mut h, &ctx(None));
        assert_eq!(r.verdict(), Level::Bad);
        assert!(r.lines[0].says.contains("does not answer"));
        let mut h = Fake::new(vec![("/api/relay", 401, json!({}))]);
        assert!(run(&mut h, &ctx(None)).lines[0].says.contains("Pair again"));
    }

    #[test]
    fn direct_mode_is_not_a_fault() {
        let mut relay = relay_new();
        relay["direct"] = json!(true);
        let mut d = diag_ok();
        d["wifi"] = json!({"joined": false, "rssi": 0, "channel": 0, "disconnects": 0, "last_reason": 0, "last_s_ago": 0});
        let mut h = Fake::new(vec![("/api/relay", 200, relay), ("/api/diag", 200, d), ("/api/audio/probe", 200, probe(true))]);
        assert_eq!(find(&run(&mut h, &ctx(None)), "Wi-Fi").level, Level::Note);
    }

    #[test]
    fn durations_in_words() {
        assert_eq!(duration_words(30), "30 seconds");
        assert_eq!(duration_words(600), "10 minutes");
        assert_eq!(duration_words(7200), "2 hours");
        assert_eq!(duration_words(3 * 86_400), "3 days");
    }
}
