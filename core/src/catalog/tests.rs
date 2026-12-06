//! Catalog tests.

use super::*;

#[cfg(test)]
mod version_tests {
    use super::version::{is_version, version_key};

    #[test]
    fn versions_sort_as_numbers() {
        let mut v = vec!["3.100", "3.82", "3.9", "4.0", "3.9.1"];
        v.sort_by_key(|n| version_key(n));
        assert_eq!(v, ["3.9", "3.9.1", "3.82", "3.100", "4.0"]);
    }

    #[test]
    fn only_dotted_numbers_are_versions() {
        for ok in ["3.82", "4", "3.9.1"] {
            assert!(is_version(ok), "{ok}");
        }
        for bad in ["", ".", "3.", ".3", "3..8", "../x", "3.8a", "3*8", "3.8 ", "v3.8"] {
            assert!(!is_version(bad), "{bad:?}");
        }
    }
}

#[cfg(test)]
mod mic_tests {
    use super::*;

    /// A single cab's value after the five that `Helix.sym` lists is its Mic (a choice of 16), not an unnamed "Setting 6".
    #[test]
    fn a_single_cabs_sixth_value_is_the_mic() {
        let Some(cat) = find_dir(None).and_then(|p| Catalog::load(&p).ok()) else { return }; // needs HX Edit's files
        let Some(n) = cat.number_of_symbol("HD2_Cab1x12FieldCoil") else { return };
        assert_eq!(cat.param(n, 4).0, "Level");
        let (name, meta) = cat.param(n, 5);
        assert_eq!(name, "Mic");
        let m = meta.expect("the Mic has a description");
        assert_eq!((m.min, m.max), (0.0, 15.0));
        assert_eq!(cat.param(n, 6).0, "Setting 7", "nothing after the Mic is named");
    }
}

#[cfg(test)]
mod trails_tests {
    use super::*;

    /// A mono Simple Delay keeps its Trails as a seventh value, after the six `Helix.sym` lists.
    #[test]
    fn a_delays_seventh_value_is_trails() {
        let Some(cat) = find_dir(None).and_then(|p| Catalog::load(&p).ok()) else { return }; // needs HX Edit's files
        let Some(n) = cat.number_of_symbol("HD2_DelaySimpleDelayMono") else { return };
        assert_eq!(cat.param(n, 5).0, "Tempo Sync");
        let (name, meta) = cat.param(n, 6);
        assert_eq!(name, "Trails");
        assert_eq!(meta.map(|m| m.value_type), Some(2), "an on/off switch");
    }
}

#[cfg(test)]
mod trails_everywhere_tests {
    use super::*;

    /// Every model HX Edit gives a Trails (delays, reverbs, loops) names the value after its listed parameters "Trails", as an
    /// on/off switch, and every cab with a Mic names it "Mic". (The pedal was only seen storing it for a mono Simple Delay.)
    #[test]
    fn every_model_with_trails_or_a_mic_names_its_extra_value() {
        let Some(cat) = find_dir(None).and_then(|p| Catalog::load(&p).ok()) else { return }; // needs HX Edit's files
        let (mut trails, mut mics) = (0, 0);
        for n in 0..cat.sym.len() as i64 {
            let Some(info) = cat.symbol(n).and_then(|s| cat.info_for_symbol(s)) else { continue };
            let extra = cat.sym[n as usize].params.len();
            let (name, meta) = cat.param(n, extra);
            if info.params.iter().any(|p| p.id == "@mic") {
                assert_eq!(name, "Mic", "{}", cat.symbol(n).unwrap_or(""));
                mics += 1;
            } else if info.params.iter().any(|p| p.id == "@trails") {
                assert_eq!(name, "Trails", "{}", cat.symbol(n).unwrap_or(""));
                assert_eq!(meta.map(|m| m.value_type), Some(2), "{}", cat.symbol(n).unwrap_or(""));
                trails += 1;
            }
        }
        assert!(trails > 50 && mics > 20, "{trails} models with Trails, {mics} with a Mic");
    }
}

#[cfg(test)]
mod colour_tests {
    use super::*;

    #[test]
    fn colour_from_reads_hex() {
        assert_eq!(colour_from("0x8899aa"), Rgb(0x88, 0x99, 0xaa));
        assert_eq!(colour_from("nonsense"), colour_from("0x8899aa"));
    }
}

