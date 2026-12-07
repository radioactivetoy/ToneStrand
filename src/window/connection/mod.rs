//! Pedal and ToneStrand Box connections: polling the device thread, events, pairing, and the sidebar cards that pick a pedal.
//!
//! `link.rs` polls the device thread and makes, drops and re-makes the link; `events.rs` handles what the pedal says;
//! `devices.rs` is the "Connect" card, boxes, pairing and the moved-box notice; `pedal_card.rs` the preset list,
//! `slot_drop.rs` its copy/swap/move dialog and `prompt.rs` what it shows while nothing is connected.

use super::*;

mod devices;
mod events;
#[cfg(test)]
mod events_tests;
mod link;
mod pedal_card;
mod prompt;
mod slot_drop;

pub(super) use link::Reconnect;
