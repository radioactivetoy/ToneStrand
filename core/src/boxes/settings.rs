//! The app's settings file: what is kept between runs, its defaults, loading and saving.

use super::*;

/// Fields missing from an older file take their value from `Default` (the struct-level
/// `#[serde(default)]`), so a new field only needs a value there.
#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Token per box, keyed by the box id (or its address when it has none).
    pub tokens: BTreeMap<String, String>,
    pub saved: Vec<BoxInfo>,
    pub library: Option<String>,
    /// Where HX Edit's resource files are, when not in the usual place.
    pub hx_edit: Option<String>,
    /// The unit picked when no pedal is connected (its device number).
    pub unit: Option<i64>,
    /// Which Helix a pedal that only calls itself "HELIX" is, as the person chose it.
    pub helix_model: Option<i64>,
    /// Ask before writing to or clearing a slot on the pedal.
    pub confirm_pedal: bool,
    /// Ask before loading another preset, or writing over the loaded one, while the loaded preset has changes that are not
    /// saved to its slot (they would be lost).
    pub confirm_unsaved_switch: bool,
    /// Ask before deleting a preset file from the library.
    pub confirm_delete: bool,
    /// Which old copies made before a write are cleared out: by age (`backup_days`) when true, else all but the
    /// newest `backup_per_slot` of each slot.
    pub backup_by_age: bool,
    pub backup_per_slot: u32,
    pub backup_days: u32,
    /// Open the sample preset when the app starts. Switched off after the first start.
    pub show_sample: bool,
    /// The sample preset has been opened once (so it is not opened again unless asked for).
    pub sample_seen: bool,
    /// The "Getting started" card was dismissed, or a first connection made.
    pub hide_getting_started: bool,
    /// Start on the library page instead of the editor.
    pub start_in_library: bool,
    /// Look for ToneStrand Boxes on the network automatically.
    pub discover_boxes: bool,
    /// Ask GitHub for a newer version when the app starts.
    pub check_updates: bool,
    /// Size of everything in the window (1.0 = normal).
    pub ui_scale: f32,
    /// Show the real gear each effect is based on instead of the pedal's names.
    pub real_names: bool,
    /// The pedal runs the community NAM A2 Lite firmware (HX Stomp, XL, HX Effects).
    pub nam_lite: bool,
    /// The pedal runs the community HXtra firmware (HX Stomp): show its snapshots 4-6, read only.
    pub hxtra: bool,
    /// Focus mode per effect (its symbol): the person's own choice, true for Focus and false for Knobs.
    pub focus_models: BTreeMap<String, bool>,
    /// Open effects in Focus mode when they have it and the person has not chosen for that effect.
    pub focus_default: bool,
    /// Converter options: keep the capture's input level and loudness.
    pub nam_use_level: bool,
    pub nam_use_loudness: bool,
    /// Where converted captures were saved last.
    pub nam_out_dir: Option<String>,
    /// The IR and NAM library folder (default: "IRs and NAM" in the preset library).
    pub tone_library: Option<String>,
    /// The accent colour (0xRRGGBB).
    pub accent: u32,
    /// "dark", "light" or "system" (follow the computer).
    pub theme: String,
    /// The window as it was left: position and size (points), when not maximized.
    pub window: Option<[f32; 4]>,
    /// The window was maximized when it was closed (the usual: also the start-up default).
    pub window_maximized: bool,
    /// The last preset files opened, newest first (at most 10).
    pub recent: Vec<String>,
    /// Open the files that were open when the app last closed.
    pub reopen_tabs: bool,
    /// The saved preset files that were open when the app last closed.
    pub last_tabs: Vec<String>,
    /// Connect again by itself when the USB pedal comes back after being unplugged.
    pub auto_reconnect: bool,
    /// Units whose "what is checked" notice has been shown (their device numbers).
    pub units_seen: Vec<i64>,
    /// Editor page layout: 0 normal, 1 chain maximized, 2 block panel maximized.
    pub editor_layout: u8,
    /// Height in points of the chain area in the normal editor layout, where the person dragged the divider
    /// (0: fit the chain by itself).
    pub chain_height: f32,
    /// The effects list is pinned beside the editor, to try one effect after another.
    pub pin_effects: bool,
    /// The preset list on the left of the editor is open (it can be dragged shut and brought back).
    pub list_open: bool,
    /// Width in points of the preset list where the person left it (0: the usual width).
    pub list_width: f32,
    /// Write the messages the pedal sends on its own (a footswitch pressed, a knob turned on it) to the
    /// activity list, to find out what a pedal says.
    pub record_pedal_messages: bool,
    /// Addresses the person agreed a paired box may move to, per box id. A paired box seen at any other
    /// address is not followed (and sent nothing) until they agree.
    pub trusted_hosts: BTreeMap<String, Vec<String>>,
    /// What the last Gig check saw of each box (keyed like `tokens`), to tell whether it restarted since.
    pub gig_seen: BTreeMap<String, crate::gigcheck::Seen>,
    /// The publishable TONE3000 client ID the person's own (ToneStrand ships none; empty: TONE3000 is off until they add one).
    pub tone3000_client_id: String,
    /// The AI assistant (MCP) feature: off until the person turns it on.
    pub llm: crate::llmbridge::settings::LlmSettings,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            tokens: BTreeMap::new(),
            saved: Vec::new(),
            library: None,
            hx_edit: None,
            unit: None,
            helix_model: None,
            confirm_pedal: true,
            confirm_unsaved_switch: true,
            confirm_delete: true,
            backup_by_age: false,
            backup_per_slot: 10,
            backup_days: 30,
            show_sample: true,
            sample_seen: false,
            hide_getting_started: false,
            start_in_library: false,
            discover_boxes: true,
            check_updates: true,
            ui_scale: 1.0,
            real_names: false,
            nam_lite: false,
            hxtra: false,
            focus_models: BTreeMap::new(),
            focus_default: false,
            nam_use_level: true,
            nam_use_loudness: true,
            nam_out_dir: None,
            tone_library: None,
            accent: 0x2ec4b6,
            theme: "dark".into(),
            window: None,
            window_maximized: true,
            recent: Vec::new(),
            reopen_tabs: false,
            last_tabs: Vec::new(),
            auto_reconnect: true,
            units_seen: Vec::new(),
            pin_effects: false,
            list_open: true,
            list_width: 0.0,
            record_pedal_messages: false,
            editor_layout: 0,
            chain_height: 0.0,
            trusted_hosts: BTreeMap::new(),
            gig_seen: BTreeMap::new(),
            tone3000_client_id: String::new(),
            llm: Default::default(),
        }
    }
}