#[cfg(test)]
mod builtin_tests {
    use super::*;

    #[test]
    fn choose_prefers_newer_builtin() {
        assert_eq!(choose(Some(900), Some(950)), Pick::Builtin);
        assert_eq!(choose(Some(950), Some(950)), Pick::Local);
        assert_eq!(choose(Some(990), Some(950)), Pick::Local);
    }

    #[test]
    fn choose_falls_back_when_folder_missing() {
        assert_eq!(choose(None, Some(950)), Pick::Builtin);
        assert_eq!(choose(Some(900), None), Pick::Local);
        assert_eq!(choose(None, None), Pick::None);
    }

    #[test]
    fn builtin_catalog_loads() {
        let (version, bytes) = builtin().expect("catalogs/ has at least one version");
        assert!(!version.is_empty());
        let cat = Catalog::from_pack(bytes).unwrap();
        assert!(cat.model_count() > 100);
    }

    #[test]
    fn load_best_with_no_local_folder_uses_builtin_and_names_its_version() {
        let cat = best_of(None).expect("built-in list");
        let (version, _) = builtin().unwrap();
        assert_eq!(cat.source(), &CatalogSource::Builtin { hx_edit_version: version.to_owned() });
    }
}

#[cfg(test)]
mod parse_shown_tests {
    use super::*;

    fn param(display: &str, min: f64, max: f64, spec: DisplaySpec) -> Param {
        Param { id: "x".into(), name: "X".into(), value_type: 1, display: display.into(), min, max, default: min, choices: vec![], spec }
    }

    fn round_trips(m: &Param) {
        for v in [m.min, (m.min + m.max) / 2.0, m.max] {
            let shown = format_value(Some(m), v);
            let back = parse_shown(Some(m), &shown).unwrap_or_else(|| panic!("{shown:?} did not parse"));
            // Within what the display rounds to: re-formatting gives the same text.
            assert_eq!(format_value(Some(m), back), shown, "{shown:?}: {v} -> {back}");
        }
    }

    #[test]
    fn typed_values_are_in_the_shown_units() {
        let knob = param("generic_knob", 0.0, 1.0, DisplaySpec::default());
        assert_eq!(parse_shown(Some(&knob), "5"), Some(0.5));
        assert_eq!(parse_shown(Some(&knob), "2,5"), Some(0.25));
        assert_eq!(parse_shown(Some(&knob), "garbage"), None);
        assert_eq!(parse_shown(Some(&knob), ""), None);
        assert_eq!(parse_shown(None, "3.25"), Some(3.25));
        round_trips(&knob);

        let linear = param(
            "x",
            0.0,
            1.0,
            DisplaySpec { min_val: Some(-12.0), max_val: Some(12.0), format_units: Some("%+.1f dB".into()), ..Default::default() },
        );
        assert_eq!(parse_shown(Some(&linear), "-12 dB"), Some(0.0));
        round_trips(&linear);

        let scaled = param("x", 0.0, 100.0, DisplaySpec { scale: 0.5, int_offset: 10, format: Some("%.1f".into()), ..Default::default() });
        assert_eq!(parse_shown(Some(&scaled), "35"), Some(50.0));
        round_trips(&scaled);

        let pieces = param(
            "x",
            0.0,
            1.0,
            DisplaySpec {
                min_val: Some(0.0),
                max_val: Some(1000.0),
                pieces: vec![
                    DisplayPiece { lower: 0.0, upper: 1.0, mult: 1000.0, format: None, format_units: Some("%.0f ms".into()) },
                    DisplayPiece { lower: 1.0, upper: 1000.0, mult: 0.001, format: None, format_units: Some("%.2f s".into()) },
                ],
                ..Default::default()
            },
        );
        round_trips(&pieces);

        let word = param(
            "x",
            0.0,
            1.0,
            DisplaySpec {
                min_val: Some(0.0),
                max_val: Some(10.0),
                pieces: vec![
                    DisplayPiece { lower: 0.0, upper: 0.0, mult: 1.0, format: None, format_units: Some("Center".into()) },
                    DisplayPiece { lower: 0.0, upper: 10.0, mult: 1.0, format: Some("%.1f".into()), format_units: None },
                ],
                ..Default::default()
            },
        );
        assert_eq!(parse_shown(Some(&word), "center"), Some(0.0));
        assert_eq!(parse_shown(Some(&word), "5"), Some(0.5));
    }

