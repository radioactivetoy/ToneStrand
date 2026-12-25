//! One listening: record, or play the test signal and record, then measure. The sound card and the pedal's
//! routing sit behind two small traits so this logic is tested with fakes.

use super::extras::{self, Extras};
use super::report::CurvePoint;
use super::report::{analyse, EarsError, EarsReport};
use super::response::{analyse_dry_wet, analyse_response, BandGain, ResponseReport};
use super::signal::{sweep, with_padding, DEFAULT_LEVEL_DBFS};

/// A mono recording.
pub struct Recording {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    /// What it was recorded from and played to, in words (empty when not known).
    pub from: String,
    pub to: String,
}

pub trait AudioIo {
    /// The rate the pedal's audio runs at (the test signal is made for it).
    fn sample_rate(&self) -> u32;
    /// Records `seconds` from the pedal.
    fn record(&mut self, seconds: f64) -> Result<Recording, String>;
    /// Plays `signal` into the pedal and records what comes back, starting at the same moment, for as long as the signal.
    fn play_and_record(&mut self, signal: &[f32]) -> Result<Recording, String>;
}

/// Switching the loaded preset's input to the pedal's USB return, in the edit buffer only (never saved).
pub trait InputRoute {
    fn to_usb(&mut self) -> Result<(), String>;
    /// Puts the input back as it was. Must be safe to call twice and when `to_usb` failed half way.
    fn restore(&mut self) -> Result<(), String>;
}

/// Puts the input back when it goes out of scope, however the listening ended (error, panic, early return).
struct Restore<'a>(&'a mut dyn InputRoute, bool);

impl Drop for Restore<'_> {
    fn drop(&mut self) {
        if self.1 {
            let _ = self.0.restore();
        }
    }
}

/// Several channels recorded together: what came out of the pedal (processed) and, when there is one, the dry guitar.
#[derive(Debug)]
pub struct Pair {
    pub wet: Vec<f32>,
    pub dry: Option<Vec<f32>>,
    pub sample_rate: u32,
    /// What each side was recorded from, as the driver names it (shown to the assistant so a wrong channel is visible).
    pub wet_from: String,
    pub dry_from: String,
    /// Where the sweep was played to (empty for a recording).
    pub played_to: String,
}

/// An Input block the player (or the app's own switch, which lives elsewhere) looks after: nothing is switched here.
pub struct NoRoute;

