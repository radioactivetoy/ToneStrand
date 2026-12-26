//! Levelling snapshots: from what was measured, how far each snapshot has to move to reach the target, and the
//! next value of the one knob that sets its level. Arithmetic only: it reads the loaded preset and changes nothing.

use serde_json::{json, Value as Json};

use crate::catalog::Param;

use super::engine::{find_param, shown, values_of, wire, Ctx};
use super::limits::{judge, Verdict, MAX_STEP};
use crate::devpreset::{DevicePreset, Kind};

/// One snapshot as measured.
#[derive(Debug, Clone, PartialEq)]
pub struct Take {
    pub snapshot: usize,
    /// Its loudness, in the unit all takes share (LUFS of the heard sound, or loudness_vs_dry_lu).
    pub loudness: f64,
    /// Earlier tries on this snapshot: (knob value then, loudness then), oldest first.
    pub earlier: Vec<(f64, f64)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Levels {
    pub slot: usize,
    pub param: String,
    pub takes: Vec<Take>,
    /// The snapshot that stays as it is and the others are matched to (the first take when left out).
    pub reference: Option<usize>,
    /// (snapshot, dB above the reference it should end up at); snapshots not listed are matched to the reference.
    pub offsets: Vec<(usize, f64)>,
    pub tolerance_db: f64,
}

/// A number from the start of a display text such as "-3.5 dB".
pub(super) fn leading_number(text: &str) -> Option<f64> {
    let t = text.trim();
    let end = t.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+')).unwrap_or(t.len());
    t[..end].parse().ok()
}

/// dB of loudness per unit of the knob, when it can be told from the display or from earlier tries.
fn slope(meta: &Param, at: f64, current_loudness: f64, earlier: &[(f64, f64)]) -> Option<(f64, &'static str)> {
    if let Some((v0, l0)) = earlier.iter().rev().find(|(v, _)| (v - at).abs() > 1e-6) {
        let s = (current_loudness - l0) / (at - v0);
        if s.is_finite() && s > 1e-6 {
            return Some((s, "from your earlier measurements of this snapshot"));
        }
    }
    let span = meta.max - meta.min;
    let d = (span * 0.01).max(1e-6);
    let (a, b) = (shown(meta, at), shown(meta, (at + d).min(meta.max)));
    if a.contains("dB") && b.contains("dB") {
        let (x, y) = (leading_number(&a)?, leading_number(&b)?);
        let s = (y - x) / ((at + d).min(meta.max) - at).max(1e-9);
        if s.is_finite() && s > 1e-6 {
            return Some((s, "the knob is in dB (assuming it sets the level 1 dB per dB)"));
        }
    }
    None
}

pub fn plan(preset: &DevicePreset, ctx: &Ctx, args: &Levels) -> Result<Json, String> {
    if args.takes.len() < 2 {
        return Err("give at least two measured snapshots (the reference and one to move)".into());
    }
    let s = preset.slot_at(args.slot).ok_or_else(|| format!("there is no slot {}", args.slot))?;
    let (Kind::Block, Some(model)) = (s.kind, s.model) else { return Err(format!("slot {} holds no effect", args.slot)) };
    let (index, meta) = find_param(ctx.cat, model, &args.param)?;
    if meta.value_type == 2 || !meta.choices.is_empty() {
        return Err(format!("'{}' is a switch or a choice, not a level knob", meta.name));
    }
    let w = wire(s.path, s.position);
    let per = preset.snapshot_controlled().into_iter().find(|(k, _)| *k == (w, index, false)).map(|(_, v)| v);
    let base = values_of(preset, &s, false).get(index).and_then(crate::msgpack::Value::as_f64).ok_or("that knob has no value")?;
    let reference = args.reference.unwrap_or(args.takes[0].snapshot);
    let ref_take = args
        .takes
        .iter()
        .find(|t| t.snapshot == reference)
        .ok_or_else(|| format!("the reference snapshot {reference} was not measured"))?;
    let count = preset.snapshot_names().len();
    let span = meta.max - meta.min;
    let mut rows = Vec::new();
    let mut done = true;
    let mut needs_own_values = false;
    for t in &args.takes {
        if t.snapshot == 0 || t.snapshot > count.max(1) {
            return Err(format!("snapshot {} does not exist", t.snapshot));
        }
        let offset = args.offsets.iter().find(|(n, _)| *n == t.snapshot).map_or(0.0, |(_, d)| *d);
        let target = ref_take.loudness + offset;
        let error = target - t.loudness;
        let value = per
            .as_ref()
            .and_then(|v| v.get(t.snapshot - 1))
            .and_then(|x| x.as_ref())
            .and_then(crate::msgpack::Value::as_f64)
            .unwrap_or(base);
        let mut row = json!({"snapshot": t.snapshot, "measured": t.loudness, "target": (target * 10.0).round() / 10.0,
            "change_needed_db": (error * 10.0).round() / 10.0, "knob_now": value, "knob_now_shown": shown(&meta, value)});
        if t.snapshot == reference || error.abs() <= args.tolerance_db {
            row["status"] = json!(if t.snapshot == reference { "reference: leave it" } else { "within tolerance: leave it" });
            rows.push(row);
            continue;
        }
        done = false;
        needs_own_values = true;
        let (step, how) = match slope(&meta, value, t.loudness, &t.earlier) {
            Some((sl, how)) => (error / sl, how),
            None => {
                (error.signum() * span * 0.05, "the size of the knob's effect is not known yet: a small probe step, measure and repeat")
            }
        };
        let limit = span * MAX_STEP * 0.9;
        let mut next = (value + step).clamp(meta.min, meta.max);
        if (next - value).abs() > limit {
            next = value + limit * (next - value).signum();
        }
        if meta.value_type == 0 {
            next = next.round();
        }
        row["next_value"] = json!(next);
        row["next_shown"] = json!(shown(&meta, next));
        row["worked_out"] = json!(how);
        if (next - value).abs() < 1e-9 {
            row["status"] = json!("the knob is at the end of its range: it cannot go further; use another level knob");
        } else {
            row["status"] = json!("change it, then measure again");
        }
        if let Verdict::NeedsApproval(why) = judge(&meta, value, next) {
            row["needs_the_players_approval"] = json!(why);
        }
        rows.push(row);
    }
    let mut out = json!({"knob": meta.name, "slot": args.slot, "snapshots": rows, "all_within_tolerance": done,
        "tolerance_db": args.tolerance_db, "reference_snapshot": reference});
    out["how_to_apply"] = json!(if done {
        "Nothing to change: the snapshots match the target."
    } else if per.is_some() || !needs_own_values {
        "This knob has its own value per snapshot: select_snapshot to each one, set_param to its next value (live edit, only that snapshot changes), then listen_to_pedal again. Finish with select_snapshot back=true."
    } else {
        "This knob is shared by all snapshots, so a live edit would move them all. Make a draft (edit_preset in Drafts mode, snapshot_set for each snapshot above with its next_value); the player sends it to the pedal (that asks them), then measure again. Or use a knob that already has per_snapshot values."
    });
    out["note"] = json!("Measure the same way every time (same phrase, same guitar, same method). Differences under about 1 dB are within the noise of separate takes. Raises past the cap still ask the player.");
    Ok(out)
}
