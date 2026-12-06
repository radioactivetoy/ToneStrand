//! Reading the control display types and building each model's parameters from `*.models`.

use super::*;

/// Built-in enum choices for common Helix 3.80 display types (used as a fallback
/// and merged with `HelixControls.json` when loaded from disk).
pub fn builtin_choices(display: &str) -> Vec<String> {
    let items: &[&str] = match display {
        "sync_note" => &[
            "1/1",
            "1/2 Dotted",
            "1/2",
            "1/2 Triplet",
            "1/4 Dotted",
            "1/4",
            "1/4 Triplet",
            "1/8 Dotted",
            "1/8",
            "1/8 Triplet",
            "1/16 Dotted",
            "1/16",
            "1/16 Triplet",
            "1/32 Dotted",
            "1/32",
            "1/32 Triplet",
            "1/64 Dotted",
            "1/64",
            "1/64 Triplet",
        ],
        "delay_mod_mode" => &["Off", "Chorus", "Vibrato"],
        "chorus_mode" => &["Chorus", "Vibrato"],
        "tremolo_mode" => &["Tremolo", "Vibrato"],
        "off_on" => &["Off", "On"],
        "OFF_ON" => &["OFF", "ON"],
        "comp_mode" => &["Compress", "Limit"],
        "comp_ratio" => &["2:1", "3:1", "4:1", "6:1", "10:1", "20:1"],
        "comp_ratio_3band" => &["2:1", "3:1", "4:1", "6:1", "10:1", "20:1", "Inf:1"],
        "mic" => &[
            "57 Dynamic",
            "409 Dynamic",
            "421 Dynamic",
            "30 Dynamic",
            "20 Dynamic",
            "121 Ribbon",
            "160 Ribbon",
            "4038 Ribbon",
            "414 Cond",
            "84 Cond",
            "67 Cond",
            "87 Cond",
            "47 Cond",
            "112 Dynamic",
            "12 Dynamic",
            "7 Dynamic",
        ],
        "cabMICir" => &[
            "57 Dynamic",
            "421 Dynamic",
            "7 Dynamic",
            "906 Dynamic",
            "30 Dynamic",
            "121 Ribbon",
            "160 Ribbon",
            "4038 Ribbon",
            "84 Ribbon",
            "414 Cond",
            "47 Cond FET",
            "67 Cond",
        ],
        "cabMICirBass" => &[
            "57 Dynamic",
            "421 Dynamic",
            "7 Dynamic",
            "88 Dynamic",
            "52 Dynamic",
            "112 Dynamic",
            "20 Dynamic",
            "12 Dynamic",
            "121 Ribbon",
            "4038 Ribbon",
            "414 Cond",
            "47 Cond FET",
        ],
        "lfo_shape" => &["Sawtooth Up", "Sawtooth Down", "Triangle", "Sine", "Square", "Exp Sine"],
        "lfo_shape_dualphaser" => &["Sine", "Square"],
        "wave_shape" => &["Saw Up", "Saw Down", "Triangle", "Sine", "Square", "Inverse Sine", "Random"],
        "wave_shape_panner" | "wave_shape_xenofuzz" => &["Triangle", "Sine", "Square"],
        "wave_shape_pattern_trem" => &["Saw Up", "Saw Down", "Triangle", "Sine", "Square"],
        "wave_shape_throbber" => &["Ramp Up", "Ramp Down", "Triangle", "Square"],
        "wave_synth" => &["Square", "PWM", "Ramp"],
        "crisscross_wave_shape" => &["Sine", "Triangle"],
        "sweep_shape" => &["Triangle", "Sine", "Square", "Saw Up", "Saw Down", "Random"],
        "delay_mode" => &["Delay", "Echo"],
        "delay_source" => &["Mono", "Stereo", "Left", "Right"],
        "delay_heads" => &["1 - -", "- 2 -", "- - 3", "1 2 -", "1 - 3", "- 2 3"],
        "heads12" => &["1-2 Off", "HD1 On", "1-2 On", "Swelled"],
        "heads34" => &["3-4 Off", "HD3 On", "3-4 On", "Multi"],
        "bbd_size" => &["1024", "2048", "4096", "8192"],
        "delay_bit_depth" => &["6", "8", "10", "12", "16", "24", "32", "Off"],
        "crisscross_bitdepth" => &["6 Bits", "8 Bits", "10 Bits", "12 Bits", "16 Bits", "24 Bits", "32 Bits", "Off"],
        "sample_rate" => &["8 kHz", "11.025 kHz", "12 kHz", "16 kHz", "22.05 kHz", "24 kHz", "32 kHz", "Off"],
        "dyn_type" => &["Ducking", "Gating"],
        "Shimmer_Mode" => &["Luster", "Sheen"],
        "dynamicAmbience_room_size" => &["8 m", "10 m", "12 m"],
        "room_size" => &["10 m", "20 m", "30 m"],
        "nonlinear_shape" => &["Linear", "Logarithmic", "Inverse Log", "Triangle", "Sine", "Cosine", "Square", "Random"],
        "rise_time" => &["Short", "Medium", "Long"],
        "ramp_time" => &["Slow", "Medium", "Fast"],
        "reel_inchespresec" => &["7.5 ips", "15 ips", "30 ips"],
        "VitalDist_Clipping" => &["Opamp", "Asymmetric", "Symmetric"],
        "clipping" => &["Up", "Center", "Down"],
        "clipping_dist" => &["Overdrive", "Boost", "Distortion"],
        "clipping_dist_xenofuzz" => &["Soft", "Hard"],
        "clipping_sym" => &["Symmetric", "Asymmetric"],
        "diode" => &["None", "Germanium", "Silicon", "LED"],
        "dist_version" => &["V2", "V4"],
        "gain_mod" => &["Normal", "Higher"],
        "ts_shape" => &["Normal", "Thick", "Thicker"],
        "voltage" => &["9V", "18V"],
        "filter_range" | "lo_high" | "low_peak_high_peak" => &["Low", "High"],
        "lo_med_high" => &["Low", "Medium", "High"],
        "mode_pass" => &["Low Pass", "Band Pass", "High Pass"],
        "GSG_Bright" => &["Off", "Bright 1", "Bright 2"],
        "GSG_Jazz_Rock" => &["Jazz", "Rock"],
        "GermanXtra_Bright" => &["Off", "B1", "B2"],
        "GermanXtra_Class" => &["A", "AB"],
        "GermanXtra_Style" | "dt_tubeconfig" => &["Triode", "Pentode"],
        "Tight_Big" => &["Tight", "Big"],
        "Tight_Medium_Loose" => &["Tight", "Medium", "Loose"],
        "amp_midfreq" => &["220 Hz", "800 Hz", "3000 Hz"],
        "amp_voice" => &["1", "2", "3", "4", "5"],
        "bright" => &["Off", "1", "2"],
        "attack" => &["Cut", "Flat", "Boost"],
        "stage" => &["4", "8", "12", "16"],
        "phase" => &["0", "90", "180"],
        "polarity" => &["Normal", "Inverted"],
        "cv_polarity" => &["Normal", "Invert"],
        "cv_delay" => &["x1", "x2", "x4"],
        "control_select" => &["LFO", "Envelope", "Manual"],
        "detector" => &["Separate", "Link"],
        "down_up" => &["Down", "Up"],
        "up_down" => &["Up", "Down"],
        "up_updown" => &["Up", "Up/Down"],
        "even_odd" => &["Even", "Odd"],
        "odd_even" => &["Odd", "Even"],
        "fast_slow" => &["Slow", "Fast"],
        "out_in" => &["Out", "In"],
        "single_dual" => &["Single", "Dual"],
        "stereo_classic" => &["True", "Classic"],
        "stereo_mode" => &["Mono", "Stereo"],
        "panstereoimager_mode" => &["Mono In", "Stereo In"],
        "pan_discrete" | "sswitch" => &["Left", "Center", "Right"],
        "shift_mode" => &["Up", "Down", "Stereo"],
        "scale_voice" => {
            &["Major", "Minor", "Major Pentatonic", "Minor Pentatonic", "Harmonic Minor", "Melodic Minor", "Whole Tone", "Diminished"]
        }
        "key_voice" => &["A", "A#", "B", "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#"],
        "note_pitch" => &["C", "C sharp", "D", "D sharp", "E", "F", "F sharp", "G", "G sharp", "A", "A sharp", "B"],
        "synthharmony_interval1" => &["-Major 6th", "-Minor 6th", "-4th", "-Major 3rd", "-Minor 3rd", "Minor 3rd", "Major 3rd", "5th"],
        "synthharmony_interval2" => &["-1 Octave", "-5th", "-4th", "-2nd", "Unison", "4th", "5th", "1 Octave", "2 Octaves"],
        "pitch_shift" => &[
            "-9th", "-8th", "-7th", "-6th", "-5th", "-4th", "-3rd", "-2nd", "Unison", "+2nd", "+3rd", "+4th", "+5th", "+6th", "+7th",
            "+8th", "+9th",
        ],
        "feedback_type" => &[
            "-Octave",
            "Unison",
            "+Octave",
            "+Octave & 5th",
            "+2 Octaves",
            "+5th",
            "+Maj 3rd",
            "+Min 3rd",
            "+4th",
            "-5th",
            "-4th",
            "Random",
        ],
        "feedbacker_dryctrl" => &["Off", "On", "Always"],
        "feedbacker_reference" => &["Lowest", "Loudest"],
        "feedbacker_retrigger" => &["---", "Trigger"],
        "poly_tracking" => &["X Fast", "Fast", "Stable", "X Stable"],
        "polysustain_operation" | "stutterEdit_Operation" => &["MuteAll", "DryKll", "Normal"],
        "polytwelvestring_plucktype" => &["Normal", "FingrPick 1", "FingrPick 2"],
        "poly_acoustic_sim" => &["Standard", "Jumbo", "Enhanced", "Piezo"],
        "poly_chorus_hicut" => &["1 kHz", "2 kHz", "5 kHz", "10 kHz", "Off"],
        "poly_chorus_lowcut" => &["Off", "20 Hz", "50 Hz", "100 Hz", "150 Hz", "200 Hz", "250 Hz", "300 Hz", "400 Hz"],
        "poly_shift_slicecurve" => &[
            "StartSlow5",
            "StartSlow4",
            "StartSlow3",
            "StartSlow2",
            "StartSlow1",
            "Linear",
            "EndSlow1",
            "EndSlow2",
            "EndSlow3",
            "EndSlow4",
            "EndSlow5",
        ],
        "stutterEdit_Mode" => &["Speed", "Pitch"],
        "stutterEdit_Reverse" => &["Forward", "Reverse", "Fwd/Rev"],
        "vowel_start" | "vowel_end" => &["A", "E", "I", "O", "U"],
        "volume_curve" => &["Linear", "Logarithmic"],
        "preamp_sensitivity" => &["Mic", "Line"],
        "horizon_gatemode" => &["Bass", "Guitar"],
        "horizon_gaterange" => &["Authentic", "Extended"],
        "horizon_attack" => &["1", "2", "3", "4", "5", "6"],
        "ashville_direction" => &["Forward", "Reverse"],
        "ashville_voice" => &["Bass", "Mid"],
        "condition" => &["Stable", "Critical", "Hazard"],
        "lo_mid_freq" => &["250 Hz", "500 Hz", "1 kHz"],
        "hi_mid_freq" => &["750 Hz", "1.5 kHz", "3 kHz"],
        "input_pad" => &["-10 dB", "0 dB", "10 dB"],
        _ => &[],
    };
    items.iter().map(|s| (*s).to_owned()).collect()
}

