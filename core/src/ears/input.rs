//! Whether the pedal's Input block is set to the input the test sweep comes in on. Only reads: nothing is changed.

use crate::devpreset::{DevicePreset, Kind};
use crate::routes::{route_name, route_names};
use crate::snapshots::Family;

/// The first path's Input block: its address on the pedal and its source (route number), if the preset has one.
pub fn input_source(d: &DevicePreset) -> Option<(i64, i64)> {
    let input = d.slots().into_iter().filter(|s| s.kind == Kind::Input).min_by_key(|s| s.path)?;
    Some((input.wire_block(), d.io_route(input.path, input.position)?))
}

/// The route number of the re-amp input on this unit's Input block.
pub fn reamp_value(fam: Family) -> Option<i64> {
    route_names(fam, true, false).into_iter().find(|(_, n)| *n == reamp_name(fam)).map(|(v, _)| v)
}

/// Units whose "set the Input source" command has been checked on the pedal (the HX Stomp, 2026-12-24). On others the
/// player sets the Input block by hand.
pub fn can_switch(unit: i64) -> bool {
    unit == 2162694
}

/// What the re-amp input is called on this unit's Input block: USB 5/6 on a Stomp (one path), USB 3/4 on a Helix.
pub fn reamp_name(fam: Family) -> &'static str {
    if fam.paths == 1 {
        "USB 5/6"
    } else {
        "USB 3/4"
    }
}

#[derive(Debug, PartialEq)]
pub enum InputCheck {
    /// The Input block listens to the re-amp input.
    Ready,
    /// It listens to something else: the sweep would not reach the preset.
    Wrong { now: String, wanted: &'static str },
    /// Could not tell (no Input block read, or a number this program has no name for): the sweep may go on, since a
    /// result that did not come through the preset is refused by the match check.
    Unknown(String),
}

pub fn check(fam: Family, read: Result<Option<(i64, i64)>, String>) -> InputCheck {
    let wanted = reamp_name(fam);
    let route = match read {
        Err(e) => return InputCheck::Unknown(format!("the Input block could not be read ({e})")),
        Ok(None) => return InputCheck::Unknown("the preset has no Input block that could be read".into()),
        Ok(Some((_, r))) => r,
    };
    let Some(now) = route_name(fam, true, route) else {
        return InputCheck::Unknown(format!("the Input block has a source number this program does not know ({route})"));
    };
    if now == wanted {
        return InputCheck::Ready;
    }
    // Only a source this unit really offers is judged: the list must hold the wanted one too.
    if !route_names(fam, true, false).iter().any(|(_, n)| *n == wanted) {
        return InputCheck::Unknown(format!("this unit's list of sources has no {wanted}"));
    }
    InputCheck::Wrong { now: now.to_owned(), wanted }
}

impl InputCheck {
    /// The plain message when the sweep must not start.
    pub fn refusal(&self) -> Option<String> {
        match self {
            InputCheck::Wrong { now, wanted } => Some(format!(
                "not started: the pedal's Input block is set to {now}, so the test sweep would not go through the preset. Ask the player to set the Input block's source to {wanted} (on the pedal or in ToneStrand's Input block panel; do not save the preset like that), then try again. Nothing was played or recorded."
            )),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshots::family_of_device;

    const STOMP: i64 = 2162694;
    const FLOOR: i64 = 2162689;

    #[test]
    fn a_stomp_input_on_usb_5_6_is_ready_and_on_the_guitar_input_is_not() {
        let f = family_of_device(STOMP);
        assert_eq!(f.paths, 1);
        assert_eq!(check(f, Ok(Some((0, 6)))), InputCheck::Ready);
        let c = check(f, Ok(Some((0, 1))));
        assert_eq!(c, InputCheck::Wrong { now: "Main L/R".into(), wanted: "USB 5/6" });
        let msg = c.refusal().unwrap();
        assert!(msg.contains("Main L/R") && msg.contains("USB 5/6") && msg.contains("Nothing was played"), "{msg}");
    }

    #[test]
    fn a_helix_wants_usb_3_4_its_own_reamp_input() {
        let f = family_of_device(FLOOR);
        assert_eq!(f.paths, 2);
        assert_eq!(check(f, Ok(Some((0, 14)))), InputCheck::Ready, "USB 3/4");
        assert!(matches!(check(f, Ok(Some((0, 15)))), InputCheck::Wrong { .. }), "USB 5/6 is not the Helix's re-amp input");
        assert!(matches!(check(f, Ok(Some((0, 1)))), InputCheck::Wrong { .. }));
    }

    #[test]
    fn what_cannot_be_judged_lets_the_sweep_run() {
        let f = family_of_device(STOMP);
        for read in [Err("timed out".to_owned()), Ok(None), Ok(Some((0, 99)))] {
            let c = check(f, read);
            assert!(matches!(c, InputCheck::Unknown(_)), "{c:?}");
            assert!(c.refusal().is_none());
        }
    }
}
