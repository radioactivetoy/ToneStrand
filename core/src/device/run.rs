use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use super::*;
use crate::session::{Session, SessionError};

/// The thread's loop: take commands, do them in order, and follow the pedal's own messages while idle.
pub(crate) fn run(s: &mut Session, rx: &Receiver<Cmd>, send: &dyn Fn(Event)) {
    if let Err(e) = refresh(s, send) {
        send(Event::Error(format!("Could not read the preset list: {e}")));
    }
    // Open the preset that is playing, ready to edit.
    let last = match read_followed(s, send) {
        Ok(i) => i,
        Err(e) => {
            send(Event::Error(format!("Could not read the loaded preset: {e}")));
            Loaded { setlist: -2, index: -2 }
        }
    };
    let mut st = LinkState::new(last);
    // A small question every so often while nothing happens keeps the pedal's editing link
    // in use (left alone for long, live edits stopped landing) and finds out early when it
    // stopped answering, to pick the loaded preset up again.
    let mut last_beat = std::time::Instant::now();
    // Commands taken from the channel and not done yet. Everything already waiting is taken at once and the superseded knob values
    // are dropped (`coalesce_set_params`), then the queue is done in order before waiting for more.
    let mut backlog: VecDeque<Cmd> = VecDeque::new();
    loop {
        if backlog.is_empty() {
            match rx.recv_timeout(Duration::from_millis(40)) {
                Ok(c) => backlog.push_back(c),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        if !backlog.is_empty() {
            let mut waiting: Vec<Cmd> = backlog.drain(..).collect();
            while let Ok(c) = rx.try_recv() {
                waiting.push(c);
            }
            backlog = coalesce_set_params(waiting).into();
        }
        let cmd = backlog.pop_front();
        if cmd.is_some() {
            last_beat = std::time::Instant::now();
            st.last_own = std::time::Instant::now();
        }
        if cmd.is_none() && last_beat.elapsed() > Duration::from_secs(15) {
            last_beat = std::time::Instant::now();
            if !heartbeat(s, send, &mut st) {
                return;
            }
            continue;
        }
        let Some(cmd) = cmd else {
            match s.idle(Duration::from_millis(30)) {
                Ok(notes) => st.on_notes(s, send, &notes),
                Err(e) => return send(Event::Disconnected(e.to_string())),
            }
            continue;
        };
        if matches!(cmd, Cmd::Disconnect) {
            return send(Event::Disconnected("Disconnected".into()));
        }
        let _ = s.take_refused();
        let action = RefusedAction::of(&cmd);
        let refreshes = cmd.refreshes_live();
        let was_edit = cmd.is_live_edit();
        let saving = matches!(cmd, Cmd::SaveCurrent { .. });
        let result = execute(s, send, &mut st, cmd);
        // Measured from when the command ended: a slow one (a write, a backup) keeps its echoes out as well.
        st.last_own = std::time::Instant::now();
        for w in s.take_warnings() {
            send(Event::Info(w));
        }
        if let Err(e) = result {
            // A refusal behind the failure (not one met and handled on the way) is also shown plainly.
            if let Some(code) = s.take_refused().filter(|c| e.contains(&SessionError::Refused(*c).to_string())) {
                send(Event::Refused { code, action });
            }
            if refreshes {
                send(Event::EditFailed);
            }
            if saving {
                send(Event::SaveFailed);
            }
            send(Event::Error(e));
            // A transfer that stopped half way leaves the pedal mid-transfer: send nothing more, drop what was queued.
            if let Some(why) = s.broken() {
                return send(Event::Disconnected(why.to_owned()));
            }
            // Edits sent together depend on each other (a swap is three moves, the second onto the place the first
            // should have emptied): behind a failed one the rest are not sent, or a block can be moved onto another.
            if was_edit {
                while let Ok(c) = rx.try_recv() {
                    backlog.push_back(c);
                }
                let mut dropped = 0;
                backlog.retain(|c| {
                    let drop = c.is_live_edit();
                    if drop {
                        dropped += 1;
                        if c.refreshes_live() {
                            send(Event::EditFailed);
                        }
                    }
                    !drop
                });
                if dropped > 0 {
                    send(Event::Info(format!(
                        "{dropped} more change{} waiting behind it {} not sent, so the pedal and the window cannot disagree. The window shows what the pedal has.",
                        if dropped == 1 { "" } else { "s" },
                        if dropped == 1 { "was" } else { "were" }
                    )));
                }
            }
            // Whatever failed, re-open the loaded preset so the next live edit has a fresh link.
            if let Ok(i) = read_followed(s, send) {
                st.last = i;
            }
            last_beat = std::time::Instant::now();
        }
    }
}

/// Do one command, routed to the group of commands it belongs to.
fn execute(s: &mut Session, send: &dyn Fn(Event), st: &mut LinkState, cmd: Cmd) -> Result<(), String> {
    match cmd {
        Cmd::Disconnect => Ok(()), // handled by the loop
        Cmd::ReadInput => {
            let read = s
                .read_current()
                .map_err(|e| e.to_string())
                .and_then(|blob| crate::devpreset::DevicePreset::parse(&blob))
                .map(|d| crate::ears::input::input_source(&d));
            send(Event::InputRoute(read));
            Ok(())
        }
        c @ (Cmd::Refresh
        | Cmd::Presets(_)
        | Cmd::Select(..)
        | Cmd::FetchSlot { .. }
        | Cmd::WriteSlot { .. }
        | Cmd::SlotOp { .. }
        | Cmd::Rename { .. }
        | Cmd::Clear { .. }
        | Cmd::SaveCurrent { .. }
        | Cmd::WriteHlx { .. }
        | Cmd::SelfTest(_)) => preset_ops(s, send, &mut st.last, c),
        c @ (Cmd::SetParam { .. }
        | Cmd::SetHidden { .. }
        | Cmd::SetEnabled { .. }
        | Cmd::SetModel { .. }
        | Cmd::ReplaceBlock { .. }
        | Cmd::AddBlock { .. }
        | Cmd::SetRoute { .. }
        | Cmd::MoveBlock { .. }
        | Cmd::MoveSplit { .. }
        | Cmd::MoveJoin { .. }
        | Cmd::ClearBlock { .. }
        | Cmd::Snapshot(_)
        | Cmd::RenameSnapshot { .. }
        | Cmd::RestoreBlock { .. }
        | Cmd::Audition { .. }
        | Cmd::SetSetting { .. }
        | Cmd::RepairTable
        | Cmd::CopySnapshot { .. }) => live_ops(s, send, c),
        c @ (Cmd::SetCommandValues { .. }
        | Cmd::SetMomentary { .. }
        | Cmd::SetCommand { .. }
        | Cmd::AssignController { .. }
        | Cmd::AssignExpression { .. }
        | Cmd::AssignKnobCc { .. }
        | Cmd::SetBlockCc { .. }
        | Cmd::SnapshotKnobs { .. }
        | Cmd::UnassignController { .. }
        | Cmd::ControllerBound { .. }
        | Cmd::ControllerCc { .. }
        | Cmd::AssignFootswitch { .. }
        | Cmd::UnassignFootswitch { .. }) => control_ops(s, send, c),
        c @ (Cmd::Backup { .. } | Cmd::FullBackup { .. } | Cmd::RestoreAll { .. }) => backup_ops(s, send, &mut st.last, c),
        c @ (Cmd::ScanIrUsage { .. } | Cmd::RelinkIr { .. }) => irusage_ops(s, send, &mut st.last, c),
        c @ (Cmd::ListIrs
        | Cmd::ImportIrs { .. }
        | Cmd::ExportIrs { .. }
        | Cmd::RenameIr { .. }
        | Cmd::IrKinds(_)
        | Cmd::DeleteIrs { .. }) => ir_ops(s, send, c),
    }
}