/// Resolve a `displayType` entry in `HelixControls.json` (following `"alias"` links).
fn resolve_control(controls: &Json, display: &str) -> (Vec<String>, DisplaySpec) {
    let mut choices = builtin_choices(display);
    let mut spec = DisplaySpec::default();
    let Some(map) = controls.as_object() else {
        apply_fallback_spec(display, &mut spec);
        return (choices, spec);
    };
    let mut chain: Vec<&serde_json::Map<String, Json>> = Vec::new();
    let mut cur_name = display.to_owned();
    for _ in 0..8 {
        let lookup = if !map.contains_key(&cur_name) && cur_name.starts_with("CabMicIr_") && cur_name.ends_with("_Position") {
            "CabMicIr_Position"
        } else {
            cur_name.as_str()
        };
        let Some(obj) = map.get(lookup).and_then(Json::as_object) else { break };
        chain.push(obj);
        match obj.get("alias").and_then(Json::as_str) {
            Some(a) => cur_name = a.to_owned(),
            None => break,
        }
    }
    if chain.is_empty() {
        apply_fallback_spec(display, &mut spec);
        return (choices, spec);
    }
    // Apply from base alias to child override.
    for obj in chain.into_iter().rev() {
        if let Some(s) = obj.get("dspToDisplayScale").and_then(Json::as_f64) {
            spec.scale = s;
        }
        if let Some(o) = obj.get("dspToDisplayIntegerOffset").and_then(Json::as_i64) {
            spec.int_offset = o;
        }
        if let Some(mn) = obj.get("minimumValue").and_then(Json::as_f64) {
            spec.min_val = Some(mn);
        }
        if let Some(mx) = obj.get("maximumValue").and_then(Json::as_f64) {
            spec.max_val = Some(mx);
        }
        if let Some(fu) = obj.get("formatUnits").and_then(Json::as_str) {
            spec.format_units = Some(fu.to_owned());
        }
        if let Some(ct) = obj.get("controlType").and_then(Json::as_str) {
            spec.segmented = ct == "segmented";
        }
        match obj.get("format") {
            Some(Json::String(f)) => {
                spec.format = Some(f.clone());
            }
            Some(Json::Array(arr)) => {
                if arr.first().is_some_and(Json::is_string) {
                    let list: Vec<String> = arr.iter().filter_map(Json::as_str).map(str::to_owned).collect();
                    if !list.iter().all(|s| s == "-") {
                        choices = list;
                    }
                } else if arr.first().is_some_and(Json::is_object) {
                    spec.pieces = arr
                        .iter()
                        .filter_map(Json::as_object)
                        .map(|p| DisplayPiece {
                            lower: num(p.get("lowerBound"), -1e9),
                            upper: num(p.get("upperBound"), 1e9),
                            mult: num(p.get("unitsMultiplier"), 1.0),
                            format: p.get("format").and_then(Json::as_str).map(str::to_owned),
                            format_units: p.get("formatUnits").and_then(Json::as_str).map(str::to_owned),
                        })
                        .collect();
                }
            }
            _ => {}
        }
    }
    (choices, spec)
}

