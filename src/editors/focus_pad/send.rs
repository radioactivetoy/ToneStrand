//! Pacing of the live sends to the pedal.

use std::collections::BTreeMap;

use crate::msgpack::Value;

use super::values::same;

/// The least time between two live sends while dragging, in seconds.
pub(super) const FLUSH_STEP: f64 = 0.05;
/// Switch-like parameters (on/off, snapping choices) are sent while dragging too when true; when false only on release.
/// Off for now: they can click; to be decided by listening on the pedal (a later phase).
pub(super) const SEND_SWITCHES_WHILE_DRAGGING: bool = false;

/// Whether a live send is due: always at the end of a gesture, otherwise when `FLUSH_STEP` has passed since the last one.
pub(super) fn should_flush(last: Option<f64>, now: f64, ended: bool) -> bool {
    ended || last.is_none_or(|t| now - t >= FLUSH_STEP)
}

/// Whether a value is worth a round trip to the pedal: at the end of a gesture always, otherwise only when it differs from the last
/// one sent for that parameter by at least 0.1% of the parameter's range (a switch or a choice: when it is not the same).
pub(super) fn worth_sending(last: Option<&Value>, new: &Value, range: f64, ended: bool) -> bool {
    let Some(last) = last else { return true };
    if ended {
        return true;
    }
    match (last.as_f64(), new.as_f64()) {
        (Some(a), Some(b)) => (a - b).abs() >= 0.001 * range,
        _ => !same(last, new),
    }
}

/// Take the values to send from the pending map (newest value per parameter). Switch-like ones (`deferred`) stay unless
/// `with_deferred`.
pub(super) fn take_flush(
    pending: &mut BTreeMap<usize, Value>,
    deferred: impl Fn(usize) -> bool,
    with_deferred: bool,
) -> Vec<(usize, Value)> {
    let keys: Vec<usize> = pending.keys().copied().filter(|k| with_deferred || !deferred(*k)).collect();
    keys.into_iter().filter_map(|k| pending.remove(&k).map(|v| (k, v))).collect()
}
