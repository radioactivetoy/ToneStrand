//! What may be applied without asking: lowering is free; raising a level-like knob past a cap or by a big step asks.
//! The caps are placeholders chosen from the knob's range, not measured on a pedal (see docs/LLM_BRIDGE.md).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::catalog::Param;

/// A level-like knob above this share of its range needs approval to be raised to.
pub const CAP: f64 = 0.8;
/// A level-like knob raised by more than this share of its range in one change needs approval.
pub const MAX_STEP: f64 = 0.3;

/// A raise in one change, in dB on a level-like knob, that asks when nothing recent was measured: the size of the
/// effect on loudness is then a guess, so a big jump is not left to the assistant.
pub const UNMEASURED_MAX_RAISE_DB: f64 = 6.0;
/// A measured peak above this (or a raise that would take it above) asks: the pedal's output is close to clipping.
pub const PEAK_LIMIT_DBFS: f64 = -1.0;
/// How far above the player's own loudest reference (rhythm level plus solo boost) a measured or predicted loudness may
/// go before it asks.
pub const OVER_REFERENCE_DB: f64 = 3.0;
/// A measurement older than this no longer counts (the amp, guitar or volume may have changed).
pub const MEASURED_FRESH_SECS: u64 = 10 * 60;

/// What the pedal measured for the loaded preset and snapshot the edit is about (from the player's own playing, through
/// `listen_to_pedal`): used only to add asks, never to skip one.
#[derive(Clone, Debug, PartialEq)]
pub struct Measured {
    pub lufs: Option<f64>,
    pub peak_dbfs: Option<f64>,
    /// The loudest the player wants this to be: their reference plus the solo boost.
    pub reference_loudest_lufs: f64,
}

impl Measured {
    /// Loud already: over the player's reference by more than the margin, or peaking close to clipping.
    fn hot(&self) -> Option<String> {
        if let Some(l) = self.lufs.filter(|l| *l > self.reference_loudest_lufs + OVER_REFERENCE_DB) {
            return Some(format!(
                "it already measures {l:.1} LUFS, more than {OVER_REFERENCE_DB:.0} dB over your loudest reference ({:.1} LUFS)",
                self.reference_loudest_lufs
            ));
        }
        self.peak_dbfs.filter(|p| *p > PEAK_LIMIT_DBFS).map(|p| format!("it already peaks at {p:.1} dBFS, close to clipping"))
    }
}

/// What a `played` listening answer says about the preset it was taken on, if it still describes the preset the edit
/// is about: the answer's own `pedal` entry must name the same preset, slot and snapshot as `now`, with nothing switched
/// during the take, and be fresh. `raised_since_db` is what the assistant has already raised the levels by since.
pub fn measured_from(
    answer: &serde_json::Value,
    now: Option<&serde_json::Value>,
    age_secs: u64,
    raised_since_db: f64,
    reference_loudest_lufs: f64,
) -> Option<Measured> {
    if age_secs > MEASURED_FRESH_SECS {
        return None;
    }
    let (pedal, now) = (answer.get("pedal")?, now?);
    if pedal["known"] != true || pedal["changed_during_listening"] == true {
        return None;
    }
    if ["preset", "slot", "snapshot"].iter().any(|k| pedal.get(*k) != now.get(*k) || now.get(*k).is_none_or(|v| v.is_null())) {
        return None;
    }
    let num = |k: &str| answer["heard"][k].as_f64().filter(|v| v.is_finite()).map(|v| v + raised_since_db.max(0.0));
    let (lufs, peak_dbfs) = (num("lufs"), num("peak_dbfs"));
    (lufs.is_some() || peak_dbfs.is_some()).then_some(Measured { lufs, peak_dbfs, reference_loudest_lufs })
}

/// A raise of a level-like knob that is not a big step: asks when the measurement says the sound is already loud.
pub fn judge_measured(p: &Param, from: f64, to: f64, m: Option<&Measured>) -> Verdict {
    if to <= from || !level_like(p) {
        return Verdict::Apply;
    }
    match m.and_then(Measured::hot) {
        Some(why) => Verdict::NeedsApproval(format!("{} raised, and {why}", p.name)),
        None => Verdict::Apply,
    }
}

/// The raises of one edit added up, in dB (only knobs that read in dB count): with a measurement, what it would
/// predict; without one, how big a jump is left to the assistant.
pub fn judge_raise_db(total_db: f64, m: Option<&Measured>) -> Verdict {
    if total_db <= 0.0 {
        return Verdict::Apply;
    }
    let Some(m) = m else {
        return if total_db > UNMEASURED_MAX_RAISE_DB {
            Verdict::NeedsApproval(format!(
                "levels raised by {total_db:.1} dB in one change, and nothing recent was measured to say how loud it already is (more than {UNMEASURED_MAX_RAISE_DB:.0} dB asks)"
            ))
        } else {
            Verdict::Apply
        };
    };
    if let Some(l) = m.lufs.filter(|l| l + total_db > m.reference_loudest_lufs + OVER_REFERENCE_DB) {
        return Verdict::NeedsApproval(format!(
            "levels raised by {total_db:.1} dB would take {l:.1} LUFS (measured) to about {:.1}, over your loudest reference ({:.1} LUFS) by more than {OVER_REFERENCE_DB:.0} dB",
            l + total_db,
            m.reference_loudest_lufs
        ));
    }
    if let Some(pk) = m.peak_dbfs.filter(|p| p + total_db > PEAK_LIMIT_DBFS) {
        return Verdict::NeedsApproval(format!(
            "levels raised by {total_db:.1} dB would take the measured peak of {pk:.1} dBFS to about {:.1}, close to clipping",
            pk + total_db
        ));
    }
    Verdict::Apply
}

