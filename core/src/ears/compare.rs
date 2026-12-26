//! What changed between two takes of the player's riff, from their answers (numbers only): so the assistant sees what its
//! last edit did, apart from how the player happened to play. Pure functions on the answer JSON, easy to test.

use serde_json::{json, Map, Value};

/// Curve bands that moved less than this (dB) are not listed.
const CURVE_MOVE_DB: f64 = 1.5;

fn num(v: &Value, path: &str) -> Option<f64> {
    v.pointer(path).and_then(Value::as_f64)
}

fn r1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// `now` minus `prev` at `path`, when both have it.
fn diff(prev: &Value, now: &Value, path: &str) -> Option<f64> {
    Some(r1(num(now, path)? - num(prev, path)?))
}

/// The answer's own words: what changed since `prev` (an earlier `played` answer) in `now`.
pub fn compare_takes(prev: &Value, now: &Value, seconds_ago: u64) -> Value {
    let mut out = Map::new();
    out.insert("previous_take_seconds_ago".into(), seconds_ago.into());
    let mut put = |key: &str, v: Option<f64>| {
        if let Some(v) = v {
            out.insert(key.into(), v.into());
        }
    };
    put("loudness_vs_dry_change_lu", diff(prev, now, "/loudness_vs_dry_lu"));
    put("loudness_change_lu", diff(prev, now, "/heard/lufs"));
    put("brightness_change_hz", diff(prev, now, "/heard/brightness_hz").map(f64::round));
    put("crest_change_db", diff(prev, now, "/extras/dynamics/crest_db"));
    put("level_spread_change_db", diff(prev, now, "/extras/dynamics/level_spread_db"));
    put("added_energy_share_change_points", diff(prev, now, "/extras/distortion/added_energy_share_pct"));
    // Noise only counts when both takes had a pause to measure it in.
    if prev.pointer("/extras/noise/silence_found") == Some(&Value::Bool(true))
        && now.pointer("/extras/noise/silence_found") == Some(&Value::Bool(true))
    {
        put("noise_change_db", diff(prev, now, "/extras/noise/quietest_dbfs"));
    }
    // The curve is relative to its loudest band, so this is a change of shape, not of level.
    let curve = |v: &Value| -> Vec<(f64, f64)> {
        v.pointer("/heard/curve")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|p| Some((p["hz"].as_f64()?, p["db"].as_f64()?))).collect())
            .unwrap_or_default()
    };
    let (cp, cn) = (curve(prev), curve(now));
    let moved: Vec<Value> = cn
        .iter()
        .filter_map(|(hz, db)| {
            let before = cp.iter().find(|(h, _)| h == hz)?.1;
            ((db - before).abs() >= CURVE_MOVE_DB).then(|| json!({"hz": hz, "change_db": r1(db - before)}))
        })
        .collect();
    out.insert("curve_shape_changes".into(), moved.into());
    let state = |v: &Value| {
        v.get("pedal").filter(|p| p["known"] == true).map(|p| json!({"preset": p["preset"], "slot": p["slot"], "snapshot": p["snapshot"]}))
    };
    let (sp, sn) = (state(prev), state(now));
    out.insert(
        "same_preset_and_snapshot".into(),
        match (&sp, &sn) {
            (Some(a), Some(b)) => (a == b).into(),
            _ => Value::Null,
        },
    );
    if sp != sn {
        out.insert("previous_preset_and_snapshot".into(), sp.unwrap_or(Value::Null));
    }
    out.insert(
        "note".into(),
        "Compare loudness_vs_dry_change_lu (the preset's own change) rather than loudness_change_lu (it also includes how hard the player played; under about 3 dB is unreliable). Curve changes are of shape, relative to the loudest band. If the preset or snapshot differ, the changes are between those, not from one edit."
            .into(),
    );
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take(lufs: f64, vs_dry: f64, db_1k: f64, snap: i64) -> Value {
        json!({"loudness_vs_dry_lu": vs_dry, "heard": {"lufs": lufs, "brightness_hz": 500.0,
            "curve": [{"hz": 250.0, "db": 0.0}, {"hz": 1000.0, "db": db_1k}, {"hz": 4000.0, "db": -10.0}]},
            "extras": {"dynamics": {"crest_db": 14.0, "level_spread_db": 12.0}, "noise": {"silence_found": false, "quietest_dbfs": -60.0}},
            "pedal": {"known": true, "preset": "Plexi", "slot": "01A", "snapshot": snap}})
    }

    #[test]
    fn it_reports_what_moved_and_what_did_not_and_whether_the_preset_changed() {
        let c = compare_takes(&take(-24.0, 20.0, -6.0, 1), &take(-21.0, 23.5, -2.0, 1), 40);
        assert_eq!(c["loudness_vs_dry_change_lu"], 3.5);
        assert_eq!(c["loudness_change_lu"], 3.0);
        assert_eq!(c["same_preset_and_snapshot"], true);
        let moved = c["curve_shape_changes"].as_array().unwrap();
        assert_eq!(moved.len(), 1, "{moved:?}");
        assert_eq!((moved[0]["hz"].as_f64(), moved[0]["change_db"].as_f64()), (Some(1000.0), Some(4.0)));
        assert!(c.get("noise_change_db").is_none(), "no pause in either take, so no noise comparison");
        let c = compare_takes(&take(-24.0, 20.0, -6.0, 1), &take(-24.0, 20.0, -6.0, 2), 5);
        assert_eq!(c["same_preset_and_snapshot"], false);
        assert_eq!(c["previous_preset_and_snapshot"]["snapshot"], 1);
    }
}
