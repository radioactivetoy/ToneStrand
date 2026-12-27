use super::*;
use crate::msgpack::Value;
use crate::session::Session;

/// Commands on controllers, footswitches and the Command Center of the loaded preset.
pub(super) fn control_ops(s: &mut Session, send: &dyn Fn(Event), cmd: Cmd) -> Result<(), String> {
    match cmd {
        Cmd::SetCommandValues { snapshot, slot, args } => {
            change_command_center(s, send, CcChange::Values { snapshot, slot, args }).map(|_| ())?;
            send(Event::Done("Command Center changed on the pedal (Save on pedal keeps it)".into()));
        }
        Cmd::SetMomentary { slot, momentary } => {
            change_command_center(s, send, CcChange::Momentary { slot, momentary }).map(|_| ())?;
            send(Event::Done("Footswitch changed on the pedal (Save on pedal keeps it)".into()));
        }
        Cmd::SetCommand { slot, id, args } => {
            change_command_center(s, send, CcChange::Type { slot, id, args }).map(|_| ())?;
            send(Event::Done("Command Center changed on the pedal (Save on pedal keeps it)".into()));
        }
        Cmd::AssignController { block, cab, index, controller, cc } => {
            s.assign_controller(block, cab, index, controller, cc).map_err(|e| e.to_string())?;
            read_live(s, send)?;
            send(Event::Done("Controller assigned".into()));
        }
        Cmd::AssignExpression { block, cab, index, controller, min, max } => {
            // What the preset holds per snapshot before, to see that adding a controller did not disturb it.
            let snaps_before =
                s.read_current().ok().and_then(|b| crate::devpreset::DevicePreset::parse(&b).ok()).map(|p| p.snapshot_controlled());
            s.assign_controller(block, cab, index, controller, 4).map_err(|e| e.to_string())?;
            s.controller_bound(false, block, cab, index, min.clone()).map_err(|e| e.to_string())?;
            s.controller_bound(true, block, cab, index, max.clone()).map_err(|e| e.to_string())?;
            // Ask the pedal what it now holds, and show that in the window whatever it is.
            let blob = s.read_current().map_err(|e| e.to_string())?;
            let parsed = crate::devpreset::DevicePreset::parse(&blob).ok();
            let held = parsed.as_ref().and_then(|p| {
                p.controllers().into_iter().find(|c| c.kind == 0 && c.wire == block && c.cab == cab && c.index as i64 == index)
            });
            let snaps_after = parsed.as_ref().map(|p| p.snapshot_controlled());
            read_live(s, send)?;
            if let (Some(before), Some(after)) = (&snaps_before, &snaps_after) {
                if before != after {
                    return Err(format!(
                        "Adding the expression pedal changed the knobs' own values per snapshot on the pedal ({} knobs had them before, {} now). Do not save: reload the preset on the pedal without saving, and tell the maintainer.",
                        before.len(),
                        after.len()
                    ));
                }
            }
            match held {
                Some(c) if c.controller == controller && same_bound(&c.min, &min) && same_bound(&c.max, &max) => {
                    send(Event::Done("Expression pedal assigned, range checked on the pedal".into()));
                }
                Some(c) => {
                    return Err(format!(
                        "The pedal did not keep the expression pedal as asked: it holds pedal {} from {} to {} (asked pedal {controller} from {} to {}). Check the assignment in ToneStrand.",
                        c.controller,
                        shown_bound(&c.min),
                        shown_bound(&c.max),
                        shown_bound(&min),
                        shown_bound(&max)
                    ));
                }
                None => {
                    return Err(
                        "The pedal does not show the expression pedal assignment after it was made. Check the preset in ToneStrand.".into(),
                    )
                }
            }
        }
        Cmd::SetBlockCc { block, cc } => {
            let before = crate::devpreset::DevicePreset::parse(&s.read_current().map_err(|e| e.to_string())?)?;
            let mut doc = before.clone();
            if !doc.set_block_cc(block, cc) {
                return Err("this preset has no room for another assignment (or its document has no table of them)".into());
            }
            // Only the edit buffer is written: nothing is stored in a slot, and switching presets drops it.
            s.write_edit_buffer(doc.encode_checked()?).map_err(|e| e.to_string())?;
            let back = crate::devpreset::DevicePreset::parse(&s.read_current().map_err(|e| e.to_string())?)?;
            read_live(s, send)?;
            // The block's assignment is what was asked, and every other assignment reads the same as before.
            let others = |p: &crate::devpreset::DevicePreset| {
                p.controllers()
                    .iter()
                    .filter(|c| !(c.kind == 2 && c.wire == block))
                    .map(|c| (c.controller, c.kind, c.wire, c.index))
                    .collect::<Vec<_>>()
            };
            if back.block_cc(block) != cc || others(&back) != others(&before) || back.snapshot_controlled() != before.snapshot_controlled()
            {
                return Err(format!(
                    "The pedal did not keep the on/off assignment as asked (it holds {:?} for this block, asked {cc:?}), or other assignments changed. Do not save: reload the preset on the pedal without saving.",
                    back.block_cc(block)
                ));
            }
            send(Event::Done(match cc {
                Some(cc) => format!("On/off on MIDI CC {cc} (Save on pedal keeps it)"),
                None => "On/off taken off its MIDI CC (Save on pedal keeps it)".into(),
            }));
        }
        Cmd::SnapshotKnobs { block, controller, indices } => {
            for index in indices {
                s.assign_controller(block, false, index, controller, 4).map_err(|e| e.to_string())?;
            }
            send(Event::Done("Knobs put on snapshots".into()));
        }
        Cmd::UnassignController { block, cab, index } => {
            s.unassign_controller(block, cab, index).map_err(|e| e.to_string())?;
            read_live(s, send)?;
            send(Event::Done("Controller removed".into()));
        }
        Cmd::ControllerBound { max, block, cab, index, value } => {
            s.controller_bound(max, block, cab, index, value).map_err(|e| e.to_string())?;
        }
        Cmd::ControllerCc { block, cab, index, cc } => {
            s.controller_cc(block, cab, index, cc).map_err(|e| e.to_string())?;
        }
        Cmd::AssignFootswitch { block, fs } => {
            s.assign_footswitch(block, fs).map_err(|e| e.to_string())?;
            read_live(s, send)?;
            send(Event::Done(format!("Block on footswitch {fs}")));
        }
        Cmd::UnassignFootswitch { block, fs } => {
            s.unassign_footswitch(block, fs).map_err(|e| e.to_string())?;
            read_live(s, send)?;
            send(Event::Done("Footswitch removed".into()));
        }
        _ => unreachable!("`execute` sends only this group's commands here"),
    }
    Ok(())
}

/// Two controller ends are the same when they differ by less than a rounding error (the pedal stores single floats).
fn same_bound(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => (x - y).abs() <= 1e-4 * (1.0 + x.abs().max(y.abs())),
        _ => a == b,
    }
}

fn shown_bound(v: &Value) -> String {
    v.as_f64().map_or_else(|| "?".into(), |x| format!("{x:.2}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_controller_end_that_was_reset_to_the_full_range_is_not_the_same() {
        assert!(same_bound(&Value::F32(3.0), &Value::F64(3.0)));
        assert!(same_bound(&Value::F32(0.1), &Value::F64(0.1)));
        assert!(!same_bound(&Value::F32(10.0), &Value::F64(6.0)));
        assert!(!same_bound(&Value::F32(0.0), &Value::F64(3.0)));
    }
}