#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Apply,
    NeedsApproval(String),
}

/// Knobs that make the sound louder or can run away: output level, master, volume, gain, drive, mix, feedback.
pub fn level_like(p: &Param) -> bool {
    if p.value_type == 2 || !p.choices.is_empty() {
        return false;
    }
    let text = format!("{} {}", p.id, p.name).to_lowercase();
    ["level", "master", "volume", "gain", "drive", "mix", "feedback", "output", "boost", "vol"].iter().any(|k| text.contains(k))
}

fn norm(p: &Param, v: f64) -> f64 {
    let span = p.max - p.min;
    if span <= 0.0 {
        0.0
    } else {
        ((v - p.min) / span).clamp(0.0, 1.0)
    }
}

/// Whether `from` -> `to` on this knob may go ahead on its own.
pub fn judge(p: &Param, from: f64, to: f64) -> Verdict {
    if !level_like(p) || to <= from {
        return Verdict::Apply;
    }
    let (a, b) = (norm(p, from), norm(p, to));
    if b > CAP && b > a {
        return Verdict::NeedsApproval(format!("{} raised past {:.0}% of its range", p.name, CAP * 100.0));
    }
    if b - a > MAX_STEP {
        return Verdict::NeedsApproval(format!("{} raised by more than {:.0}% of its range at once", p.name, MAX_STEP * 100.0));
    }
    Verdict::Apply
}

/// At most `max` changes in `window`: a runaway LLM cannot flood the pedal.
pub struct RateLimit {
    window: Duration,
    max: usize,
    stamps: VecDeque<Instant>,
}

impl RateLimit {
    pub fn new(max: usize, window: Duration) -> RateLimit {
        RateLimit { window, max, stamps: VecDeque::new() }
    }

