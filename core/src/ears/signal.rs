//! The test signal: a quiet sweep played into the pedal so the answer shows what the preset does to every pitch.

use std::f64::consts::PI;

/// The loudest the test signal is ever made (dB below full scale). The pedal's output goes on to an amp or
/// headphones, so this stays well under a guitar's level, whatever is asked.
pub const MAX_LEVEL_DBFS: f64 = -24.0;
/// The level used when nothing else is asked.
pub const DEFAULT_LEVEL_DBFS: f64 = -34.0;
const FROM_HZ: f64 = 60.0;
const TO_HZ: f64 = 14_000.0;
/// Seconds of the sweep itself; a second of silence before and after is added by `with_padding`.
pub const SWEEP_SECONDS: f64 = 4.0;
const FADE_SECONDS: f64 = 0.25;

/// A mono logarithmic sweep with slow fades in and out (no click at the start or the end), peaking at
/// `level_dbfs` (clamped to `MAX_LEVEL_DBFS`).
pub fn sweep(sample_rate: u32, level_dbfs: f64) -> Vec<f32> {
    let level = level_dbfs.min(MAX_LEVEL_DBFS);
    let amp = 10f64.powf(level / 20.0);
    let fs = sample_rate as f64;
    let n = (SWEEP_SECONDS * fs) as usize;
    let k = (TO_HZ / FROM_HZ).ln();
    let fade = (FADE_SECONDS * fs) as usize;
    (0..n)
        .map(|i| {
            let t = i as f64 / fs;
            let phase = 2.0 * PI * FROM_HZ * SWEEP_SECONDS / k * ((t * k / SWEEP_SECONDS).exp() - 1.0);
            let ramp = if i < fade {
                0.5 - 0.5 * (PI * i as f64 / fade as f64).cos()
            } else if i >= n - fade {
                0.5 - 0.5 * (PI * (n - 1 - i) as f64 / fade as f64).cos()
            } else {
                1.0
            };
            (amp * ramp * phase.sin()) as f32
        })
        .collect()
}

/// The signal with `seconds` of silence before and after it.
pub fn with_padding(signal: &[f32], sample_rate: u32, seconds: f64) -> Vec<f32> {
    let pad = (seconds * sample_rate as f64) as usize;
    let mut v = vec![0.0; pad];
    v.extend_from_slice(signal);
    v.extend(std::iter::repeat(0.0).take(pad));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_never_goes_above_the_ceiling_even_when_asked() {
        let s = sweep(48_000, 0.0);
        let peak = s.iter().fold(0f32, |m, v| m.max(v.abs())) as f64;
        assert!(20.0 * peak.log10() <= MAX_LEVEL_DBFS + 0.01, "{peak}");
    }

    #[test]
    fn it_starts_and_ends_silent_and_has_the_asked_level() {
        let s = sweep(48_000, DEFAULT_LEVEL_DBFS);
        assert!(s[0].abs() < 1e-6 && s[s.len() - 1].abs() < 1e-3);
        let peak = s.iter().fold(0f32, |m, v| m.max(v.abs())) as f64;
        assert!((20.0 * peak.log10() - DEFAULT_LEVEL_DBFS).abs() < 0.3);
        assert_eq!(s.len(), (SWEEP_SECONDS * 48_000.0) as usize);
    }

    #[test]
    fn padding_adds_silence_on_both_sides() {
        let v = with_padding(&[0.5, 0.5], 1000, 0.5);
        assert_eq!(v.len(), 1002);
        assert_eq!((v[0], v[500], v[1001]), (0.0, 0.5, 0.0));
    }
}
