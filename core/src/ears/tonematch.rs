//! Tone match: a recording of a guitar the player picked, measured like the pedal, and the differences between the two
//! frequency curves as text. The overall level is left out. The notes played shape a curve too, so only broad
//! differences (two or more neighbouring bands, 3 dB or more) are reported as tone; a single band that sticks out is
//! reported as "probably the notes". No audio is kept or sent: only these numbers.

use serde::Serialize;
use serde_json::{json, Value};

use super::fft::power_spectrum;
use super::report::{analyse, round1, CurvePoint, EarsError, EarsReport};

/// Longest stretch of a reference that is measured (the rest of a long file is ignored).
pub const MAX_REFERENCE_SECONDS: f64 = 120.0;
/// A difference smaller than this is what different notes cause: not reported as tone.
pub const BROAD_DB: f64 = 3.0;
/// Bands quieter than this (relative to the loudest, in either curve) say nothing reliable.
const FLOOR_DB: f64 = -45.0;

/// A reference recording, measured.
#[derive(Debug, Clone)]
pub struct Reference {
    pub report: EarsReport,
    /// Seconds of actual playing that were measured (quiet stretches are left out).
    pub playing_seconds: f64,
    /// Set when it does not look like one guitar alone through an amp: the result is then a rough hint.
    pub mix_hint: Option<String>,
}

/// Quiet blocks (rests, silence, fade-outs) would add noise to the average, so only the blocks within 40 dB of the
/// loudest are measured.
fn playing_only(samples: &[f32], rate: u32) -> Vec<f32> {
    let block = (rate as usize / 10).max(1);
    let rms: Vec<f64> =
        samples.chunks(block).map(|c| (c.iter().map(|&s| (s as f64).powi(2)).sum::<f64>() / c.len() as f64).sqrt()).collect();
    let top = rms.iter().cloned().fold(0.0, f64::max);
    let mut out = Vec::with_capacity(samples.len());
    for (c, r) in samples.chunks(block).zip(&rms) {
        if *r >= top * 0.01 {
            out.extend_from_slice(c);
        }
    }
    out
}

pub fn analyse_reference(samples: &[f32], rate: u32) -> Result<Reference, EarsError> {
    let cap = (MAX_REFERENCE_SECONDS * rate as f64) as usize;
    let samples = &samples[..samples.len().min(cap)];
    let playing = playing_only(samples, rate);
    let report = analyse(&playing, rate)?;
    let mix_hint = mix_hint(&playing, rate);
    Ok(Reference { playing_seconds: report.seconds, report, mix_hint })
}