impl InputRoute for NoRoute {
    fn to_usb(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn restore(&mut self) -> Result<(), String> {
        Ok(())
    }
}

/// A sound card that can record the processed and the dry guitar at once (the pedal's own multichannel driver).
pub trait PairIo {
    fn sample_rate(&self) -> u32;
    /// Records both for `seconds`.
    fn record_pair(&mut self, seconds: f64) -> Result<Pair, String>;
    /// Plays `signal` into the pedal's re-amp input and records what comes back (the dry side is not used).
    fn play_and_record_pair(&mut self, signal: &[f32]) -> Result<Pair, String>;
}

#[derive(Debug)]
pub enum Heard {
    /// You playing: what the recording sounds like.
    Played(EarsReport, Option<Extras>),
    /// The test signal: what the preset did to it, and what came back.
    Signal { response: ResponseReport, heard: EarsReport, from: String, to: String, takes_differ_by_db: f64 },
    /// You playing, recorded processed and dry together: what the preset did to your own playing.
    PlayedDry {
        response: Option<ResponseReport>,
        heard: EarsReport,
        loudness_vs_dry_lu: Option<f64>,
        extras: Option<Extras>,
        wet_from: String,
        dry_from: String,
    },
}

impl Heard {
    /// The measurements as the assistant receives them (numbers only, never audio).
    pub fn to_json(&self) -> serde_json::Value {
        use serde_json::json;
        match self {
            Heard::Played(r, extras) => json!({"how": "played", "heard": r, "extras": extras,
                "caution": "No dry-guitar channel was recorded, so this loudness includes how hard the player played: separately played takes can differ by a few dB from the playing alone. Treat differences under about 3 dB as unreliable, and say so.",
                "next": "These are measurements of what the player played, from one processed channel. The curve is relative to its loudest band. Say what it was recorded from and what you see; the player judges how it sounds. 'extras' has more measurements of this take: dynamics (crest and level spread, and against the dry guitar when recorded), noise (only a real figure when 'silence_found': the player left a pause), and for a processed+dry take 'distortion' (share of the processed sound where the dry guitar had nothing, and the crest change). Their notes say what they cannot tell. If 'change_since_previous_take' is present it is what moved since the earlier take: use it to judge your last edit, and check 'same_preset_and_snapshot'."}),
            Heard::PlayedDry { response, heard, loudness_vs_dry_lu, extras, wet_from, dry_from } => {
                json!({"how": "played", "heard": heard, "extras": extras,
                "loudness_vs_dry_lu": loudness_vs_dry_lu,
                "response_to_the_players_own_playing": response,
                "response_note": if response.is_none() { "The processed sound could not be lined up with the dry guitar, so no per-band figures are given." } else { "" },
                "recorded_from": {"processed": wet_from, "dry_guitar": dry_from},
                "next": "'response_to_the_players_own_playing' is what the preset did to the dry guitar the player just played (gain per third-octave band, level change). Bands where the playing had no energy are left out, so it is not a full curve. 'loudness_vs_dry_lu' is the processed loudness minus the dry guitar's loudness on this same playing: compare it between snapshots or presets (raw loudness depends on how hard the player played). 'heard' is the processed sound's loudness and curve. If 'recorded_from' names look wrong, tell the player. Change one thing, measure again."})
            }
            Heard::Signal { response, heard, from, to, takes_differ_by_db } => {
                json!({"how": "test_signal", "response": response, "heard": heard,
                "played_to": to, "recorded_from": from, "two_sweeps_differed_by_db": takes_differ_by_db,
                "next": "'response' is what the preset does to a flat test sweep, from two sweeps that agreed (gain per third-octave band, level change). 'heard' is the loudness of what came back. A distorting amp adds harmonics, so per-band gains of a high-gain preset include them. Change one thing, measure again, and compare. The player judges how it sounds."})
            }
        }
    }
}

pub const MAX_SECONDS: f64 = 15.0;

/// Records the player for `seconds` (clamped to 2..=15).
pub fn listen_played(io: &mut dyn AudioIo, seconds: f64) -> Result<Heard, String> {
    let rec = io.record(seconds.clamp(2.0, MAX_SECONDS))?;
    analyse(&rec.samples, rec.sample_rate)
        .map(|h| Heard::Played(h, extras::measure(&rec.samples, None, rec.sample_rate)))
        .map_err(|e: EarsError| e.to_string())
}

/// Records the player on the processed and the dry channel together and compares them.
pub fn listen_played_pair(io: &mut dyn PairIo, seconds: f64) -> Result<Heard, String> {
    let p = io.record_pair(seconds.clamp(2.0, MAX_SECONDS))?;
    let heard = analyse(&p.wet, p.sample_rate).map_err(|e| e.to_string())?;
    let Some(dry) = p.dry else {
        let extras = extras::measure(&p.wet, None, p.sample_rate);
        return Ok(Heard::Played(heard, extras));
    };
    let dry_heard = analyse(&dry, p.sample_rate).map_err(|e| match e {
        EarsError::Silent => "the dry channel is silent: is the guitar plugged in and playing?".to_owned(),
        other => other.to_string(),
    })?;
    let loudness_vs_dry_lu = heard.lufs.zip(dry_heard.lufs).map(|(w, d)| (w - d) * 10.0).map(|v| v.round() / 10.0);
    // No clear match between the dry and processed sound means no level figures from it, not a wrong number (the
    // loudness comparison above does not need the alignment and stays).
    let response = analyse_dry_wet(&dry, &p.wet, p.sample_rate).ok();
    let extras = extras::measure(&p.wet, Some(&dry), p.sample_rate);
    Ok(Heard::PlayedDry { response, heard, loudness_vs_dry_lu, extras, wet_from: p.wet_from, dry_from: p.dry_from })
}

/// The test sweep through a card that has the pedal's re-amp input. Same safety as `listen_signal`.
pub fn listen_signal_pair(io: &mut dyn PairIo, route: &mut dyn InputRoute, level_dbfs: Option<f64>) -> Result<Heard, String> {
    struct OneChannel<'a>(&'a mut dyn PairIo);
    impl AudioIo for OneChannel<'_> {
        fn sample_rate(&self) -> u32 {
            self.0.sample_rate()
        }
        fn record(&mut self, seconds: f64) -> Result<Recording, String> {
            self.0.record_pair(seconds).map(|p| Recording { samples: p.wet, sample_rate: p.sample_rate, from: p.wet_from, to: p.played_to })
        }
        fn play_and_record(&mut self, signal: &[f32]) -> Result<Recording, String> {
            self.0.play_and_record_pair(signal).map(|p| Recording {
                samples: p.wet,
                sample_rate: p.sample_rate,
                from: p.wet_from,
                to: p.played_to,
            })
        }
    }
    listen_signal(&mut OneChannel(io), route, level_dbfs)
}

