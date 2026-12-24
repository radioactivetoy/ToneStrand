//! What a listening is doing right now, for the window to show: waiting for the device, recording (as the device or the Box
//! really reports it, not a timer), fetching the clip, measuring. One listening runs at a time, so there is one sink
//! (where updates go) and one cancel flag. The window sets the sink; the helper process prints the updates as lines.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "stage", rename_all = "snake_case")]
pub enum Update {
    /// Started; the device or the Box has not said it is recording yet.
    Starting,
    /// Recording: `left` seconds of `seconds` remain. For a test sweep, `run` of `runs` (otherwise 0 and 0).
    Recording {
        seconds: f64,
        left: f64,
        run: u32,
        runs: u32,
    },
    /// The clip is being fetched from the Box.
    Fetching {
        done: u64,
        total: u64,
    },
    Measuring,
}

type Sink = Box<dyn Fn(Update) + Send>;

static SINK: Mutex<Option<Sink>> = Mutex::new(None);
static CANCEL: AtomicBool = AtomicBool::new(false);

/// Where updates go from now on. Also clears an earlier cancel.
pub fn set_sink(f: impl Fn(Update) + Send + 'static) {
    *SINK.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(f));
    CANCEL.store(false, Ordering::SeqCst);
}

pub fn clear_sink() {
    *SINK.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

pub fn report(u: Update) {
    if let Some(f) = SINK.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        f(u);
    }
}

/// The player pressed Cancel (or a time limit ran out): whatever is listening should stop and clean up.
pub fn request_cancel() {
    CANCEL.store(true, Ordering::SeqCst);
}

pub fn cancelled() -> bool {
    CANCEL.load(Ordering::SeqCst)
}

/// What a listening says when it stopped because of `cancelled()`.
pub const CANCELLED: &str = "listening was cancelled";

/// Tests that use the sink or the cancel flag take this first: the flag is shared by the whole process.
#[cfg(test)]
pub(crate) static TEST_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex as M};

    // These share the process-wide sink and flag, so one test covers them in order.
    #[test]
    fn updates_reach_the_sink_and_cancel_is_cleared_by_a_new_listening() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let seen = Arc::new(M::new(Vec::new()));
        let s = seen.clone();
        set_sink(move |u| s.lock().unwrap().push(u));
        report(Update::Starting);
        report(Update::Recording { seconds: 5.0, left: 4.0, run: 0, runs: 0 });
        assert_eq!(seen.lock().unwrap().len(), 2);
        request_cancel();
        assert!(cancelled());
        set_sink(|_| {});
        assert!(!cancelled());
        clear_sink();
        report(Update::Measuring); // nowhere to go: harmless
        let line = serde_json::to_string(&Update::Fetching { done: 3, total: 9 }).unwrap();
        assert_eq!(line, r#"{"stage":"fetching","done":3,"total":9}"#);
        assert_eq!(serde_json::from_str::<Update>(&line).unwrap(), Update::Fetching { done: 3, total: 9 });
    }
}
