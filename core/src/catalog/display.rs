//! Showing and typing parameter values: printf patterns, steps, drag speed, parsing what was typed.

use super::*;

fn c_printf(pattern: &str, val: f64) -> String {
    let clean = pattern.replace("%%", "\x01");
    if !clean.contains('%') {
        return clean.replace('\x01', "%");
    }
    type Format = fn(f64) -> String;
    let specs: &[(&str, Format)] = &[
        ("%+.0f", |x| format!("{x:+.0}")),
        ("%+.1f", |x| format!("{x:+.1}")),
        ("%+.2f", |x| format!("{x:+.2}")),
        ("%.0f", |x| format!("{x:.0}")),
        ("%.1f", |x| format!("{x:.1}")),
        ("%.2f", |x| format!("{x:.2}")),
        ("%.3f", |x| format!("{x:.3}")),
        ("%f", |x| format!("{x:.1}")),
        ("%+d", |x| format!("{:+}", x.round() as i64)),
        ("%03d", |x| format!("{:03}", x.round() as i64)),
        ("%d", |x| format!("{}", x.round() as i64)),
    ];
    for (tok, f) in specs {
        if let Some(pos) = clean.find(tok) {
            let mut out = String::new();
            out.push_str(&clean[..pos]);
            out.push_str(&f(val));
            out.push_str(&clean[pos + tok.len()..]);
            return out.replace('\x01', "%");
        }
    }
    clean.replace('\x01', "%")
}

/// A number as shown (or typed): "Left 30" is -30, "1.2 kHz" is 1.2 with a ×1000 unit,
/// "Center" is 0. Returns the bare number and the unit's multiplier, if it says one.
fn shown_number(s: &str) -> Option<(f64, Option<f64>)> {
    let l = s.trim().to_lowercase();
    if matches!(l.as_str(), "center" | "centre" | "c") {
        return Some((0.0, None));
    }
    let chars: Vec<char> = l.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next_digit = chars.get(i + 1).is_some_and(|n| n.is_ascii_digit() || *n == '.');
        if c.is_ascii_digit() || (c == '.' && next_digit) || ((c == '-' || c == '+') && next_digit) {
            break;
        }
        i += 1;
    }
    if i >= chars.len() {
        return None;
    }
    let mut j = i + 1;
    while j < chars.len() && (chars[j].is_ascii_digit() || chars[j] == '.') {
        j += 1;
    }
    let mut n: f64 = chars[i..j].iter().collect::<String>().parse().ok()?;
    let rest: String = chars[j..].iter().collect::<String>().trim().to_owned();
    if l.starts_with("left") || (l.starts_with('l') && !l[1..].starts_with(|c: char| c.is_alphabetic())) {
        n = -n.abs();
    }
    let unit = if rest.starts_with("khz") || rest == "k" {
        Some(1000.0)
    } else if rest.starts_with("hz") || rest.starts_with("ms") {
        Some(1.0)
    } else if rest == "s" || rest == "sec" {
        Some(1000.0)
    } else {
        None
    };
    Some((n, unit))
}

/// The value between `lo` and `hi` that shows as close as possible to what the person typed
/// ("12", "-3.5 dB", "1.2k", "Left 20", "Off"), searched over the shown values themselves.
pub fn parse_typed(meta: Option<&Param>, typed: &str, lo: f64, hi: f64) -> Option<f64> {
    let typed = typed.trim();
    if typed.is_empty() {
        return None;
    }
    if meta.is_none() || hi <= lo {
        return shown_number(typed).map(|(n, u)| (n * u.unwrap_or(1.0)).clamp(lo.min(hi), hi.max(lo)));
    }
    const N: usize = 4000;
    let raw_at = |k: usize| lo + (hi - lo) * k as f64 / N as f64;
    let want = shown_number(typed);
    let word = typed.to_lowercase();
    let errs: Vec<f64> = (0..=N)
        .map(|k| {
            let shown = format_value(meta, raw_at(k));
            match (&want, shown_number(&shown)) {
                (Some((n, Some(u))), Some((dn, du))) => (n * u - dn * du.unwrap_or(1.0)).abs(),
                (Some((n, None)), Some((dn, du))) => (n - dn).abs().min((n - dn * du.unwrap_or(1.0)).abs()),
                (None, _) if shown.to_lowercase().starts_with(&word) => 0.0,
                _ => f64::INFINITY,
            }
        })
        .collect();
    let (best, min) = errs.iter().enumerate().fold((0, f64::INFINITY), |a, (k, e)| if *e < a.1 { (k, *e) } else { a });
    if !min.is_finite() {
        return None;
    }
    // Several values show the same; take the middle of that run.
    let (mut a, mut b) = (best, best);
    while a > 0 && errs[a - 1] <= min + 1e-9 {
        a -= 1;
    }
    while b < N && errs[b + 1] <= min + 1e-9 {
        b += 1;
    }
    Some(raw_at((a + b) / 2))
}

