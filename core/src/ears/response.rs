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
    /// Test sweep only: how clearly the recording matched the sweep (about 5 or less would be chance).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub match_clarity: Option<f64>,
    /// The player's own playing only: how alike the dry and processed sound are (correlation, 0 to 1). A distorting or
    /// reverberant preset lowers it without the figures being wrong; the sweep's "clarity" does not apply to a riff.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub similarity: Option<f64>,
}

/// The delay (in samples, 0 to `max_lag`) at which `recorded` best matches `played`, and how clear that match is:
/// the height of the correlation peak in units of the correlation's own spread elsewhere. Noise alone gives about 4 to 5;
/// a real match, even a weak or distorted one, gives far more because a sweep is long.
fn find_lag(played: &[f32], recorded: &[f32], max_lag: usize) -> (usize, f64) {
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
    let last = max_lag.min(recorded.len().saturating_sub(1));
    // The strongest match either way up (an amp or a cable can invert the signal).
    let lag = (0..=last).max_by(|&a, &b| cr[a].abs().total_cmp(&cr[b].abs())).unwrap_or(0);
    let guard = 480; // leave the peak's own neighbourhood out of the spread
    let (mut sum, mut count) = (0.0, 0usize);
    for (i, c) in cr.iter().enumerate().take(last + 1) {
        if i + guard < lag || i > lag + guard {
            sum += c * c;
            count += 1;
        }
    }
    let spread = if count > 0 { (sum / count as f64).sqrt() } else { 0.0 };
    (lag, if spread > 0.0 { cr[lag].abs() / spread } else { 0.0 })
}

/// A match clearer than this is taken as real (noise alone stays below 6).
const CLEAR_MATCH: f64 = 12.0;
/// How alike the dry guitar and the processed sound must be (correlation coefficient) before figures are given for playing.
/// A riff repeats itself, so the sweep's sharp-peak "clarity" is no measure here; below this the match is too weak to trust.
const MIN_SIMILARITY: f64 = 0.3;
/// The longest believable delay through a pedal and its driver.
const MAX_DELAY_SECONDS: f64 = 0.3;

/// Compares the test sweep played into the pedal with what came back. Both are mono at `sample_rate`; `recorded`
/// must have started at the same moment as `played`. The sweep must be clearly found in the recording, at a believable
/// delay (up to 0.3 s); otherwise `NoMatch`, never a figure.
pub fn analyse_response(played: &[f32], recorded: &[f32], sample_rate: u32) -> Result<ResponseReport, EarsError> {
    respond(played, recorded, sample_rate, 1.0, Input::Sweep, |lag_s, clarity, _| clarity >= CLEAR_MATCH && lag_s <= MAX_DELAY_SECONDS)
}

/// Compares the dry guitar with the processed sound recorded at the same time (the same sound card clock, so the
/// delay is tiny). A played phrase is not a sweep: it repeats itself, so instead of a sharp peak the two must simply
/// be alike (correlation coefficient of at least 0.3 at a delay of up to 50 ms), so that noise, unrelated sound and a match
/// too weak to trust give no figures. Bands where the dry guitar is weak
/// (more than 20 dB under its strongest band) are left out: there the output is mostly what a distorting preset makes up,
/// not gain.
pub fn analyse_dry_wet(dry: &[f32], wet: &[f32], sample_rate: u32) -> Result<ResponseReport, EarsError> {
    respond(dry, wet, sample_rate, 0.05, Input::Played, |lag_s, _, r| lag_s <= 0.05 && r >= MIN_SIMILARITY)
}

/// What was sent in: a test sweep (flat spectrum) or the player's own playing.
#[derive(Clone, Copy, PartialEq)]
enum Input {
    Sweep,
    Played,
}

