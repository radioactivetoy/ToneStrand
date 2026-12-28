//! The link's life: polling the device thread and the background jobs, connecting, disconnecting and reconnecting.

use super::devices::{follow_decision, Follow};
use super::*;

impl App {
    pub(in crate::window) fn poll(&mut self, ctx: &egui::Context) {
        if let Some(e) = boxes::take_save_error() {
            self.note(LogLevel::Bad, e);
        }
        // The USB list is read on another thread (the call can take a while); its answer is taken here.
        if let Some(rx) = &self.usb_job {
            match rx.try_recv() {
                Ok(list) => {
                    self.usb = list;
                    self.usb_job = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.usb_job = None,
            }
        }
        if let Some((host, rx)) = &self.relay_job {
            match rx.try_recv() {
                Ok(done) => {
                    let host = host.clone();
                    self.relay_job = None;
                    match done {
                        Ok(()) => self.note(LogLevel::Good, "Relay mode is on."),
                        Err(e) => self.note(LogLevel::Bad, e),
                    }
                    self.check_box(host);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.relay_job = None,
            }
        }
        if self.usb_job.is_none() && self.usb_scanned.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) {
            if self.screenshot.is_some() {
                // Pictures read it here and now, so they are the same every time.
                self.usb = wire::list_usb_pedals();
            } else {
                let (tx, rx) = channel();
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(wire::list_usb_pedals());
                    ctx.request_repaint();
                });
                self.usb_job = Some(rx);
            }
            self.usb_scanned = Some(Instant::now());
            // "Follow the computer": pick up a change of its light or dark setting.
            if self.settings.theme == "system" && theme::wants_light("system", ctx) != theme::is_light() {
                theme::set_light(!theme::is_light());
                theme::apply(ctx);
            }
        }
        self.maybe_reconnect(ctx);
        // A box that did not answer (it changed network, or went into direct mode) is looked for again by its .local name every
        // few seconds, so it is found at its new address in seconds, not minutes.
        let unanswered = matches!(&self.status, Some((_, Err(_)))) || (self.boxes.is_empty() && self.settings.discover_boxes);
        if unanswered && self.box_lookup_at.is_none_or(|t| t.elapsed() > Duration::from_secs(5)) {
            self.box_lookup_at = Some(Instant::now());
            boxes::lookup_local_names_once(self.box_tx.clone());
        }
        let mut moved: Option<String> = None;
        while let Ok(b) = self.box_rx.try_recv() {
            if let Some(pos) = self.boxes.iter().position(|x| (!b.id.is_empty() && x.id == b.id) || x.host == b.host) {
                let known = self.boxes[pos].clone();
                let paired = self.settings.token_for(&known).is_some();
                match follow_decision(&known, &b, paired, self.settings.trusted_for(&known.id)) {
                    Follow::Automatic => {
                        // The same box at another address: follow it and ask it again.
                        moved = Some(b.host.clone());
                        self.boxes[pos].host = b.host.clone();
                    }
                    Follow::Ask => {
                        // A paired box at an address we don't know: it would be sent the saved token, so wait for a yes.
                        let key = (known.id.clone(), b.host.clone());
                        if !self.moved_declined.contains(&key) && !self.moved_boxes.iter().any(|m| m.id == key.0 && m.host == key.1) {
                            self.moved_boxes.retain(|m| m.id != key.0);
                            self.moved_boxes.push(MovedBox { name: known.name.clone(), id: key.0, host: key.1 });
                        }
                    }
                    Follow::Ignore => {}
                }
                let existing = &mut self.boxes[pos];
                if existing.id.is_empty() {
                    existing.id = b.id.clone();
                }
            } else {
                self.note(LogLevel::Info, format!("Found {} at {}", b.name, b.host));
                self.boxes.push(b);
            }
        }
        if let Some(host) = moved {
            self.note(LogLevel::Info, format!("The box is now at {host}"));
            self.check_box(host);
        }
        if let Some((host, rx)) = &self.status_rx {
            if let Ok(r) = rx.try_recv() {
                let host = host.clone();
                // Learn the box id from its status, so its token is kept by id.
                if let Ok(st) = &r {
                    if let Some(b) = self.boxes.iter_mut().find(|b| b.host == host) {
                        if b.id.is_empty() && !st.id.is_empty() {
                            b.id = st.id.clone();
                        }
                    }
                }
                self.status = Some((host, r));
                self.status_rx = None;
            }
        }
        if let Some(p) = &self.pairing {
            if let Ok(r) = p.rx.try_recv() {
                let key = p.key.clone();
                let host = p.host.clone();
                self.pairing = None;
                match r {
                    Ok(token) => {
                        self.settings.tokens.insert(key, token);
                        if let Some(b) = self.boxes.iter().find(|b| b.host == host).cloned() {
                            self.settings.saved.retain(|s| s.host != b.host);
                            self.settings.saved.push(b);
                        }
                        self.settings.save();
                        self.note(LogLevel::Good, "Paired with the box. You can connect now.");
                        self.pair_note = Some((host, LogLevel::Good, "Paired. You can connect now.".into()));
                    }
                    Err(e) => {
                        self.note(LogLevel::Bad, format!("Pairing failed: {e}"));
                        self.pair_note = Some((host, LogLevel::Bad, format!("Pairing failed: {e}")));
                    }
                }
            }
        }