/// Plays the quiet sweep through the pedal and measures the answer. The route is switched to USB first and is
/// always put back. If it could not be put back, that is the error the caller must show.
pub fn listen_signal(io: &mut dyn AudioIo, route: &mut dyn InputRoute, level_dbfs: Option<f64>) -> Result<Heard, String> {
    let fs = io.sample_rate();
    let played = with_padding(&sweep(fs, level_dbfs.unwrap_or(DEFAULT_LEVEL_DBFS)), fs, 1.0);
    // Two sweeps in a row: a run is trusted only when both come back clearly and agree.
    let outcome = {
        let guard_target: &mut dyn InputRoute = &mut *route;
        let mut guard = Restore(guard_target, false);
        guard.0.to_usb().inspect_err(|_| {
            let _ = guard.0.restore();
        })?;
        guard.1 = true;
        let first = io.play_and_record(&played);
        let second = if first.is_ok() { Some(io.play_and_record(&played)) } else { None };
        drop(guard);
        (first, second)
    };
    // The guard's restore ignored its own error (it can run while unwinding); call it again here to report one.
    route.restore().map_err(|e| format!("could not put the pedal's input back: {e}. Check the Input block before playing."))?;
    let first = outcome.0?;
    let second = outcome.1.ok_or("the second sweep did not run")??;
    let measure = |rec: &Recording| {
        analyse_response(&played, &rec.samples, rec.sample_rate).map_err(|e| match e {
            EarsError::NoMatch | EarsError::Silent => "The test sweep did not come back through the preset: nothing in the recording matches it, so no levels are given. Check that the preset's Input block is set to USB 5/6 (with any other input the sweep never enters the preset), and that no noise gate or other effect in the preset mutes a quiet signal.".to_owned(),
            other => other.to_string(),
        })
    };
    let (r1, r2) = (measure(&first)?, measure(&second)?);
    let differ = (r1.level_change_db - r2.level_change_db).abs();
    if differ > MAX_SWEEP_DISAGREEMENT_DB {
        return Err(format!(
            "The two test sweeps disagreed by {differ:.1} dB, so no levels are given. A tremolo or other modulation, a gate, or something that reacts to level in the preset changes the sound from one sweep to the next: bypass it (or use a snapshot without it) and try again."
        ));
    }
    let response = average(&r1, &r2);
    let heard = analyse(&second.samples, second.sample_rate).map_err(|e| e.to_string())?;
    Ok(Heard::Signal { response, heard, from: second.from, to: second.to, takes_differ_by_db: (differ * 10.0).round() / 10.0 })
}

/// How far apart two sweeps' level changes may be and still be trusted.
const MAX_SWEEP_DISAGREEMENT_DB: f64 = 1.5;

