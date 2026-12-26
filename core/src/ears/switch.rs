//! A test sweep with the Input block switched to the re-amp input for the run and put back afterwards. This is only the
//! decisions (what to do after each answer from the pedal), so every way it can go wrong is tested; the window does what
//! it says. Nothing is saved to the pedal: only the edit buffer changes, and the original source goes back whatever happens.

use serde_json::Value;

use super::input::{can_switch, check, reamp_name, reamp_value, InputCheck};
use crate::routes::route_name;
use crate::snapshots::Family;

/// What the window should do next.
#[derive(Debug, PartialEq)]
pub enum Action {
    /// Set the Input block at this address to this source (edit buffer only).
    SetInput { block: i64, value: i64 },
    /// Read the Input block back from the pedal; the answer comes to `on_read`.
    ReadInput,
    /// Start the listening (in the helper); its result comes to `on_listened`.
    StartListening,
    /// The pedal is out of reach with the Input block switched: put the original back when it is reachable again (the
    /// window keeps this, and only does it if the Input block still reads the re-amp input).
    RestoreLater { block: i64, orig: i64 },
    /// Answer the assistant. The run is over.
    Reply(Result<Value, String>),
}

#[derive(Debug)]
enum Phase {
    Reading,
    /// Switched, waiting for the read-back.
    Switching {
        block: i64,
        orig: i64,
    },
    /// Listening. `restore` is where to put the Input block back, when it was switched.
    Running {
        restore: Option<(i64, i64)>,
    },
    /// Put back, waiting for the read-back; `result` goes to the assistant afterwards.
    Restoring {
        block: i64,
        orig: i64,
        result: Result<Value, String>,
    },
    Done,
}

pub struct Sweep {
    fam: Family,
    switch: bool,
    phase: Phase,
    note: Option<String>,
}

impl Sweep {
    /// Starts a sweep on a unit; `unit` is its device id. The first action is always to read the Input block.
    pub fn start(unit: i64, fam: Family) -> (Sweep, Vec<Action>) {
        let switch = can_switch(unit) && reamp_value(fam).is_some();
        (Sweep { fam, switch, phase: Phase::Reading, note: None }, vec![Action::ReadInput])
    }

    /// Whether the listening itself is under way (it may take longer than a read from the pedal).
    pub fn running(&self) -> bool {
        matches!(self.phase, Phase::Running { .. })
    }

    pub fn finished(&self) -> bool {
        matches!(self.phase, Phase::Done)
    }

    /// Whether the pedal's Input block may now be on another source than the player's (a restore is due or under way).
    pub fn input_is_changed(&self) -> bool {
        matches!(self.phase, Phase::Switching { .. } | Phase::Running { restore: Some(_) } | Phase::Restoring { .. })
    }

    fn source_name(&self, orig: i64) -> String {
        route_name(self.fam, true, orig).map_or_else(|| format!("its earlier source (number {orig})"), str::to_owned)
    }

    fn by_hand(&self, orig: i64) -> String {
        format!(
            "WARNING: the pedal's Input block may still be on {}. Set it back to {} on the pedal or in ToneStrand's Input block panel (it was not saved).",
            reamp_name(self.fam),
            self.source_name(orig)
        )
    }

    fn reply(&mut self, r: Result<Value, String>) -> Vec<Action> {
        self.phase = Phase::Done;
        let r = match (r, self.note.take()) {
            (Ok(mut v), Some(n)) => {
                v["input_block"] = format!("Not checked: {n}. The match check decided whether the sweep came through the preset.").into();
                Ok(v)
            }
            (r, _) => r,
        };
        vec![Action::Reply(r)]
    }

    fn restore(&mut self, block: i64, orig: i64, result: Result<Value, String>) -> Vec<Action> {
        self.phase = Phase::Restoring { block, orig, result };
        vec![Action::SetInput { block, value: orig }, Action::ReadInput]
    }