fn respond(
    played: &[f32],
    recorded: &[f32],
    sample_rate: u32,
    max_lag_s: f64,
    input: Input,
    accept: impl Fn(f64, f64, f64) -> bool,
) -> Result<ResponseReport, EarsError> {
    let fs = sample_rate as f64;
    if played.len() < 4096 || recorded.len() < played.len() / 2 {
        return Err(EarsError::TooShort);
    }
    let peak = recorded.iter().fold(0f32, |m, v| m.max(v.abs()));
    if peak < 1e-5 {
        return Err(EarsError::Silent);
    }
    let (lag, clarity) = find_lag(played, recorded, (max_lag_s * fs) as usize);
    let end = (lag + played.len()).min(recorded.len());
    let got = &recorded[lag..end];
    let sent = &played[..got.len()];
    let dot: f64 = sent.iter().zip(got).map(|(a, b)| *a as f64 * *b as f64).sum();
    let norm = (sent.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() * got.iter().map(|v| (*v as f64).powi(2)).sum::<f64>()).sqrt();
    let coefficient = if norm > 0.0 { dot.abs() / norm } else { 0.0 };
    if !accept(lag as f64 / fs, clarity, coefficient) {
        return Err(EarsError::NoMatch);
    }
    let size = 8192;
    let (sx, sy) = (power_spectrum(sent, size), power_spectrum(got, size));
    let bin_hz = fs / size as f64;
    let sum = |s: &[f64], from: f64, to: f64| -> f64 {
        s.iter().enumerate().filter(|(k, _)| (*k as f64 * bin_hz) >= from && (*k as f64 * bin_hz) < to).map(|(_, p)| p).sum()
    };
    // A band where the input has (almost) no energy says nothing about the preset: leave it out.
    let top_in = BANDS.iter().map(|b| sum(&sx, b.from, b.to)).fold(0.0, f64::max);
    // Only where the input really has energy (within 30 dB of its strongest band): where it has little, the output is
    // mostly what the preset adds (harmonics, noise), and a gain there would only mislead.
    let rel = if input == Input::Played { 1e-2 } else { 1e-3 };
    let has_input = |p: f64| p > top_in * rel;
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
        .filter(|(_, (x, _))| **x > top_third * 1e-3)
        .map(|(&hz, (x, y))| CurvePoint { hz, db: round1(10.0 * (y.max(1e-20) / x.max(1e-20)).log10()) })
        .collect();
    let energy = |v: &[f32]| v.iter().map(|&s| (s as f64).powi(2)).sum::<f64>();
    let level_change_db = 10.0 * (energy(got).max(1e-20) / energy(sent).max(1e-20)).log10();
    let mut notes = Vec::new();
    if input == Input::Played {
        notes.push(format!(
            "This is what the preset did to the dry guitar of this one take. similarity {:.2} is how alike the dry and processed sound are (1 is identical): the figures are accepted from 0.3, and a distorting or reverberant preset lowers it without making them wrong. Bands where the dry guitar had little energy are left out.",
            coefficient
        ));
    }
    if (20.0 * (peak as f64).log10()) < -60.0 {
        notes.push("The answer is very weak; check that the preset's input is the USB signal and that the pedal's USB level is up.".into());
    }
    Ok(ResponseReport {
        delay_ms: round1(lag as f64 / fs * 1000.0),
        level_change_db: round1(level_change_db),
        bands,
        curve,
        notes,
        match_clarity: (input == Input::Sweep).then(|| clarity.round()),
        similarity: (input == Input::Played).then(|| (coefficient * 100.0).round() / 100.0),
    })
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
        assert!(r.match_clarity.is_some_and(|c| c >= 12.0) && r.similarity.is_none(), "{r:?}");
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

    /// Deterministic noise, so the test does not depend on a random generator.
    fn noise(n: usize, amp: f32) -> Vec<f32> {
        let mut x = 0x2545F491u32;
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                amp * ((x as f32 / u32::MAX as f32) - 0.5)
            })
            .collect()
    }

    #[test]
    fn a_recording_without_the_sweep_is_refused_instead_of_given_a_wrong_number() {
        let played = with_padding(&sweep(48_000, -30.0), 48_000, 0.5);
        // Hiss and hum only, as when the sweep never entered the preset.
        let hum: Vec<f32> =
            noise(played.len() + 9000, 0.02).iter().enumerate().map(|(i, v)| v + 0.01 * (i as f32 * 0.0654).sin()).collect();
        assert_eq!(analyse_response(&played, &hum, 48_000), Err(EarsError::NoMatch));
    }

    #[test]
    fn a_weak_but_real_answer_is_still_matched_and_an_inverted_one_too() {
        let played = with_padding(&sweep(48_000, -30.0), 48_000, 0.5);
        let mut back = pedal(&played, 2000, -0.05); // 26 dB down, polarity flipped
        for (v, n) in back.iter_mut().zip(noise(played.len() + 2000, 0.0005)) {
            *v += n;
        }
        let r = analyse_response(&played, &back, 48_000).unwrap();
        assert!((r.delay_ms - 41.7).abs() < 0.5, "{}", r.delay_ms);
        assert!((r.level_change_db + 26.0).abs() < 2.0, "{}", r.level_change_db);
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
        let r = analyse_dry_wet(&d, &wet, 48_000).unwrap();
        assert!((r.level_change_db - 6.0).abs() < 0.3, "{}", r.level_change_db);
        assert!(r.bands.iter().all(|b| b.name != "air" && b.name != "treble"), "{:?}", r.bands.iter().map(|b| b.name).collect::<Vec<_>>());
        assert!(r.curve.iter().all(|p| p.hz < 6000.0), "{:?}", r.curve);
        assert!(r.curve.iter().any(|p| p.hz == 250.0));
    }

    #[test]
    fn a_distorted_and_dulled_copy_still_matches_but_unrelated_sound_does_not() {
        let d = dry(6.0, 48_000);
        let mut y = 0.0f32;
        let wet: Vec<f32> = d
            .iter()
            .map(|v| {
                y += 0.3 * ((v * 12.0).tanh() - y);
                y
            })
            .collect();
        let r = analyse_dry_wet(&d, &wet, 48_000).unwrap();
        assert!(r.similarity.is_some_and(|x| (0.3..=1.0).contains(&x)) && r.match_clarity.is_none(), "{r:?}");
        assert!(r.notes.iter().any(|n| n.contains("similarity")), "{:?}", r.notes);
        let j = serde_json::to_value(&r).unwrap();
        assert!(j.get("similarity").is_some() && j.get("match_clarity").is_none(), "{j}");
        let other: Vec<f32> = (0..d.len()).map(|i| 0.1 * ((i as f32 * 0.37).sin() * (i as f32 * 0.0011).cos())).collect();
        assert_eq!(analyse_dry_wet(&d, &other, 48_000), Err(EarsError::NoMatch));
    }

    #[test]
    fn a_band_the_dry_guitar_barely_reached_is_not_given_a_gain_even_if_the_preset_fills_it() {
        // A low riff with a trace of 3 kHz (40 dB down); a distorting preset makes plenty of 3 kHz from it.
        let n = 48_000 * 6;
        let d: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / 48_000.0;
                0.3 * (2.0 * std::f32::consts::PI * 196.0 * t).sin() * (1.0 + 0.5 * (t * 3.0).sin())
                    + 0.003 * (2.0 * std::f32::consts::PI * 3000.0 * t).sin()
            })
            .collect();
        let wet: Vec<f32> = d.iter().map(|v| (v * 20.0).tanh() * 0.3).collect();
        let r = analyse_dry_wet(&d, &wet, 48_000).unwrap();
        assert!(r.bands.iter().all(|b| b.from_hz > 3500.0 || b.to_hz < 2000.0), "{:?}", r.bands);
        assert!(r.curve.iter().all(|p| p.hz < 2000.0), "{:?}", r.curve);
    }
}
