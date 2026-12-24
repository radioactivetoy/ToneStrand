//! More measurements from the same recording, for choosing an edit: how much the playing is squashed (dynamics), whether
//! there is hiss or hum when nothing is played (noise), and how much sound the preset added where the dry guitar had none
//! (distortion). Numbers only. Each says in plain words what it can and cannot tell, because a short riff is not a lab test.

use serde::Serialize;

use super::fft::power_spectrum;
use super::report::{round1, third_octave_powers};

/// Length of one level block (100 ms), and how far under the loudest block still counts as playing.
const BLOCK_S: f64 = 0.1;
const PLAYING_WITHIN_DB: f64 = 35.0;
/// A block this far under the playing level is a pause.
const PAUSE_BELOW_DB: f64 = 25.0;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Dynamics {
    /// Peak over the average level of the playing, in dB: high is lively, low is squashed or clipped.
    pub crest_db: f64,
    /// Loud notes minus soft notes (95th minus 10th percentile of 100 ms levels while playing), in dB.
    pub level_spread_db: f64,
    /// Against the dry guitar of the same playing (processed minus dry); negative means more squashed than the dry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crest_change_vs_dry_db: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level_spread_change_vs_dry_db: Option<f64>,
    pub note: &'static str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Noise {
    /// Whether the clip has a pause (about 25 dB under the playing) to measure noise in.
    pub silence_found: bool,
    pub silence_seconds: f64,
    /// Level of the quietest part, in dBFS (only a noise figure when `silence_found`).
    pub quietest_dbfs: f64,
    /// Level of the playing minus the quietest part, in dB.
    pub playing_minus_quietest_db: f64,
    /// What the quiet part sounds like: "hiss" (mostly above 3 kHz), "hum or rumble" (mostly under 400 Hz) or "mixed".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub character: Option<&'static str>,
    pub note: &'static str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Distortion {
    /// Share of the processed sound's energy (100 Hz to 12.5 kHz) that sits in bands where the dry guitar had almost
    /// nothing (20 dB under its strongest band), in percent. A distorting preset fills those bands with harmonics.
    pub added_energy_share_pct: f64,
    /// Processed crest minus dry crest, in dB: clipping and compression both lower it.
    pub crest_change_db: f64,
    pub note: &'static str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Extras {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dynamics: Option<Dynamics>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub noise: Option<Noise>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distortion: Option<Distortion>,
}

/// Mean power of each 100 ms block, in dBFS, with where each block starts.
fn blocks(x: &[f32], fs: u32) -> Vec<(usize, f64)> {
    let n = (BLOCK_S * fs as f64) as usize;
    if n == 0 {
        return vec![];
    }
    x.chunks_exact(n)
        .enumerate()
        .map(|(i, c)| (i * n, 10.0 * (c.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / n as f64).max(1e-20).log10()))
        .collect()
}

fn percentile(sorted: &[f64], q: f64) -> f64 {
    sorted[((sorted.len() - 1) as f64 * q).round() as usize]
}

/// Crest (dB) and level spread (dB) of the playing part, or `None` when there is too little playing to say.
fn shape(x: &[f32], fs: u32) -> Option<(f64, f64)> {
    let levels = blocks(x, fs);
    let top = levels.iter().map(|b| b.1).fold(f64::MIN, f64::max);
    let mut playing: Vec<f64> = levels.iter().map(|b| b.1).filter(|l| *l >= top - PLAYING_WITHIN_DB).collect();
    if playing.len() < 5 || top < -80.0 {
        return None;
    }
    let mean_power = playing.iter().map(|l| 10f64.powf(l / 10.0)).sum::<f64>() / playing.len() as f64;
    let peak = x.iter().fold(0f32, |m, v| m.max(v.abs())) as f64;
    playing.sort_by(f64::total_cmp);
    Some((20.0 * peak.max(1e-9).log10() - 10.0 * mean_power.max(1e-20).log10(), percentile(&playing, 0.95) - percentile(&playing, 0.10)))
}