    /// The pedal answered a read of the Input block (or it could not be read).
    pub fn on_read(&mut self, read: Result<Option<(i64, i64)>, String>) -> Vec<Action> {
        match std::mem::replace(&mut self.phase, Phase::Done) {
            Phase::Reading if !self.switch => {
                let c = check(self.fam, read);
                if let Some(why) = c.refusal() {
                    return self.reply(Err(why));
                }
                if let InputCheck::Unknown(why) = c {
                    self.note = Some(why);
                }
                self.phase = Phase::Running { restore: None };
                vec![Action::StartListening]
            }
            Phase::Reading => {
                let want = reamp_value(self.fam).unwrap_or(-1);
                match read {
                    Ok(Some((_, now))) if now == want => {
                        self.phase = Phase::Running { restore: None };
                        vec![Action::StartListening]
                    }
                    Ok(Some((block, orig))) => {
                        self.phase = Phase::Switching { block, orig };
                        vec![Action::SetInput { block, value: want }, Action::ReadInput]
                    }
                    other => {
                        let why = match other {
                            Err(e) => e,
                            _ => "the preset has no Input block".into(),
                        };
                        self.reply(Err(format!(
                            "not started: ToneStrand could not read the pedal's Input block ({why}), so it will not switch it. Ask the player to set the Input block's source to {} by hand (do not save the preset like that), then try again. Nothing was played or recorded.",
                            reamp_name(self.fam)
                        )))
                    }
                }
            }
            Phase::Switching { block, orig } => {
                let want = reamp_value(self.fam).unwrap_or(-1);
                match read {
                    Ok(Some((_, now))) if now == want => {
                        self.phase = Phase::Running { restore: Some((block, orig)) };
                        vec![Action::StartListening]
                    }
                    other => {
                        let seen = match other {
                            Ok(Some((_, n))) => format!("it reports {}", self.source_name(n)),
                            Ok(None) => "the Input block was not found".into(),
                            Err(e) => e,
                        };
                        self.restore(
                            block,
                            orig,
                            Err(format!(
                                "not started: the pedal did not take the switch of its Input block to {} ({seen}). Nothing was played or recorded.",
                                reamp_name(self.fam)
                            )),
                        )
                    }
                }
            }
            Phase::Restoring { orig, result, .. } => {
                let back = matches!(read, Ok(Some((_, now))) if now == orig);
                if back {
                    return self.reply(result);
                }
                let warn = self.by_hand(orig);
                self.reply(add_warning(result, &warn))
            }
            other => {
                self.phase = other; // a late answer: nothing to do
                vec![]
            }
        }
    }

    /// The listening ended with this result.
    pub fn on_listened(&mut self, result: Result<Value, String>) -> Vec<Action> {
        match std::mem::replace(&mut self.phase, Phase::Done) {
            Phase::Running { restore: None } => self.reply(result),
            Phase::Running { restore: Some((block, orig)) } => self.restore(block, orig, result),
            other => {
                self.phase = other;
                vec![]
            }
        }
    }

    /// The pedal (or the listening) did not answer in time.
    pub fn on_timeout(&mut self) -> Vec<Action> {
        match &self.phase {
            Phase::Reading | Phase::Switching { .. } => self.on_read(Err("the pedal did not answer in time".into())),
            Phase::Running { restore: None } => self.reply(Err("the listening took too long and was stopped".into())),
            Phase::Running { restore: Some((block, orig)) } => {
                let (block, orig) = (*block, *orig);
                self.restore(block, orig, Err("the listening took too long and was stopped".into()))
            }
            Phase::Restoring { orig, .. } => {
                let orig = *orig;
                let Phase::Restoring { result, .. } = std::mem::replace(&mut self.phase, Phase::Done) else { return vec![] };
                let warn = format!("The pedal did not confirm that the Input block went back. {}", self.by_hand(orig));
                self.reply(add_warning(result, &warn))
            }
            Phase::Done => vec![],
        }
    }

    /// The pedal's connection is gone (the USB cable, or the Box's Wi-Fi): nothing can be put back from here now.
    pub fn on_link_lost(&mut self) -> Vec<Action> {
        let orig = match self.phase {
            Phase::Switching { block, orig } | Phase::Restoring { block, orig, .. } => Some((block, orig)),
            Phase::Running { restore: Some(r) } => Some(r),
            _ => None,
        };
        let result = match std::mem::replace(&mut self.phase, Phase::Done) {
            Phase::Restoring { result, .. } => result,
            _ => Err("the pedal's connection was lost during the test".into()),
        };
        self.phase = Phase::Done;
        match orig {
            Some((block, o)) => {
                let w = format!(
                    "{} ToneStrand will put it back by itself when the pedal is connected again, if the same preset is still loaded.",
                    self.by_hand(o)
                );
                let mut out = vec![Action::RestoreLater { block, orig: o }];
                out.extend(self.reply(add_warning(result, &w)));
                out
            }
            None => self.reply(result),
        }
    }

