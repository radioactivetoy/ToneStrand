//! Exchanging two places of the loaded preset on the pedal.
//!
//! The pedal's "move block" is only known to work into an EMPTY place (the editor's "add an effect here" does exactly
//! that). Onto an effect it may replace what is there, so two effects never trade with one move: they go through a
//! spare empty place of the same path, and a move into an empty place is a single move.

use super::Cmd;
use crate::devpreset::{DevicePreset, Kind, SlotView};

/// Why two effects cannot trade places.
pub const NO_SPARE_PLACE: &str = "No empty place is left to trade two effects through. Remove or move an effect first.";

fn wire(path: i64, position: usize) -> i64 {
    20 * path + position as i64
}

/// The commands that exchange the places `a` and `b` of one path, or why that cannot be done safely.
pub fn swap_commands(preset: &DevicePreset, path: i64, a: usize, b: usize) -> Result<Vec<Cmd>, &'static str> {
    let slots: Vec<SlotView> = preset.slots().into_iter().filter(|s| s.path == path).collect();
    let (Some(sa), Some(sb)) = (slots.iter().find(|s| s.position == a), slots.iter().find(|s| s.position == b)) else {
        return Err("that place does not exist");
    };
    if a == b {
        return Err("pick two different places");
    }
    // Only effects and empty places trade: a move onto anything else (a split, a merge, an input or an output) could
    // replace it.
    if ![sa.kind, sb.kind].iter().all(|k| matches!(k, Kind::Block | Kind::Empty)) {
        return Err("only an effect and another effect or an empty place can trade places");
    }
    let mv = |from: usize, to: usize| Cmd::MoveBlock { from: wire(path, from), to: wire(path, to) };
    Ok(match (sa.kind == Kind::Block, sb.kind == Kind::Block) {
        (true, true) => {
            let spare = slots
                .iter()
                .filter(|s| s.kind == Kind::Empty && s.position != a && s.position != b)
                .min_by_key(|s| s.position.abs_diff(a))
                .ok_or(NO_SPARE_PLACE)?;
            vec![mv(a, spare.position), mv(b, a), mv(spare.position, b)]
        }
        (true, false) => vec![mv(a, b)],
        (false, true) => vec![mv(b, a)],
        (false, false) => Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::test_support::mini_hx_edit_dir;
    use crate::catalog::Catalog;

    /// A pedal whose "move block" replaces what it lands on: the worst case.
    fn on_pedal(p: &DevicePreset, cmds: &[Cmd]) -> Vec<Option<i64>> {
        let mut pedal: Vec<Option<i64>> = p.slots().iter().map(|s| (s.kind == Kind::Block).then(|| s.model.unwrap_or(0))).collect();
        for c in cmds {
            if let Cmd::MoveBlock { from, to } = c {
                let m = pedal[*from as usize].take();
                assert!(m.is_some(), "moved an empty place");
                pedal[*to as usize] = m;
            }
        }
        pedal
    }

    fn preset(c: &Catalog, empties: usize) -> DevicePreset {
        let amp = c.number_of_symbol("TS_TestAmp").unwrap();
        let delay = c.number_of_symbol("TS_TestDelayStereo").unwrap();
        let mut p =
            DevicePreset::path_for_tests((0..2 + empties).map(|_| crate::devpreset::block_slot(c, amp, None, true, true)).collect());
        p.place_model(c, 0, 1, delay, None);
        for i in 2..2 + empties {
            p.clear_slot(0, i);
        }
        p
    }

    #[test]
    fn two_effects_trade_through_a_spare_place_and_lose_nothing() {
        let c = Catalog::load(&mini_hx_edit_dir()).unwrap();
        let mut p = preset(&c, 1);
        let cmds = swap_commands(&p, 0, 0, 1).unwrap();
        assert_eq!(cmds.len(), 3);
        let pedal = on_pedal(&p, &cmds);
        p.swap_slots(0, 0, 1);
        let want: Vec<Option<i64>> = p.slots().iter().map(|s| (s.kind == Kind::Block).then(|| s.model.unwrap())).collect();
        assert_eq!(pedal, want);
    }

    #[test]
    fn a_place_with_itself_or_a_marker_is_refused() {
        let c = Catalog::load(&mini_hx_edit_dir()).unwrap();
        let p = preset(&c, 1);
        assert!(swap_commands(&p, 0, 1, 1).is_err());
        let mut q = preset(&c, 1);
        q.clear_slot(0, 1);
        assert!(swap_commands(&q, 0, 2, 2).is_err());
        let slots = p.slots();
        if let Some(m) = slots.iter().find(|s| !matches!(s.kind, Kind::Block | Kind::Empty)) {
            assert!(swap_commands(&p, m.path, 0, m.position).is_err());
        }
    }

    #[test]
    fn with_no_spare_place_nothing_is_sent() {
        let c = Catalog::load(&mini_hx_edit_dir()).unwrap();
        let p = preset(&c, 0);
        assert_eq!(swap_commands(&p, 0, 0, 1).err(), Some(NO_SPARE_PLACE));
    }

    #[test]
    fn an_effect_and_an_empty_place_is_one_move_into_the_empty_place() {
        let c = Catalog::load(&mini_hx_edit_dir()).unwrap();
        let p = preset(&c, 1);
        let cmds = swap_commands(&p, 0, 2, 1).unwrap();
        assert!(matches!(cmds.as_slice(), [Cmd::MoveBlock { from: 1, to: 2 }]));
    }
}
