//! The person's choices for the assistant, kept in the settings file (a new field has its value in `Default`).

use serde::{Deserialize, Serialize};

use super::Mode;

/// One of the person's guitars.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Guitar {
    /// e.g. "Strat" or "Les Paul Standard".
    pub name: String,
    /// e.g. "single coils (neck, middle, bridge)" or "humbuckers".
    pub pickups: String,
    /// e.g. "standard", "drop D", "baritone".
    pub tuning: String,
    pub notes: String,
}

/// The most guitars kept.
pub const MAX_GUITARS: usize = 12;

/// What the person plays and plays through: the same preset sounds very different through headphones and through a
/// guitar amp, and a Strat and a Les Paul want different presets. Shared with the assistant only when the person
/// turns sharing on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rig {
    pub guitars: Vec<Guitar>,
    /// The guitar being played now (an index in `guitars`).
    pub current: usize,
    /// "headphones", "studio monitors", "FRFR or PA speaker", "guitar amp (power amp in)", "guitar amp (front)", "audio interface".
    pub plays_through: String,
    pub style_and_taste: String,
    /// The single guitar and pickups of the first version of this card: moved into `guitars` by `tidy`, never written again.
    #[serde(skip_serializing)]
    guitar: String,
    #[serde(skip_serializing)]
    pickups: String,
}

impl Rig {
    /// Move an old single guitar into the list and keep `current` inside it.
    pub fn tidy(&mut self) {
        if !self.guitar.is_empty() || !self.pickups.is_empty() {
            if self.guitars.is_empty() {
                self.guitars.push(Guitar {
                    name: std::mem::take(&mut self.guitar),
                    pickups: std::mem::take(&mut self.pickups),
                    ..Guitar::default()
                });
            }
            self.guitar.clear();
            self.pickups.clear();
        }
        self.guitars.truncate(MAX_GUITARS);
        if self.current >= self.guitars.len() {
            self.current = 0;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LlmSettings {
    /// The assistant feature is on: the app listens (on this computer only) for `tonestrand --mcp`.
    pub enabled: bool,
    pub mode: Mode,
    /// Every change waits for the person's click. A slot save and a raise past a cap always ask, whatever this says.
    pub approve_each: bool,
    pub share_rig: bool,
    pub rig: Rig,
}

impl Default for LlmSettings {
    fn default() -> LlmSettings {
        LlmSettings { enabled: false, mode: Mode::Drafts, approve_each: true, share_rig: false, rig: Rig::default() }
    }
}

impl LlmSettings {
    /// What `get_rig` answers.
    pub fn rig_json(&self) -> serde_json::Value {
        if !self.share_rig {
            return serde_json::json!({"shared": false, "note": "The player has not shared their rig. Ask them which guitar they are playing (and its pickups) and what they play through (headphones, monitors, a guitar amp), then work from their answer."});
        }
        let mut r = self.rig.clone();
        r.tidy();
        let list = |g: &Guitar| serde_json::json!({"name": g.name, "pickups": g.pickups, "tuning": g.tuning, "notes": g.notes});
        let now = r.guitars.get(r.current).map(list);
        serde_json::json!({
            "shared": true,
            "playing_now": now,
            "all_guitars": r.guitars.iter().map(list).collect::<Vec<_>>(),
            "plays_through": r.plays_through,
            "style_and_taste": r.style_and_taste,
            "how_to_use": "Build for playing_now unless the player says otherwise. If a song or sound would suit another of their guitars better (pickup type, output, tuning), say which and why, and offer to adjust the preset for it. A preset made for single coils needs different gain and EQ than for humbuckers.",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guitar(name: &str, pickups: &str) -> Guitar {
        Guitar { name: name.into(), pickups: pickups.into(), ..Guitar::default() }
    }

    #[test]
    fn off_and_asking_by_default_and_the_rig_is_private_until_shared() {
        let s = LlmSettings::default();
        assert!(!s.enabled && s.approve_each && !s.share_rig);
        assert_eq!(s.mode, Mode::Drafts);
        let mut s = LlmSettings::default();
        s.rig.guitars.push(guitar("Strat", "single coils"));
        assert!(!s.rig_json().to_string().contains("Strat"));
        s.share_rig = true;
        assert!(s.rig_json().to_string().contains("Strat"));
    }

    #[test]
    fn an_old_settings_file_loads_with_the_assistant_off() {
        let s: LlmSettings = serde_json::from_str("{}").unwrap();
        assert!(!s.enabled);
    }

    #[test]
    fn the_single_guitar_of_the_first_version_becomes_the_first_in_the_list() {
        let mut s: LlmSettings =
            serde_json::from_str(r#"{"share_rig": true, "rig": {"guitar": "Strat", "pickups": "single coils"}}"#).unwrap();
        let j = s.rig_json();
        assert_eq!(j["playing_now"]["name"], "Strat");
        assert_eq!(j["playing_now"]["pickups"], "single coils");
        s.rig.tidy();
        let saved = serde_json::to_string(&s).unwrap();
        assert!(!saved.contains("\"guitar\""), "the old fields are not written again: {saved}");
        assert_eq!(s.rig.guitars.len(), 1);
    }

    #[test]
    fn several_guitars_with_one_playing_now() {
        let mut s = LlmSettings { share_rig: true, ..LlmSettings::default() };
        s.rig.guitars = vec![guitar("Strat", "single coils"), guitar("Les Paul", "humbuckers")];
        s.rig.current = 1;
        let j = s.rig_json();
        assert_eq!(j["playing_now"]["name"], "Les Paul");
        assert_eq!(j["all_guitars"].as_array().unwrap().len(), 2);
        assert!(j["how_to_use"].as_str().unwrap().contains("another of their guitars"));
    }

    #[test]
    fn a_current_guitar_that_is_gone_falls_back_to_the_first_and_the_list_is_bounded() {
        let mut r = Rig { guitars: (0..20).map(|i| guitar(&format!("g{i}"), "")).collect(), current: 15, ..Rig::default() };
        r.tidy();
        assert_eq!(r.guitars.len(), MAX_GUITARS);
        assert_eq!(r.current, 0);
        let mut none = Rig { current: 3, ..Rig::default() };
        none.tidy();
        assert_eq!(none.current, 0);
    }
}
