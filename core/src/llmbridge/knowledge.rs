//! What the LLM may learn about the pedal's effects: real gear names, descriptions, usage, and knob ranges.
//! All of it comes from the effects list the app already loads (see `catalog`) and the descriptions the app already
//! shows; nothing is fetched from the network and nothing from the person's files is read.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Deserialize;
use serde_json::{json, Value};

use crate::catalog::{format_value, Catalog, Param};
use crate::realnames;

use super::limits::level_like;

const DESCRIPTIONS: &str = include_str!("../../../assets/models/models.json");
const GUIDE: &str = include_str!("../../data/tone_guide.md");

#[derive(Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
struct Info {
    based_on: Option<String>,
    description: Option<String>,
    notable_users: Option<String>,
}

#[derive(Deserialize)]
struct File {
    models: HashMap<String, Info>,
}

fn descriptions() -> &'static HashMap<String, Info> {
    static T: OnceLock<HashMap<String, Info>> = OnceLock::new();
    T.get_or_init(|| serde_json::from_str::<File>(DESCRIPTIONS).map(|f| f.models).unwrap_or_default())
}

fn info_for(symbol: &str) -> Info {
    let t = descriptions();
    let mut s = symbol;
    for _ in 0..3 {
        if let Some(i) = t.get(s) {
            return i.clone();
        }
        match s.strip_suffix("Mono").or_else(|| s.strip_suffix("Stereo")).or_else(|| s.strip_suffix("WithPan")) {
            Some(n) => s = n,
            None => break,
        }
    }
    Info::default()
}

/// Sections of the tone guide whose heading or text mentions the topic (all of it for no topic).
pub fn tone_guide(topic: Option<&str>) -> String {
    let Some(t) = topic.map(str::to_lowercase).filter(|t| !t.is_empty()) else { return GUIDE.to_owned() };
    let mut out = Vec::new();
    for section in GUIDE.split("\n## ") {
        if section.to_lowercase().contains(&t) {
            out.push(if section.starts_with('#') { section.to_owned() } else { format!("## {section}") });
        }
    }
    if out.is_empty() {
        format!("No section mentions '{t}'. Sections: block order, fixing a problem, pick attack, ambient, style reference points, snapshots, level staging.")
    } else {
        out.join("\n")
    }
}

/// One effect offered to the person: its number, display name, category and sub-group.
pub struct Offered {
    pub number: i64,
    pub name: String,
    pub category: String,
    pub sub: String,
}

/// Every effect the picker would offer (the same list the person sees), for this unit.
pub fn offered(cat: &Catalog, unit: i64) -> Vec<Offered> {
    let mut out = Vec::new();
    for g in cat.picker_groups() {
        for m in &g.models {
            let allowed = cat.symbol(m.number).is_none_or(|s| cat.allowed_on(s, unit));
            // Routing, loops and the looper are not for an LLM to place; IR and NAM blocks need files the LLM cannot
            // choose (and NAM captures never go to a pedal without the NAM firmware, AGENTS.md rule 1).
            let off_limits = ["Send", "Return", "Looper", "Split", "Join", "Merge", "Input", "Output", "Impulse", "NAM"]
                .iter()
                .any(|k| g.category.contains(k))
                || cat.nam_number() == Some(m.number);
            if allowed && !off_limits {
                out.push(Offered { number: m.number, name: m.name.clone(), category: g.category.clone(), sub: g.sub.clone() });
            }
        }
    }
    out
}

/// Find an effect by its name (as `search_effects` gives it), the real gear's name or its symbol.
/// `want_cab`: only cabs; `want_amp`: not cabs. Amp+Cab entries resolve to the amp.
pub fn resolve_model(cat: &Catalog, unit: i64, name: &str, cabs: bool) -> Result<i64, String> {
    let want = name.trim().to_lowercase();
    let list: Vec<Offered> =
        offered(cat, unit).into_iter().filter(|o| (o.category.contains("Cab") && !o.category.contains("Amp")) == cabs).collect();
    let symbol_hit = cat.number_of_symbol(name.trim()).filter(|n| list.iter().any(|o| o.number == *n));
    if let Some(n) = symbol_hit {
        return Ok(n);
    }
    let named = |o: &Offered| o.name.to_lowercase() == want || realnames::real(&o.name).is_some_and(|r| r.to_lowercase() == want);
    if let Some(o) = list.iter().find(|o| named(o)) {
        return Ok(o.number);
    }
    let mut part: Vec<&Offered> = list.iter().filter(|o| o.name.to_lowercase().contains(&want)).collect();
    part.dedup_by_key(|o| o.number);
    match part.len() {
        1 => Ok(part[0].number),
        0 => Err(format!(
            "no {} named '{name}' on this unit; use search_effects to find the exact name",
            if cabs { "cab" } else { "effect" }
        )),
        _ => {
            let names: Vec<String> = part.iter().take(8).map(|o| o.name.clone()).collect();
            Err(format!("'{name}' matches several effects ({}); use the exact name", names.join(", ")))
        }
    }
}

