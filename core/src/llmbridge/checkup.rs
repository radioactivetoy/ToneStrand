//! A read-only check-up of the loaded preset: blocks that can never be heard, knobs that make a block do nothing,
//! and, from measurements the assistant passes back (never audio), clipping, noise and a harsh, muddy, boomy or fizzy
//! curve. It suggests; it changes nothing. The curve limits are rules of thumb for a guitar through a cab, not standards.

use serde_json::{json, Value as Json};

use crate::catalog::Param;
use crate::devpreset::{DevicePreset, Kind};
use crate::msgpack::Value;

use super::engine::{find_param, wire, Ctx};

/// What `listen_to_pedal` measured, as passed back.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Heard {
    pub peak_dbfs: Option<f64>,
    pub rms_dbfs: Option<f64>,
    pub clipping: bool,
    /// (centre Hz, dB): the third-octave curve.
    pub curve: Vec<(f64, f64)>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Checkup {
    pub heard: Option<Heard>,
    /// RMS of a recording made while the player was NOT playing (hum, hiss), in dBFS.
    pub noise_rms_dbfs: Option<f64>,
}

fn mean(curve: &[(f64, f64)], lo: f64, hi: f64) -> Option<f64> {
    let v: Vec<f64> = curve.iter().filter(|(hz, _)| *hz >= lo && *hz <= hi).map(|(_, db)| *db).collect();
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}

fn knob_named(cat: &crate::catalog::Catalog, model: i64, names: &[&str]) -> Option<(usize, Param)> {
    names.iter().find_map(|n| find_param(cat, model, n).ok())
}

pub fn check(preset: &DevicePreset, ctx: &Ctx, c: &Checkup) -> Json {
    let cat = ctx.cat;
    let snaps = preset.snapshot_names().len();
    let mut findings: Vec<Json> = Vec::new();
    let mut add = |kind: &str, what: String, suggestion: &str| findings.push(json!({"kind": kind, "what": what, "suggestion": suggestion}));
    for s in preset.slots() {
        let (Kind::Block, Some(m)) = (s.kind, s.model) else { continue };
        let name = cat.model_name(m);
        let w = wire(s.path, s.position);
        let on_in = |n: usize| preset.snapshot_enabled(n, w.max(0) as usize).or(s.enabled).unwrap_or(true);
        let ever_on = if snaps == 0 { s.enabled.unwrap_or(true) } else { (0..snaps).any(on_in) };
        let footswitch = preset.block_footswitch(s.wire_block());
        if !ever_on {
            let how = if footswitch.is_some() { " (a footswitch is assigned, so the player may turn it on by hand)" } else { "" };
            add(
                "never_heard",
                format!("{name} (slot {}) is off in every snapshot{how}.", s.global),
                "Ask whether it is a leftover: remove it to free DSP, or turn it on in the snapshot that needs it.",
            );
            continue;
        }
        if let Some((i, p)) = knob_named(cat, m, &["Mix"]) {
            if let Some(v) = s.values.get(i).and_then(Value::as_f64) {
                if v <= p.min + 1e-6 && p.max > p.min {
                    add(
                        "does_nothing",
                        format!("{name} (slot {}) has its Mix at the minimum, so it adds nothing.", s.global),
                        "Raise the Mix if it should be heard, or remove the block.",
                    );
                }
            }
        }
        if let Some((i, p)) = knob_named(cat, m, &["Level", "Volume", "Output Level"]) {
            if let Some(v) = s.values.get(i).and_then(Value::as_f64) {
                if v <= p.min + 1e-6 && p.max > p.min && p.value_type != 2 {
                    add(
                        "very_quiet",
                        format!("{name} (slot {}) has its {} at the minimum.", s.global, p.name),
                        "Check that this is on purpose: it silences the block.",
                    );
                }
            }
        }
    }
    if let Some(h) = &c.heard {
        if h.clipping || h.peak_dbfs.is_some_and(|p| p > -1.0) {
            add(
                "clipping",
                "The recording reaches full scale (clips) or comes within 1 dB of it.".into(),
                "Lower the loudest block's level or the output by a few dB, then measure again. Raising anything first would make it worse.",
            );
        } else if let Some(p) = h.peak_dbfs.filter(|p| *p > -3.0) {
            add(
                "little_headroom",
                format!("The loudest peak is {p:.1} dBFS: very little headroom."),
                "Leave a few dB: lower the output a little.",
            );
        }
        if h.rms_dbfs.is_some_and(|r| r < -45.0) {
            add(
                "very_quiet",
                "The recording is very quiet.".into(),
                "Check the input and the output level, or that the player was playing.",
            );
        }
        if let Some(mid) = mean(&h.curve, 500.0, 2000.0) {
            let rel = |lo, hi| mean(&h.curve, lo, hi).map(|v| v - mid);
            if rel(200.0, 400.0).is_some_and(|d| d > 4.0) {
                add(
                    "muddy",
                    "The 200 to 400 Hz area stands more than 4 dB above the middle: it may sound muddy.".into(),
                    "Try a low cut, less low-mid on the amp, or a cab or mic with less low-mid.",
                );
            }
            if rel(100.0, 160.0).is_some_and(|d| d > 6.0) {
                add(
                    "boomy",
                    "The bass (100 to 160 Hz) stands more than 6 dB above the middle.".into(),
                    "Try a low cut around 80 to 100 Hz.",
                );
            }
            if rel(2500.0, 5000.0).is_some_and(|d| d > 3.0) {
                add(
                    "harsh",
                    "The 2.5 to 5 kHz area stands more than 3 dB above the middle: it may sound harsh.".into(),
                    "Try a high cut around 5 to 6 kHz, less presence, or a darker cab or mic.",
                );
            }
            if rel(6300.0, 10000.0).is_some_and(|d| d > -12.0) {
                add(
                    "fizzy",
                    "There is a lot of energy above 6 kHz (less than 12 dB below the middle): it may sound fizzy.".into(),
                    "Add a high cut near 6 to 8 kHz.",
                );
            }
        }
    }
    if let Some(n) = c.noise_rms_dbfs {
        if n > -60.0 {
            add(
                "noise",
                format!("With nobody playing the output sits at {n:.0} dBFS: there is hum or hiss."),
                "Check the cable and the guitar's pickup noise; a noise gate early in the chain or lower gain may help.",
            );
        }
    }
    let heard_given = c.heard.is_some();
    json!({
        "findings": findings,
        "nothing_found": findings.is_empty(),
        "what_was_checked": {"preset_structure": true, "from_measurements": heard_given, "noise": c.noise_rms_dbfs.is_some(), "snapshots": snaps},
        "how_to_get_the_rest": "For the sound itself pass 'heard' from a listen_to_pedal answer (peak_dbfs, rms_dbfs, clipping and the curve). For noise, ask the player to stay silent, record with listen_to_pedal (played), and pass heard.rms_dbfs as noise_rms_dbfs. The limits are rules of thumb for a guitar through a cab, not standards: say so, and let the player judge how it sounds.",
        "this_tool_changes_nothing": "Suggest, then ask before making any change.",
    })
}