fn settings_path() -> Option<std::path::PathBuf> {
    Some(dirs::config_dir()?.join("ToneStrand").join("settings.json"))
}

/// The last failed settings save, for the window to show (see [`take_save_error`]).
static SAVE_ERROR: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// A settings save that failed since the last call, if any.
pub fn take_save_error() -> Option<String> {
    SAVE_ERROR.lock().ok().and_then(|mut e| e.take())
}

/// Set by [`no_saving_for_tests`]; only exists in test builds and with the `test-support` feature.
#[cfg(any(test, feature = "test-support"))]
static NO_SAVING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// From now on `Settings::save` does nothing in this process, so that a test of another crate never writes the
/// person's settings file. Nothing changes until it is called.
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub fn no_saving_for_tests() {
    NO_SAVING.store(true, std::sync::atomic::Ordering::SeqCst);
}

impl Settings {
    pub fn load() -> Settings {
        Self::load_reporting().0
    }

    /// The settings, plus a note for the person when the file couldn't be used. An
    /// unreadable file is moved aside (never silently overwritten by the next save).
    pub fn load_reporting() -> (Settings, Option<String>) {
        let Some(p) = settings_path() else { return (Settings::default(), None) };
        Self::load_from(&p)
    }

    fn load_from(p: &std::path::Path) -> (Settings, Option<String>) {
        let text = match std::fs::read_to_string(p) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Settings::default(), None),
            Err(e) => return (Settings::default(), Some(set_aside(p, &format!("couldn't be read ({e})")))),
        };
        match serde_json::from_str(&text) {
            Ok(s) => (s, None),
            Err(e) => (Settings::default(), Some(set_aside(p, &format!("couldn't be understood ({e})")))),
        }
    }

    pub fn save(&self) {
        if crate::offline::is_offline() {
            return;
        }
        #[cfg(any(test, feature = "test-support"))]
        if NO_SAVING.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let Some(p) = settings_path() else { return };
        let result = (|| {
            if let Some(dir) = p.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            let s = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
            crate::files::write_atomic_private(&p, s.as_bytes()).map_err(|e| e.to_string())
        })();
        if let Err(e) = result {
            if let Ok(mut slot) = SAVE_ERROR.lock() {
                *slot = Some(format!("Could not save settings to {} ({e})", p.display()));
            }
        }
    }
    /// What the settings say about the copies made before a write (never fewer than 1).
    pub fn backup_retention(&self) -> crate::device::Retention {
        use crate::device::Retention;
        if self.backup_by_age {
            Retention::Days(self.backup_days.max(1))
        } else {
            Retention::PerSlot(self.backup_per_slot.max(1))
        }
    }

    pub fn token_for(&self, b: &BoxInfo) -> Option<String> {
        self.tokens.get(&box_key(b)).cloned()
    }

    /// The token for a box found by its address: the pairing saved under the box's id when a saved box has that
    /// address (the one the app keeps current), else one saved under the address itself (an older pairing).
    pub fn token_for_address(&self, host: &str) -> Option<String> {
        self.saved.iter().find(|b| b.host == host).and_then(|b| self.token_for(b)).or_else(|| self.tokens.get(host).cloned())
    }

    /// The addresses the person agreed this box id may move to.
    pub fn trusted_for(&self, id: &str) -> &[String] {
        self.trusted_hosts.get(id).map(|v| v.as_slice()).unwrap_or(&[])
    }

    /// Remember that a box id may be found at this address.
    pub fn trust_host(&mut self, id: &str, host: &str) {
        let list = self.trusted_hosts.entry(id.to_owned()).or_default();
        if !list.iter().any(|h| h == host) {
            list.push(host.to_owned());
        }
    }
}

