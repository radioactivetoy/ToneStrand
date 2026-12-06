//! Which knob messages from the pedal are only the echo of what this window just sent. The pedal repeats every
//! change it is given; an older echo would pull a knob back while it is being dragged. A message that does not match
//! something sent a moment ago is a knob turned on the unit itself, and is shown.

use crate::msgpack::Value;
use std::time::{Duration, Instant};

/// How long a sent value is remembered as something the pedal may repeat.
const MEMORY: Duration = Duration::from_millis(1500);
/// How many sent values are remembered (a drag sends many; only the recent ones matter).
const KEEP: usize = 64;

#[derive(Default)]
pub struct SentKnobs {
    sent: Vec<(Instant, i64, i64, i64, f64)>,
}

impl SentKnobs {
    /// A knob change (block, cab: 0 or 1, index, value) was sent to the pedal.
    pub fn sent(&mut self, now: Instant, block: i64, cab: i64, index: i64, value: &Value) {
        let Some(v) = value.as_f64() else { return };
        self.sent.retain(|s| now.duration_since(s.0) < MEMORY);
        if self.sent.len() >= KEEP {
            self.sent.remove(0);
        }
        self.sent.push((now, block, cab, index, v));
    }

    /// Whether a message from the pedal repeats a value sent within the memory: the same knob and the same value.
    pub fn is_echo(&self, now: Instant, block: i64, cab: i64, index: i64, value: &Value) -> bool {
        let Some(v) = value.as_f64() else { return false };
        self.sent.iter().any(|&(t, b, c, i, x)| {
            now.duration_since(t) < MEMORY && b == block && c == cab && i == index && (x - v).abs() <= 1e-4 * x.abs().max(1.0)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_repeat_of_what_was_sent_is_an_echo() {
        let t = Instant::now();
        let mut k = SentKnobs::default();
        k.sent(t, 3, 0, 2, &Value::F32(0.5));
        k.sent(t, 3, 0, 2, &Value::F32(0.6));
        assert!(k.is_echo(t, 3, 0, 2, &Value::F32(0.5)), "an older value of the drag still comes back");
        assert!(k.is_echo(t, 3, 0, 2, &Value::F64(0.6)));
        assert!(!k.is_echo(t, 3, 0, 2, &Value::F32(0.9)), "another value is the unit's own knob");
        assert!(!k.is_echo(t, 3, 0, 1, &Value::F32(0.5)), "another knob");
        assert!(!k.is_echo(t, 4, 0, 2, &Value::F32(0.5)), "another block");
        assert!(!k.is_echo(t, 3, 1, 2, &Value::F32(0.5)), "the paired cab is another knob");
    }

    #[test]
    fn an_old_send_is_forgotten() {
        let t = Instant::now();
        let mut k = SentKnobs::default();
        k.sent(t, 1, 0, 0, &Value::Int(7, 0xd2));
        assert!(k.is_echo(t + Duration::from_millis(1000), 1, 0, 0, &Value::Int(7, 0xd2)));
        assert!(!k.is_echo(t + Duration::from_millis(1600), 1, 0, 0, &Value::Int(7, 0xd2)));
    }

    #[test]
    fn memory_is_bounded() {
        let t = Instant::now();
        let mut k = SentKnobs::default();
        for i in 0..200 {
            k.sent(t, 1, 0, i, &Value::F32(1.0));
        }
        assert_eq!(k.sent.len(), KEEP);
    }
}