/// How far a knob moves in one step at `v`: as far as it takes for the shown text to change once (1 ms, 1%,
/// 0.1 dB...). `lo..hi` is the knob's range. A hundredth of the range where the text gives nothing to go by
/// (a word over a wide stretch, such as "Off").
pub fn shown_step(meta: Option<&Param>, v: f64, lo: f64, hi: f64) -> f64 {
    let span = hi - lo;
    let coarse = span / 100.0;
    if span <= 0.0 || meta.is_none() {
        return coarse.max(0.0);
    }
    // Look upwards, or downwards near the top.
    let dir = if v + span / 10.0 <= hi { 1.0 } else { -1.0 };
    // The first value past `from` that is shown differently, within a tenth of the range.
    let change = |from: f64| {
        let shown = format_value(meta, from);
        let differs = |d: f64| format_value(meta, from + dir * d) != shown;
        let (mut same, mut far) = (0.0, span * 1e-7);
        while !differs(far) {
            if far > span / 10.0 {
                return None;
            }
            same = far;
            far *= 2.0;
        }
        for _ in 0..40 {
            let mid = (same + far) / 2.0;
            if differs(mid) {
                far = mid;
            } else {
                same = mid;
            }
        }
        Some(from + dir * far)
    };
    let Some(first) = change(v) else { return coarse };
    let Some(second) = change(first) else { return coarse };
    let Some(third) = change(second) else { return coarse };
    // Changes are one shown unit apart, except across zero, where "+0.0" turns "-0.0" half way: take the
    // wider of two gaps. Then drop the noise of the search.
    let step = (second - first).abs().max((third - second).abs());
    let unit = 10f64.powf(step.log10().floor() - 3.0);
    let step = (step / unit).round() * unit;
    if step > 0.0 && step <= span / 10.0 {
        step
    } else {
        coarse
    }
}

/// One notch of the wheel (`dir` 1 or -1) from `v`: the next round value that is shown differently.
pub fn step_value(meta: Option<&Param>, v: f64, lo: f64, hi: f64, dir: f64) -> f64 {
    let step = shown_step(meta, v, lo, hi);
    if step <= 0.0 {
        return v;
    }
    let shown = format_value(meta, v);
    let mut next = ((v / step).round() + dir) * step;
    // A value half way between two steps, or a word over a stretch of the range: go on until the text changes.
    for _ in 0..20 {
        if meta.is_none() || next <= lo || next >= hi || format_value(meta, next) != shown {
            break;
        }
        next += dir * step;
    }
    next.clamp(lo, hi)
}

/// Whether a knob has so many steps (a delay time, a frequency, a level in dB) that it should move faster
/// the faster it is turned.
pub fn long_range(meta: Option<&Param>, v: f64, lo: f64, hi: f64) -> bool {
    let step = shown_step(meta, v, lo, hi);
    meta.is_some() && step > 0.0 && (hi - lo) / step > 200.5
}

