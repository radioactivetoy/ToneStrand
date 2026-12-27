//! A conversation with the pedal over any wire: open the channels, send
//! requests, acknowledge what arrives, and read replies and notifications.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

mod controllers;
mod ir;
mod live;
mod names;
mod preset;
mod transport;

use names::wire_name;
pub use names::{clean, name_note, pedal_name, PRESET_NAME_MAX, SNAPSHOT_NAME_MAX};

use crate::msgpack::Value;
use crate::proto::*;
use crate::wire::{Wire, TIMEOUT};

/// Acknowledgements are this base plus the stream bytes received.
const ACK_BASE: u32 = 0x1000;
/// Handshake frame: the ack slot holds this, then these four bytes follow.
const HELLO_FIELD: u32 = 0x2100_0100;
const HELLO_TAIL: [u8; 4] = [0x00, 0x10, 0x00, 0x00];
/// Stream bytes per frame; the pedal chunks its own large transfers the same way.
const CHUNK: usize = 256;
// The tests talk to a fake pedal (fakepedal.rs) that answers at once, so they use short
// waits; the real values are the ones the pedal needs.
const HANDSHAKE_WAIT: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 2000 });
const REPLY_IDLE: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 6000 });
const REPLY_MAX: Duration = Duration::from_millis(if cfg!(test) { 600 } else { 10_000 });
const BETWEEN_CHUNKS: Duration = Duration::from_millis(if cfg!(test) { 2 } else { 80 });
/// Pause after a flash write so commits never stack.
pub const SETTLE_FLASH: Duration = Duration::from_millis(if cfg!(test) { 5 } else { 750 });
/// A User IR: 2,048 samples of 32-bit float at 48 kHz.
pub const IR_AUDIO_BYTES: usize = 8192;
pub const IR_SLOTS: i64 = 128;
pub const IR_NAME_MAX: usize = 26;
/// The key that carries an IR slot number.
const IR_SLOT: i64 = 112;

struct Channel {
    seq: u16,
    rx_bytes: u32,
    acked: u32,
    reader: StreamReader,
    txn: i64,
    /// The pedal asked "still there?" (a message of type 0x10 with no data).
    /// It must be answered with an acknowledgement, or after a few unanswered
    /// ones the pedal stops replying on that channel and every request times out.
    pinged: bool,
    /// Frames that have arrived on this channel (of any kind) since it was opened.
    heard: u32,
}

/// The pedal's "are you still there?" message on a channel (no data).
const MSG_PING: u16 = 0x10;

impl Channel {
    fn new() -> Channel {
        Channel { seq: 0, rx_bytes: 0, acked: 0, reader: StreamReader::default(), txn: FIRST_TXN, pinged: false, heard: 0 }
    }
    fn ack(&self) -> u32 {
        ACK_BASE.wrapping_add(self.rx_bytes)
    }
}

#[derive(Debug)]
pub enum SessionError {
    Wire(String),
    Timeout,
    Refused(i64),
    Protocol(String),
    /// The pedal answered the opening hello of a channel but did not confirm the service. Only the opening steps have
    /// been sent by then, so nothing on the pedal can have changed.
    NotConfirmed,
    /// The link is gone, or a transfer stopped half way and nothing more may be sent on it.
    Lost(String),
}

impl SessionError {
    /// Whether the connection itself failed (no answer in time, a failed read or write, a broken transfer), as opposed to
    /// the pedal refusing a request or a document being wrong. Decided by the kind of error, never by its words.
    pub fn is_link_lost(&self) -> bool {
        matches!(self, SessionError::Wire(_) | SessionError::Timeout | SessionError::Lost(_))
    }
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SessionError::Wire(e) => write!(f, "{e}"),
            SessionError::Timeout => write!(f, "the pedal did not answer in time"),
            SessionError::Refused(-302) => write!(f, "your pedal does not know this model (its firmware may be older)"),
            SessionError::Refused(-306) => write!(f, "it does not fit — this path does not have enough DSP left"),
            SessionError::Refused(-3) => write!(f, "the pedal has no such block or setting there"),
            SessionError::Refused(-46) => write!(f, "the pedal has no such snapshot"),
            SessionError::Refused(code) => write!(f, "the pedal refused the request (code {code})"),
            SessionError::NotConfirmed => write!(f, "the pedal did not confirm the channel"),
            SessionError::Protocol(e) | SessionError::Lost(e) => write!(f, "{e}"),
        }
    }
}

pub type Result<T> = std::result::Result<T, SessionError>;

pub struct Session {
    wire: Box<dyn Wire>,
    channels: BTreeMap<u16, Channel>,
    leftover: Vec<u8>,
    notifications: Vec<(i64, Value)>,
    broken: Option<String>,
    browse_open: bool,
    /// Things worth telling the person that didn't stop an operation.
    warnings: Vec<String>,
    /// The code of the last request the pedal refused (see `take_refused`).
    refused: Option<i64>,
    /// Every frame decoded so far, on any channel.
    frames_seen: u64,
}