fn dsp_percent(cat: &Catalog, number: i64) -> f64 {
    (cat.dsp_cost(number) / crate::catalog::DSP_BUDGET * 100.0 * 10.0).round() / 10.0
}

/// The unit a preset is made for and its limits, as the LLM needs them: what fits, how many effects, how many
/// footswitches and snapshots. Every effect the tools offer is already limited to this unit.
pub fn unit_json(unit: i64) -> Value {
    let fam = crate::snapshots::family_of_device(unit);
    let name = crate::snapshots::UNITS.iter().find(|(n, _)| *n == unit).map_or("unit", |(_, n)| *n);
    json!({
        "name": name,
        "dsp_paths": fam.paths,
        "max_effects_in_total": fam.max_blocks,
        "positions_per_path_on_one_lane": fam.positions,
        "parallel_lanes_per_path": fam.lanes,
        "footswitches_for_effects": fam.fs_count,
        "snapshots": fam.snapshot_count,
        "expression_pedals": fam.exp_count,
        "command_center_switches": fam.cc_switches,
        "fx_loops": fam.fx_loops,
        "notes": format!("You are making this preset for the {name}. Only effects that run on it are offered, and a change that goes past these limits (effects, DSP) is refused. Do not rely on features of other units (more paths, parallel lanes, more footswitches or snapshots)."),
    })
}

/// Search by words across name, real gear, category, the gear it is based on and its description.
pub fn search(cat: &Catalog, unit: i64, query: &str, category: Option<&str>, limit: usize) -> Value {
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_owned).collect();
    let want_cat = category.map(str::to_lowercase);
    let mut hits: Vec<(i32, Value)> = Vec::new();
    for o in offered(cat, unit) {
        if want_cat.as_ref().is_some_and(|c| !o.category.to_lowercase().contains(c.as_str())) {
            continue;
        }
        let sym = cat.symbol(o.number).unwrap_or("");
        let info = info_for(sym);
        let real = realnames::real(&o.name).unwrap_or_default();
        let name_part = format!("{} {} {}", o.name, real, o.category).to_lowercase();
        let deep = format!(
            "{} {} {} {}",
            name_part,
            o.sub,
            info.based_on.clone().unwrap_or_default(),
            info.description.clone().unwrap_or_default()
        )
        .to_lowercase();
        // A word in the name, real gear or category counts most, one in the description counts too. An effect needs at
        // least one word, and those with more rank first (so "ambient reverb" finds reverbs).
        let in_name = words.iter().filter(|w| name_part.contains(w.as_str())).count() as i32;
        let in_text = words.iter().filter(|w| deep.contains(w.as_str())).count() as i32;
        if !words.is_empty() && in_text == 0 {
            continue;
        }
        let score = in_name * 3 + in_text * 2 + i32::from(words.is_empty());
        let mut e =
            json!({"name": o.name, "category": o.category, "sub_group": o.sub, "dsp_percent_of_a_path": dsp_percent(cat, o.number)});
        if !real.is_empty() {
            e["real_gear"] = json!(real);
        }
        if let Some(b) = &info.based_on {
            e["based_on"] = json!(b);
        }
        hits.push((score, e));
    }
    hits.sort_by_key(|(s, _)| -s);
    let total = hits.len();
    let shown: Vec<Value> = hits.into_iter().take(limit).map(|(_, e)| e).collect();
    json!({"for_unit": crate::snapshots::UNITS.iter().find(|(n, _)| *n == unit).map_or("unit", |(_, n)| *n), "matches": shown, "total_matches": total, "tip": "Use describe_effect for knobs and usage. Names are exact; pass them as 'model'."})
}

