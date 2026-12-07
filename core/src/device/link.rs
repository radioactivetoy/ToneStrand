use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

use super::*;
use crate::session::Session;
use crate::wire::{BoxWire, UsbWire, Wire};

pub struct Link {
    pub tx: Sender<Cmd>,
    pub rx: Receiver<Event>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Link {
    /// A link with no pedal thread behind it, and the commands sent on it, for tests in other crates.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn for_tests() -> (Link, Receiver<Cmd>) {
        let (tx, cmds) = channel();
        (Link { tx, rx: channel().1, thread: None }, cmds)
    }

    /// Ask the pedal thread to stop and wait up to `limit` for it, so a write in progress
    /// finishes and the USB / box link is closed cleanly. True when it has stopped.
    pub fn shut_down(&mut self, limit: Duration) -> bool {
        let _ = self.tx.send(Cmd::Disconnect);
        let Some(t) = self.thread.take() else { return true };
        let until = std::time::Instant::now() + limit;
        while !t.is_finished() && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        if t.is_finished() {
            let _ = t.join();
            true
        } else {
            false
        }
    }
}

pub fn connect(target: Target, repaint: impl Fn() + Send + 'static) -> Link {
    let (cmd_tx, cmd_rx) = channel::<Cmd>();
    let (ev_tx, ev_rx) = channel::<Event>();
    let thread = std::thread::spawn(move || {
        let send = |e: Event| {
            let _ = ev_tx.send(e);
            repaint();
        };
        send(Event::Busy("Connecting...".into()));
        let wire: Result<Box<dyn Wire>, String> = match target {
            Target::Usb { pid } => UsbWire::open(pid).map(|w| Box::new(w) as Box<dyn Wire>),
            Target::Box { host, token, label } => BoxWire::open(&host, &token, &label).map(|w| Box::new(w) as Box<dyn Wire>),
        };
        let wire = match wire {
            Ok(w) => w,
            Err(e) => return send(Event::Failed(e)),
        };
        let mut s = match Session::open(wire) {
            Ok(s) => s,
            Err(e) => return send(Event::Failed(e.to_string())),
        };
        if let Some(pid) = s.product_id() {
            send(Event::ProductId(pid));
        }
        send(Event::Connected(s.describe()));
        run(&mut s, &cmd_rx, &send);
    });
    Link { tx: cmd_tx, rx: ev_rx, thread: Some(thread) }
}
