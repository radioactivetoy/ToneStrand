use super::*;

/// The block a command touches, for the commands that name one and change only that block (the others count as touching everything).
pub(super) fn block_of(c: &Cmd) -> Option<i64> {
    match c {
        Cmd::SetParam { block, .. }
        | Cmd::SetHidden { block, .. }
        | Cmd::SetEnabled { block, .. }
        | Cmd::SetModel { block, .. }
        | Cmd::ReplaceBlock { block, .. }
        | Cmd::ClearBlock { block } => Some(*block),
        _ => None,
    }
}

/// Drop each `SetParam` that a later `SetParam` for the same knob (block, path, index) replaces: only the newest value matters, and
/// a fast drag (a Focus pad sends about nine knobs every 50 ms, each a round trip to the pedal) must not leave the pedal catching up.
/// Everything else keeps its place, and nothing is dropped across another command for the same block (a `SetEnabled` or `SetModel`
/// between two values of one knob keeps both) or across a command that names no block (a preset change, a snapshot...).
pub fn coalesce_set_params(cmds: Vec<Cmd>) -> Vec<Cmd> {
    let key = |c: &Cmd| match c {
        Cmd::SetParam { block, path, index, .. } => Some((*block, *path, *index)),
        _ => None,
    };
    let mut drop = vec![false; cmds.len()];
    for i in 0..cmds.len() {
        let Some(k) = key(&cmds[i]) else { continue };
        for later in cmds.iter().skip(i + 1) {
            if key(later) == Some(k) {
                drop[i] = true;
                break;
            }
            // Another SetParam is no obstacle; a command for another block is none; anything else is.
            let ok = matches!(later, Cmd::SetParam { .. }) || block_of(later).is_some_and(|b| b != k.0);
            if !ok {
                break;
            }
        }
    }
    cmds.into_iter().zip(drop).filter(|(_, d)| !d).map(|(c, _)| c).collect()
}

#[cfg(test)]
mod coalesce_tests {
    use super::*;
    use crate::msgpack::Value;

    fn p(block: i64, index: i64, v: f32) -> Cmd {
        Cmd::SetParam { block, path: 0, index, value: Value::F32(v) }
    }

    /// A short name for each command, to compare lists.
    fn names(cmds: &[Cmd]) -> Vec<String> {
        cmds.iter()
            .map(|c| match c {
                Cmd::SetParam { block, index, value, .. } => format!("P{block}.{index}={}", value.as_f64().unwrap()),
                Cmd::SetEnabled { block, .. } => format!("E{block}"),
                Cmd::SetHidden { block, index, .. } => format!("H{block}.{index}"),
                Cmd::Snapshot(n) => format!("S{n}"),
                Cmd::Refresh => "R".into(),
                _ => "?".into(),
            })
            .collect()
    }

    #[test]
    fn a_later_value_for_the_same_knob_replaces_the_earlier_one() {
        let out = coalesce_set_params(vec![p(1, 0, 0.1), p(1, 0, 0.2), p(1, 0, 0.3)]);
        assert_eq!(names(&out), vec!["P1.0=0.30000001192092896"]);
    }

    #[test]
    fn different_knobs_are_all_kept_in_order() {
        let out = coalesce_set_params(vec![p(1, 0, 0.1), p(1, 1, 0.2), p(2, 0, 0.3), p(1, 0, 0.4), p(1, 1, 0.5)]);
        // The first two are superseded (a flush of nine knobs, twice, leaves the newest nine); the rest keep their order.
        assert_eq!(out.len(), 3);
        assert_eq!(names(&out)[0], "P2.0=0.30000001192092896");
        assert!(names(&out)[1].starts_with("P1.0=0.4") && names(&out)[2].starts_with("P1.1=0.5"));
    }

    #[test]
    fn other_commands_never_move_or_vanish() {
        let out = coalesce_set_params(vec![
            Cmd::Snapshot(2),
            p(1, 0, 0.1),
            Cmd::SetHidden { block: 3, cab: false, index: 4, value: Value::F32(0.0) },
            p(1, 0, 0.2),
            Cmd::Refresh,
        ]);
        // The SetHidden is for another block: no obstacle, the first value is dropped; the others stay put.
        assert_eq!(names(&out), vec!["S2", "H3.4", "P1.0=0.20000000298023224", "R"]);
    }

    #[test]
    fn a_command_for_the_same_block_between_two_values_keeps_both() {
        let out = coalesce_set_params(vec![p(1, 0, 0.1), Cmd::SetEnabled { block: 1, enabled: false }, p(1, 0, 0.2)]);
        assert_eq!(out.len(), 3);
        let out = coalesce_set_params(vec![
            p(1, 0, 0.1),
            Cmd::SetHidden { block: 1, cab: false, index: 9, value: Value::F32(0.0) },
            p(1, 0, 0.2),
        ]);
        assert_eq!(out.len(), 3);
        // A command naming no block (a snapshot change, a refresh) is a barrier too.
        let out = coalesce_set_params(vec![p(1, 0, 0.1), Cmd::Snapshot(1), p(1, 0, 0.2)]);
        assert_eq!(out.len(), 3);
        // ...while one for another block is not.
        let out = coalesce_set_params(vec![p(1, 0, 0.1), Cmd::SetEnabled { block: 2, enabled: true }, p(1, 0, 0.2)]);
        assert_eq!(out.len(), 2);
    }
}
