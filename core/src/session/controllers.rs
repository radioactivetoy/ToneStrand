//! Controllers and footswitch assignments, live on the loaded preset.

use super::*;

impl Session {
    // ------------------------------------------- controllers and footswitches ---
    // Live, on the loaded preset; requests
    // (assignControllerRequest, controllerCcRequest, controllerMin/Max, (un)assignFootswitchRequest).

    /// Put a knob on a controller (op 37): `{98 block, 29 true, 26 cab, 28 knob, 74 controller, 71 cc, 129 false}`.
    pub fn assign_controller(&mut self, block: i64, cab: bool, index: i64, controller: i64, cc: i64) -> Result<()> {
        self.request(
            op::ASSIGN_CONTROLLER,
            Value::map(vec![
                (key::BLOCK, Value::int(block)),
                (key::COMMIT, Value::Bool(true)),
                (key::PATH, Value::int(cab as i64)),
                (key::PARAM_INDEX, Value::int(index)),
                (74, Value::int(controller)),
                (71, Value::int(cc)),
                (129, Value::Bool(false)),
            ]),
        )?;
        Ok(())
    }

    /// Take a knob off its controller (op 37 with controller 0).
    pub fn unassign_controller(&mut self, block: i64, cab: bool, index: i64) -> Result<()> {
        self.assign_controller(block, cab, index, 0, 0)
    }

    /// A controller's lowest or highest value for a knob (ops 65 / 66).
    pub fn controller_bound(&mut self, max: bool, block: i64, cab: bool, index: i64, value: Value) -> Result<()> {
        let value = match value {
            Value::F64(f) => Value::F32(f as f32),
            other => other,
        };
        self.request(
            if max { op::CONTROLLER_MAX } else { op::CONTROLLER_MIN },
            Value::map(vec![
                (key::BLOCK, Value::int(block)),
                (key::COMMIT, Value::Bool(true)),
                (key::PATH, Value::int(cab as i64)),
                (key::PARAM_INDEX, Value::int(index)),
                (key::VALUE, value),
            ]),
        )?;
        Ok(())
    }

    /// The MIDI CC number of a knob's MIDI controller (op 64).
    pub fn controller_cc(&mut self, block: i64, cab: bool, index: i64, cc: i64) -> Result<()> {
        self.request(
            op::CONTROLLER_CC,
            Value::map(vec![
                (key::BLOCK, Value::int(block)),
                (key::COMMIT, Value::Bool(true)),
                (key::PATH, Value::int(cab as i64)),
                (key::PARAM_INDEX, Value::int(index)),
                (71, Value::int(cc)),
            ]),
        )?;
        Ok(())
    }

    /// Put a block's on/off on footswitch `fs` (1-based): op 56, then op 33 for that switch.
    pub fn assign_footswitch(&mut self, block: i64, fs: i64) -> Result<()> {
        self.request(op::ASSIGN_FOOTSWITCH, Value::map(vec![(key::BLOCK, Value::int(block)), (102, Value::int(fs - 1))]))?;
        self.request(op::FOOTSWITCH_INDEX, Value::map(vec![(102, Value::int(fs))]))?;
        Ok(())
    }

    /// Take a block's on/off off footswitch `fs` (op 57).
    pub fn unassign_footswitch(&mut self, block: i64, fs: i64) -> Result<()> {
        self.request(op::UNASSIGN_FOOTSWITCH, Value::map(vec![(key::BLOCK, Value::int(block)), (102, Value::int(fs - 1))]))?;
        Ok(())
    }
}