fn average(a: &ResponseReport, b: &ResponseReport) -> ResponseReport {
    let mid = |x: f64, y: f64| ((x + y) * 5.0).round() / 10.0;
    ResponseReport {
        delay_ms: a.delay_ms,
        level_change_db: mid(a.level_change_db, b.level_change_db),
        bands: a
            .bands
            .iter()
            .filter_map(|x| b.bands.iter().find(|y| y.name == x.name).map(|y| BandGain { gain_db: mid(x.gain_db, y.gain_db), ..x.clone() }))
            .collect(),
        curve: a
            .curve
            .iter()
            .filter_map(|x| b.curve.iter().find(|y| y.hz == x.hz).map(|y| CurvePoint { hz: x.hz, db: mid(x.db, y.db) }))
            .collect(),
        notes: a.notes.clone(),
        match_clarity: a.match_clarity.zip(b.match_clarity).map(|(x, y)| x.min(y)),
        similarity: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    struct Io {
        fail: bool,
        gain: f32,
        calls: u32,
        noise_only: bool,
        alternate: bool,
    }
    impl Io {
        fn new(fail: bool, gain: f32) -> Io {
            Io { fail, gain, calls: 0, noise_only: false, alternate: false }
        }
    }
    impl AudioIo for Io {
        fn sample_rate(&self) -> u32 {
            48_000
        }
        fn record(&mut self, seconds: f64) -> Result<Recording, String> {
            let n = (seconds * 48_000.0) as usize;
            Ok(Recording {
                samples: (0..n).map(|i| 0.2 * (i as f32 * 0.05).sin()).collect(),
                sample_rate: 48_000,
                from: String::new(),
                to: String::new(),
            })
        }
        fn play_and_record(&mut self, signal: &[f32]) -> Result<Recording, String> {
            if self.fail {
                return Err("the sound card went away".into());
            }
            let mut s = vec![0.0; 240];
            s.extend(signal.iter().map(|v| v * self.gain));
            self.calls += 1;
            if self.noise_only {
                let mut x = 12345u32;
                let n = s.len();
                return Ok(Recording {
                    samples: (0..n)
                        .map(|_| {
                            x ^= x << 13;
                            x ^= x >> 17;
                            x ^= x << 5;
                            0.01 * ((x as f32 / u32::MAX as f32) - 0.5)
                        })
                        .collect(),
                    sample_rate: 48_000,
                    from: "USB 1 + USB 2".into(),
                    to: "USB 5 + USB 6".into(),
                });
            }
            if self.alternate && self.calls.is_multiple_of(2) {
                s.iter_mut().for_each(|v| *v *= 0.5);
            }
            Ok(Recording { samples: s, sample_rate: 48_000, from: "USB 1 + USB 2".into(), to: "USB 5 + USB 6".into() })
        }
    }

    #[derive(Default)]
    struct Route {
        log: Rc<RefCell<Vec<&'static str>>>,
        fail_to: bool,
    }
    impl InputRoute for Route {
        fn to_usb(&mut self) -> Result<(), String> {
            self.log.borrow_mut().push("usb");
            if self.fail_to {
                Err("pedal not answering".into())
            } else {
                Ok(())
            }
        }
        fn restore(&mut self) -> Result<(), String> {
            self.log.borrow_mut().push("restore");
            Ok(())
        }
    }

    #[test]
    fn the_input_is_switched_and_put_back() {
        let mut r = Route::default();
        let log = r.log.clone();
        let h = listen_signal(&mut Io::new(false, 2.0), &mut r, None).unwrap();
        let Heard::Signal { response, .. } = h else { panic!() };
        assert!((response.level_change_db - 6.0).abs() < 0.3, "{}", response.level_change_db);
        assert_eq!(log.borrow()[0], "usb");
        assert_eq!(*log.borrow().last().unwrap(), "restore");
    }

    #[test]
    fn the_input_is_put_back_when_the_sound_card_fails() {
        let mut r = Route::default();
        let log = r.log.clone();
        let e = listen_signal(&mut Io::new(true, 1.0), &mut r, None).unwrap_err();
        assert!(e.contains("sound card"));
        assert!(log.borrow().contains(&"restore"));
    }

    #[test]
    fn nothing_is_played_if_the_input_cannot_be_switched() {
        let mut r = Route { fail_to: true, ..Route::default() };
        let log = r.log.clone();
        let e = listen_signal(&mut Io::new(false, 1.0), &mut r, None).unwrap_err();
        assert!(e.contains("not answering"));
        assert!(log.borrow().contains(&"restore"));
    }

    struct Pairs {
        gain: f32,
        dry_on: bool,
    }
    impl PairIo for Pairs {
        fn sample_rate(&self) -> u32 {
            48_000
        }
        fn record_pair(&mut self, seconds: f64) -> Result<Pair, String> {
            let n = (seconds * 48_000.0) as usize;
            let dry: Vec<f32> = (0..n).map(|i| 0.2 * (i as f32 * 0.03).sin() + 0.1 * (i as f32 * 0.09).sin()).collect();
            let wet = dry.iter().map(|v| v * self.gain).collect();
            Ok(Pair {
                wet,
                dry: self.dry_on.then_some(dry),
                sample_rate: 48_000,
                wet_from: "USB 1".into(),
                dry_from: "USB 5".into(),
                played_to: String::new(),
            })
        }
        fn play_and_record_pair(&mut self, signal: &[f32]) -> Result<Pair, String> {
            let wet = signal.iter().map(|v| v * self.gain).collect();
            Ok(Pair { wet, dry: None, sample_rate: 48_000, wet_from: "USB 1".into(), dry_from: String::new(), played_to: "USB 5".into() })
        }
    }

    #[test]
    fn processed_and_dry_are_compared_and_the_channel_names_are_reported() {
        let h = listen_played_pair(&mut Pairs { gain: 2.0, dry_on: true }, 5.0).unwrap();
        let Heard::PlayedDry { response, wet_from, dry_from, .. } = &h else { panic!("{h:?}") };
        let response = response.as_ref().unwrap();
        assert!((response.level_change_db - 6.0).abs() < 0.3, "{}", response.level_change_db);
        assert_eq!((wet_from.as_str(), dry_from.as_str()), ("USB 1", "USB 5"));
        // The same gain read in LUFS: doubling the amplitude is 6 LU, whatever the take's own level was.
        assert!((h.to_json()["loudness_vs_dry_lu"].as_f64().unwrap() - 6.0).abs() < 0.3, "{}", h.to_json());
        assert!(h.to_json()["recorded_from"]["dry_guitar"] == "USB 5");
        // Without a dry channel it falls back to measuring the processed sound alone.
        assert!(matches!(listen_played_pair(&mut Pairs { gain: 1.0, dry_on: false }, 3.0).unwrap(), Heard::Played(..)));
    }

    #[test]
    fn an_unalignable_dry_channel_still_gives_the_loudness_comparison_but_no_band_figures() {
        struct Unrelated;
        impl PairIo for Unrelated {
            fn sample_rate(&self) -> u32 {
                48_000
            }
            fn record_pair(&mut self, seconds: f64) -> Result<Pair, String> {
                let n = (seconds * 48_000.0) as usize;
                let wet = (0..n).map(|i| 0.1 * (i as f32 * 0.37).sin() * (i as f32 * 0.0011).cos()).collect();
                let dry = (0..n).map(|i| 0.1 * (i as f32 * 0.021).sin()).collect();
                Ok(Pair { wet, dry: Some(dry), sample_rate: 48_000, wet_from: "a".into(), dry_from: "b".into(), played_to: String::new() })
            }
            fn play_and_record_pair(&mut self, _: &[f32]) -> Result<Pair, String> {
                Err("no".into())
            }
        }
        let h = listen_played_pair(&mut Unrelated, 4.0).unwrap();
        let j = h.to_json();
        assert!(j["response_to_the_players_own_playing"].is_null() && !j["response_note"].as_str().unwrap().is_empty(), "{j}");
        assert!(j["loudness_vs_dry_lu"].is_number(), "{j}");
        assert!(j["extras"]["dynamics"].is_object() && j["extras"]["distortion"]["added_energy_share_pct"].is_number(), "{j}");
    }

    #[test]
    fn the_sweep_through_a_pair_card_puts_the_input_back_too() {
        let mut r = Route::default();
        let log = r.log.clone();
        let h = listen_signal_pair(&mut Pairs { gain: 2.0, dry_on: false }, &mut r, None).unwrap();
        assert!(matches!(h, Heard::Signal { .. }));
        assert_eq!(*log.borrow().last().unwrap(), "restore");
    }

    #[test]
    fn a_sweep_that_never_entered_the_preset_gives_no_numbers_and_says_what_to_check() {
        let mut r = Route::default();
        let log = r.log.clone();
        let e = listen_signal(&mut Io { noise_only: true, ..Io::new(false, 1.0) }, &mut r, None).unwrap_err();
        assert!(e.contains("USB 5/6") && e.contains("no levels"), "{e}");
        assert_eq!(*log.borrow().last().unwrap(), "restore");
    }

    #[test]
    fn two_sweeps_that_disagree_give_no_numbers() {
        let mut r = Route::default();
        let e = listen_signal(&mut Io { alternate: true, ..Io::new(false, 2.0) }, &mut r, None).unwrap_err();
        assert!(e.contains("disagreed") && e.contains("tremolo"), "{e}");
    }

    #[test]
    fn two_agreeing_sweeps_are_averaged_and_name_the_channels() {
        let mut r = Route::default();
        let h = listen_signal(&mut Io::new(false, 2.0), &mut r, None).unwrap();
        let j = h.to_json();
        assert_eq!((j["played_to"].as_str(), j["recorded_from"].as_str()), (Some("USB 5 + USB 6"), Some("USB 1 + USB 2")));
        assert!((j["response"]["level_change_db"].as_f64().unwrap() - 6.0).abs() < 0.3, "{j}");
    }

    #[test]
    fn a_played_clip_is_measured() {
        let h = listen_played(&mut Io::new(false, 1.0), 3.0).unwrap();
        let Heard::Played(r, _) = h else { panic!() };
        assert!((r.seconds - 3.0).abs() < 0.01);
    }
}
