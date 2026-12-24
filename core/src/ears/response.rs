//! What the pedal did to the test signal: the delay, the level change and the gain in each band.

use super::fft::{fft, power_spectrum};
use super::report::{round1, third_octave_powers, CurvePoint, EarsError, BANDS};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BandGain {
    pub name: &'static str,
    pub from_hz: f64,
    pub to_hz: f64,
    /// Output level minus input level in this band, in dB.
    pub gain_db: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ResponseReport {
    /// How long the sound took to come back (pedal and sound card), in milliseconds.
    pub delay_ms: f64,
    /// Whole-signal level change: output minus input, in dB (positive means the preset adds level).
    pub level_change_db: f64,
    pub bands: Vec<BandGain>,
    /// Output minus input in third-octave bands from 100 Hz to 12.5 kHz: the preset's frequency response (dB).
    pub curve: Vec<CurvePoint>,
    /// Plain-words notes about the measurement ("the answer is very weak").
    pub notes: Vec<String>,
}

/// The delay (in samples, 0 to `max_lag`) at which `recorded` best matches `played`.
fn find_lag(played: &[f32], recorded: &[f32], max_lag: usize) -> usize {
    let n = (played.len() + recorded.len()).next_power_of_two();
    let mut ar: Vec<f64> = played.iter().map(|&v| v as f64).collect();
    let mut br: Vec<f64> = recorded.iter().map(|&v| v as f64).collect();
    ar.resize(n, 0.0);
    br.resize(n, 0.0);
    let (mut ai, mut bi) = (vec![0.0; n], vec![0.0; n]);
    fft(&mut ar, &mut ai);
    fft(&mut br, &mut bi);
    // corr = IFFT(B * conj(A)); the inverse FFT is the forward one of the conjugate.
    let mut cr = vec![0.0; n];
    let mut ci = vec![0.0; n];
    for k in 0..n {
        let (xr, xi) = (br[k] * ar[k] + bi[k] * ai[k], bi[k] * ar[k] - br[k] * ai[k]);
        cr[k] = xr;
        ci[k] = -xi;
    }
    fft(&mut cr, &mut ci);
    (0..=max_lag.min(recorded.len().saturating_sub(1))).max_by(|&a, &b| cr[a].total_cmp(&cr[b])).unwrap_or(0)
}

/// Compares what was played into the pedal with what came back. Both are mono at `sample_rate`; `recorded`
/// must have started at the same moment as `played`.
pub fn analyse_response(played: &[f32], recorded: &[f32], sample_rate: u32) -> Result<ResponseReport, EarsError> {
    let fs = sample_rate as f64;
    if played.len() < 4096 || recorded.len() < played.len() / 2 {
        return Err(EarsError::TooShort);
    }
    let peak = recorded.iter().fold(0f32, |m, v| m.max(v.abs()));
    if peak < 1e-5 {
        return Err(EarsError::Silent);
    }
    let lag = find_lag(played, recorded, sample_rate as usize);
    let end = (lag + played.len()).min(recorded.len());
    let got = &recorded[lag..end];
    let sent = &played[..got.len()];
    let size = 8192;
    let (sx, sy) = (power_spectrum(sent, size), power_spectrum(got, size));
    let bin_hz = fs / size as f64;
    let sum = |s: &[f64], from: f64, to: f64| -> f64 {
        s.iter().enumerate().filter(|(k, _)| (*k as f64 * bin_hz) >= from && (*k as f64 * bin_hz) < to).map(|(_, p)| p).sum()
    };
    // A band where the input has (almost) no energy says nothing about the preset: leave it out.
    let top_in = BANDS.iter().map(|b| sum(&sx, b.from, b.to)).fold(0.0, f64::max);
    let has_input = |p: f64| p > top_in * 1e-5;
    let bands: Vec<BandGain> = BANDS
        .iter()
        .filter(|b| has_input(sum(&sx, b.from, b.to)))
        .map(|b| BandGain {
            name: b.name,
            from_hz: b.from,
            to_hz: b.to,
            gain_db: round1(10.0 * (sum(&sy, b.from, b.to).max(1e-20) / sum(&sx, b.from, b.to).max(1e-20)).log10()),
        })
        .collect();
    let (tx, ty) = (third_octave_powers(&sx, bin_hz), third_octave_powers(&sy, bin_hz));
    let top_third = tx.iter().cloned().fold(0.0, f64::max);
    let curve = super::report::THIRD_OCTAVES
        .iter()
        .zip(tx.iter().zip(&ty))
        .filter(|(_, (x, _))| **x > top_third * 1e-5)
        .map(|(&hz, (x, y))| CurvePoint { hz, db: round1(10.0 * (y.max(1e-20) / x.max(1e-20)).log10()) })
        .collect();
    let energy = |v: &[f32]| v.iter().map(|&s| (s as f64).powi(2)).sum::<f64>();
    let level_change_db = 10.0 * (energy(got).max(1e-20) / energy(sent).max(1e-20)).log10();
    let mut notes = Vec::new();
    if (20.0 * (peak as f64).log10()) < -60.0 {
        notes.push("The answer is very weak; check that the preset's input is the USB signal and that the pedal's USB level is up.".into());
    }
    if lag as f64 / fs > 0.5 {
        notes.push("The sound took over half a second to come back; the alignment may be off.".into());
    }
    Ok(ResponseReport { delay_ms: round1(lag as f64 / fs * 1000.0), level_change_db: round1(level_change_db), bands, curve, notes })
}

#[cfg(test)]
mod tests {
    use super::super::signal::{sweep, with_padding};
    use super::*;

    /// Fake "pedal": delay, then +6 dB, and a one-pole low-pass (dull) so the treble is down.
    fn pedal(x: &[f32], delay: usize, gain: f32) -> Vec<f32> {
        let mut out = vec![0.0; delay];
        let mut y = 0.0f32;
        for &s in x {
            y += 0.25 * (s * gain - y);
            out.push(y);
        }
        out
    }

    #[test]
    fn it_finds_the_delay_the_level_change_and_a_dull_top() {
        let played = with_padding(&sweep(48_000, -30.0), 48_000, 0.5);
        let back = pedal(&played, 1440, 4.0); // 30 ms
        let r = analyse_response(&played, &back, 48_000).unwrap();
        assert!((r.delay_ms - 30.0).abs() < 0.2, "{}", r.delay_ms);
        let low = r.bands.iter().find(|b| b.name == "low").unwrap().gain_db;
        let treble = r.bands.iter().find(|b| b.name == "treble").unwrap().gain_db;
        // 4x is +12 dB; the low-pass leaves the bass near that and takes the treble well down.
        assert!(low > 9.0 && low < 13.0, "{low}");
        assert!(treble < low - 10.0, "{treble} vs {low}");
        // The curve falls with pitch too (the fake is a one-pole low-pass: -3 dB at about 1.9 kHz).
        let at = |hz: f64| r.curve.iter().find(|p| p.hz == hz).unwrap().db;
        assert!(at(200.0) > 9.0 && at(8000.0) < at(1000.0) - 6.0, "{} {} {}", at(200.0), at(1000.0), at(8000.0));
        assert_eq!(r.curve.len(), 22, "a sweep has energy in every band");
    }

    #[test]
    fn silence_and_short_input_are_refused() {
        let played = with_padding(&sweep(48_000, -30.0), 48_000, 0.5);
        assert_eq!(analyse_response(&played, &vec![0.0; played.len()], 48_000), Err(EarsError::Silent));
        assert_eq!(analyse_response(&[0.1; 100], &[0.1; 100], 48_000), Err(EarsError::TooShort));
    }
}

#[cfg(test)]
mod dry_wet_tests {
    use super::*;
    use std::f64::consts::PI;

    /// A guitar-like dry signal: a few strong low harmonics only (nothing above ~3 kHz).
    fn dry(secs: f64, fs: u32) -> Vec<f32> {
        (0..(secs * fs as f64) as usize)
            .map(|i| {
                let t = i as f64 / fs as f64;
                let env = 0.5 + 0.5 * (2.0 * PI * 0.7 * t).sin();
                (env * [(110.0, 0.5), (220.0, 0.3), (330.0, 0.2), (880.0, 0.1), (1760.0, 0.05)]
                    .iter()
                    .map(|(f, a)| a * (2.0 * PI * f * t).sin())
                    .sum::<f64>()) as f32
            })
            .collect()
    }

    #[test]
    fn bands_where_the_player_gave_nothing_are_left_out() {
        let d = dry(6.0, 48_000);
        let wet: Vec<f32> = d.iter().map(|v| v * 2.0).collect();
        let r = analyse_response(&d, &wet, 48_000).unwrap();
        assert!((r.level_change_db - 6.0).abs() < 0.3, "{}", r.level_change_db);
        assert!(r.bands.iter().all(|b| b.name != "air" && b.name != "treble"), "{:?}", r.bands.iter().map(|b| b.name).collect::<Vec<_>>());
        assert!(r.curve.iter().all(|p| p.hz < 6000.0), "{:?}", r.curve);
        assert!(r.curve.iter().any(|p| p.hz == 250.0));
    }
}
