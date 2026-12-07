//! What the person asked of the pad this frame, and the gesture flags the window's undo reads.

use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{Pos2, Rect};

use super::geometry::{snap_to_tone, xy_at};

/// What the user did to the pad this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Gesture {
    /// Dragging: continuous.
    Move(f64, f64),
    /// A click, Centre or the preview: exact, and sent at once.
    Jump(f64, f64),
    Revert,
    Undo,
    Redo,
    /// The drag ended.
    Release,
}

/// What the pad's controls report in one frame.
#[derive(Clone, Copy, Default)]
pub(super) struct Input {
    /// Where the pointer is while it drags on the pad.
    pub(super) dragging: Option<Pos2>,
    /// Where a click on the pad landed.
    pub(super) clicked: Option<Pos2>,
    pub(super) drag_stopped: bool,
    pub(super) centre: bool,
    pub(super) revert: bool,
    pub(super) undo: bool,
    pub(super) redo: bool,
}

/// What the input asks for. Nothing asked, nothing done: opening Focus, switching block or reloading never writes anything.
pub(super) fn decide(input: Input, inner: Rect, snap: f32) -> Option<Gesture> {
    let mut g = None;
    if let Some(p) = input.dragging {
        let (x, y) = xy_at(inner, p);
        g = Some(Gesture::Move(x, y));
    } else if let Some(p) = input.clicked {
        let (x, y) = snap_to_tone(inner, p, snap).unwrap_or_else(|| xy_at(inner, p));
        g = Some(Gesture::Jump(x, y));
    }
    if input.drag_stopped {
        g = g.or(Some(Gesture::Release));
    }
    if input.centre {
        g = Some(Gesture::Jump(0.0, 0.0));
    }
    if input.revert {
        g = Some(Gesture::Revert);
    }
    if input.undo {
        g = Some(Gesture::Undo);
    }
    if input.redo {
        g = Some(Gesture::Redo);
    }
    g
}

// The window's undo groups a pad gesture into one step: these flags tell it when a gesture begins and while it lasts.
pub(super) static GESTURE_START: AtomicBool = AtomicBool::new(false);
pub(super) static GESTURE_ACTIVE: AtomicBool = AtomicBool::new(false);

/// True from the start of a pad gesture until the window has made it an undo step (it calls [`gesture_started`] then).
pub fn gesture_start_pending() -> bool {
    GESTURE_START.load(Ordering::Relaxed)
}

/// The window made the step.
pub fn gesture_started() {
    GESTURE_START.store(false, Ordering::Relaxed);
}

/// True if a pad drag went on this frame (read once per frame: it is cleared).
pub fn gesture_active() -> bool {
    GESTURE_ACTIVE.swap(false, Ordering::Relaxed)
}
