//! The numbers the assistant gets: peak, loudness and the tone balance.

use super::fft::power_spectrum;
use super::loudness::integrated_lufs;
use serde::{Deserialize, Serialize};

/// A named slice of the spectrum, in Hz.
pub struct Band {
    pub name: &'static str,
    pub from: f64,
    pub to: f64,
}

/// The bands, low to high. Names are everyday guitar words; the ranges are common mixing ranges.
pub const BANDS: [Band; 7] = [
    Band { name: "low", from: 60.0, to: 200.0 },
    Band { name: "low_mid", from: 200.0, to: 500.0 },
    Band { name: "mid", from: 500.0, to: 1500.0 },
    Band { name: "upper_mid", from: 1500.0, to: 3000.0 },
    Band { name: "presence", from: 3000.0, to: 6000.0 },
    Band { name: "treble", from: 6000.0, to: 10000.0 },
    Band { name: "air", from: 10000.0, to: 16000.0 },
];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BandLevel {
    pub name: &'static str,
    pub from_hz: f64,
    pub to_hz: f64,
    /// Level of the band relative to the loudest band, in dB (0 for the loudest, negative for the rest).
    pub relative_db: f64,
}

/// One point of the frequency curve: a third-octave band's centre and its level in dB.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CurvePoint {
    pub hz: f64,
    pub db: f64,
}

/// Third-octave centres from 100 Hz to 12.5 kHz (the standard ISO series).
pub const THIRD_OCTAVES: [f64; 22] = [
    100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0, 500.0, 630.0, 800.0, 1000.0, 1250.0, 1600.0, 2000.0, 2500.0, 3150.0, 4000.0, 5000.0,
    6300.0, 8000.0, 10000.0, 12500.0,
];

/// Power in each third-octave band of a spectrum from `power_spectrum`.
pub(super) fn third_octave_powers(spec: &[f64], bin_hz: f64) -> Vec<f64> {
    let edge = 2f64.powf(1.0 / 6.0);
    THIRD_OCTAVES
        .iter()
        .map(|c| {
            let (lo, hi) = (c / edge, c * edge);
            spec.iter().enumerate().filter(|(k, _)| (*k as f64 * bin_hz) >= lo && (*k as f64 * bin_hz) < hi).map(|(_, p)| p).sum()
        })
        .collect()
}

pub(super) fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EarsReport {
    pub seconds: f64,
    pub sample_rate: u32,
    /// Highest sample, in dB below full scale (0 means it clips).
    pub peak_dbfs: f64,
    pub rms_dbfs: f64,
    /// Integrated loudness. `None` when too short or silent.
    pub lufs: Option<f64>,
    /// Where the "centre of gravity" of the sound sits, in Hz: higher means brighter.
    pub brightness_hz: f64,
    pub bands: Vec<BandLevel>,
    /// The frequency curve in third-octave bands, in dB relative to the loudest band (0 at the top).
    pub curve: Vec<CurvePoint>,
    pub clipping: bool,
    /// Plain-words notes about the recording itself ("very quiet", "clips").
    pub notes: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub enum EarsError {
    TooShort,
    Silent,
    BadRate,
    /// Nothing in the recording matches what was played (or it matches only at an impossible delay).
    NoMatch,
}

impl std::fmt::Display for EarsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            EarsError::TooShort => "The recording is too short to measure (needs at least one second).",
            EarsError::Silent => "The recording has no sound. Check that the pedal is the input and that it is playing.",
            EarsError::BadRate => "The sample rate is not usable.",
            EarsError::NoMatch => "Nothing in the recording matches what was played, so no levels are given.",
        })
    }
}

fn db(x: f64) -> f64 {
    10.0 * x.max(1e-20).log10()
}