    /// The assistant was switched off: put the Input block back (best effort) and answer.
    pub fn on_stopped(&mut self) -> Vec<Action> {
        let restore = match self.phase {
            Phase::Switching { block, orig } | Phase::Running { restore: Some((block, orig)) } => Some((block, orig)),
            _ => None,
        };
        let mut out = match restore {
            Some((block, orig)) => vec![Action::SetInput { block, value: orig }],
            None => vec![],
        };
        self.phase = Phase::Done;
        out.push(Action::Reply(Err("declined: the player switched the assistant off. The pedal's Input block was put back.".into())));
        out
    }
}

fn add_warning(result: Result<Value, String>, warn: &str) -> Result<Value, String> {
    match result {
        Ok(mut v) => {
            v["input_block_warning"] = warn.into();
            Ok(v)
        }
        Err(e) => Err(format!("{e} {warn}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshots::family_of_device;
    use serde_json::json;

    const STOMP: i64 = 2162694;
    const GUITAR: i64 = 1; // Main L/R
    const USB: i64 = 6; // USB 5/6
    const IN: i64 = 0; // the Input block's address

    fn stomp() -> (Sweep, Vec<Action>) {
        Sweep::start(STOMP, family_of_device(STOMP))
    }

    fn reply_of(a: &[Action]) -> &Result<Value, String> {
        match a {
            [.., Action::Reply(r)] => r,
            _ => panic!("no reply in {a:?}"),
        }
    }

    #[test]
    fn it_switches_runs_and_puts_the_original_back_reading_each_time() {
        let (mut s, first) = stomp();
        assert_eq!(first, vec![Action::ReadInput]);
        assert_eq!(s.on_read(Ok(Some((IN, GUITAR)))), vec![Action::SetInput { block: IN, value: USB }, Action::ReadInput]);
        assert!(s.input_is_changed());
        assert_eq!(s.on_read(Ok(Some((IN, USB)))), vec![Action::StartListening]);
        assert_eq!(s.on_listened(Ok(json!({"lufs": -20}))), vec![Action::SetInput { block: IN, value: GUITAR }, Action::ReadInput]);
        let done = s.on_read(Ok(Some((IN, GUITAR))));
        assert_eq!(reply_of(&done).as_ref().unwrap()["lufs"], -20);
        assert!(reply_of(&done).as_ref().unwrap().get("input_block_warning").is_none());
        assert!(s.finished() && !s.input_is_changed());
    }

    #[test]
    fn an_input_already_on_the_reamp_source_is_not_touched() {
        let (mut s, _) = stomp();
        assert_eq!(s.on_read(Ok(Some((IN, USB)))), vec![Action::StartListening]);
        assert!(!s.input_is_changed());
        let done = s.on_listened(Ok(json!({"ok": true})));
        assert!(reply_of(&done).is_ok()); // no restore: it was the player's own setting
    }

    #[test]
    fn a_failed_listening_still_puts_the_input_back() {
        let (mut s, _) = stomp();
        s.on_read(Ok(Some((IN, GUITAR))));
        s.on_read(Ok(Some((IN, USB))));
        assert_eq!(
            s.on_listened(Err("the audio helper ended".into())),
            vec![Action::SetInput { block: IN, value: GUITAR }, Action::ReadInput]
        );
        let done = s.on_read(Ok(Some((IN, GUITAR))));
        assert_eq!(reply_of(&done), &Err("the audio helper ended".to_owned()));
    }

    #[test]
    fn a_switch_the_pedal_did_not_take_is_undone_and_nothing_runs() {
        let (mut s, _) = stomp();
        s.on_read(Ok(Some((IN, GUITAR))));
        let a = s.on_read(Ok(Some((IN, GUITAR)))); // still on the guitar input
        assert_eq!(a, vec![Action::SetInput { block: IN, value: GUITAR }, Action::ReadInput]);
        let done = s.on_read(Ok(Some((IN, GUITAR))));
        let e = reply_of(&done).as_ref().unwrap_err();
        assert!(e.contains("did not take the switch") && e.contains("Main L/R") && e.contains("Nothing was played"), "{e}");
    }

    #[test]
    fn if_it_cannot_be_put_back_the_player_is_told_what_to_set() {
        let (mut s, _) = stomp();
        s.on_read(Ok(Some((IN, GUITAR))));
        s.on_read(Ok(Some((IN, USB))));
        s.on_listened(Ok(json!({"lufs": -20})));
        let done = s.on_read(Ok(Some((IN, USB)))); // read-back still USB 5/6
        let w = reply_of(&done).as_ref().unwrap()["input_block_warning"].as_str().unwrap().to_owned();
        assert!(w.contains("WARNING") && w.contains("Main L/R") && w.contains("USB 5/6"), "{w}");
        // The same when the read-back fails or never comes.
        let (mut s, _) = stomp();
        s.on_read(Ok(Some((IN, GUITAR))));
        s.on_read(Ok(Some((IN, USB))));
        s.on_listened(Err("x".into()));
        let done = s.on_timeout();
        assert!(reply_of(&done).as_ref().unwrap_err().contains("Set it back to Main L/R"));
    }

    #[test]
    fn a_dead_helper_a_timeout_a_lost_pedal_and_a_stop_all_end_with_the_input_handled() {
        // Listening takes too long: put back.
        let (mut s, _) = stomp();
        s.on_read(Ok(Some((IN, GUITAR))));
        s.on_read(Ok(Some((IN, USB))));
        assert_eq!(s.on_timeout(), vec![Action::SetInput { block: IN, value: GUITAR }, Action::ReadInput]);
        // The pedal goes away while switched: nothing can be sent, the player is told.
        let (mut s, _) = stomp();
        s.on_read(Ok(Some((IN, GUITAR))));
        s.on_read(Ok(Some((IN, USB))));
        let done = s.on_link_lost();
        assert_eq!(done[0], Action::RestoreLater { block: IN, orig: GUITAR }, "kept to do when the pedal is back");
        let e = reply_of(&done).as_ref().unwrap_err();
        assert!(e.contains("Set it back to Main L/R") && e.contains("by itself when the pedal is connected again"), "{e}");
        // Switched off in the middle: a restore is still sent.
        let (mut s, _) = stomp();
        s.on_read(Ok(Some((IN, GUITAR))));
        s.on_read(Ok(Some((IN, USB))));
        let a = s.on_stopped();
        assert_eq!(a[0], Action::SetInput { block: IN, value: GUITAR });
        assert!(s.finished());
    }

    #[test]
    fn an_unreadable_original_is_never_switched() {
        for read in [Err("no answer".to_owned()), Ok(None)] {
            let (mut s, _) = stomp();
            let a = s.on_read(read);
            assert!(!a.iter().any(|x| matches!(x, Action::SetInput { .. })), "{a:?}");
            let e = reply_of(&a).as_ref().unwrap_err();
            assert!(e.contains("by hand") && e.contains("USB 5/6") && e.contains("Nothing was played"), "{e}");
        }
        let (mut s, _) = stomp();
        let a = s.on_timeout(); // the pedal never answered the first read
        assert!(reply_of(&a).is_err());
    }

    #[test]
    fn units_not_checked_keep_the_manual_way() {
        let floor = 2162689;
        let (mut s, _) = Sweep::start(floor, family_of_device(floor));
        let a = s.on_read(Ok(Some((IN, 1))));
        assert!(!a.iter().any(|x| matches!(x, Action::SetInput { .. })));
        assert!(reply_of(&a).as_ref().unwrap_err().contains("USB 3/4"));
        let (mut s, _) = Sweep::start(floor, family_of_device(floor));
        assert_eq!(s.on_read(Ok(Some((IN, 14)))), vec![Action::StartListening]);
        let (mut s, _) = Sweep::start(floor, family_of_device(floor));
        assert_eq!(s.on_read(Err("x".into())), vec![Action::StartListening], "unreadable: runs, the match check protects");
        let done = s.on_listened(Ok(json!({})));
        assert!(reply_of(&done).as_ref().unwrap().get("input_block").is_some());
    }
}