/// Move a settings file that can't be used out of the way, keeping it for the person.
fn set_aside(p: &std::path::Path, why: &str) -> String {
    let dir = p.parent().unwrap_or(std::path::Path::new("."));
    let kept = crate::files::unique_path(dir, "settings.json.bad");
    match std::fs::rename(p, &kept) {
        Ok(_) => format!("Your settings file {why}; started with default settings. The old file was kept as {}", kept.display()),
        Err(e) => format!("Your settings file {why} and couldn't be moved aside ({e}); started with default settings"),
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pairing_saved_under_the_boxs_id_wins_over_an_old_one_under_its_address() {
        let mut s = Settings::default();
        s.saved.push(BoxInfo { name: "Box".into(), host: "192.168.1.5".into(), id: "box-1".into() });
        s.tokens.insert("192.168.1.5".into(), "old".into());
        s.tokens.insert("box-1".into(), "current".into());
        assert_eq!(s.token_for_address("192.168.1.5").as_deref(), Some("current"));
        // Without a saved box with that address, the address's own pairing is used.
        assert_eq!(s.token_for_address("10.0.0.1"), None);
        s.tokens.insert("10.0.0.1".into(), "by address".into());
        assert_eq!(s.token_for_address("10.0.0.1").as_deref(), Some("by address"));
    }

    #[test]
    fn asking_before_losing_unsaved_changes_is_on_in_an_old_file_and_can_be_switched_off() {
        let s: Settings = serde_json::from_str(r#"{"confirm_pedal": false}"#).unwrap();
        assert!(s.confirm_unsaved_switch);
        let s: Settings = serde_json::from_str(r#"{"confirm_unsaved_switch": false}"#).unwrap();
        assert!(!s.confirm_unsaved_switch);
    }

    #[test]
    fn focus_choices_default_off_in_an_old_file_and_round_trip() {
        // A settings file from before Focus mode has neither field.
        let s: Settings = serde_json::from_str(r#"{"confirm_pedal": false}"#).unwrap();
        assert!(s.focus_models.is_empty() && !s.focus_default);
        assert!(!s.confirm_pedal);
        let mut s = Settings { focus_default: true, ..Settings::default() };
        s.focus_models.insert("HD2_AmpA".into(), false);
        s.focus_models.insert("HD2_DelayB".into(), true);
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert!(back.focus_default);
        assert_eq!(back.focus_models.get("HD2_AmpA"), Some(&false));
        assert_eq!(back.focus_models.get("HD2_DelayB"), Some(&true));
    }

    #[test]
    fn backup_retention_defaults_to_ten_per_slot_and_round_trips() {
        use crate::device::Retention;
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert!(!s.backup_by_age);
        assert_eq!((s.backup_per_slot, s.backup_days), (10, 30));
        assert_eq!(s.backup_retention(), Retention::PerSlot(10));
        let s = Settings { backup_by_age: true, backup_per_slot: 4, backup_days: 7, ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!((back.backup_by_age, back.backup_per_slot, back.backup_days), (true, 4, 7));
        assert_eq!(back.backup_retention(), Retention::Days(7));
        // Never fewer than one.
        let zero: Settings = serde_json::from_str(r#"{"backup_per_slot": 0, "backup_days": 0}"#).unwrap();
        assert_eq!(zero.backup_retention(), Retention::PerSlot(1));
        assert_eq!(Settings { backup_by_age: true, ..zero }.backup_retention(), Retention::Days(1));
    }

    #[test]
    fn trusted_hosts_default_empty_and_round_trip() {
        let mut s: Settings = serde_json::from_str("{}").unwrap();
        assert!(s.trusted_hosts.is_empty() && s.trusted_for("box1").is_empty());
        s.trust_host("box1", "192.168.1.9");
        s.trust_host("box1", "192.168.1.9");
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.trusted_for("box1"), ["192.168.1.9".to_string()]);
    }

    #[test]
    fn editor_layout_defaults_to_normal_and_round_trips() {
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(s.editor_layout, 0);
        let s = Settings { editor_layout: 2, ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.editor_layout, 2);
    }

    #[test]
    fn preset_list_starts_open_and_remembers_its_state() {
        let s = Settings::default();
        assert!(s.list_open);
        assert_eq!(s.list_width, 0.0);
        let s = Settings { list_open: false, list_width: 400.0, ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert!(!back.list_open);
        assert_eq!(back.list_width, 400.0);
        // A file from an older version has neither: the list is open at its usual width.
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert!(old.list_open);
    }

    #[test]
    fn chain_height_defaults_to_automatic_and_round_trips() {
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(s.chain_height, 0.0);
        let s = Settings { chain_height: 310.0, ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.chain_height, 310.0);
    }

    #[test]
    fn a_broken_settings_file_is_kept_not_lost() {
        let dir = std::env::temp_dir().join(format!("tonestrand-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("settings.json");

        // Missing file: defaults, nothing to say.
        let (s, note) = Settings::load_from(&p);
        assert!(note.is_none() && s.confirm_pedal);

        // Unreadable JSON: defaults, a note, and the old file moved aside intact.
        std::fs::write(&p, b"{\"tokens\": {\"box\": \"secret\"}, \"ui_scale\": \"big\"}").unwrap();
        let (s, note) = Settings::load_from(&p);
        assert!(s.tokens.is_empty());
        assert!(note.unwrap().contains("settings.json.bad"));
        assert!(!p.exists());
        assert!(std::fs::read_to_string(dir.join("settings.json.bad")).unwrap().contains("secret"));

        // A good file still loads, with defaults for fields it doesn't have.
        std::fs::write(&p, b"{\"ui_scale\": 1.25}").unwrap();
        let (s, note) = Settings::load_from(&p);
        assert!(note.is_none());
        assert_eq!(s.ui_scale, 1.25);
        assert!(s.confirm_pedal);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The window as it was left last time (position and size, maximized), read without any side
/// effect: a damaged settings file is dealt with when the app loads its settings.
pub fn saved_window() -> Option<([f32; 4], bool)> {
    parse_window(&std::fs::read_to_string(settings_path()?).ok()?)
}

fn parse_window(text: &str) -> Option<([f32; 4], bool)> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let a = v.get("window")?.as_array()?;
    let n: Vec<f32> = a.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect();
    let rect: [f32; 4] = n.try_into().ok()?;
    let maximized = v.get("window_maximized").and_then(|m| m.as_bool()).unwrap_or(true);
    Some((rect, maximized))
}

#[cfg(test)]
mod window_tests {
    use super::parse_window;

    #[test]
    fn the_saved_window_is_read_when_it_is_whole() {
        let (r, max) = parse_window(r#"{"window": [10, 20, 1300.5, 800], "window_maximized": false, "ui_scale": 1.0}"#).unwrap();
        assert_eq!(r, [10.0, 20.0, 1300.5, 800.0]);
        assert!(!max);
        // Maximized is the default when the file doesn't say.
        assert!(parse_window(r#"{"window": [0, 0, 900, 600]}"#).unwrap().1);
        // Anything incomplete or damaged is simply "no saved window".
        assert!(parse_window(r#"{"window": [1, 2, 3]}"#).is_none());
        assert!(parse_window(r#"{"window": null}"#).is_none());
        assert!(parse_window("{ not json").is_none());
        assert!(parse_window("{}").is_none());
    }
}