/// Measures mono samples in -1..1 recorded at `sample_rate`.
pub fn analyse(samples: &[f32], sample_rate: u32) -> Result<EarsReport, EarsError> {
    if !(8_000..=384_000).contains(&sample_rate) {
        return Err(EarsError::BadRate);
    }
    let fs = sample_rate as f64;
    if (samples.len() as f64) < fs {
        return Err(EarsError::TooShort);
    }
    let peak = samples.iter().fold(0f32, |m, s| m.max(s.abs())) as f64;
    let rms = (samples.iter().map(|&s| (s as f64).powi(2)).sum::<f64>() / samples.len() as f64).sqrt();
    if peak < 1e-5 {
        return Err(EarsError::Silent);
    }
    let size = 8192;
    let spec = power_spectrum(samples, size);
    let bin_hz = fs / size as f64;
    let power_in = |from: f64, to: f64| -> f64 {
        spec.iter()
            .enumerate()
            .filter(|(k, _)| {
                let f = *k as f64 * bin_hz;
                f >= from && f < to.min(fs / 2.0)
            })
            .map(|(_, p)| p)
            .sum()
    };
    let powers: Vec<f64> = BANDS.iter().map(|b| power_in(b.from, b.to)).collect();
    let top = powers.iter().cloned().fold(0.0, f64::max);
    let bands = BANDS
        .iter()
        .zip(&powers)
        .map(|(b, &p)| BandLevel {
            name: b.name,
            from_hz: b.from,
            to_hz: b.to,
            relative_db: if top > 0.0 { db(p / top) } else { f64::NEG_INFINITY },
        })
        .collect();
    let third = third_octave_powers(&spec, bin_hz);
    let third_top = third.iter().cloned().fold(0.0, f64::max);
    let curve = THIRD_OCTAVES
        .iter()
        .zip(&third)
        .map(|(&hz, &p)| CurvePoint { hz, db: if third_top > 0.0 { round1(db(p / third_top)) } else { -120.0 } })
        .collect();
    let (num, den) = spec.iter().enumerate().skip(1).fold((0.0, 0.0), |(n, d), (k, p)| (n + k as f64 * bin_hz * p, d + p));
    let brightness_hz = if den > 0.0 { num / den } else { 0.0 };
    let peak_dbfs = 20.0 * peak.max(1e-10).log10();
    let rms_dbfs = 20.0 * rms.max(1e-10).log10();
    let lufs = integrated_lufs(samples, sample_rate);
    let clipping = peak >= 0.999;
    let mut notes = Vec::new();
    if clipping {
        notes.push("The recording clips (reaches full scale). Lower the pedal's output level and record again.".into());
    }
    if peak_dbfs < -40.0 {
        notes.push("The recording is very quiet; the numbers may be unreliable.".into());
    }
    Ok(EarsReport {
        seconds: round1(samples.len() as f64 / fs),
        sample_rate,
        peak_dbfs: round1(peak_dbfs),
        rms_dbfs: round1(rms_dbfs),
        lufs: lufs.map(round1),
        brightness_hz: brightness_hz.round(),
        bands,
        curve,
        clipping,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    fn sine(freq: f64, amp: f64, secs: f64, fs: u32) -> Vec<f32> {
        (0..(secs * fs as f64) as usize).map(|i| (amp * (2.0 * PI * freq * i as f64 / fs as f64).sin()) as f32).collect()
    }

    #[test]
    fn peak_and_rms_of_a_sine() {
        let r = analyse(&sine(1000.0, 0.5, 2.0, 48_000), 48_000).unwrap();
        assert!((r.peak_dbfs - (-6.02)).abs() < 0.1, "{}", r.peak_dbfs);
        assert!((r.rms_dbfs - (-9.03)).abs() < 0.1, "{}", r.rms_dbfs);
        assert!(!r.clipping);
    }

    #[test]
    fn loudness_matches_the_standard_for_a_1khz_sine() {
        // BS.1770: a 1 kHz sine at -23 dBFS RMS reads about -23 LUFS (mono).
        let amp = 10f64.powf(-23.0 / 20.0) * 2f64.sqrt();
        let r = analyse(&sine(1000.0, amp, 5.0, 48_000), 48_000).unwrap();
        let l = r.lufs.unwrap();
        assert!((l - (-23.0)).abs() < 0.4, "{l}");
    }

    #[test]
    fn brightness_follows_the_pitch_and_the_bands_find_it() {
        let low = analyse(&sine(150.0, 0.3, 2.0, 48_000), 48_000).unwrap();
        let high = analyse(&sine(4000.0, 0.3, 2.0, 48_000), 48_000).unwrap();
        assert!((low.brightness_hz - 150.0).abs() < 30.0, "{}", low.brightness_hz);
        assert!((high.brightness_hz - 4000.0).abs() < 100.0, "{}", high.brightness_hz);
        let top = |r: &EarsReport| r.bands.iter().find(|b| b.relative_db == 0.0).unwrap().name;
        assert_eq!(top(&low), "low");
        assert_eq!(top(&high), "presence");
    }

    #[test]
    fn a_sine_twice_as_loud_reads_6_db_louder() {
        let a = analyse(&sine(500.0, 0.1, 3.0, 44_100), 44_100).unwrap();
        let b = analyse(&sine(500.0, 0.2, 3.0, 44_100), 44_100).unwrap();
        assert!((b.lufs.unwrap() - a.lufs.unwrap() - 6.02).abs() < 0.1);
    }

    #[test]
    fn clipping_silence_and_short_recordings_are_reported() {
        let clip = analyse(&sine(300.0, 1.5, 2.0, 48_000).iter().map(|s| s.clamp(-1.0, 1.0)).collect::<Vec<_>>(), 48_000).unwrap();
        assert!(clip.clipping && !clip.notes.is_empty());
        assert_eq!(analyse(&vec![0.0; 96_000], 48_000), Err(EarsError::Silent));
        assert_eq!(analyse(&sine(300.0, 0.3, 0.5, 48_000), 48_000), Err(EarsError::TooShort));
        assert_eq!(analyse(&[0.1; 100], 100), Err(EarsError::BadRate));
    }
}