    #[test]
    fn review_cases() {
        // No meta: egui's strict number parse.
        assert_eq!(parse_shown(None, " 2.5 "), Some(2.5));
        assert_eq!(parse_shown(None, "2.5 dB"), None);
        // Negative numbers, linear -12..12 dB.
        let linear = param("x", 0.0, 1.0, DisplaySpec { min_val: Some(-12.0), max_val: Some(12.0), ..Default::default() });
        assert_eq!(parse_shown(Some(&linear), "-6"), Some(0.25));
        assert_eq!(parse_shown(Some(&linear), "-99"), Some(0.0), "clamped");
        // Pan: bare numbers follow the sign.
        let pan = param("pan", 0.0, 1.0, DisplaySpec::default());
        assert_eq!(parse_shown(Some(&pan), "30"), Some(0.65));
        assert_eq!(parse_shown(Some(&pan), "-30"), Some(0.35));
        assert_eq!(parse_shown(Some(&pan), "0"), Some(0.5));
        assert_eq!(parse_shown(Some(&pan), "c"), Some(0.5));
        assert_eq!(parse_shown(Some(&pan), "Left 30"), Some(0.35));
        assert_eq!(parse_shown(Some(&pan), "Right 100"), Some(1.0));
        // A degenerate range never produces a value outside it.
        let flat = param("x", 3.0, 3.0, DisplaySpec::default());
        assert_eq!(parse_shown(Some(&flat), "7"), Some(3.0));
        // "Off" is the param's own off value.
        let nam = param("nam_highcut", 0.0, 1.0, DisplaySpec::default());
        assert_eq!(parse_shown(Some(&nam), "Off"), Some(1.0));
        // A two-sided delay: the letter picks the side, not the unit.
        let d = param(
            "dualIR_time_ms",
            -0.05,
            0.05,
            DisplaySpec {
                scale: 1000.0,
                pieces: vec![
                    DisplayPiece { lower: -50.1, upper: -9.95, mult: -1.0, format: None, format_units: Some("A %.0f ms".into()) },
                    DisplayPiece { lower: 9.95, upper: 50.1, mult: 1.0, format: None, format_units: Some("B %.0f ms".into()) },
                ],
                ..Default::default()
            },
        );
        assert_eq!(parse_shown(Some(&d), "B 50 ms"), Some(0.05));
        assert_eq!(parse_shown(Some(&d), "A 50 ms"), Some(-0.05));
    }

