use super::*;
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
