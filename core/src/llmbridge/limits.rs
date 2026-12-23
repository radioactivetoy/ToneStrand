//! What may be applied without asking: lowering is free; raising a level-like knob past a cap or by a big step asks.
//! The caps are placeholders chosen from the knob's range, not measured on a pedal (see docs/LLM_BRIDGE.md).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::catalog::Param;

/// A level-like knob above this share of its range needs approval to be raised to.
pub const CAP: f64 = 0.8;
/// A level-like knob raised by more than this share of its range in one change needs approval.
pub const MAX_STEP: f64 = 0.3;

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
}
