use super::*;
use crate::msgpack::Value;

/// What the pedal had been asked to do when it refused, for the window's message.
#[derive(Clone, Debug, PartialEq)]
pub enum RefusedAction {
    /// Change the effect in a block (`SetModel`): the pedal keeps the one it had.
    Change { block: i64, model: i64 },
    /// Replace a block (`ReplaceBlock`: the old one is removed, then the new one added). `restored`: after a refusal,
    /// the old one was added back in its place.
    Replace { block: i64, model: Option<i64>, restored: bool },
    /// Add an effect in an empty place (`AddBlock`).
    Add { block: i64, model: Option<i64> },
    /// Anything else.
    Other,
}

impl RefusedAction {
    pub fn of(cmd: &Cmd) -> RefusedAction {
        match cmd {
            Cmd::SetModel { block, model, .. } => RefusedAction::Change { block: *block, model: *model },
            Cmd::ReplaceBlock { block, slot } => RefusedAction::Replace { block: *block, model: slot_model(slot), restored: false },
            Cmd::AddBlock { block, body } => RefusedAction::Add { block: *block, model: slot_model(body) },
            _ => RefusedAction::Other,
        }
    }
}

/// The model a slot sent with "add block" carries (`devpreset::block_slot`).
pub(super) fn slot_model(slot: &Value) -> Option<i64> {
    use crate::devpreset::key;
    slot.at(&[key::BODY, key::MODEL_REF, key::MODEL]).or_else(|| slot.at(&[key::BODY, key::INLINE_MODEL])).and_then(Value::as_i64)
}

/// Why the pedal refused, in plain words, from its code.
pub fn refusal_reason(code: i64) -> String {
    match code {
        -306 => "not enough DSP left".into(),
        -302 => "it does not know this effect (its firmware may be older)".into(),
        -3 => "it has no such block or setting there".into(),
        -46 => "it has no such snapshot".into(),
        c => format!("it gave no reason ToneStrand knows (code {c})"),
    }
}

/// The message shown when the pedal refuses: what was refused, why, and what is on the pedal now. `name` gives a model's name.
pub fn refusal_message(code: i64, action: &RefusedAction, name: impl Fn(i64) -> String) -> String {
    let why = refusal_reason(code);
    let what = |model: &Option<i64>, block: i64| {
        let effect = model.map(&name).unwrap_or_else(|| "the effect".into());
        format!("The pedal refused {effect} on path {}: {why}.", block / 20 + 1)
    };
    match action {
        RefusedAction::Change { block, model } => format!("{} The previous effect was put back.", what(&Some(*model), *block)),
        RefusedAction::Replace { block, model, restored: true } => format!("{} The previous effect was put back.", what(model, *block)),
        RefusedAction::Replace { block, model, restored: false } => format!(
            "{} That place is now empty on the pedal. To get the old effect back, load the preset again: \
             the pedal keeps the saved version until you use Save on pedal.",
            what(model, *block)
        ),
        RefusedAction::Add { block, model } => format!("{} The place stays empty.", what(model, *block)),
        RefusedAction::Other => format!("The pedal refused the change: {why}."),
    }
}

#[cfg(test)]
mod refusal_tests {
    use super::*;

    fn name(n: i64) -> String {
        if n == 7 {
            "Poly Sustain".into()
        } else {
            format!("Model {n}")
        }
    }

    #[test]
    fn a_dsp_refusal_says_what_and_why() {
        let m = refusal_message(-306, &RefusedAction::Change { block: 3, model: 7 }, name);
        assert_eq!(m, "The pedal refused Poly Sustain on path 1: not enough DSP left. The previous effect was put back.");
        let m = refusal_message(-306, &RefusedAction::Add { block: 22, model: Some(7) }, name);
        assert_eq!(m, "The pedal refused Poly Sustain on path 2: not enough DSP left. The place stays empty.");
        let m = refusal_message(-306, &RefusedAction::Replace { block: 2, model: None, restored: true }, name);
        assert_eq!(m, "The pedal refused the effect on path 1: not enough DSP left. The previous effect was put back.");
    }

    #[test]
    fn a_replacement_that_could_not_be_undone_says_the_place_is_empty() {
        let m = refusal_message(-306, &RefusedAction::Replace { block: 23, model: Some(7), restored: false }, name);
        assert!(
            m.starts_with("The pedal refused Poly Sustain on path 2: not enough DSP left. That place is now empty on the pedal."),
            "{m}"
        );
        assert!(m.contains("load the preset again"), "{m}");
        assert!(!m.contains("put back"), "{m}");
    }

    #[test]
    fn an_unknown_code_falls_back_to_the_plain_text() {
        assert_eq!(refusal_reason(-999), "it gave no reason ToneStrand knows (code -999)");
        assert_eq!(
            refusal_message(-999, &RefusedAction::Other, name),
            "The pedal refused the change: it gave no reason ToneStrand knows (code -999)."
        );
        assert!(refusal_reason(-302).contains("firmware"));
    }

    #[test]
    fn the_action_comes_from_the_command() {
        let cat = crate::catalog::Catalog::load(&crate::catalog::test_support::mini_hx_edit_dir()).unwrap();
        let amp = cat.number_of_symbol("TS_TestAmp").unwrap();
        let slot = crate::devpreset::block_slot(&cat, amp, None, true, false);
        assert_eq!(RefusedAction::of(&Cmd::AddBlock { block: 4, body: slot.clone() }), RefusedAction::Add { block: 4, model: Some(amp) });
        assert_eq!(
            RefusedAction::of(&Cmd::ReplaceBlock { block: 4, slot }),
            RefusedAction::Replace { block: 4, model: Some(amp), restored: false }
        );
        assert_eq!(RefusedAction::of(&Cmd::SetModel { block: 1, model: 9, paired: None }), RefusedAction::Change { block: 1, model: 9 });
        assert_eq!(RefusedAction::of(&Cmd::Refresh), RefusedAction::Other);
    }
}