    #[test]
    fn a_knob_step_is_one_shown_unit() {
        let near = |a: f64, b: f64| (a - b).abs() < b * 0.01;
        let step = |m: &Param, v: f64| shown_step(Some(m), v, m.min, m.max);

        // A delay time of up to 8 s: 1 ms below a second.
        let time = param("time_ms_0_8000", 0.0, 8.0, DisplaySpec::default());
        assert!(near(step(&time, 0.66), 0.001), "{}", step(&time, 0.66));
        assert!(near(step(&time, 8.0), 0.001), "from the top of the range: {}", step(&time, 8.0));

        // A mix or feedback of 0..1 shown as a percentage.
        let mix = param("percent", 0.0, 1.0, DisplaySpec { scale: 100.0, format_units: Some("%.0f %%".into()), ..Default::default() });
        for v in [0.0, 0.35, 1.0] {
            assert!(near(step(&mix, v), 0.01), "{v}: {}", step(&mix, v));
        }

        // A level in dB: tenths.
        let level = param("volume", -60.0, 12.0, DisplaySpec { format_units: Some("%+.1f dB".into()), ..Default::default() });
        assert!(near(step(&level, 1.3), 0.1), "{}", step(&level, 1.3));

        // At zero near the top of the range ("+0.0" and "-0.0" are shown differently) the step is still a tenth.
        let top = param("volume", -60.0, 6.0, DisplaySpec { format_units: Some("%+.1f dB".into()), ..Default::default() });
        assert!(near(step(&top, 0.0), 0.1), "{}", step(&top, 0.0));

        // Every notch changes what is shown: half way between two steps, and at the top of a range in kHz.
        for (m, v) in [(&level, -8.25), (&level, 5.25), (&param("frequency", 20.0, 2000.0, DisplaySpec::default()), 2000.0)] {
            for dir in [1.0, -1.0] {
                let next = step_value(Some(m), v, m.min, m.max, dir);
                if next > m.min && next < m.max {
                    assert_ne!(format_value(Some(m), next), format_value(Some(m), v), "{v} {dir}");
                }
            }
        }
        // Long ranges can be turned faster; short ones can't. Fast notches land on round numbers.
        assert!(long_range(Some(&time), 0.66, 0.0, 8.0));
        assert!(!long_range(Some(&mix), 0.5, 0.0, 1.0));
        assert!(near(fast_step_value(Some(&time), 0.663, 0.0, 8.0, 1.0, 20.0), 0.68));
        assert!(near(fast_step_value(Some(&time), 0.663, 0.0, 8.0, -1.0, 20.0), 0.64));
        assert!(near(fast_step_value(Some(&time), 0.663, 0.0, 8.0, 1.0, 1.0), 0.664));
        assert_eq!(fast_step_value(Some(&time), 7.999, 0.0, 8.0, 1.0, 20.0), 8.0);
        assert!(near(fast_step_value(Some(&time), 0.663, 0.0, 8.0, 1.0, 100.0), 0.8));
        assert!(near(fast_step_value(Some(&time), 0.8, 0.0, 8.0, 1.0, 100.0), 0.9));
        // A level has 660 steps of 0.1 dB: a spin moves 2 dB, not 10.
        let wide = param("volume", -60.0, 6.0, DisplaySpec { format_units: Some("%+.1f dB".into()), ..Default::default() });
        assert!((fast_step_value(Some(&wide), 0.0, -60.0, 6.0, -1.0, 100.0) + 2.0).abs() < 1e-6);

        // A long time is dragged a few milliseconds a point; a percentage as before.
        assert!(near(drag_speed(Some(&time), 0.66, 0.0, 8.0), 0.005));
        assert!(near(drag_speed(Some(&mix), 0.5, 0.0, 1.0), 0.005));

        // Nothing to go by: a hundredth of the range.
        assert_eq!(shown_step(None, 0.5, 0.0, 1.0), 0.01);
    }

    #[test]
    fn integer_parse_rounds_like_the_editor() {
        // The editor rounds what parse_shown returns, so an inexact float stores the nearer integer.
        let m = param("x", 0.0, 100.0, DisplaySpec { scale: 0.1, ..Default::default() });
        let v = parse_shown(Some(&m), "5.5").map(f64::round);
        assert_eq!(v, Some(55.0));
    }

    #[test]
    fn choice_labels_parse_to_their_value() {
        let mut m = param("x", 2.0, 4.0, DisplaySpec::default());
        m.value_type = 0;
        m.choices = vec!["Low".into(), "Mid".into(), "High".into()];
        assert_eq!(parse_shown(Some(&m), "mid"), Some(3.0));
        assert_eq!(parse_shown(Some(&m), " HIGH "), Some(4.0));
        round_trips(&m);
    }

    /// Across the built-in list, what `format_value` shows parses back to something that shows the same.
    #[test]
    fn every_builtin_param_round_trips() {
        let (_, bytes) = builtin().expect("built-in list");
        let cat = Catalog::from_pack(bytes).unwrap();
        let (mut n, mut offset, mut bad) = (0, 0, Vec::new());
        for info in cat.models.values() {
            for m in &info.params {
                n += 1;
                if m.spec.int_offset != 0 {
                    offset += 1;
                }
                for v in [m.min, (m.min + m.max) / 2.0, m.max] {
                    let shown = format_value(Some(m), v);
                    match parse_shown(Some(m), &shown) {
                        Some(b) if format_value(Some(m), b) == shown => {}
                        other => bad.push(format!("{}.{} {v}: {shown:?} -> {other:?}", info.name, m.id)),
                    }
                }
            }
        }
        eprintln!("params {n}, with int_offset != 0: {offset}, not round-tripping: {}", bad.len());
        for b in bad.iter().take(25) {
            eprintln!("  {b}");
        }
        assert!(bad.is_empty(), "{} of {n} params do not round-trip", bad.len());
    }
}

#[cfg(test)]
mod issue1_tests {
    use super::test_support::mini_hx_edit_dir;
    use super::*;