fn dynamics(wet: &[f32], dry: Option<&[f32]>, fs: u32) -> Option<Dynamics> {
    let (crest, spread) = shape(wet, fs)?;
    let vs = dry.and_then(|d| shape(d, fs));
    Some(Dynamics {
        crest_db: round1(crest),
        level_spread_db: round1(spread),
        crest_change_vs_dry_db: vs.map(|(c, _)| round1(crest - c)),
        level_spread_change_vs_dry_db: vs.map(|(_, s)| round1(spread - s)),
        note: "Compare between takes. Against the dry guitar, a lower crest or smaller spread means the preset squashes the playing (a compressor, or heavy clipping, which does the same). It depends on how the player played, so small differences mean little.",
    })
}

fn noise(wet: &[f32], fs: u32) -> Option<Noise> {
    let levels = blocks(wet, fs);
    let top = levels.iter().map(|b| b.1).fold(f64::MIN, f64::max);
    if levels.len() < 10 || top < -80.0 {
        return None;
    }
    let mut playing: Vec<f64> = levels.iter().map(|b| b.1).filter(|l| *l >= top - PLAYING_WITHIN_DB).collect();
    playing.sort_by(f64::total_cmp);
    let level = percentile(&playing, 0.5);
    let mut order: Vec<(usize, f64)> = levels.clone();
    order.sort_by(|a, b| a.1.total_cmp(&b.1));
    let quiet_n = (levels.len() / 10).max(3);
    let quiet = &order[..quiet_n];
    let quietest = 10.0 * (quiet.iter().map(|b| 10f64.powf(b.1 / 10.0)).sum::<f64>() / quiet_n as f64).max(1e-20).log10();
    let pause_blocks = levels.iter().filter(|b| b.1 < level - PAUSE_BELOW_DB).count();
    let found = quietest <= level - PAUSE_BELOW_DB;
    let character = found.then(|| {
        let n = (BLOCK_S * fs as f64) as usize;
        let samples: Vec<f32> = quiet.iter().flat_map(|(start, _)| wet[*start..*start + n].iter().copied()).collect();
        let spec = power_spectrum(&samples, 4096);
        let bin_hz = fs as f64 / 4096.0;
        let share = |from: f64, to: f64| {
            let all: f64 = spec.iter().sum::<f64>().max(1e-30);
            spec.iter().enumerate().filter(|(k, _)| (*k as f64 * bin_hz) >= from && (*k as f64 * bin_hz) < to).map(|(_, p)| p).sum::<f64>()
                / all
        };
        if share(3000.0, 24000.0) > 0.5 {
            "hiss"
        } else if share(0.0, 400.0) > 0.5 {
            "hum or rumble"
        } else {
            "mixed"
        }
    });
    Some(Noise {
        silence_found: found,
        silence_seconds: round1(pause_blocks as f64 * BLOCK_S),
        quietest_dbfs: round1(quietest),
        playing_minus_quietest_db: round1(level - quietest),
        character,
        note: if found {
            "Measured in the pauses of this take, so it includes the pedal's and the guitar input's noise. Compare between takes."
        } else {
            "No pause in this take (nothing 25 dB under the playing), so this is not a noise figure. Ask the player to stop playing for a second before the clip ends if noise matters (a gate, or the preset's gain)."
        },
    })
}

fn distortion(wet: &[f32], dry: &[f32], fs: u32) -> Option<Distortion> {
    let size = 8192;
    let bin_hz = fs as f64 / size as f64;
    let (tx, ty) = (third_octave_powers(&power_spectrum(dry, size), bin_hz), third_octave_powers(&power_spectrum(wet, size), bin_hz));
    let top = tx.iter().cloned().fold(0.0, f64::max);
    let total: f64 = ty.iter().sum();
    if top <= 0.0 || total <= 0.0 {
        return None;
    }
    let added: f64 = tx.iter().zip(&ty).filter(|(x, _)| **x <= top * 1e-2).map(|(_, y)| y).sum();
    let share = 100.0 * added / total;
    let (cw, _) = shape(wet, fs)?;
    let (cd, _) = shape(dry, fs)?;
    Some(Distortion {
        added_energy_share_pct: round1(share),
        crest_change_db: round1(cw - cd),
        note: "Not tuned on real riffs yet, so there is no scale from number to words: compare the number between takes (more means more added sound). A bright EQ boost, reverb or noise can also fill bands the dry guitar left empty, so read it together with the crest change.",
    })
}

