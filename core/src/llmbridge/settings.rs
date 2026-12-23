//! The person's choices for the assistant, kept in the settings file (a new field has its value in `Default`).

use serde::{Deserialize, Serialize};

use super::Mode;

/// What the person plays and plays through: the same preset sounds very different through headphones and through a
/// guitar amp. Shared with the assistant only when the person turns sharing on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rig {
    pub guitar: String,
    pub pickups: String,
    /// "headphones", "studio monitors", "FRFR or PA speaker", "guitar amp (power amp in)", "guitar amp (front)", "audio interface".
    pub plays_through: String,
    pub style_and_taste: String,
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
            return serde_json::json!({"shared": false, "note": "The player has not shared their rig. Ask them what they play through (headphones, monitors, a guitar amp) and which guitar, then work from their answer."});
        }
        let r = &self.rig;
        serde_json::json!({"shared": true, "guitar": r.guitar, "pickups": r.pickups, "plays_through": r.plays_through, "style_and_taste": r.style_and_taste})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_and_asking_by_default_and_the_rig_is_private_until_shared() {
        let s = LlmSettings::default();
        assert!(!s.enabled && s.approve_each && !s.share_rig);
        assert_eq!(s.mode, Mode::Drafts);
        let mut s = LlmSettings::default();
        s.rig.guitar = "Strat".into();
        assert!(!s.rig_json().to_string().contains("Strat"));
        s.share_rig = true;
        assert!(s.rig_json().to_string().contains("Strat"));
    }

    #[test]
    fn an_old_settings_file_loads_with_the_assistant_off() {
        let s: LlmSettings = serde_json::from_str("{}").unwrap();
        assert!(!s.enabled);
    }
}