/// A notch that counts as `times` steps (see [`step_value`] for one), landing on a round number of them.
/// No notch goes more than a twentieth of the range, so a level or a frequency leaps less than a delay time.
pub fn fast_step_value(meta: Option<&Param>, v: f64, lo: f64, hi: f64, dir: f64, times: f64) -> f64 {
    let step = shown_step(meta, v, lo, hi);
    let most = if step > 0.0 { (hi - lo) / step / 20.0 } else { 1.0 };
    // The largest of these that is asked for and allowed.
    let times = [100.0, 50.0, 20.0, 10.0, 5.0, 2.0].into_iter().find(|t| *t <= times && *t <= most + 0.5).unwrap_or(1.0);
    if times <= 1.0 {
        return step_value(meta, v, lo, hi, dir);
    }
    let big = step * times;
    let mut next = ((v / big).round() + dir) * big;
    if (next - v) * dir <= 0.0 {
        next += dir * big;
    }
    next.clamp(lo, hi)
}

/// How far a number moves for each point it is dragged: its range in 200 points, but no more than a few
/// steps a point, so that a long delay time doesn't leap.
pub fn drag_speed(meta: Option<&Param>, v: f64, lo: f64, hi: f64) -> f64 {
    let whole = (hi - lo).max(0.0) / 200.0;
    match meta {
        Some(_) => whole.min(shown_step(meta, v, lo, hi) * 5.0),
        None => whole,
    }
}

/// How to show a value, from the parameter's display type (`HelixControls.json` + fallbacks).
pub fn format_value(meta: Option<&Param>, v: f64) -> String {
    let Some(m) = meta else { return format!("{v:.2}") };
    if let Some(lbl) = m.choice_label(v.round() as i64) {
        return lbl.to_owned();
    }
    let spec = &m.spec;
    let dv = match (spec.min_val, spec.max_val) {
        (Some(lo_v), Some(hi_v)) if m.max > m.min => lo_v + ((v - m.min) / (m.max - m.min)) * (hi_v - lo_v),
        _ => v * spec.scale + (spec.int_offset as f64),
    };
    if !spec.pieces.is_empty() {
        let piece = spec
            .pieces
            .iter()
            // From each range's lower bound up to (not including) its upper one, as HX Edit
            // shows them: a cab mic's Position reads "Center" at 0 and "Edge" at 10.0.
            .find(|p| dv >= p.lower && dv < p.upper)
            .or_else(|| spec.pieces.iter().rev().find(|p| dv >= p.lower && dv <= p.upper))
            .or_else(|| if dv < spec.pieces[0].lower { spec.pieces.first() } else { spec.pieces.last() });
        if let Some(p) = piece {
            let shown = dv * p.mult;
            let pat = p.format_units.as_deref().or(p.format.as_deref()).unwrap_or("%.1f");
            return c_printf(pat, shown);
        }
    }
    if let Some(pat) = spec.format_units.as_deref().or(spec.format.as_deref()) {
        return c_printf(pat, dv);
    }
    match m.display.as_str() {
        // The NAM A2 Lite block (optional firmware).
        "nam_input" => format!("{:+.1} dB", (v - 0.5) * 40.0),
        "nam_band" => format!("{:+.1} dB", (v - 0.5) * 24.0),
        "nam_output" => format!("{:.1}", v * 10.0),
        "nam_slot" => {
            let slot = v.trunc() as i64;
            if (1..=128).contains(&slot) {
                match crate::nam::ir_name(slot) {
                    Some(n) => format!("{slot} · {n}"),
                    None => format!("IR slot {slot}"),
                }
            } else {
                "<EMPTY>".into()
            }
        }
        "nam_midfreq" => {
            if v >= 1000.0 {
                format!("{:.2} kHz", v / 1000.0)
            } else {
                format!("{v:.0} Hz")
            }
        }
        "nam_highcut" if v >= 0.995 => "Off".into(),
        "nam_highcut" => format!("{:.1}", v * 10.0),
        "generic_knob" | "raw_knob" if m.max <= 1.0 && m.min >= 0.0 => format!("{:.1}", v * 10.0),
        "percent" | "percent_braced" if m.max <= 1.0 => format!("{:.0}%", v * 100.0),
        "volume" | "volume_eq" => format!("{v:+.1} dB"),
        "pan" | "split_balance" => {
            if (v - 0.5).abs() < 0.005 {
                "Center".into()
            } else if v < 0.5 {
                format!("Left {:.0}", (0.5 - v) * 200.0)
            } else {
                format!("Right {:.0}", (v - 0.5) * 200.0)
            }
        }
        d if d.contains("low_cut") && v <= 20.0 => "Off".into(),
        d if d.contains("high_cut") && v >= 20000.1 => "Off".into(),
        d if d.contains("freq") || d.contains("cut") => {
            if v >= 1000.0 {
                format!("{:.1} kHz", v / 1000.0)
            } else {
                format!("{v:.0} Hz")
            }
        }
        d if d.contains("time_ms") || d == "comp_attack" || d == "comp_release" => {
            let ms = if m.max <= 10.0 { v * 1000.0 } else { v };
            if ms < 10.0 {
                format!("{ms:.1} ms")
            } else if ms >= 1000.0 {
                format!("{:.3} s", ms / 1000.0)
            } else {
                format!("{ms:.0} ms")
            }
        }
        _ if m.value_type == 0 => format!("{:.0}", dv),
        _ => format!("{dv:.2}"),
    }
}