/// The extra measurements of one take: `wet` is the processed sound; `dry` the dry guitar of the same playing, if recorded.
/// `None` when the recording is too short or too quiet for any of them.
pub fn measure(wet: &[f32], dry: Option<&[f32]>, fs: u32) -> Option<Extras> {
    let e = Extras { dynamics: dynamics(wet, dry, fs), noise: noise(wet, fs), distortion: dry.and_then(|d| distortion(wet, d, fs)) };
    (e.dynamics.is_some() || e.noise.is_some() || e.distortion.is_some()).then_some(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: u32 = 48_000;

    /// A plucked-note riff: notes with a decay, then a pause of `pause_s`.
    fn riff(seconds: f64, pause_s: f64, noise: f32) -> Vec<f32> {
        let n = (seconds * FS as f64) as usize;
        let play = n - (pause_s * FS as f64) as usize;
        (0..n)
            .map(|i| {
                let t = i as f64 / FS as f64;
                let note = (t * 2.0) as usize;
                let age = t * 2.0 - note as f64;
                let f = [110.0, 147.0, 165.0, 98.0][note % 4];
                let env = (-3.0 * age).exp() * (0.4 + 0.6 * ((note * 7) % 5) as f64 / 4.0);
                let s = if i < play {
                    env * ((2.0 * std::f64::consts::PI * f * t).sin() + 0.4 * (2.0 * std::f64::consts::PI * 2.0 * f * t).sin())
                } else {
                    0.0
                };
                (0.2 * s) as f32 + noise * (((i * 2654435761usize) >> 7) as f32 % 2.0 - 1.0)
            })
            .collect()
    }

    #[test]
    fn a_squashed_copy_has_a_lower_crest_and_spread_than_the_dry() {
        let dry = riff(8.0, 1.5, 0.0);
        let wet: Vec<f32> = dry.iter().map(|v| (v * 12.0).tanh() * 0.3).collect();
        let d = dynamics(&wet, Some(&dry), FS).unwrap();
        assert!(d.crest_change_vs_dry_db.unwrap() < -1.0, "{d:?}");
        assert!(d.level_spread_change_vs_dry_db.unwrap() < 0.0, "{d:?}");
    }

    #[test]
    fn a_pause_is_found_and_its_noise_described_but_none_is_claimed_without_one() {
        let n = noise(&riff(8.0, 1.5, 0.0005), FS).unwrap();
        assert!(n.silence_found && n.silence_seconds >= 1.0, "{n:?}");
        assert!(n.playing_minus_quietest_db > 25.0 && n.quietest_dbfs < -55.0, "{n:?}");
        let n = noise(&riff(8.0, 0.0, 0.0005), FS).unwrap();
        assert!(!n.silence_found && n.character.is_none() && n.note.contains("No pause"), "{n:?}");
    }

    #[test]
    fn a_distorting_copy_has_more_added_energy_than_a_clean_one() {
        let dry = riff(8.0, 1.0, 0.0);
        let clean: Vec<f32> = dry.iter().map(|v| v * 0.7).collect();
        let dirty: Vec<f32> = dry.iter().map(|v| (v * 25.0).tanh() * 0.3).collect();
        let c = distortion(&clean, &dry, FS).unwrap();
        let d = distortion(&dirty, &dry, FS).unwrap();
        assert!(c.added_energy_share_pct < 1.0 && c.crest_change_db.abs() < 1.0, "{c:?}");
        assert!(d.added_energy_share_pct > c.added_energy_share_pct + 1.0 && d.crest_change_db < -3.0, "{c:?} {d:?}");
    }

    #[test]
    fn too_short_or_silent_gives_nothing() {
        assert!(measure(&vec![0.0; 48_000], None, FS).is_none());
        assert!(measure(&vec![0.0; 48_000 * 5], Some(&vec![0.0; 48_000 * 5]), FS).is_none());
    }
}