/// A guitar through an amp and cab has almost nothing below 60 Hz and little above 10 kHz; bass, kick drum or cymbals
/// have. This is a hint from the spectrum, not a certainty.
fn mix_hint(samples: &[f32], rate: u32) -> Option<String> {
    let size = 8192;
    let spec = power_spectrum(samples, size);
    let bin = rate as f64 / size as f64;
    let power = |from: f64, to: f64| -> f64 {
        spec.iter().enumerate().filter(|(k, _)| (*k as f64 * bin) >= from && (*k as f64 * bin) < to).map(|(_, p)| p).sum::<f64>().max(1e-30)
    };
    let mid = power(200.0, 1500.0);
    let db = |p: f64| 10.0 * (p / mid).log10();
    let (bass, air) = (db(power(25.0, 60.0)), if rate >= 24_000 { db(power(10_000.0, (rate as f64 / 2.0).min(16_000.0))) } else { -99.0 });
    let mut why = Vec::new();
    if bass > -22.0 {
        why.push("a lot of deep bass (below 60 Hz), which a guitar through an amp rarely has");
    }
    if air > -32.0 {
        why.push("a lot of very high content (above 10 kHz), like cymbals or a guitar without a cab");
    }
    if why.is_empty() {
        None
    } else {
        Some(format!(
            "This recording has {}: it may be a full mix or a guitar without a speaker simulation. Everything else playing is measured too, so treat the comparison as a rough hint only.",
            why.join(" and ")
        ))
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Region {
    pub from_hz: f64,
    pub to_hz: f64,
    /// The pedal's level minus the reference's, averaged over the region (positive: the pedal has more there).
    pub pedal_minus_reference_db: f64,
    pub meaning: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Comparison {
    /// The pedal's curve minus the reference's, per band, level left out (only bands both have clear energy in).
    pub difference: Vec<CurvePoint>,
    pub differences: Vec<Region>,
    /// Single bands that stick out alone: the notes played, not the tone.
    pub probably_the_notes: Vec<CurvePoint>,
    /// High band (4 to 10 kHz) minus low-mid band (150 to 600 Hz) of the difference: positive means the pedal is brighter.
    pub brighter_by_db: Option<f64>,
    /// How far apart the curves are overall, as the typical difference in dB.
    pub typical_difference_db: f64,
}

fn mean_of(points: &[(f64, f64)], from: f64, to: f64) -> Option<f64> {
    let v: Vec<f64> = points.iter().filter(|(hz, _)| *hz >= from && *hz <= to).map(|(_, d)| *d).collect();
    if v.is_empty() {
        None
    } else {
        Some(v.iter().sum::<f64>() / v.len() as f64)
    }
}

/// Compares two curves (third-octave bands, in dB relative to each one's loudest band).
pub fn compare(pedal: &[CurvePoint], reference: &[CurvePoint]) -> Result<Comparison, String> {
    // The overall level is left out by lining the two up on the guitar's main range.
    let usable: Vec<(f64, f64, f64)> = pedal
        .iter()
        .zip(reference)
        .filter(|(p, r)| p.hz == r.hz && p.db > FLOOR_DB && r.db > FLOOR_DB)
        .map(|(p, r)| (p.hz, p.db, r.db))
        .collect();
    let main: Vec<&(f64, f64, f64)> = usable.iter().filter(|(hz, _, _)| (200.0..=4000.0).contains(hz)).collect();
    if main.len() < 6 {
        return Err("too few bands with clear energy in both recordings between 200 Hz and 4 kHz to compare".into());
    }
    let off = main.iter().map(|(_, p, r)| p - r).sum::<f64>() / main.len() as f64;
    let diff: Vec<(f64, f64)> = usable.iter().map(|(hz, p, r)| (*hz, p - r - off)).collect();
    // Broad differences: the smoothed difference (1-2-1) stays past 3 dB, the same way, over two or more neighbours.
    let smooth: Vec<f64> = (0..diff.len())
        .map(|i| {
            let (a, b, c) = (diff[i.saturating_sub(1)].1, diff[i].1, diff[(i + 1).min(diff.len() - 1)].1);
            0.25 * a + 0.5 * b + 0.25 * c
        })
        .collect();
    let mut differences = Vec::new();
    let mut i = 0;
    while i < diff.len() {
        let sign = smooth[i].signum();
        if smooth[i].abs() >= BROAD_DB {
            let mut j = i;
            while j + 1 < diff.len() && smooth[j + 1].abs() >= BROAD_DB && smooth[j + 1].signum() == sign {
                j += 1;
            }
            if j > i {
                let mean = diff[i..=j].iter().map(|(_, d)| d).sum::<f64>() / (j - i + 1) as f64;
                differences.push(Region {
                    from_hz: diff[i].0,
                    to_hz: diff[j].0,
                    pedal_minus_reference_db: round1(mean),
                    meaning: if mean > 0.0 {
                        "the pedal has more here than the reference".into()
                    } else {
                        "the pedal has less here than the reference".into()
                    },
                });
            }
            i = j + 1;
        } else {
            i += 1;
        }
    }
    // A single band far out with quiet neighbours is a note, not a tone.
    let in_region = |hz: f64| differences.iter().any(|r| hz >= r.from_hz && hz <= r.to_hz);
    let probably_the_notes = (0..diff.len())
        .filter(|&i| {
            let near = |k: Option<usize>| k.and_then(|k| diff.get(k)).map_or(0.0, |d| d.1);
            diff[i].1.abs() >= 5.0 && near(i.checked_sub(1)).abs() < 2.5 && near(Some(i + 1)).abs() < 2.5 && !in_region(diff[i].0)
        })
        .map(|i| CurvePoint { hz: diff[i].0, db: round1(diff[i].1) })
        .collect();
    let typical = (diff.iter().map(|(_, d)| d * d).sum::<f64>() / diff.len() as f64).sqrt();
    let brighter = mean_of(&diff, 4000.0, 10_000.0).zip(mean_of(&diff, 150.0, 600.0)).map(|(h, l)| round1(h - l));
    Ok(Comparison {
        difference: diff.iter().map(|(hz, d)| CurvePoint { hz: *hz, db: round1(*d) }).collect(),
        differences,
        probably_the_notes,
        brighter_by_db: brighter,
        typical_difference_db: round1(typical),
    })
}

/// What the assistant gets: the comparison and plain words about how far to trust it.
pub fn to_json(pedal_seconds: f64, reference: &Reference, c: &Comparison) -> Value {
    let mut caveats = vec![
        "The overall level is left out: only the shape of the curve is compared (lined up on 200 Hz to 4 kHz).".to_owned(),
        format!("Only differences of {BROAD_DB} dB or more over two or more neighbouring bands are given as tone differences. Smaller ones, and single bands, depend on which notes were played."),
    ];
    if let Some(h) = &reference.mix_hint {
        caveats.insert(0, h.clone());
    }
    if reference.playing_seconds < 8.0 || pedal_seconds < 4.0 {
        caveats.push("One of the two is short, so few notes were measured and the curve follows those notes. Ask the player for a longer take of similar playing.".into());
    }
    json!({
        "pedal_seconds": pedal_seconds,
        "reference_playing_seconds": reference.playing_seconds,
        "reference_looks_like_one_guitar": reference.mix_hint.is_none(),
        "comparison": c,
        "how_far_to_trust_it": caveats,
        "cannot_be_matched_this_way": "The character of the distortion, how the amp reacts to picking, dynamics, reverb and delay, and stereo width are not in this curve. The player's ears decide those.",
        "next": "Suggest or draft EQ, cab (mic, distance, low and high cut) or amp tone changes for the regions listed, one or two at a time, then ask the player to play similar material again (listen_to_pedal how=played) and call this again: the reference stays in ToneStrand, no new file is needed. Say what the numbers cannot show. If 'reference_looks_like_one_guitar' is false, say the result is a rough hint."
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ears::report::THIRD_OCTAVES;

    fn curve(f: impl Fn(f64) -> f64) -> Vec<CurvePoint> {
        let raw: Vec<f64> = THIRD_OCTAVES.iter().map(|&hz| f(hz)).collect();
        let top = raw.iter().cloned().fold(f64::MIN, f64::max);
        THIRD_OCTAVES.iter().zip(raw).map(|(&hz, v)| CurvePoint { hz, db: v - top }).collect()
    }

    // A guitar-like curve: rolls off above 5 kHz and below 120 Hz.
    fn guitar(hz: f64) -> f64 {
        let hi = if hz > 5000.0 { -((hz / 5000.0).log2() * 18.0) } else { 0.0 };
        let lo = if hz < 120.0 { -((120.0 / hz).log2() * 12.0) } else { 0.0 };
        hi + lo - (hz / 1000.0).log2().abs() * 1.5
    }

    #[test]
    fn the_same_curve_at_another_level_has_no_differences() {
        let a = curve(guitar);
        let b = curve(|hz| guitar(hz) - 17.0);
        let c = compare(&a, &b).unwrap();
        assert!(c.differences.is_empty() && c.probably_the_notes.is_empty(), "{c:?}");
        assert!(c.typical_difference_db < 0.2);
    }

    #[test]
    fn a_darker_pedal_is_found_as_a_broad_region_with_its_size() {
        let reference = curve(|hz| guitar(hz) + if hz >= 3000.0 { 6.0 } else { 0.0 });
        let pedal = curve(guitar);
        let c = compare(&pedal, &reference).unwrap();
        let r = c.differences.iter().find(|r| r.pedal_minus_reference_db < 0.0).expect("a region where the pedal has less");
        assert!(r.from_hz <= 4000.0 && r.to_hz >= 8000.0, "{r:?}");
        assert!(c.brighter_by_db.unwrap() < -3.0, "the pedal is darker: {c:?}");
    }

    #[test]
    fn one_band_sticking_out_is_the_notes_not_the_tone() {
        let reference = curve(|hz| guitar(hz) + if hz == 800.0 { 9.0 } else { 0.0 });
        let c = compare(&curve(guitar), &reference).unwrap();
        assert!(c.differences.is_empty(), "{c:?}");
        assert_eq!(c.probably_the_notes.iter().map(|p| p.hz).collect::<Vec<_>>(), vec![800.0]);
    }

    #[test]
    fn bands_without_energy_in_either_curve_are_left_out() {
        let reference = curve(|hz| if hz > 6000.0 { -80.0 } else { guitar(hz) });
        let c = compare(&curve(guitar), &reference).unwrap();
        assert!(c.difference.iter().all(|p| p.hz <= 6000.0), "{c:?}");
    }

    #[test]
    fn too_little_to_compare_says_so() {
        let silent = curve(|_| -90.0);
        let c: Vec<CurvePoint> = silent.iter().map(|p| CurvePoint { hz: p.hz, db: -120.0 }).collect();
        assert!(compare(&c, &c).unwrap_err().contains("too few"));
    }

    /// Harmonics of a few notes with a guitar-through-a-cab roll-off, plus an optional bass note or cymbal-like hiss.
    fn synth(seconds: f64, rate: u32, bass: f32, air: f32) -> Vec<f32> {
        let n = (seconds * rate as f64) as usize;
        (0..n)
            .map(|i| {
                let t = i as f64 / rate as f64;
                let mut v = 0.0;
                for (note, f0) in [110.0, 146.8, 196.0, 247.0].iter().enumerate() {
                    for h in 1..=40 {
                        let f = f0 * h as f64;
                        if f > 6000.0 {
                            break;
                        }
                        let a = 1.0 / (h as f64) / (1.0 + (f / 2500.0).powi(2));
                        v += a * (2.0 * std::f64::consts::PI * f * t + note as f64 + h as f64).sin();
                    }
                }
                let hiss = ((i as f64 * 12_345.678).sin() * 43_758.545).fract() - 0.5; // cheap noise
                (0.1 * v + bass as f64 * (2.0 * std::f64::consts::PI * 40.0 * t).sin() + air as f64 * hiss * 0.6) as f32
            })
            .collect()
    }

    #[test]
    fn a_guitar_alone_is_not_flagged_but_deep_bass_or_cymbals_are() {
        let alone = analyse_reference(&synth(6.0, 48_000, 0.0, 0.0), 48_000).unwrap();
        assert!(alone.mix_hint.is_none(), "{:?}", alone.mix_hint);
        let bassy = analyse_reference(&synth(6.0, 48_000, 0.5, 0.0), 48_000).unwrap();
        assert!(bassy.mix_hint.as_deref().is_some_and(|h| h.contains("deep bass") && h.contains("rough hint")), "{:?}", bassy.mix_hint);
        let airy = analyse_reference(&synth(6.0, 48_000, 0.0, 0.2), 48_000).unwrap();
        assert!(airy.mix_hint.as_deref().is_some_and(|h| h.contains("10 kHz")), "{:?}", airy.mix_hint);
    }

    #[test]
    fn rests_are_not_measured_and_a_long_file_is_cut() {
        let mut s = synth(3.0, 48_000, 0.0, 0.0);
        s.extend(vec![0.0f32; 48_000 * 5]); // five seconds of silence
        let r = analyse_reference(&s, 48_000).unwrap();
        assert!(r.playing_seconds < 3.5, "{}", r.playing_seconds);
        let long = vec![0.1f32; 48_000 * 200];
        assert!(analyse_reference(&long, 48_000).map_or(true, |r| r.report.seconds <= MAX_REFERENCE_SECONDS));
    }

    #[test]
    fn the_answer_says_what_it_cannot_do_and_flags_a_mix() {
        let r = analyse_reference(&synth(6.0, 48_000, 0.5, 0.0), 48_000).unwrap();
        let c = compare(&curve(guitar), &curve(guitar)).unwrap();
        let j = to_json(8.0, &r, &c);
        assert_eq!(j["reference_looks_like_one_guitar"], false);
        assert!(j["how_far_to_trust_it"][0].as_str().unwrap().contains("rough hint"));
        assert!(j["cannot_be_matched_this_way"].as_str().unwrap().contains("distortion"));
    }
}