/// The first number in `text` (sign, decimal point or decimal comma allowed) and what follows it.
fn first_number(text: &str) -> Option<(f64, String)> {
    let cs: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        let starts = c.is_ascii_digit()
            || ((c == '-' || c == '+' || c == '.' || c == ',' || c == '\u{2212}')
                && cs.get(i + 1).is_some_and(|n| {
                    n.is_ascii_digit() || ((*n == '.' || *n == ',') && cs.get(i + 2).is_some_and(|d| d.is_ascii_digit()))
                }));
        if starts {
            let mut s = String::new();
            let mut j = i;
            let mut dot = false;
            while j < cs.len() {
                let d = cs[j];
                if d.is_ascii_digit() {
                    s.push(d);
                } else if (j == i) && (d == '-' || d == '+' || d == '\u{2212}') {
                    s.push(if d == '+' { '+' } else { '-' });
                } else if (d == '.' || d == ',') && !dot {
                    dot = true;
                    s.push('.');
                } else {
                    break;
                }
                j += 1;
            }
            if let Ok(v) = s.parse::<f64>() {
                return Some((v, cs[j..].iter().collect::<String>().trim().to_owned()));
            }
        }
        i += 1;
    }
    None
}

/// The raw value behind a displayed-by-the-spec value `dv` (the inverse of `format_value`'s outer mapping).
fn raw_from_dv(m: &Param, dv: f64) -> f64 {
    let spec = &m.spec;
    match (spec.min_val, spec.max_val) {
        (Some(lo_v), Some(hi_v)) if m.max > m.min => {
            if (hi_v - lo_v).abs() < f64::EPSILON {
                m.min
            } else {
                m.min + (dv - lo_v) / (hi_v - lo_v) * (m.max - m.min)
            }
        }
        _ => {
            if spec.scale == 0.0 {
                dv
            } else {
                (dv - spec.int_offset as f64) / spec.scale
            }
        }
    }
}