fn apply_fallback_spec(display: &str, spec: &mut DisplaySpec) {
    match display {
        "generic_knob" | "phasing" => {
            spec.scale = 10.0;
            spec.format = Some("%.1f".into());
        }
        "percent" | "percent_braced" | "percent_feedback" | "variax_strlevel" => {
            spec.scale = 100.0;
            spec.format_units = Some("%.0f %%".into());
        }
        "percent_discrete" => {
            spec.scale = 100.0;
            spec.format_units = Some("%d %%".into());
        }
        "volume" | "volume_eq" | "volume_old" => {
            spec.format_units = Some("%+.1f dB".into());
        }
        "cab_mic_distance" => {
            spec.format_units = Some("%.2f \"".into());
        }
        "time_sec" => {
            spec.format = Some("%.1f sec".into());
        }
        "amp_fac_type" | "matchstick_tone" | "integer1-5" | "synth_preset" | "preamp_fac" | "channel" | "integer_slider_1based" => {
            spec.int_offset = 1;
        }
        _ => {}
    }
}

fn build_param(p: &serde_json::Map<String, Json>, controls: &Json, stereo_variant: bool) -> Option<Param> {
    if !stereo_variant && p.get("stereo-only").and_then(Json::as_bool).unwrap_or(false) {
        return None;
    }
    let id = p.get("symbolicID")?.as_str()?.to_owned();
    let name = p.get("name").and_then(Json::as_str).unwrap_or("").to_owned();
    let value_type = num(p.get("valueType"), 1.0) as i64;
    let display = if stereo_variant {
        p.get("displayType_stereo").and_then(Json::as_str).or_else(|| p.get("displayType").and_then(Json::as_str)).unwrap_or("").to_owned()
    } else {
        p.get("displayType").and_then(Json::as_str).unwrap_or("").to_owned()
    };
    let min = num(p.get("min"), 0.0);
    let max = if stereo_variant { num(p.get("max_stereo").or_else(|| p.get("max")), 1.0) } else { num(p.get("max"), 1.0) };
    let default = if stereo_variant { num(p.get("default_stereo").or_else(|| p.get("default")), 0.0) } else { num(p.get("default"), 0.0) };
    let (mut choices, spec) = resolve_control(controls, &display);
    if choices.is_empty() && value_type == 0 && spec.int_offset != 0 && max >= min && (max - min) <= 32.0 {
        let lo = min.round() as i64;
        let hi = max.round() as i64;
        choices = (lo..=hi).map(|v| format!("{}", v + spec.int_offset)).collect();
    }
    Some(Param { id, name, value_type, display, min, max, default, choices, spec })
}