/// A knob as the LLM sees it.
pub fn param_json(p: &Param, index: usize) -> Value {
    let mut e = json!({"name": p.name, "id": p.id, "index": index, "min": p.min, "max": p.max, "default": p.default,
        "shown_at_min": format_value(Some(p), p.min), "shown_at_max": format_value(Some(p), p.max), "shown_at_default": format_value(Some(p), p.default)});
    e["kind"] = json!(match p.value_type {
        2 => "switch (0 or 1)",
        0 if !p.choices.is_empty() => "choice (whole number)",
        0 => "whole number",
        _ => "decimal",
    });
    if !p.choices.is_empty() {
        e["choices"] = json!(p.choices);
    }
    if level_like(p) {
        e["affects_loudness"] = json!(true);
    }
    e
}

pub fn describe(cat: &Catalog, unit: i64, name: &str) -> Result<Value, String> {
    let number = resolve_model(cat, unit, name, false).or_else(|e| resolve_model(cat, unit, name, true).map_err(|_| e))?;
    let sym = cat.symbol(number).unwrap_or("").to_owned();
    let model_name = cat.model_name(number);
    let info = info_for(&sym);
    let ids = cat.wire_params(number);
    let params: Vec<Value> = ids
        .iter()
        .enumerate()
        .filter_map(|(i, id)| cat.info(number)?.params.iter().find(|p| &p.id == id).map(|p| param_json(p, i)))
        .collect();
    let category = cat.category_name(number);
    let mut e = json!({"name": model_name, "category": category, "dsp_percent_of_a_path": dsp_percent(cat, number), "knobs": params});
    if let Some(r) = realnames::real(&model_name) {
        e["real_gear"] = json!(r);
    }
    if let Some(v) = info.based_on {
        e["based_on"] = json!(v);
    }
    if let Some(v) = info.description {
        e["description"] = json!(v);
    }
    if let Some(v) = info.notable_users {
        e["notable_users"] = json!(v);
    }
    if let Some(cab) = cat.paired_cab(number) {
        e["pairs_with_cab"] = json!(cat.model_name(cab));
        let cab_params: Vec<Value> = cat
            .wire_params(cab)
            .iter()
            .enumerate()
            .filter_map(|(i, id)| cat.info(cab)?.params.iter().find(|p| &p.id == id).map(|p| param_json(p, i)))
            .collect();
        e["cab_knobs"] = json!(cab_params);
    }
    Ok(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cat() -> Catalog {
        Catalog::load(&crate::catalog::test_support::mini_hx_edit_dir()).unwrap()
    }

    #[test]
    fn search_finds_by_name_and_category() {
        let c = cat();
        let r = search(&c, 2162694, "delay", None, 10);
        assert!(r["total_matches"].as_u64().unwrap() >= 1);
        let r = search(&c, 2162694, "", Some("amp"), 10);
        assert_eq!(r["matches"][0]["name"], "Test Amp");
    }

    #[test]
    fn a_search_with_a_word_nothing_has_still_finds_the_rest() {
        let c = cat();
        let r = search(&c, 2162694, "ambient amp", None, 10);
        assert_eq!(r["matches"][0]["name"], "Test Amp");
        let none = search(&c, 2162694, "zzzz", None, 10);
        assert_eq!(none["total_matches"], 0);
    }

    #[test]
    fn describe_lists_knobs_with_ranges_and_cab() {
        let c = cat();
        let d = describe(&c, 2162694, "Test Amp").unwrap();
        assert_eq!(d["knobs"][0]["name"], "Drive");
        assert_eq!(d["knobs"][0]["affects_loudness"], true);
        assert_eq!(d["pairs_with_cab"], "Test Cab");
        assert!(describe(&c, 2162694, "Nonexistent").is_err());
    }

    #[test]
    fn a_name_that_matches_nothing_says_how_to_find_it() {
        let c = cat();
        let e = resolve_model(&c, 2162694, "Zzz", false).unwrap_err();
        assert!(e.contains("search_effects"));
    }

    #[test]
    fn cabs_and_effects_are_kept_apart() {
        let c = cat();
        assert!(resolve_model(&c, 2162694, "Test Cab", false).is_err());
        assert!(resolve_model(&c, 2162694, "Test Cab", true).is_ok());
    }

    #[test]
    fn the_guide_can_be_filtered_by_topic() {
        assert!(tone_guide(None).contains("Block order"));
        assert!(tone_guide(Some("muddy")).contains("Muddy"));
        assert!(tone_guide(Some("zzzz")).starts_with("No section"));
    }
}