/// What a person typed for a knob (in the units `format_value` shows) as the raw value, or `None` when it is not a value.
/// The inverse of [`format_value`].
pub fn parse_shown(meta: Option<&Param>, text: &str) -> Option<f64> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let Some(m) = meta else { return text.parse::<f64>().ok() };
    let clamp = |v: f64| v.clamp(m.min.min(m.max), m.min.max(m.max));
    let lower = text.to_lowercase();
    if !m.choices.is_empty() {
        let base = if m.value_type == 2 { 0 } else { m.min.round() as i64 };
        if let Some(i) = m.choices.iter().position(|c| c.trim().to_lowercase() == lower) {
            return Some((base + i as i64) as f64);
        }
    }
    let spec = &m.spec;
    // A piece shown as a word ("Center"): the one whose label at its lower bound matches.
    for p in &spec.pieces {
        let pat = p.format_units.as_deref().or(p.format.as_deref()).unwrap_or("%.1f");
        if c_printf(pat, p.lower * p.mult).trim().to_lowercase() == lower {
            return Some(clamp(raw_from_dv(m, p.lower)));
        }
    }
    let Some((n, rest)) = first_number(text) else {
        // Words only: the few labels the display rules print ("Off", "Center").
        let d = m.display.as_str();
        return match lower.as_str() {
            "off" if d == "nam_highcut" => Some(1.0),
            "off" if d.contains("low_cut") => Some(m.min),
            "off" if d.contains("high_cut") => Some(m.max),
            "c" | "center" if d == "pan" || d == "split_balance" => Some(0.5),
            _ => None,
        };
    };
    let unit = rest.to_lowercase();
    if !spec.pieces.is_empty() {
        let shown = |p: &DisplayPiece| (p.lower * p.mult, p.upper * p.mult);
        // Ranges in different units overlap (500 ms, 1.5 s): the typed unit picks the piece, else the first.
        let words_of = |p: &DisplayPiece| {
            let pat = p.format_units.as_deref().or(p.format.as_deref()).unwrap_or("").replace("%%", "\x01");
            let start = pat.find('%').unwrap_or(0);
            let end = pat.rfind(['f', 'd']).map_or(pat.len(), |i| i + 1);
            let tidy = |s: &str| s.trim().replace('\x01', "%").to_lowercase();
            (tidy(&pat[..start]), tidy(pat.get(end..).unwrap_or("")))
        };
        let in_range = |p: &&DisplayPiece| {
            let (a, b) = shown(p);
            n >= a.min(b) && n <= a.max(b)
        };
        let by_unit = |p: &&DisplayPiece| {
            let (pre, suf) = words_of(p);
            if pre.is_empty() {
                !suf.is_empty() && unit.starts_with(&suf)
            } else {
                lower.starts_with(&pre)
            }
        };
        let inside = spec.pieces.iter().filter(in_range).find(by_unit).or_else(|| spec.pieces.iter().find(in_range));
        let piece = inside.or_else(|| {
            spec.pieces.iter().min_by(|x, y| {
                let d = |p: &DisplayPiece| {
                    let (a, b) = shown(p);
                    if n < a.min(b) {
                        a.min(b) - n
                    } else {
                        n - a.max(b)
                    }
                };
                d(x).total_cmp(&d(y))
            })
        })?;
        let dv = if piece.mult == 0.0 { n } else { n / piece.mult };
        return Some(clamp(raw_from_dv(m, dv)));
    }
    if spec.format_units.is_some() || spec.format.is_some() {
        return Some(clamp(raw_from_dv(m, n)));
    }
    let khz = unit.starts_with("khz") || unit.starts_with('k');
    let v = match m.display.as_str() {
        "nam_input" => n / 40.0 + 0.5,
        "nam_band" => n / 24.0 + 0.5,
        "nam_output" => n / 10.0,
        "nam_highcut" => n / 10.0,
        "nam_midfreq" => {
            if khz {
                n * 1000.0
            } else {
                n
            }
        }
        "generic_knob" | "raw_knob" if m.max <= 1.0 && m.min >= 0.0 => n / 10.0,
        "percent" | "percent_braced" if m.max <= 1.0 => n / 100.0,
        "volume" | "volume_eq" => n,
        "pan" | "split_balance" => {
            // "Left 30" / "Right 30"; a bare number is Right when positive, Left when negative.
            if lower.starts_with('l') {
                0.5 - n.abs() / 200.0
            } else if lower.starts_with('r') {
                0.5 + n.abs() / 200.0
            } else {
                0.5 + n / 200.0
            }
        }
        d if d.contains("freq") || d.contains("cut") => {
            if khz {
                n * 1000.0
            } else {
                n
            }
        }
        d if d.contains("time_ms") || d == "comp_attack" || d == "comp_release" => {
            let ms = if unit.starts_with("ms") || !unit.starts_with('s') { n } else { n * 1000.0 };
            if m.max <= 10.0 {
                ms / 1000.0
            } else {
                ms
            }
        }
        _ => return Some(clamp(raw_from_dv(m, n))),
    };
    Some(clamp(v))
}

