//! Which models have Focus tones, and the Focus on/off choice per effect.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use tonestrand_core::focus::{self, FocusModel, FocusSet};

fn set() -> Option<&'static FocusSet> {
    static SET: OnceLock<Option<FocusSet>> = OnceLock::new();
    SET.get_or_init(focus::load_builtin).as_ref()
}

/// The model's Focus tones, when it has any (cabs, IRs and the standard EQs have none).
pub fn model_for(symbol: &str) -> Option<&'static FocusModel> {
    set()?.model_for(symbol)
}

/// What the program knows about Focus on/off: the person's choices per effect (kept in the settings), the "open in Focus" default, and
/// whether a choice changed since the window last looked (to save the settings).
#[derive(Default)]
struct Modes {
    models: BTreeMap<String, bool>,
    default_on: bool,
    changed: bool,
}

fn modes() -> &'static Mutex<Modes> {
    static MODES: OnceLock<Mutex<Modes>> = OnceLock::new();
    MODES.get_or_init(Default::default)
}

/// Whether an effect shows Focus. The person's own choice for that effect wins, then `TONESTRAND_FOCUS=1` (pictures), then the
/// "open in Focus" setting, then Knobs.
pub(super) fn focus_choice(explicit: Option<bool>, env_on: bool, default_on: bool) -> bool {
    explicit.unwrap_or(env_on || default_on)
}

/// Hand the saved choices over at start (not in a picture run: pictures never depend on the owner's settings).
pub fn load_choices(models: BTreeMap<String, bool>, default_on: bool) {
    if let Ok(mut m) = modes().lock() {
        m.models = models;
        m.default_on = default_on;
        m.changed = false;
    }
}

/// The Settings page changed "open in Focus".
pub fn set_default(on: bool) {
    if let Ok(mut m) = modes().lock() {
        m.default_on = on;
    }
}

/// The person's choices if one changed since the last call (to be saved), else None.
pub fn take_changed_choices() -> Option<BTreeMap<String, bool>> {
    let mut m = modes().lock().ok()?;
    std::mem::take(&mut m.changed).then(|| m.models.clone())
}

/// Whether this model's panel shows Focus.
pub fn in_focus(symbol: &str) -> bool {
    let (explicit, default_on) = modes().lock().map(|m| (m.models.get(symbol).copied(), m.default_on)).unwrap_or((None, false));
    focus_choice(explicit, std::env::var("TONESTRAND_FOCUS").is_ok_and(|v| v == "1"), default_on)
}

pub fn set_focus(symbol: &str, on: bool) {
    if let Ok(mut m) = modes().lock() {
        m.models.insert(symbol.to_owned(), on);
        m.changed = true;
    }
}
