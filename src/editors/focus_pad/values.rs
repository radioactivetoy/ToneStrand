//! Stored values: converting and comparing them, and writing them into the block.

use tonestrand_core::focus::{FocusModel, FocusValue, Located};

use crate::msgpack::Value;

use super::state::PadState;
use super::target::PadTarget;

/// The value to store for a Focus result, in the type the parameter already has.
pub(super) fn to_value(old: &Value, fv: FocusValue) -> Value {
    let num = match fv {
        FocusValue::Float(f) => f,
        FocusValue::Int(i) => i as f64,
        FocusValue::Bool(b) => f64::from(b),
    };
    match old {
        Value::Bool(_) => Value::Bool(num != 0.0),
        Value::Int(..) => Value::int(num.round() as i64),
        Value::F64(_) => Value::F64(num),
        _ => Value::F32(num as f32),
    }
}

/// Whether two stored values are the same for our purposes.
pub(super) fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Bool(x), Value::Bool(y)) => x == y,
        _ => matches!((a.as_f64(), b.as_f64()), (Some(x), Some(y)) if (x - y).abs() < 1e-6),
    }
}

/// The values of a block's Focus parameters (value index, value), in the model's order.
pub(super) type Vals = Vec<(usize, Value)>;

/// Whether two lists of values are the same.
pub(super) fn same_vals(a: &[(usize, Value)], b: &[(usize, Value)]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.0 == y.0 && same(&x.1, &y.1))
}

/// A stored value as a number for `locate` (a switch is 0 or 1).
pub(super) fn num(v: &Value) -> f64 {
    match v {
        Value::Bool(b) => f64::from(*b),
        _ => v.as_f64().unwrap_or(0.0),
    }
}

/// The block's values at the model's parameters.
pub(super) fn focus_values(model: &FocusModel, cur: &[Value]) -> Vals {
    model.params.iter().filter_map(|p| cur.get(p.index).map(|v| (p.index, v.clone()))).collect()
}

fn write(t: &mut dyn PadTarget, st: &mut PadState, live: bool, dirty: &mut bool, index: usize, v: Value) {
    t.set(index, v.clone());
    *dirty = true;
    if live {
        st.pending.insert(index, v);
    }
}

/// Write these values (where they differ from the block's).
pub(super) fn write_values(t: &mut dyn PadTarget, st: &mut PadState, live: bool, dirty: &mut bool, vals: Vals) {
    let cur = t.values();
    for (index, v) in vals {
        if cur.get(index).is_some_and(|c| !same(c, &v)) {
            write(t, st, live, dirty, index, v);
        }
    }
}

pub(super) fn apply_at(t: &mut dyn PadTarget, st: &mut PadState, model: &FocusModel, live: bool, dirty: &mut bool, x: f64, y: f64) {
    let cur = t.values();
    if st.originals.is_empty() {
        st.originals = focus_values(model, &cur);
    }
    for (index, fv) in model.evaluate(x, y) {
        let Some(old) = cur.get(index) else { continue };
        let new = to_value(old, fv);
        if !same(old, &new) {
            if model.params.iter().find(|p| p.index == index).is_some_and(|p| t.put_on_snapshots(index, p.min, p.max)) {
                st.assign.push(index as i64);
            }
            write(t, st, live, dirty, index, new);
        }
    }
    st.pos = Some((x, y));
    st.solid = true;
    st.located = Some(Located { x, y, error: 0.0 });
    st.seen = focus_values(model, &t.values()).iter().map(|(i, v)| (*i, num(v))).collect();
}

/// Look where the block's current values sit on the pad (when they changed since the last look).
pub(super) fn relocate(st: &mut PadState, model: &FocusModel, cur: &[Value]) {
    let nums: Vec<(usize, f64)> = focus_values(model, cur).iter().map(|(i, v)| (*i, num(v))).collect();
    if nums == st.seen {
        return;
    }
    st.solid = false;
    st.located = model.locate(&nums, st.pos);
    if let Some(l) = st.located {
        st.pos = Some((l.x, l.y));
    }
    st.seen = nums;
}