/// Find every object that looks like a model (an id and a parameter list).
pub(super) fn collect_models(v: &Json, controls: &Json, out: &mut HashMap<String, ModelInfo>) {
    match v {
        Json::Array(items) => items.iter().for_each(|i| collect_models(i, controls, out)),
        Json::Object(o) => {
            if let (Some(Json::String(id)), Some(Json::Array(params))) = (o.get("symbolicID"), o.get("params")) {
                let mono_supported = o.get("mono").and_then(Json::as_bool).unwrap_or(true);
                let stereo_supported = o.get("stereo").and_then(Json::as_bool).unwrap_or(false);
                let mono_params: Vec<Param> =
                    params.iter().filter_map(|p| build_param(p.as_object()?, controls, !mono_supported && stereo_supported)).collect();
                let stereo_params: Vec<Param> = params.iter().filter_map(|p| build_param(p.as_object()?, controls, true)).collect();
                let base_info = ModelInfo {
                    name: o.get("name").and_then(Json::as_str).unwrap_or(id).to_owned(),
                    load: num(o.get("load"), 0.0),
                    load_stereo: num(o.get("load_stereo"), num(o.get("load"), 0.0)),
                    load_320: o.get("load_320").and_then(Json::as_f64),
                    params: mono_params,
                    cablink: o.get("cablink").and_then(Json::as_str).map(str::to_owned),
                    devices: o
                        .get("devices")
                        .and_then(Json::as_array)
                        .map(|a| a.iter().filter_map(|d| d.get("id").and_then(Json::as_i64)).collect())
                        .unwrap_or_default(),
                };
                if stereo_supported {
                    let mut st_info = base_info.clone();
                    st_info.params = stereo_params;
                    out.insert(format!("{id}Stereo"), st_info);
                }
                out.insert(id.clone(), base_info);
            }
            for (_, child) in o {
                if child.is_array() || child.is_object() {
                    collect_models(child, controls, out);
                }
            }
        }
        _ => {}
    }
}
