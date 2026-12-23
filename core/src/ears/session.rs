//! One listening: record, or play the test signal and record, then measure. The sound card and the pedal's
//! routing sit behind two small traits so this logic is tested with fakes.

use super::report::{analyse, EarsError, EarsReport};
use super::response::{analyse_response, ResponseReport};
use super::signal::{sweep, with_padding, DEFAULT_LEVEL_DBFS};

/// A mono recording.
pub struct Recording {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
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

#[derive(Debug)]
pub enum Heard {
    /// You playing: what the recording sounds like.
    Played(EarsReport),
    /// The test signal: what the preset did to it, and what came back.
    Signal { response: ResponseReport, heard: EarsReport },
}

impl Heard {
    /// The measurements as the assistant receives them (numbers only, never audio).
    pub fn to_json(&self) -> serde_json::Value {
        use serde_json::json;
        match self {
            Heard::Played(r) => json!({"how": "played", "heard": r,
                "next": "These are measurements of what the player played. LUFS compares between calls; the curve is relative to its loudest band. Say what you see and what you would change; the player judges how it sounds."}),
            Heard::Signal { response, heard } => json!({"how": "test_signal", "response": response, "heard": heard,
                "next": "'response' is what the preset does to a flat test sweep (gain per third-octave band, level change). 'heard' is the loudness of what came back. Change one thing, measure again, and compare. The player judges how it sounds."}),
        }
    }
}

pub const MAX_SECONDS: f64 = 15.0;

/// Records the player for `seconds` (clamped to 2..=15).
pub fn listen_played(io: &mut dyn AudioIo, seconds: f64) -> Result<Heard, String> {
    let rec = io.record(seconds.clamp(2.0, MAX_SECONDS))?;
    analyse(&rec.samples, rec.sample_rate).map(Heard::Played).map_err(|e: EarsError| e.to_string())
}

/// Plays the quiet sweep through the pedal and measures the answer. The route is switched to USB first and is
/// always put back. If it could not be put back, that is the error the caller must show.
pub fn listen_signal(io: &mut dyn AudioIo, route: &mut dyn InputRoute, level_dbfs: Option<f64>) -> Result<Heard, String> {
    let fs = io.sample_rate();
    let played = with_padding(&sweep(fs, level_dbfs.unwrap_or(DEFAULT_LEVEL_DBFS)), fs, 1.0);
    let outcome = {
        let guard_target: &mut dyn InputRoute = &mut *route;
        let mut guard = Restore(guard_target, false);
        guard.0.to_usb().inspect_err(|_| {
            let _ = guard.0.restore();
        })?;
        guard.1 = true;
        let rec = io.play_and_record(&played);
        drop(guard);
        rec
    };
    // The guard's restore ignored its own error (it can run while unwinding); call it again here to report one.
    route.restore().map_err(|e| format!("could not put the pedal's input back: {e}. Check the Input block before playing."))?;
    let rec = outcome?;
    let response = analyse_response(&played, &rec.samples, rec.sample_rate).map_err(|e| e.to_string())?;
    let heard = analyse(&rec.samples, rec.sample_rate).map_err(|e| e.to_string())?;
    Ok(Heard::Signal { response, heard })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    struct Io {
        fail: bool,
        gain: f32,
    }
    impl AudioIo for Io {
        fn sample_rate(&self) -> u32 {
            48_000
        }
        fn record(&mut self, seconds: f64) -> Result<Recording, String> {
            let n = (seconds * 48_000.0) as usize;
            Ok(Recording { samples: (0..n).map(|i| 0.2 * (i as f32 * 0.05).sin()).collect(), sample_rate: 48_000 })
        }
        fn play_and_record(&mut self, signal: &[f32]) -> Result<Recording, String> {
            if self.fail {
                return Err("the sound card went away".into());
            }
            let mut s = vec![0.0; 240];
            s.extend(signal.iter().map(|v| v * self.gain));
            Ok(Recording { samples: s, sample_rate: 48_000 })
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
        let h = listen_signal(&mut Io { fail: false, gain: 2.0 }, &mut r, None).unwrap();
        let Heard::Signal { response, .. } = h else { panic!() };
        assert!((response.level_change_db - 6.0).abs() < 0.3, "{}", response.level_change_db);
        assert_eq!(log.borrow()[0], "usb");
        assert_eq!(*log.borrow().last().unwrap(), "restore");
    }

    #[test]
    fn the_input_is_put_back_when_the_sound_card_fails() {
        let mut r = Route::default();
        let log = r.log.clone();
        let e = listen_signal(&mut Io { fail: true, gain: 1.0 }, &mut r, None).unwrap_err();
        assert!(e.contains("sound card"));
        assert!(log.borrow().contains(&"restore"));
    }

    #[test]
    fn nothing_is_played_if_the_input_cannot_be_switched() {
        let mut r = Route { fail_to: true, ..Route::default() };
        let log = r.log.clone();
        let e = listen_signal(&mut Io { fail: false, gain: 1.0 }, &mut r, None).unwrap_err();
        assert!(e.contains("not answering"));
        assert!(log.borrow().contains(&"restore"));
    }

    #[test]
    fn a_played_clip_is_measured() {
        let h = listen_played(&mut Io { fail: false, gain: 1.0 }, 3.0).unwrap();
        let Heard::Played(r) = h else { panic!() };
        assert!((r.seconds - 3.0).abs() < 0.01);
    }
}
