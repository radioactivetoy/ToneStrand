//! Whether a path is split and merged, and its inputs and outputs.

use serde_json::{Map, Value};

use super::{blocks, dsp_index, split_of};

/// Split a path on purpose (before any block is on the lower lane): the
/// split goes before the first free position, starting with one parallel slot.
/// Whether a path is really split: a split and merge that HX Edit keeps in the file while the
/// path is a single lane (topology "A", nothing on the lower lane) don't count.
pub fn split_active(doc: &Value, dsp: &str) -> bool {
    if split_of(doc, dsp).is_none() {
        return false;
    }
    if blocks(doc).iter().any(|b| b.dsp == dsp && b.path == 1 && b.key.starts_with("block")) {
        return true;
    }
    doc.pointer(&format!("/data/tone/global/@topology{}", dsp_index(dsp))).and_then(Value::as_str).unwrap_or("A") != "A"
}

/// Whether a split path's two lanes merge again, or each lane ends in its own Output block.
///
/// Routing rules (Line 6's manuals; issue #3): a split that is not merged always ends in two
/// Output blocks, `outputA` for lane A and `outputB` for lane B, each with its own route. So "no
/// merge" and "lane B has its own output" are one case. HX Edit gets there when the merge is dragged
/// past the end (or down onto lane B). Read from the file:
/// - no `join` section: not merged;
/// - `outputB` routed somewhere (`@output` != 0): not merged (every merged file seen keeps it at 0);
/// - `@topologyN` naming a split ("S..."): merged only when it names the join ("SABJ", not "SAB");
/// - otherwise merged.
///
/// Known: merged files carry `"SABJ"` and an `outputB` at 0. Assumed (no such file seen yet): an
/// unmerged one carries `"SAB"` and/or a routed `outputB`.
pub fn lanes_merge(doc: &Value, dsp: &str) -> bool {
    let Some(section) = doc.pointer(&format!("/data/tone/{dsp}")) else { return true };
    // The topology, when the file has one, decides: HX Edit keeps the join section (enabled, at the
    // end) and outputB's old route in files whose lanes don't merge ("SAB", issue #3's preset), and
    // may keep a routed outputB after the lanes merge again ("SABJ").
    if let Some(t) = doc.pointer(&format!("/data/tone/global/@topology{}", dsp_index(dsp))).and_then(Value::as_str) {
        return !t.starts_with('S') || t.contains('J');
    }
    if section.get("join").is_none() {
        return false;
    }
    !output_route(doc, dsp, true).is_some_and(|r| r != 0)
}

/// Where a path's output sends its sound (`outputA`, or `outputB` for lane B's own output).
pub fn output_route(doc: &Value, dsp: &str, lane_b: bool) -> Option<i64> {
    let name = if lane_b { "outputB" } else { "outputA" };
    doc.pointer(&format!("/data/tone/{dsp}/{name}/@output")).and_then(Value::as_i64)
}

/// Where a path's input takes its sound from (`inputA`).
pub fn input_route(doc: &Value, dsp: &str) -> Option<i64> {
    doc.pointer(&format!("/data/tone/{dsp}/inputA/@input")).and_then(Value::as_i64)
}

/// The input or output section of a DSP (`inputA`, `outputA`).
pub fn io_mut<'a>(doc: &'a mut Value, dsp: &str, input: bool) -> Option<&'a mut Map<String, Value>> {
    io_lane_mut(doc, dsp, input, false)
}

/// The input or output section of either lane (`inputA`/`inputB`, `outputA`/`outputB`).
pub fn io_lane_mut<'a>(doc: &'a mut Value, dsp: &str, input: bool, lane_b: bool) -> Option<&'a mut Map<String, Value>> {
    let name = match (input, lane_b) {
        (true, false) => "inputA",
        (true, true) => "inputB",
        (false, false) => "outputA",
        (false, true) => "outputB",
    };
    doc.pointer_mut(&format!("/data/tone/{dsp}/{name}")).and_then(Value::as_object_mut)
}
