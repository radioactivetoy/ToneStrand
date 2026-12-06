use crate::msgpack::Value;

/// Whether the pedal's own messages are written to the activity list (a setting; `set_record_messages`).
pub(super) static RECORD_MESSAGES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_record_messages(on: bool) {
    RECORD_MESSAGES.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The block and its new state, from the arguments of a "block switched on or off" message.
pub(super) fn block_enabled(args: &Value) -> Option<(i64, bool)> {
    let inner = args.get(crate::proto::key::EVENT_ARGS)?;
    let block = inner.get(crate::proto::key::BLOCK)?.as_i64()?;
    match inner.get(crate::proto::key::ENABLED)? {
        Value::Bool(on) => Some((block, *on)),
        _ => None,
    }
}

/// The knob and its new value, from the arguments of a "knob turned" message: (wire block, 1 for the paired cab,
/// value index, value).
pub(super) fn param_changed(args: &Value) -> Option<(i64, i64, usize, Value)> {
    let inner = args.get(crate::proto::key::EVENT_ARGS)?;
    let block = inner.get(crate::proto::key::BLOCK)?.as_i64()?;
    let cab = inner.get(crate::proto::key::PATH)?.as_i64()?;
    let index = usize::try_from(inner.get(crate::proto::key::PARAM_INDEX)?.as_i64()?).ok()?;
    let value = inner.get(crate::proto::key::VALUE)?.clone();
    Some((block, cab, index, value))
}

/// One line for a message the pedal sent: its number and what it carried, cut short.
pub(super) fn message_line(event: i64, args: &Value) -> String {
    let mut text = format!("{args:?}");
    if text.len() > 300 {
        let mut end = 300;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str("...");
    }
    format!("Pedal message {event}: {text}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_footswitch_message_gives_the_block_and_its_state() {
        // As an HX Stomp sent it when an effect's footswitch was pressed.
        let args = |on: bool| {
            Value::map(vec![
                (82, Value::int(0)),
                (68, Value::int(5)),
                (121, Value::int(17)),
                (106, Value::map(vec![(98, Value::int(2)), (59, Value::Bool(on))])),
            ])
        };
        assert_eq!(block_enabled(&args(true)), Some((2, true)));
        assert_eq!(block_enabled(&args(false)), Some((2, false)));
        // Not that message.
        assert_eq!(block_enabled(&Value::Nil), None);
        assert_eq!(block_enabled(&Value::map(vec![(106, Value::Nil)])), None);
    }

    #[test]
    fn a_knob_message_gives_the_block_index_and_value() {
        // As an HX Stomp sent it (the values of one knob going by).
        let args = Value::map(vec![
            (82, Value::int(0)),
            (68, Value::int(6)),
            (121, Value::int(20)),
            (
                106,
                Value::map(vec![
                    (98, Value::int(2)),
                    (29, Value::Bool(true)),
                    (26, Value::int(0)),
                    (28, Value::int(0)),
                    (119, Value::F32(0.36)),
                ]),
            ),
        ]);
        let (block, cab, index, value) = param_changed(&args).unwrap();
        assert_eq!((block, cab, index), (2, 0, 0));
        assert_eq!(value.as_f64().map(|v| (v * 100.0).round() as i64), Some(36));
        assert!(param_changed(&Value::Nil).is_none());
    }
}