#[cfg(test)]
mod format_pattern_tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Every distinct `format` / `format_units` string of the built-in list, from the parameters and their pieces.
    fn builtin_patterns() -> (Catalog, BTreeSet<String>) {
        let (_, bytes) = builtin().expect("built-in list");
        let cat = Catalog::from_pack(bytes).unwrap();
        let mut set = BTreeSet::new();
        for info in cat.models.values() {
            for m in &info.params {
                let s = &m.spec;
                set.extend(s.format.iter().chain(&s.format_units).cloned());
                for p in &s.pieces {
                    set.extend(p.format.iter().chain(&p.format_units).cloned());
                }
            }
        }
        (cat, set)
    }

    #[test]
    fn every_builtin_format_pattern_formats_a_sample_without_panicking() {
        let (_, patterns) = builtin_patterns();
        assert!(!patterns.is_empty());
        let samples = [f64::NEG_INFINITY, -20000.5, -12.0, -0.5, 0.0, 0.004, 0.5, 1.0, 2.5, 99.99, 20000.7, f64::INFINITY, f64::NAN];
        let mut unsupported = Vec::new();
        for pat in &patterns {
            // Only literal percent signs (%%) may be left once the one conversion is replaced.
            let literal = pat.matches("%%").count();
            for v in samples {
                let out = c_printf(pat, v);
                if out.matches('%').count() != literal {
                    unsupported.push(format!("{pat:?} at {v}: {out:?}"));
                    break;
                }
            }
        }
        eprintln!("{} distinct patterns: {patterns:?}", patterns.len());
        assert!(unsupported.is_empty(), "patterns c_printf leaves unconverted: {unsupported:#?}");
    }

    #[test]
    fn c_printf_converts_each_supported_conversion_and_keeps_literal_percents() {
        assert_eq!(c_printf("%+.1f dB", 3.0), "+3.0 dB");
        assert_eq!(c_printf("%+.1f dB", -3.04), "-3.0 dB");
        assert_eq!(c_printf("%.0f%%", 49.6), "50%");
        assert_eq!(c_printf("%03d", 7.0), "007");
        assert_eq!(c_printf("%+d", 2.4), "+2");
        assert_eq!(c_printf("%d Hz", 440.4), "440 Hz");
        assert_eq!(c_printf("%.3f s", 1.0), "1.000 s");
        assert_eq!(c_printf("%f", 1.25), "1.2");
        assert_eq!(c_printf("Off", 5.0), "Off");
        assert_eq!(c_printf("100%%", 5.0), "100%");
    }

    /// What `format_value` shows parses back to a raw value that shows the same text, for every parameter of the
    /// built-in list that is shown with a pattern and is not a choice list. (`every_builtin_param_round_trips` checks the
    /// ends and the middle show the same text; this walks the whole range.)
    #[test]
    fn numeric_patterns_round_trip_to_the_same_text() {
        let (cat, _) = builtin_patterns();
        let (mut n, mut bad) = (0, Vec::new());
        for info in cat.models.values() {
            for m in &info.params {
                let s = &m.spec;
                let patterned = s.format.is_some() || s.format_units.is_some() || !s.pieces.is_empty();
                if !patterned || !m.choices.is_empty() || m.max <= m.min {
                    continue;
                }
                for k in 0..=20 {
                    let v = m.min + (m.max - m.min) * f64::from(k) / 20.0;
                    let shown = format_value(Some(m), v);
                    n += 1;
                    let Some(back) = parse_shown(Some(m), &shown) else {
                        bad.push(format!("{}.{} {v}: {shown:?} does not parse", info.name, m.id));
                        continue;
                    };
                    // The parsed value shows the same text (it may differ from v by what a whole-number display rounds away).
                    let again = format_value(Some(m), back);
                    // (At the edge between two pieces the same number may be worded two ways: "10.0 ms" and "10 ms".)
                    let same_number = || shown_number(&again).map(|x| x.0) == shown_number(&shown).map(|x| x.0);
                    if again != shown && !same_number() {
                        bad.push(format!("{}.{} {v}: {shown:?} -> {back} -> {again:?}", info.name, m.id));
                    }
                }
            }
        }
        eprintln!("checked {n} shown values, {} not round-tripping", bad.len());
        for b in bad.iter().take(25) {
            eprintln!("  {b}");
        }
        assert!(n > 100 && bad.is_empty(), "{} of {n} values do not round-trip", bad.len());
    }
}
