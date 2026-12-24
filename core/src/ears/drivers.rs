//! Which multichannel (ASIO) driver belongs to the connected pedal, and which of its channels carry what.
//! Pure logic (the registry reading is in `src/asio.rs`) so it can be tested anywhere.

/// Which driver channels (from 0) carry what, per family of units. Documented by Line 6 and the Helix Help site:
/// HX Stomp: USB out 1/2 processed, 5/6 dry guitar, USB in 5/6 re-amp. Helix Floor/LT/Rack: out 1/2 processed,
/// 7/8 dry DI, in 3/4 re-amp. Anything else (HX Effects...) is not known: only the processed sound is recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Map {
    pub wet: [usize; 2],
    pub dry: Option<[usize; 2]>,
    pub reamp: Option<[usize; 2]>,
}

/// The channel map for a driver's registry name, or None when it is not a driver for a Helix or HX pedal. Those
/// are never opened: other Line 6 products (POD Express, THR II...) have drivers of their own.
pub fn map_for(key: &str) -> Option<Map> {
    let k = key.to_lowercase();
    if k.contains("stomp") {
        Some(Map { wet: [0, 1], dry: Some([4, 5]), reamp: Some([4, 5]) })
    } else if k.contains("helix") {
        Some(Map { wet: [0, 1], dry: Some([6, 7]), reamp: Some([2, 3]) })
    } else if k.split(|c: char| !c.is_alphanumeric()).any(|w| w == "hx") {
        Some(Map { wet: [0, 1], dry: None, reamp: None })
    } else {
        None
    }
}

/// A driver's model name without "ASIO", lower case: "ASIO HX Stomp" is "hx stomp".
pub fn model(key: &str) -> String {
    key.to_lowercase().replace("asio", "").trim().to_owned()
}

/// Which of the registered driver names to try, in order. `hint` is the audio device's own name from the system
/// ("Digital Audio Interface (Line 6 HX Stomp)"): only drivers whose model it contains are used, because another
/// unit's driver has another channel map and fails without that unit. With no hint every Helix/HX driver is tried.
pub fn candidates<'a>(registered: &'a [String], hint: &str) -> Result<Vec<&'a str>, String> {
    let eligible: Vec<&str> = registered.iter().map(String::as_str).filter(|k| map_for(k).is_some()).collect();
    if eligible.is_empty() {
        return Err(format!(
            "no multichannel driver for a Helix or HX pedal is registered (found: {})",
            if registered.is_empty() { "none".to_owned() } else { registered.join(", ") }
        ));
    }
    let hint = hint.trim().to_lowercase();
    if hint.is_empty() {
        return Ok(eligible);
    }
    let matching: Vec<&str> = eligible.iter().copied().filter(|k| hint.contains(&model(k))).collect();
    if matching.is_empty() {
        return Err(format!("no driver for '{hint}' is registered; the Helix/HX drivers found are: {}", eligible.join(", ")));
    }
    Ok(matching)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pc() -> Vec<String> {
        ["ASIO Helix", "ASIO HX Stomp", "ASIO POD Express", "ASIO THRII", "FiiO USB DAC ASIO Driver", "Realtek ASIO", "TONEX ASIO Driver"]
            .iter()
            .map(|s| s.to_string())
            .collect()
    }

    #[test]
    fn the_connected_stomps_own_driver_is_picked_not_the_helix_one() {
        let r = pc();
        assert_eq!(candidates(&r, "Digital Audio Interface (Line 6 HX Stomp)").unwrap(), vec!["ASIO HX Stomp"]);
        assert_eq!(candidates(&r, "Speakers (Line 6 Helix)").unwrap(), vec!["ASIO Helix"]);
    }

    #[test]
    fn other_products_drivers_are_never_candidates() {
        let r = pc();
        assert_eq!(candidates(&r, "").unwrap(), vec!["ASIO Helix", "ASIO HX Stomp"]);
        let only_others: Vec<String> = ["ASIO POD Express", "ASIO THRII", "Realtek ASIO"].iter().map(|s| s.to_string()).collect();
        let e = candidates(&only_others, "").unwrap_err();
        assert!(e.contains("POD Express") && e.contains("no multichannel driver"), "{e}");
    }

    #[test]
    fn an_unknown_unit_says_what_was_found_instead_of_guessing() {
        let e = candidates(&pc(), "Line 6 HX Effects").unwrap_err();
        assert!(e.contains("ASIO Helix") && e.contains("ASIO HX Stomp"), "{e}");
    }

    #[test]
    fn channel_maps_follow_the_unit() {
        assert_eq!(map_for("ASIO HX Stomp").unwrap().reamp, Some([4, 5]));
        assert_eq!(map_for("ASIO Helix").unwrap().dry, Some([6, 7]));
        assert_eq!(map_for("ASIO HX Effects").unwrap().dry, None);
        assert!(map_for("ASIO THRII").is_none() && map_for("ASIO POD Express").is_none() && map_for("TONEX ASIO Driver").is_none());
    }
}
