//! Facts about a model derived from its catalog entry: DSP cost, mic-ness, trails and the like.

use super::*;

impl Catalog {
    /// DSP cost of a model, in the catalog's own units.
    pub fn dsp_cost(&self, number: i64) -> f64 {
        let Some(sym) = self.symbol(number) else { return 0.0 };
        // Split and merge are routing: every pedal preset keeps both even when the path
        // isn't split, and counting them (the merge alone is listed at ~11) put presets
        // that run fine on the pedal over 100%.
        if sym.starts_with("HD2_AppDSPFlow") {
            return 0.0;
        }
        match self.info_for_symbol(sym) {
            // Current firmware (3.20 and later) runs these models (the IR blocks) at their newer cost.
            Some(ModelInfo { load_320: Some(l), .. }) => *l,
            Some(i) if sym.ends_with("Stereo") => i.load_stereo,
            Some(i) => i.load,
            None => 0.0,
        }
    }

    /// Whether a model is one of Line 6's "Poly" effects, of which a path runs at most one (Line 6's manual). HX Edit's
    /// files carry no flag for it, so this goes by HX Edit's own name: Poly Pitch, Poly Wham, Poly Bass Wham, Poly Capo,
    /// Poly Detune and Poly Sustain (both versions).
    pub fn is_poly(&self, number: i64) -> bool {
        self.symbol(number).and_then(|s| self.info_for_symbol(s)).is_some_and(|i| i.name.starts_with("Poly "))
    }

    /// Whether a .hlx model can run on a unit: effects limited to some units,
    /// and HX Effects, which has no amps, preamps or cabs.
    pub fn allowed_on(&self, model: &str, device: i64) -> bool {
        let Some(info) = self.info_for_symbol(model) else { return true };
        if !info.devices.is_empty() && !info.devices.contains(&device) {
            return false;
        }
        if device == 2162693 {
            let cat = self.category_of_symbol(model).map(|c| c.0).unwrap_or_default();
            let amp_or_cab = matches!(cat.as_str(), "Amp" | "Amp+Cab" | "Preamp" | "Cab");
            if amp_or_cab || model.starts_with("HD2_Amp") || model.starts_with("HD2_Cab") || model.starts_with("HD2_Preamp") {
                return false;
            }
        }
        true
    }

    /// The model's parameters in the pedal's own order (impulse data excluded).
    pub fn wire_params(&self, number: i64) -> Vec<String> {
        self.sym
            .get(usize::try_from(number).unwrap_or(usize::MAX))
            .map(|s| s.params.iter().filter(|p| p.as_str() != "IrData").cloned().collect())
            .unwrap_or_default()
    }

    fn param_meta(&self, number: i64, id: &str) -> Option<Param> {
        self.info(number)?.params.iter().find(|p| p.id == id).cloned()
    }

    /// The value a model keeps after the parameters `Helix.sym` lists, when it has one: a single cab's Mic or a delay's or
    /// reverb's Trails. (value index, id like `@trails`, value type, default).
    pub fn hidden_value(&self, number: i64) -> Option<(usize, String, i64, f64)> {
        let index = self.wire_params(number).len();
        let meta = self.param(number, index).1?;
        meta.id.starts_with('@').then(|| (index, meta.id.clone(), meta.value_type, meta.default))
    }

    /// Category name as HX Edit's catalog gives it ("Distortion", "Amp", "Cab"...).
    pub fn category_name(&self, number: i64) -> String {
        self.category(number).map(|c| c.0).unwrap_or_default()
    }

    /// The model id a .hlx file uses: the symbol without its Mono/Stereo ending.
    pub fn hlx_model(&self, number: i64) -> Option<(String, bool)> {
        let sym = self.symbol(number)?;
        Some((base_id(sym).to_owned(), sym.ends_with("Stereo")))
    }

    /// The pedal's number for a .hlx `@model`, honouring `@stereo`.
    pub fn number_for_hlx(&self, model: &str, stereo: bool) -> Option<i64> {
        let (first, second) = if stereo { ("Stereo", "Mono") } else { ("Mono", "Stereo") };
        [format!("{model}{first}"), model.to_owned(), format!("{model}{second}")]
            .iter()
            .find_map(|s| self.sym_index.get(s))
            .map(|i| *i as i64)
    }

    /// Each parameter with its type (0 whole number, 1 decimal, 2 on/off) and
    /// default, in the pedal's order.
    pub fn default_values(&self, number: i64) -> Vec<(String, i64, f64)> {
        self.wire_params(number)
            .into_iter()
            .map(|id| {
                let m = self.param_meta(number, &id);
                let vt = m.as_ref().map(|m| m.value_type).unwrap_or(1);
                let d = m.as_ref().map(|m| m.default).unwrap_or(0.0);
                (id, vt, d)
            })
            .collect()
    }

    /// The "kind" number the pedal keeps with a block (field 9), by category.
    pub fn kind_code(&self, number: i64) -> i64 {
        let Some(sym) = self.symbol(number) else { return 1 };
        let base = base_id(sym);
        let fixed: &[(&str, i64)] = &[
            ("HD2_SendMono1", 25),
            ("HD2_SendMono2", 26),
            ("HD2_FXLoopMono2", 10),
            ("HD2_FXLoopMono1", 9),
            ("HD2_FXLoopStereo1_2", 13),
            ("HD2_SendStereo1_2", 29),
            ("HD2_ReturnMono1", 2),
            ("HD2_ReturnMono2", 3),
            ("HD2_ReturnStereo1_2", 6),
            ("HD2_ImpulseResponse2048", 20),
        ];
        if let Some((_, k)) = fixed.iter().find(|(s, _)| *s == sym || *s == base) {
            return *k;
        }
        if sym.starts_with("HD2_Cab") {
            return if sym.starts_with("HD2_CabMicIr") { 31 } else { 15 };
        }
        match self.category_name(number).as_str() {
            "Delay" | "Reverb" => 8,
            "IR" => 19,
            "Amp" | "Amp+Cab" | "Preamp" => 17,
            "Looper" => 22,
            _ => 1,
        }
    }

    /// The kind number for a block carrying an amp (or a cab) together with a cab.
    pub fn paired_kind(&self, first: i64, cab: i64) -> i64 {
        let mic = |n: i64| self.symbol(n).is_some_and(|s| s.starts_with("HD2_CabMicIr"));
        let first_is_cab = self.symbol(first).is_some_and(|s| s.starts_with("HD2_Cab"));
        match (first_is_cab, mic(first), mic(cab)) {
            (false, _, true) => 33,
            (false, _, false) => 18,
            (true, true, true) => 32,
            _ => 16,
        }
    }
}