    fn mini() -> Catalog {
        Catalog::load(&mini_hx_edit_dir()).unwrap()
    }

    #[test]
    fn an_ir_block_costs_its_current_firmware_load() {
        let cat = mini();
        let ir = cat.number_of_symbol("TS_TestIR").unwrap();
        assert_eq!(cat.info_for_symbol("TS_TestIR").unwrap().load, 7.0, "the old figure is kept");
        assert_eq!(cat.dsp_cost(ir), 2.5);
        let amp = cat.number_of_symbol("TS_TestAmp").unwrap();
        assert_eq!(cat.dsp_cost(amp), 12.5, "models without load_320 keep their load");
    }

    #[test]
    fn the_real_ir_blocks_cost_2_50() {
        for cat in [load_builtin(), find_dir(None).and_then(|d| Catalog::load(&d).ok())].into_iter().flatten() {
            for sym in ["HD2_ImpulseResponse1024Mono", "HD2_ImpulseResponse2048Mono"] {
                let n = cat.number_of_symbol(sym).expect(sym);
                assert_eq!(cat.dsp_cost(n), 2.5, "{sym}");
            }
        }
    }

    #[test]
    fn a_pack_keeps_load_320() {
        let a = mini();
        let b = Catalog::from_pack(&a.to_pack().unwrap()).unwrap();
        assert_eq!(b.info_for_symbol("TS_TestIR").unwrap().load_320, Some(2.5));
        assert_eq!(b.info_for_symbol("TS_TestAmp").unwrap().load_320, None);
        assert_eq!(a.models, b.models);
    }

    #[test]
    fn a_model_without_load_320_reads_from_an_older_pack() {
        let json = r#"{"name":"X","load":3.0,"load_stereo":4.0,"params":[],"cablink":null,"devices":[]}"#;
        let m: ModelInfo = serde_json::from_str(json).unwrap();
        assert_eq!(m.load_320, None);
        assert!(!serde_json::to_string(&m).unwrap().contains("load_320"), "not written when absent");
    }

    #[test]
    fn hidden_models_are_not_offered_but_still_known() {
        let cat = mini();
        let old = cat.number_of_symbol("TS_OldDelay").unwrap();
        assert!(cat.groups.iter().all(|g| g.models.iter().all(|m| m.number != old)), "not in the picker");
        assert!(cat.groups.iter().any(|g| g.models.iter().any(|m| m.name.starts_with("Test Delay"))), "its neighbours still are");
        assert_eq!(cat.model_name(old), "Old Delay", "a preset using it still shows its name");
        assert_eq!(cat.param(old, 0).0, "Time", "and its knobs");
        assert_eq!(cat.category(old).map(|c| c.0), Some("Delay".to_owned()));
        assert!(is_hidden(&serde_json::json!({"hidden": "true"})));
        assert!(!is_hidden(&serde_json::json!({"hidden": false})));
        assert!(!is_hidden(&serde_json::json!({})));
    }

    #[test]
    fn hx_edits_hidden_duplicates_are_listed_once() {
        let Some(cat) = find_dir(None).and_then(|d| Catalog::load(&d).ok()).or_else(load_builtin) else { return };
        for name in ["Poly Sustain", "Glitch Delay"] {
            let n = cat.groups.iter().flat_map(|g| &g.models).filter(|m| m.name == name).count();
            assert_eq!(n, 1, "{name}");
        }
    }

    #[test]
    fn poly_effects_go_by_name() {
        let cat = mini();
        assert!(cat.is_poly(cat.number_of_symbol("TS_PolyThing").unwrap()));
        assert!(!cat.is_poly(cat.number_of_symbol("TS_TestDelayStereo").unwrap()));
        assert!(!cat.is_poly(999));
    }

    #[test]
    fn the_real_poly_effects() {
        let Some(cat) = load_builtin() else { return };
        let mut names: Vec<String> = (0..cat.sym.len() as i64)
            .filter(|n| cat.is_poly(*n))
            .filter_map(|n| cat.symbol(n).and_then(|s| cat.info_for_symbol(s)).map(|i| i.name.clone()))
            .collect();
        names.sort();
        names.dedup();
        assert_eq!(names, ["Poly Bass Wham", "Poly Capo", "Poly Detune", "Poly Pitch", "Poly Sustain", "Poly Wham"]);
    }
}
