use std::time::{Duration, Instant};

use crate::msgpack::Value;

use super::*;
use crate::session::Session;

/// What the loop remembers between rounds about the link and the pedal's own messages.
pub(super) struct LinkState {
    /// The preset (setlist and index) last read as the loaded one.
    pub(super) last: Loaded,
    /// The pedal's own messages, counted for a second at a time and written to the activity list as
    /// "[seconds since the link opened] message ... xN", so that a message that comes all the time can be told from one
    /// that comes when something is done on the pedal. `written` caps what one session may write.
    link_opened: Instant,
    counted: Vec<(String, u32)>,
    counted_since: Instant,
    written: usize,
    /// When the app last asked the pedal to do something, and when a preset change was last followed: a message about the
    /// chain that comes soon after either is the pedal's echo, not something done on the unit.
    pub(super) last_own: Instant,
    /// When a block was moved on the unit (a message with a from and to block): read the preset again once it settles.
    reread_at: Option<Instant>,
    /// When a footswitch was last pressed on the unit (it sends a chain-looking message of its own right after).
    last_toggle: Instant,
}

impl LinkState {
    pub(super) fn new(last: Loaded) -> Self {
        LinkState {
            last,
            link_opened: Instant::now(),
            counted: Vec::new(),
            counted_since: Instant::now(),
            written: 0,
            last_own: Instant::now(),
            reread_at: None,
            last_toggle: Instant::now().checked_sub(Duration::from_secs(60)).unwrap_or_else(Instant::now),
        }
    }

    /// The pedal's own messages that came while nothing was asked of it: follow what they say.
    pub(super) fn on_notes(&mut self, s: &mut Session, send: &dyn Fn(Event), notes: &[(i64, Value)]) {
        self.follow_events(send, notes);
        self.record_messages(send, notes);
        self.follow_preset_changes(s, send, notes);
    }

    /// Tell the window about a block switched, picked or changed on the unit, and schedule a re-read when the chain changed.
    fn follow_events(&mut self, send: &dyn Fn(Event), notes: &[(i64, Value)]) {
        // A preset change on the pedal itself: find out which.
        use crate::proto::event::{BLOCK_ENABLED, PARAM_CHANGED};
        for (e, args) in notes {
            if *e == BLOCK_ENABLED {
                if let Some((block, on)) = block_enabled(args) {
                    self.last_toggle = std::time::Instant::now();
                    // While the chain is about to be read again the positions may be stale: the read brings the state.
                    if self.reread_at.is_none() {
                        send(Event::BlockEnabled(block, on));
                    }
                } else if args.get(crate::proto::key::EVENT_ARGS).and_then(|a| a.get(75)).is_some() {
                    // A block moved on the unit: read the preset again once it has settled.
                    self.reread_at = Some(reread_time(self.last_own, 500));
                } else {
                    // Any other change (a Helix sends one when a block is added or removed): read again.
                    self.reread_at = Some(reread_time(self.last_own, 500));
                }
            } else if *e == 39 && self.last_toggle.elapsed() >= Duration::from_millis(800) {
                // A block picked on the unit's screen (the same message comes with an added block too).
                if let Some(b) = args.get(crate::proto::key::EVENT_ARGS).and_then(|a| a.get(98)).and_then(Value::as_i64) {
                    send(Event::BlockSelected(b));
                }
            } else if *e == 42 || *e == 46 {
                // A snapshot picked on the pedal (the same number comes at the start and the end).
                if let Some(i) = args.get(crate::proto::key::SNAPSHOT).and_then(Value::as_i64).and_then(|i| usize::try_from(i).ok()) {
                    send(Event::SnapshotPicked(i));
                }
            } else if *e == 22 {
                // Steady noise, except when it carries the tempo (value 15, 16 on a Helix) as a number.
                if let Some(inner) = args.get(crate::proto::key::EVENT_ARGS) {
                    if matches!(inner.get(118).and_then(Value::as_i64), Some(15 | 16)) {
                        if let Some(bpm) = inner.get(119).and_then(Value::as_f64) {
                            send(Event::TempoChanged(bpm));
                        }
                    }
                }
            } else if *e == PARAM_CHANGED {
                if let Some((block, cab, index, value)) = param_changed(args).filter(|_| self.reread_at.is_none()) {
                    send(Event::ParamChanged(block, cab, index, value));
                }
            }
        }
    }