        let mut events = Vec::new();
        let mut gone = std::mem::take(&mut self.link_dead);
        if let Some(l) = &self.link {
            let (e, g) = drain_events(&l.rx);
            events = e;
            gone |= g;
        }
        for e in events {
            self.on_event(e);
        }
        // The pedal thread is gone without having said so (it stopped, or a send found nobody listening). What it did say
        // was handled first; if that already ended the link there is nothing left to do.
        if gone && self.link.is_some() {
            self.on_event(Event::Disconnected("The link to the pedal stopped".into()));
        }
        if self.link.is_some() || self.pairing.is_some() || self.status_rx.is_some() {
            ctx.request_repaint_after(Duration::from_millis(200));
        } else {
            ctx.request_repaint_after(Duration::from_secs(2));
        }
    }

    /// After a USB pedal dropped out: once it has left the USB list and shows up again (it
    /// was unplugged and plugged back in), connect to it once more. Never for a ToneStrand Box,
    /// and never after the person pressed Disconnect.
    /// Make a dropped link again: a few tries, further and further apart. A USB pedal that has
    /// left the USB list is waited for (that costs no tries); a link that dropped while the
    /// pedal is still there, and a ToneStrand Box, are tried again after a short pause.
    fn maybe_reconnect(&mut self, ctx: &egui::Context) {
        if !self.settings.auto_reconnect || self.user_disconnected {
            self.reconnect = None;
            return;
        }
        let Some(r) = self.reconnect.as_mut() else { return };
        if r.trying || self.link.is_some() || Instant::now() < r.next {
            return;
        }
        if let Target::Usb { pid } = &r.target {
            if !self.usb.iter().any(|p| p.pid == *pid) {
                r.waiting = true;
                return;
            }
            if r.waiting {
                r.waiting = false;
                self.note(LogLevel::Info, "The pedal is back; connecting again");
            }
        }
        let Some(r) = self.reconnect.as_mut() else { return };
        r.trying = true;
        let target = r.target.clone();
        self.start_link(target, ctx);
    }

    // --------------------------------------------------------------- actions ---

    pub(in crate::window) fn connect(&mut self, ctx: &egui::Context) {
        let Some(pick) = self.pick.clone() else { return };
        let target = match pick {
            Pick::Usb(i) => match self.usb.get(i) {
                Some(p) => Target::Usb { pid: p.pid },
                None => return,
            },
            Pick::Box(i) => {
                let Some(b) = self.boxes.get(i).cloned() else { return };
                let Some(token) = self.settings.token_for(&b) else {
                    self.note(LogLevel::Bad, "Pair with this box first.");
                    return;
                };
                Target::Box { host: b.host.clone(), token, label: b.name.clone() }
            }
        };
        // A connection the person asked for: forget any automatic one pending.
        self.reconnect = None;
        self.user_disconnected = false;
        self.start_link(target, ctx);
    }

    fn start_link(&mut self, target: Target, ctx: &egui::Context) {
        self.last_target = Some(target.clone());
        self.refresh.reset();
        self.live_focused = false;
        self.show_loaded = None;
        let c = ctx.clone();
        self.link = Some(device::connect(target, move || c.request_repaint()));
        self.connecting = true;
    }

    pub(in crate::window) fn disconnect(&mut self) {
        self.user_disconnected = true;
        self.reconnect = None;
        if let Some(l) = &self.link {
            let _ = l.tx.send(Cmd::Disconnect);
        }
    }
}

/// Everything waiting from the pedal thread, and whether that thread has gone (its sending end is dropped).
fn drain_events(rx: &Receiver<Event>) -> (Vec<Event>, bool) {
    let mut events = Vec::new();
    loop {
        match rx.try_recv() {
            Ok(e) => events.push(e),
            Err(std::sync::mpsc::TryRecvError::Empty) => return (events, false),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => return (events, true),
        }
    }
}

/// How many times a dropped link is tried again, and how long to wait before each.
pub(super) const RECONNECT_TRIES: u32 = 5;

pub(in crate::window) struct Reconnect {
    target: Target,
    /// Failed tries so far.
    pub(super) tries: u32,
    pub(super) next: Instant,
    /// A try is under way.
    pub(super) trying: bool,
    /// The USB pedal is not in the list; waiting for it to come back.
    waiting: bool,
}

impl Reconnect {
    pub(super) fn new(target: Target) -> Reconnect {
        Reconnect { target, tries: 0, next: Instant::now() + reconnect_delay(0), trying: false, waiting: false }
    }
}

/// 3 s, 6 s, 12 s, 24 s, 48 s.
pub(super) fn reconnect_delay(tries: u32) -> Duration {
    Duration::from_secs(3 << tries.min(4))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stopped_thread_is_noticed_after_its_last_events() {
        let (tx, rx) = channel::<Event>();
        tx.send(Event::Busy("x".into())).unwrap();
        let (events, gone) = drain_events(&rx);
        assert_eq!(events.len(), 1);
        assert!(!gone, "the sender is still there");
        tx.send(Event::Busy("y".into())).unwrap();
        drop(tx);
        let (events, gone) = drain_events(&rx);
        assert_eq!(events.len(), 1, "what was said before it stopped is still read");
        assert!(gone);
    }

    #[test]
    fn reconnect_waits_longer_each_time_then_gives_up() {
        let secs: Vec<u64> = (0..RECONNECT_TRIES).map(|t| reconnect_delay(t).as_secs()).collect();
        assert_eq!(secs, vec![3, 6, 12, 24, 48]);
        assert_eq!(reconnect_delay(9).as_secs(), 48, "never longer than the last step");
    }
}
