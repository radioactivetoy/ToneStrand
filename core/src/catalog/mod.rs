//! The effect catalog: model names, categories and knob names and ranges.
//!
//! These are read at start-up from the person's own HX Edit installation
//! (Line 6's files stay where they are; nothing is copied into this app):
//! - `Helix.sym`: every model symbol in the pedal's numbering (position = the
//!   model number the pedal stores), with its parameters in the pedal's order.
//! - `*.models`: each model's display name and its parameters' names, types,
//!   ranges and how to show them.
//! - `HX_ModelCatalog.json`: categories, their colours and sub-groups, for the
//!   model picker.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value as Json;

mod controls;
mod display;
mod facts;
mod pack;
pub use controls::builtin_choices;
use controls::collect_models;
pub use display::{drag_speed, fast_step_value, format_value, long_range, parse_shown, parse_typed, shown_step, step_value};
pub use pack::{read_pack_meta, PackMeta, PACK_FORMAT};
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
#[cfg(test)]
mod tests;
pub mod version;

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DisplayPiece {
    pub lower: f64,
    pub upper: f64,
    pub mult: f64,
    pub format: Option<String>,
    pub format_units: Option<String>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DisplaySpec {
    pub scale: f64,
    pub int_offset: i64,
    pub min_val: Option<f64>,
    pub max_val: Option<f64>,
    pub format: Option<String>,
    pub format_units: Option<String>,
    pub pieces: Vec<DisplayPiece>,
    /// HX Edit shows it as a few fixed choices (its "segmented" control), e.g. a mic Angle of 0° or 45°.
    pub segmented: bool,
}

impl Default for DisplaySpec {
    fn default() -> Self {
        Self {
            scale: 1.0,
            int_offset: 0,
            min_val: None,
            max_val: None,
            format: None,
            format_units: None,
            pieces: Vec::new(),
            segmented: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Param {
    pub id: String,
    pub name: String,
    /// 0 whole number / choice, 1 decimal, 2 on/off.
    pub value_type: i64,
    pub display: String,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    /// Explanatory labels for discrete/enum parameters (indexed from `min as i64`).
    pub choices: Vec<String>,
    /// How continuous values are scaled and formatted for display.
    pub spec: DisplaySpec,
}

impl Param {
    /// Label for an integer or boolean choice value, if this parameter is an enum.
    pub fn choice_label(&self, val: i64) -> Option<&str> {
        if self.choices.is_empty() {
            return None;
        }
        let base = if self.value_type == 2 { 0 } else { self.min.round() as i64 };
        let idx = (val - base).clamp(0, self.choices.len() as i64 - 1) as usize;
        self.choices.get(idx).map(String::as_str)
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ModelInfo {
    pub name: String,
    /// DSP cost of the mono (or only) version, and of the stereo one.
    pub load: f64,
    pub load_stereo: f64,
    /// The cost on firmware 3.20 and later, for the models HX Edit gives one (the IR blocks: `load_320` in `fixed.models`,
    /// 2.50 where `load` says 7 or 13). Read from HX Edit's own file, not measured on a pedal. Absent in older packs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_320: Option<f64>,
    pub params: Vec<Param>,
    pub cablink: Option<String>,
    /// Units the model is limited to (empty: every unit).
    pub devices: Vec<i64>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SymEntry {
    pub symbol: String,
    pub params: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PickModel {
    pub name: String,
    pub number: i64,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PickGroup {
    pub category: String,
    pub sub: String,
    pub colour: Rgb,
    pub models: Vec<PickModel>,
}

/// Where a catalog came from.
#[derive(Clone, Debug, PartialEq)]
pub enum CatalogSource {
    /// Read from an HX Edit installation's resource folder.
    HxEdit(PathBuf),
    /// Read from a pack made on a computer with HX Edit (the Android app's built-in list).
    Builtin { hx_edit_version: String },
}

pub struct Catalog {
    source: CatalogSource,
    pub sym: Vec<SymEntry>,
    sym_index: HashMap<String, usize>,
    models: HashMap<String, ModelInfo>,
    /// Base model id -> (category name, colour).
    category: HashMap<String, (String, Rgb)>,
    pub groups: Vec<PickGroup>,
    /// The NAM A2 Lite block's look (name, knobs), shown in place of the mono
    /// Xenomorph Fuzz when that optional firmware is turned on.
    nam_info: Option<ModelInfo>,
}

/// Knob ranges and displays for the NAM A2 Lite block, over the stock ones it reuses.
fn nam_param(p: &Param) -> Param {
    let mut q = p.clone();
    if let Some((_, n)) = crate::nam::KNOBS.iter().find(|(id, _)| *id == p.id) {
        q.name = (*n).to_owned();
    }
    q.spec = DisplaySpec::default();
    q.choices = Vec::new();
    match p.id.as_str() {
        "Gain" => q.display = "nam_input".into(),
        "Tone" | "OscLevel" | "OscTone" => q.display = "nam_band".into(),
        "Level" => q.display = "nam_output".into(),
        "Clipping" => q.choices = vec!["Normal".into(), "Inverted".into()],
        "MinFreq" => {
            q.display = "nam_slot".into();
            q.min = 0.0;
            q.max = 129.0;
        }
        "MaxFreq" => {
            q.display = "nam_midfreq".into();
            q.min = 150.0;
            q.max = 3000.0;
        }
        "WaveShape" => q.choices = vec!["0.7 (wide)".into(), "1.4".into(), "2.8 (narrow)".into()],
        "Sensitivity" => q.display = "nam_highcut".into(),
        _ => {}
    }
    // A new block starts flat: tone knobs at 5.0, High Cut off, Model on IR slot 1, Mid at 650 Hz.
    q.default = match p.id.as_str() {
        "Gain" | "Tone" | "Level" | "OscLevel" | "OscTone" => 0.5,
        "Sensitivity" => 1.0,
        "MinFreq" => 1.0,
        "MaxFreq" => 650.0,
        "Clipping" | "WaveShape" => 0.0,
        _ => p.default,
    };
    q
}

/// Where HX Edit usually keeps its resources.
pub fn find_dir(custom: Option<&str>) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(c) = custom {
        candidates.push(PathBuf::from(c));
        candidates.push(PathBuf::from(c).join("res"));
    }
    // Program Files wherever Windows put it (another drive, a localised name), then the usual places.
    for var in ["ProgramFiles(x86)", "ProgramFiles", "ProgramW6432"] {
        if let Some(pf) = std::env::var_os(var) {
            candidates.push(PathBuf::from(pf).join("Line6").join("HX Edit").join("res"));
        }
    }
    for base in ["C:\\Program Files (x86)\\Line6\\HX Edit", "C:\\Program Files\\Line6\\HX Edit"] {
        candidates.push(PathBuf::from(base).join("res"));
    }
    candidates.push(PathBuf::from("/Applications/HX Edit.app/Contents/Resources"));
    candidates.into_iter().find(|p| p.join("Helix.sym").is_file())
}

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/builtin_catalog.rs"));
}

/// The effects list built into ToneStrand: (HX Edit version it was made from, pack bytes). The newest folder in
/// `catalogs/` at build time; `None` when there was none.
pub fn builtin() -> Option<(&'static str, &'static [u8])> {
    embedded::BUILTIN
}

/// Which effects list to use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Local,
    Builtin,
    None,
}

/// HX Edit's files do not record a version, but the list of models only grows, so more models means newer.
/// The local list wins a tie.
pub fn choose(local_symbols: Option<usize>, builtin_symbols: Option<usize>) -> Pick {
    match (local_symbols, builtin_symbols) {
        (None, None) => Pick::None,
        (Some(_), None) => Pick::Local,
        (None, Some(_)) => Pick::Builtin,
        (Some(l), Some(b)) => {
            if b > l {
                Pick::Builtin
            } else {
                Pick::Local
            }
        }
    }
}

/// The built-in list, or `None` (logged) when it is missing or unreadable.
fn load_builtin() -> Option<Catalog> {
    let (version, bytes) = builtin()?;
    match Catalog::from_pack(bytes) {
        Ok(mut c) => {
            c.source = CatalogSource::Builtin { hx_edit_version: version.to_owned() };
            Some(c)
        }
        Err(e) => {
            eprintln!("the built-in effects list could not be read: {e}");
            None
        }
    }
}

fn best_of(local: Option<Catalog>) -> Option<Catalog> {
    let builtin = load_builtin();
    match choose(local.as_ref().map(|c| c.sym.len()), builtin.as_ref().map(|c| c.sym.len())) {
        Pick::Local => {
            eprintln!("effects list: from HX Edit");
            local
        }
        Pick::Builtin => {
            eprintln!("effects list: built into ToneStrand");
            builtin
        }
        Pick::None => None,
    }
}

/// The effects list to use: HX Edit's files when found and not older than the built-in list, else the built-in one.
pub fn load_best(custom_hx_edit: Option<&str>) -> Option<Catalog> {
    best_of(find_dir(custom_hx_edit).and_then(|d| Catalog::load(&d).ok()))
}

/// A colour as red, green, blue; the app turns it into its own colour type (`theme::rgb`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Rgb(pub u8, pub u8, pub u8);

/// How much of one path's DSP the catalog's load figures (HX Edit's own "load" values) add up to, on every unit.
///
/// 75 load units is the real ceiling of a path:
/// - a user calibrated it in HX Edit: a preset above 75 was refused, one just below opened;
/// - Ben Vesco's published Helix DSP allocation tables (<https://benvesco.com/store/helix-dsp-allocations/>) are HX Edit's
///   load divided by 75 exactly (Poly Sustain 40 is 53.33%, Glitch Delay 6.5 is 8.67%); they are only corroboration:
///   ToneStrand uses HX Edit's own figures;
/// - the owner's 126 HX Stomp presets (all running on the pedal) stay at or below 74.90 once IR blocks are counted at their
///   current-firmware cost (`ModelInfo::load_320`). An earlier budget of 80 came from one preset that summed 77.65 only
///   because its IR block was counted at its old cost.
///
/// It stays an estimate: split and merge are not counted, and the pedal has its own exact figure.
pub const DSP_BUDGET: f64 = 75.0;

fn colour_from(text: &str) -> Rgb {
    let hex = text.trim_start_matches("0x").trim_start_matches('#');
    let n = u32::from_str_radix(hex, 16).unwrap_or(0x8899aa);
    Rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}

/// An entry of `HX_ModelCatalog.json` marked `"hidden": true` (HX Edit also writes it once as the text `"true"`).
fn is_hidden(entry: &Json) -> bool {
    matches!(entry.get("hidden"), Some(Json::Bool(true))) || entry.get("hidden").and_then(Json::as_str) == Some("true")
}

/// Strip the variant ending the pedal's numbering adds to a model id.
fn base_id(symbol: &str) -> &str {
    for suffix in ["Mono", "Stereo"] {
        if let Some(b) = symbol.strip_suffix(suffix) {
            return b;
        }
    }
    symbol
}

fn num(v: Option<&Json>, default: f64) -> f64 {
    match v {
        Some(Json::Number(n)) => n.as_f64().unwrap_or(default),
        Some(Json::Bool(b)) => *b as u8 as f64,
        _ => default,
    }
}

impl Catalog {
    pub fn load(dir: &Path) -> Result<Catalog, String> {
        let sym_text = std::fs::read_to_string(dir.join("Helix.sym")).map_err(|e| format!("Helix.sym: {e}"))?;
        let sym_json: Json = serde_json::from_str(&sym_text).map_err(|e| format!("Helix.sym: {e}"))?;
        let sym: Vec<SymEntry> = sym_json
            .as_array()
            .ok_or("Helix.sym is not a list")?
            .iter()
            .map(|e| SymEntry {
                symbol: e.get("symbol").and_then(Json::as_str).unwrap_or("").to_owned(),
                params: e
                    .get("parameters")
                    .and_then(Json::as_array)
                    .map(|a| a.iter().filter_map(|p| p.as_str().map(str::to_owned)).collect())
                    .unwrap_or_default(),
            })
            .collect();

        let controls: Json =
            std::fs::read_to_string(dir.join("HelixControls.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Json::Null);

        let mut models = HashMap::new();
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().and_then(|x| x.to_str()) == Some("models") {
                    if let Ok(t) = std::fs::read_to_string(&p) {
                        if let Ok(j) = serde_json::from_str::<Json>(&t) {
                            collect_models(&j, &controls, &mut models);
                        }
                    }
                }
            }
        }

        let mut cat = Catalog::assemble(CatalogSource::HxEdit(dir.to_owned()), sym, models, HashMap::new(), Vec::new());
        if let Ok(t) = std::fs::read_to_string(dir.join("HX_ModelCatalog.json")) {
            if let Ok(j) = serde_json::from_str::<Json>(&t) {
                cat.read_categories(&j);
            }
        }
        Ok(cat)
    }

    /// The one place a catalog is put together (from HX Edit's files or from a pack): the symbol index and the NAM block's look
    /// are worked out from the rest.
    fn assemble(
        source: CatalogSource,
        sym: Vec<SymEntry>,
        models: HashMap<String, ModelInfo>,
        category: HashMap<String, (String, Rgb)>,
        groups: Vec<PickGroup>,
    ) -> Catalog {
        let sym_index = sym.iter().enumerate().map(|(i, s)| (s.symbol.clone(), i)).collect();
        let nam_info = models.get(crate::nam::BASE_SYMBOL).map(|x| ModelInfo {
            name: crate::nam::NAME.to_owned(),
            load: crate::nam::DSP_LOAD,
            load_stereo: crate::nam::DSP_LOAD,
            load_320: None,
            params: x.params.iter().map(nam_param).collect(),
            cablink: None,
            devices: crate::nam::UNITS.to_vec(),
        });
        Catalog { source, sym, sym_index, models, category, groups, nam_info }
    }

    pub fn source(&self) -> &CatalogSource {
        &self.source
    }

    fn read_categories(&mut self, j: &Json) {
        let Some(cats) = j.get("categories").and_then(Json::as_array) else { return };
        for c in cats {
            let cname = c.get("name").and_then(Json::as_str).unwrap_or("").to_owned();
            if cname == "None" {
                continue;
            }
            let colour = colour_from(c.get("color").and_then(Json::as_str).unwrap_or("0x8899aa"));
            let mut subs: Vec<(String, &Vec<Json>)> = Vec::new();
            if let Some(m) = c.get("models").and_then(Json::as_array) {
                subs.push((String::new(), m));
            }
            if let Some(s) = c.get("subcategories").and_then(Json::as_array) {
                for sc in s {
                    if let Some(m) = sc.get("models").and_then(Json::as_array) {
                        subs.push((sc.get("name").and_then(Json::as_str).unwrap_or("").to_owned(), m));
                    }
                }
            }
            for (sub, list) in subs {
                let mut picks = Vec::new();
                for m in list {
                    let Some(id) = m.get("id").and_then(Json::as_str) else { continue };
                    self.category.entry(id.to_owned()).or_insert_with(|| (cname.clone(), colour));
                    // Entries that only point back at another group are not repeated.
                    // Models HX Edit hides (older versions of an effect it lists again under the same name) are not
                    // offered; they stay in the catalog, so presets that use them still show their names and knobs.
                    if m.get("use_subcategory").is_some() || is_hidden(m) {
                        continue;
                    }
                    let Some(number) = self.number_for(id, &sub) else { continue };
                    let name = m.get("name").and_then(Json::as_str).map(str::to_owned).unwrap_or_else(|| self.model_name(number));
                    picks.push(PickModel { name, number });
                }
                if !picks.is_empty() {
                    self.groups.push(PickGroup { category: cname.clone(), sub, colour, models: picks });
                }
            }
        }
    }

    /// The pedal's number for a catalog id in a sub-group (Mono, Stereo...).
    fn number_for(&self, id: &str, sub: &str) -> Option<i64> {
        let variants = [format!("{id}{sub}"), id.to_owned(), format!("{id}Mono"), format!("{id}Stereo")];
        variants.iter().find_map(|v| self.sym_index.get(v)).map(|i| *i as i64)
    }

    pub fn model_count(&self) -> usize {
        self.models.len()
    }

    /// The pedal's number for an exact symbol (with its Mono or Stereo ending).
    pub fn number_of_symbol(&self, symbol: &str) -> Option<i64> {
        self.sym_index.get(symbol).map(|i| *i as i64)
    }

    pub fn symbol(&self, number: i64) -> Option<&str> {
        self.sym.get(usize::try_from(number).ok()?).map(|s| s.symbol.as_str())
    }

    pub fn info_for_symbol(&self, symbol: &str) -> Option<&ModelInfo> {
        if crate::nam::is_nam_symbol(symbol) {
            if let Some(i) = &self.nam_info {
                return Some(i);
            }
        }
        self.models.get(symbol).or_else(|| self.models.get(base_id(symbol)))
    }

    /// The symbol and pedal number of the NAM A2 Lite block (the mono Xenomorph Fuzz).
    pub fn nam_number(&self) -> Option<i64> {
        self.sym_index.get(&format!("{}Mono", crate::nam::BASE_SYMBOL)).map(|&i| i as i64)
    }

    /// The model picker's groups, with the NAM A2 Lite block where its firmware lists it.
    pub fn picker_groups(&self) -> Vec<PickGroup> {
        let mut groups = self.groups.clone();
        // "Amp+Cab": the amps again, each placed with its matching cab (as HX Edit offers).
        if !groups.iter().any(|g| g.category.contains("Amp") && g.category.contains("Cab")) {
            let amps: Vec<PickGroup> = groups
                .iter()
                .filter(|g| g.category == "Amp")
                .map(|g| PickGroup {
                    category: "Amp+Cab".into(),
                    sub: g.sub.clone(),
                    colour: g.colour,
                    models: g.models.iter().filter(|m| self.paired_cab(m.number).is_some()).cloned().collect(),
                })
                .filter(|g| !g.models.is_empty())
                .collect();
            if let Some(at) = groups.iter().rposition(|g| g.category == "Amp").map(|i| i + 1) {
                for (k, g) in amps.into_iter().enumerate() {
                    groups.insert(at + k, g);
                }
            }
        }
        let Some(num) = self.nam_number().filter(|_| crate::nam::active()) else { return groups };
        if crate::nam::in_amp_menu() {
            // HX Stomp / XL: Amp → NAM, and the mono Xenomorph is gone from Distortion.
            for g in &mut groups {
                g.models.retain(|m| m.number != num);
            }
            let colour = groups.iter().find(|g| g.category == "Amp").map(|g| g.colour).unwrap_or(Rgb(0xff, 0x8a, 0x3d));
            let at = groups.iter().rposition(|g| g.category == "Amp").map(|i| i + 1).unwrap_or(groups.len());
            groups.insert(
                at,
                PickGroup {
                    category: "Amp".into(),
                    sub: "NAM".into(),
                    colour,
                    models: vec![PickModel { name: crate::nam::NAME.into(), number: num }],
                },
            );
        } else {
            // HX Effects: in the mono Xenomorph's place.
            for g in &mut groups {
                for m in &mut g.models {
                    if m.number == num {
                        m.name = crate::nam::NAME.into();
                    }
                }
            }
        }
        groups
    }

    pub fn info_for_hlx(&self, symbol: &str, stereo: bool) -> Option<&ModelInfo> {
        if stereo {
            let st = format!("{}Stereo", base_id(symbol));
            if let Some(i) = self.models.get(&st) {
                return Some(i);
            }
        }
        self.info_for_symbol(symbol)
    }

    pub fn info(&self, number: i64) -> Option<&ModelInfo> {
        self.info_for_symbol(self.symbol(number)?)
    }

    /// A model's display name, with its variant when there is one.
    pub fn model_name(&self, number: i64) -> String {
        let Some(sym) = self.symbol(number) else { return format!("Model {number}") };
        let variant = if sym.ends_with("Stereo") { " (stereo)" } else { "" };
        match self.info_for_symbol(sym) {
            Some(i) => format!("{}{variant}", crate::realnames::show(&i.name)),
            None => crate::hlx::pretty_model(sym),
        }
    }

    pub fn category_of_symbol(&self, symbol: &str) -> Option<(String, Rgb)> {
        if crate::nam::is_nam_symbol(symbol) && crate::nam::in_amp_menu() {
            if let Some(g) = self.groups.iter().find(|g| g.category == "Amp") {
                return Some(("Amp".into(), g.colour));
            }
        }
        self.category.get(base_id(symbol)).or_else(|| self.category.get(symbol)).cloned()
    }

    pub fn category(&self, number: i64) -> Option<(String, Rgb)> {
        self.category_of_symbol(self.symbol(number)?)
    }

    /// Name and description of parameter `index` of model `number`, in the pedal's order.
    pub fn param(&self, number: i64, index: usize) -> (String, Option<Param>) {
        let sym = self.sym.get(usize::try_from(number).unwrap_or(usize::MAX));
        let info = sym.and_then(|s| self.info_for_symbol(&s.symbol));
        let mut pid = sym.and_then(|s| s.params.get(index)).cloned();
        if pid.is_none() {
            // The pedal keeps one more value after the parameters `Helix.sym` lists: a single cab's Mic (HX Edit's `@mic`, a
            // choice of 16 mics) and a delay's Trails (`@trails`, checked on a Simple Delay by switching Trails on and reading
            // the preset back: the seventh value went from false to true). Name it instead of leaving "Setting N".
            if let (Some(s), Some(i)) = (sym, info) {
                if index == s.params.len() {
                    pid = ["@mic", "@trails"].into_iter().find(|id| i.params.iter().any(|p| p.id == *id)).map(str::to_owned);
                }
            }
        }
        let meta = match (&pid, info) {
            (Some(pid), Some(info)) => info.params.iter().find(|p| &p.id == pid).cloned(),
            _ => None,
        };
        let name =
            meta.as_ref().map(|m| m.name.clone()).filter(|n| !n.is_empty()).or(pid).unwrap_or_else(|| format!("Setting {}", index + 1));
        (name, meta)
    }

    /// Whether value `index` of model `number` sits after the parameters the pedal lets be set one by one (a single cab's Mic, a
    /// delay's Trails): those are changed by writing the document back.
    pub fn is_hidden_value(&self, number: i64, index: usize) -> bool {
        self.sym.get(usize::try_from(number).unwrap_or(usize::MAX)).is_some_and(|s| index >= s.params.len())
    }

    /// The matching cab for an amp, by the pedal's number.
    pub fn paired_cab(&self, number: i64) -> Option<i64> {
        let link = self.info(number)?.cablink.clone()?;
        self.number_for(&link, "")
    }
}