    pub fn allow(&mut self, now: Instant) -> bool {
        while self.stamps.front().is_some_and(|t| now.duration_since(*t) > self.window) {
            self.stamps.pop_front();
        }
        if self.stamps.len() >= self.max {
            return false;
        }
        self.stamps.push_back(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::DisplaySpec;

    fn p(name: &str, min: f64, max: f64) -> Param {
        Param {
            id: name.into(),
            name: name.into(),
            value_type: 1,
            display: String::new(),
            min,
            max,
            default: min,
            choices: Vec::new(),
            spec: DisplaySpec::default(),
        }
    }

    #[test]
    fn lowering_a_level_is_free() {
        assert_eq!(judge(&p("Master", 0.0, 1.0), 0.95, 0.2), Verdict::Apply);
    }

    #[test]
    fn raising_a_level_over_the_cap_asks() {
        assert!(matches!(judge(&p("Master", 0.0, 1.0), 0.7, 0.9), Verdict::NeedsApproval(_)));
        assert_eq!(judge(&p("Master", 0.0, 1.0), 0.5, 0.7), Verdict::Apply);
    }

    #[test]
    fn a_big_step_asks_even_under_the_cap() {
        assert!(matches!(judge(&p("Gain", 0.0, 1.0), 0.0, 0.6), Verdict::NeedsApproval(_)));
    }

    #[test]
    fn already_over_the_cap_and_not_raised_is_free() {
        assert_eq!(judge(&p("Level", 0.0, 1.0), 0.95, 0.9), Verdict::Apply);
    }

    #[test]
    fn other_knobs_are_free() {
        assert_eq!(judge(&p("Treble", 0.0, 1.0), 0.0, 1.0), Verdict::Apply);
    }

    #[test]
    fn switches_and_choices_are_not_levels() {
        let mut q = p("Mix mode", 0.0, 2.0);
        q.choices = vec!["a".into(), "b".into()];
        assert!(!level_like(&q));
        let mut s = p("Level lock", 0.0, 1.0);
        s.value_type = 2;
        assert!(!level_like(&s));
    }

    #[test]
    fn db_ranges_work_on_their_share() {
        assert!(matches!(judge(&p("Output", -20.0, 20.0), 0.0, 14.0), Verdict::NeedsApproval(_)));
    }

    #[test]
    fn rate_limit_blocks_a_burst_then_recovers() {
        let mut r = RateLimit::new(3, Duration::from_secs(10));
        let t = Instant::now();
        assert!(r.allow(t) && r.allow(t) && r.allow(t));
        assert!(!r.allow(t));
        assert!(r.allow(t + Duration::from_secs(11)));
    }

    fn hot(lufs: f64, peak: f64) -> Measured {
        Measured { lufs: Some(lufs), peak_dbfs: Some(peak), reference_loudest_lufs: -18.0 }
    }

    #[test]
    fn a_measured_loud_sound_asks_for_any_raise_of_a_level_knob_and_a_quiet_one_does_not_loosen_the_caps() {
        let out = p("Output", 0.0, 1.0);
        assert!(matches!(judge_measured(&out, 0.2, 0.3, Some(&hot(-12.0, -6.0))), Verdict::NeedsApproval(_)));
        assert!(matches!(judge_measured(&out, 0.2, 0.3, Some(&hot(-25.0, -0.5))), Verdict::NeedsApproval(_)));
        assert_eq!(judge_measured(&out, 0.2, 0.3, Some(&hot(-25.0, -12.0))), Verdict::Apply);
        // Lowering and other knobs are free; no measurement adds nothing here.
        assert_eq!(judge_measured(&out, 0.3, 0.2, Some(&hot(-12.0, -0.5))), Verdict::Apply);
        assert_eq!(judge_measured(&p("Treble", 0.0, 1.0), 0.2, 0.9, Some(&hot(-12.0, -0.5))), Verdict::Apply);
        assert_eq!(judge_measured(&out, 0.2, 0.3, None), Verdict::Apply);
        // And the caps themselves are untouched by a quiet measurement.
        assert!(matches!(judge(&p("Master", 0.0, 1.0), 0.7, 0.9), Verdict::NeedsApproval(_)));
    }

    #[test]
    fn db_raises_are_predicted_from_the_measurement_and_a_big_jump_asks_without_one() {
        assert_eq!(judge_raise_db(0.0, None), Verdict::Apply);
        assert_eq!(judge_raise_db(-3.0, None), Verdict::Apply);
        assert_eq!(judge_raise_db(4.0, None), Verdict::Apply);
        assert!(matches!(judge_raise_db(7.0, None), Verdict::NeedsApproval(_)));
        // -26 LUFS + 5 dB = -21: fine. +10 dB = -16, over -18 + 3? no (-15 is the limit): fine; +12 = -14: asks.
        let m = hot(-26.0, -14.0);
        assert_eq!(judge_raise_db(5.0, Some(&m)), Verdict::Apply);
        assert_eq!(judge_raise_db(10.0, Some(&m)), Verdict::Apply);
        assert!(matches!(judge_raise_db(12.0, Some(&m)), Verdict::NeedsApproval(_)));
        // The peak would reach clipping before the loudness gets there.
        assert!(matches!(
            judge_raise_db(14.0, Some(&Measured { lufs: None, peak_dbfs: Some(-14.0), reference_loudest_lufs: -18.0 })),
            Verdict::NeedsApproval(_)
        ));
        // With a measurement a big jump that stays inside the limits is allowed (the caps per knob still apply).
        assert_eq!(judge_raise_db(7.0, Some(&hot(-30.0, -20.0))), Verdict::Apply);
    }

    #[test]
    fn a_measurement_counts_only_for_the_same_preset_and_snapshot_and_while_fresh() {
        let answer = serde_json::json!({"heard": {"lufs": -22.0, "peak_dbfs": -9.0},
            "pedal": {"preset": "Lead", "slot": "01A", "snapshot": 2, "known": true, "changed_during_listening": false}});
        let now = serde_json::json!({"preset": "Lead", "slot": "01A", "snapshot": 2});
        let m = measured_from(&answer, Some(&now), 30, 0.0, -18.0).unwrap();
        assert_eq!((m.lufs, m.peak_dbfs), (Some(-22.0), Some(-9.0)));
        // What the assistant has raised since is counted.
        assert_eq!(measured_from(&answer, Some(&now), 30, 4.0, -18.0).unwrap().lufs, Some(-18.0));
        // Another snapshot, another preset, too old, switched during the take, unknown pedal: nothing.
        assert!(
            measured_from(&answer, Some(&serde_json::json!({"preset": "Lead", "slot": "01A", "snapshot": 3})), 30, 0.0, -18.0).is_none()
        );
        assert!(
            measured_from(&answer, Some(&serde_json::json!({"preset": "Rhythm", "slot": "01B", "snapshot": 2})), 30, 0.0, -18.0).is_none()
        );
        assert!(measured_from(&answer, Some(&now), MEASURED_FRESH_SECS + 1, 0.0, -18.0).is_none());
        assert!(measured_from(&answer, None, 30, 0.0, -18.0).is_none());
        let mut changed = answer.clone();
        changed["pedal"]["changed_during_listening"] = true.into();
        assert!(measured_from(&changed, Some(&now), 30, 0.0, -18.0).is_none());
        let unknown = serde_json::json!({"heard": {"lufs": -22.0}, "pedal": {"known": false}});
        assert!(measured_from(&unknown, Some(&now), 30, 0.0, -18.0).is_none());
    }
}