    /// Count the messages by their text, for the activity list, and write the counts out once a second.
    fn record_messages(&mut self, send: &dyn Fn(Event), notes: &[(i64, Value)]) {
        if RECORD_MESSAGES.load(std::sync::atomic::Ordering::Relaxed) {
            for (e, args) in notes {
                let line = message_line(*e, args);
                match self.counted.iter_mut().find(|(l, _)| *l == line) {
                    Some((_, n)) => *n += 1,
                    None => self.counted.push((line, 1)),
                }
            }
        }
        if !self.counted.is_empty() && self.counted_since.elapsed() >= Duration::from_secs(1) {
            let at = self.link_opened.elapsed().as_secs();
            for (line, n) in self.counted.drain(..) {
                if self.written < 400 {
                    self.written += 1;
                    send(Event::Info(if n > 1 { format!("[{at} s] {line} x{n}") } else { format!("[{at} s] {line}") }));
                }
            }
            self.counted_since = std::time::Instant::now();
        }
    }

    /// A preset change on the pedal, or a change in its chain: read the preset again, and follow another preset.
    fn follow_preset_changes(&mut self, s: &mut Session, send: &dyn Fn(Event), notes: &[(i64, Value)]) {
        use crate::proto::event::{PRESET_CHANGED, PRESET_CHANGED_ALT, PRESET_LOADED};
        let preset_event = notes.iter().any(|(e, _)| *e == PRESET_CHANGED || *e == PRESET_CHANGED_ALT || *e == PRESET_LOADED);
        // Picking the loaded preset again (to drop edits) brings the same index: a "loaded" message not caused by
        // this app still means the chain on the pedal may differ from the tab.
        let reloaded = notes.iter().any(|(e, _)| *e == PRESET_LOADED) && self.last_own.elapsed() > Duration::from_secs(2);
        // Something changed in the chain on the unit (not what this app just sent, and not the message a
        // footswitch press brings along): read the preset again shortly, so a burst makes one read.
        let chain_event = notes.iter().any(|(e, _)| {
            crate::proto::event::CHAIN_CHANGED.contains(e) && !(*e == 39 && self.last_toggle.elapsed() < Duration::from_millis(800))
        });
        if !preset_event && chain_event {
            self.reread_at = Some(reread_time(self.last_own, 400));
        }
        if preset_event {
            self.reread_at = None;
        }
        if self.reread_at.is_some_and(|t| t <= std::time::Instant::now()) {
            self.reread_at = None;
            if let Ok(i) = read_followed(s, send) {
                self.last = i;
            }
        }
        if preset_event {
            if let Ok((sl, idx, name)) = s.preset_info() {
                send(Event::Current(sl.max(0), idx, name));
                // Another preset was picked on the pedal: follow it.
                if changed_preset(self.last, sl, idx) || reloaded {
                    if let Ok(i) = read_followed_loaded(s, send) {
                        self.last = i;
                    }
                }
            }
        }
    }
}

/// A small question to the pedal after a while of nothing: false when it is gone for good (the link is reported
/// down and the loop should end).
pub(super) fn heartbeat(s: &mut Session, send: &dyn Fn(Event), st: &mut LinkState) -> bool {
    match s.preset_info() {
        Ok((sl, idx, name)) => {
            if changed_preset(st.last, sl, idx) && idx >= 0 {
                send(Event::Current(sl.max(0), idx, name));
                if let Ok(i) = read_followed_loaded(s, send) {
                    st.last = i;
                }
            }
        }
        Err(_) => {
            // No answer: open the loaded preset again so live edits land; if even that
            // fails, say the link is gone so the app offers to reconnect.
            match read_followed(s, send) {
                Ok(i) => {
                    st.last = i;
                    send(Event::Info("The pedal stopped answering for a while; picked the loaded preset up again".into()));
                }
                Err(e) => {
                    send(Event::Disconnected(format!("The pedal stopped answering ({e}). Connect again.")));
                    return false;
                }
            }
        }
    }
    true
}

/// Whether the pedal now has another preset loaded than the one last read: another index, or the same index in another
/// setlist (the pedal may report no setlist, -1, for the first one).
fn changed_preset(last: Loaded, setlist: i64, index: i64) -> bool {
    index != last.index || setlist.max(0) != last.setlist.max(0)
}

/// When to read the loaded preset again after a change on the unit: after `ms`, and never inside the two seconds after this
/// app's own last command (its echoes come then), so a change that lands inside that window is read later, not lost.
fn reread_time(last_own: std::time::Instant, ms: u64) -> std::time::Instant {
    let due = std::time::Instant::now() + Duration::from_millis(ms);
    due.max(last_own + Duration::from_millis(2000 + ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_setlist_with_the_same_index_is_a_change() {
        let at = Loaded { setlist: 0, index: 4 };
        assert!(!changed_preset(at, 0, 4));
        assert!(changed_preset(at, 0, 5));
        assert!(changed_preset(at, 1, 4), "same index, other setlist");
        // A unit that reports no setlist (-1) is on the first one.
        assert!(!changed_preset(at, -1, 4));
        assert!(!changed_preset(Loaded { setlist: -1, index: 4 }, 0, 4));
        // Nothing read yet (the loop's start-up value): any preset is a change.
        assert!(changed_preset(Loaded { setlist: -2, index: -2 }, 0, 0));
    }
}
