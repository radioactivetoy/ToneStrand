//! Which User IR slots a preset uses, and moving its blocks from one slot to another.
//!
//! A preset names a User IR by its slot number (1 to 128): an IR block's "IR Select" knob (a dual IR block has two),
//! and the NAM A2 Lite block's Capture knob. Nothing here touches the pedal; the device thread does the reading and
//! the writing (see `Cmd::ScanIrUsage` and `Cmd::RelinkIr`).

use crate::catalog::Catalog;
use crate::devpreset::{DevicePreset, Kind};
use crate::msgpack::Value;

/// One block of a preset that points at a User IR slot.
#[derive(Clone, Debug, PartialEq)]
pub struct IrRef {
    /// Where the block is, as the preset keeps it.
    pub path: i64,
    pub position: usize,
    /// The knob (in the pedal's order) that holds the slot, and whether it belongs to the cab paired with the block.
    pub index: usize,
    pub cab: bool,
    /// The slot, 1 to 128.
    pub slot: i64,
    /// What the block is, as shown ("IR 1024", "NAM A2 Lite capture").
    pub block: String,
}

/// Whether a knob holds a User IR slot.
fn holds_slot(display: &str) -> bool {
    matches!(display, "ir_select" | "nam_slot")
}

/// Every block of `p` that points at a User IR slot (an empty NAM Capture points at none).
pub fn refs(p: &DevicePreset, cat: &Catalog) -> Vec<IrRef> {
    let mut out = Vec::new();
    for s in p.slots().iter().filter(|s| s.kind == Kind::Block) {
        let sets = [(s.model, false, s.values.clone()), (s.paired, true, p.paired_values(s.path, s.position))];
        for (model, cab, values) in sets {
            let Some(model) = model else { continue };
            for (index, v) in values.iter().enumerate() {
                let (_, meta) = cat.param(model, index);
                let Some(meta) = meta.filter(|m| holds_slot(&m.display)) else { continue };
                let Some(slot) = v.as_f64().map(|f| f.trunc() as i64).filter(|n| (1..=crate::session::IR_SLOTS).contains(n)) else {
                    continue;
                };
                let block = if meta.display == "nam_slot" { "NAM capture".to_owned() } else { cat.model_name(model) };
                out.push(IrRef { path: s.path, position: s.position, index, cab, slot, block });
            }
        }
    }
    out
}

/// Move every block that points at slot `from` to slot `to` (1 to 128). Returns how many were changed.
pub fn relink(p: &mut DevicePreset, cat: &Catalog, from: i64, to: i64) -> usize {
    if from == to || !(1..=crate::session::IR_SLOTS).contains(&to) {
        return 0;
    }
    let found: Vec<IrRef> = refs(p, cat).into_iter().filter(|r| r.slot == from).collect();
    for r in &found {
        if r.cab {
            p.set_paired_value(r.path, r.position, r.index, Value::int(to));
        } else {
            p.set_value(r.path, r.position, r.index, Value::int(to));
        }
    }
    found.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devpreset::block_slot;

    fn ir_model(cat: &Catalog) -> Option<i64> {
        cat.number_of_symbol("HD2_ImpulseResponse1024Mono")
    }

    #[test]
    fn a_preset_without_ir_blocks_uses_no_slots() {
        let cat = Catalog::load(&crate::catalog::test_support::mini_hx_edit_dir()).unwrap();
        let amp = cat.number_of_symbol("TS_TestAmp").unwrap();
        let p = DevicePreset::path_for_tests(vec![block_slot(&cat, amp, None, true, true)]);
        assert!(refs(&p, &cat).is_empty());
        let mut p = p;
        assert_eq!(relink(&mut p, &cat, 1, 2), 0);
    }

    #[test]
    fn blocks_on_a_slot_move_to_another_and_nothing_else_changes() {
        let (_, bytes) = crate::catalog::builtin().expect("a built-in catalog");
        let cat = Catalog::from_pack(bytes).unwrap();
        let ir = ir_model(&cat).expect("the built-in catalog has an IR block");
        let a = block_slot(&cat, ir, None, true, true);
        let b = block_slot(&cat, ir, None, true, true);
        let mut p = DevicePreset::path_for_tests(vec![a, b]);
        // Both blocks start on slot 1 (the default); put the second on slot 5.
        let idx = cat.default_values(ir).iter().position(|(id, _, _)| id == "Index").unwrap();
        p.set_value(0, 1, idx, Value::int(5));
        let found = refs(&p, &cat);
        assert_eq!(found.iter().map(|r| (r.position, r.slot)).collect::<Vec<_>>(), vec![(0, 1), (1, 5)]);
        assert_eq!(relink(&mut p, &cat, 1, 9), 1);
        assert_eq!(refs(&p, &cat).iter().map(|r| (r.position, r.slot)).collect::<Vec<_>>(), vec![(0, 9), (1, 5)]);
        assert_eq!(relink(&mut p, &cat, 9, 9), 0, "to the same slot is nothing");
        assert_eq!(relink(&mut p, &cat, 9, 200), 0, "there is no slot 200");
    }
}
