//! Focus mode: an X-Y pad that steers several parameters of a block at once, next to the normal knobs.
//!
//! The five named tones of a model (the centre and the four corners) come from `tonestrand_core::focus`. Dragging the puck
//! evaluates the blend and writes the parameters into the preset, so the knob grid, drawn after the pad in the same frame, turns
//! with it. The logic that is not drawing (pad position and x,y, value conversion, send pacing, "edited by hand") is in small
//! functions, with tests (`tests.rs`).

mod choices;
mod geometry;
mod input;
mod paint;
mod send;
mod state;
mod target;
#[cfg(test)]
mod tests;
mod values;
mod widget;

pub use choices::{in_focus, load_choices, model_for, set_default, set_focus, take_changed_choices};
pub use geometry::{pad_size, panel_height};
pub use input::{gesture_active, gesture_start_pending, gesture_started};
pub(super) use state::{hlx_pad_id, knob_order, knobs_for, pad_id, KnobSlot};
pub(super) use target::{DeviceTarget, PadTarget};
pub use widget::focus_pad;
