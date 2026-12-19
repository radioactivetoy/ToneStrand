//! Lab tools that write to the pedal: a slot, or one raw request.

use super::{fail, need, open_session, tool_catalog};
use crate::msgpack::Value;
use crate::{catalog, devpreset, hlx};

/// `--put-slot <box address> <slot like 42B> <file.hxpreset> <name> [backup folder]`: WRITES a saved pedal document
/// back to a slot (to undo a test). The document must fit the pedal's loaded preset and the slot's old contents are
/// kept first (in the backup folder, by default the file's own folder). Reads the slot back and says whether it came
/// back the same.
pub(super) fn put_slot_tool(rest: &[String]) {
    let (Some(host), Some(label), Some(file), Some(name)) = (rest.first(), rest.get(1), rest.get(2), rest.get(3)) else {
        bad!("usage: --put-slot <box address> <slot like 42B> <file.hxpreset> <name> [backup folder]");
        return;
    };
    let Some(slot) = crate::cmdtool::slot_index(label) else {
        bad!("{label}: not a slot like 42B");
        return;
    };
    let Some(bytes) = need(std::fs::read(file), file) else { return };
    if need(devpreset::DevicePreset::parse(&bytes), file).is_none() {
        return;
    }
    let Some(mut s) = open_session(Some(host)) else { return };
    let folder = rest.get(4).map(std::path::PathBuf::from).unwrap_or_else(|| {
        std::path::Path::new(file).parent().filter(|d| !d.as_os_str().is_empty()).map_or_else(|| ".".into(), std::path::Path::to_path_buf)
    });
    let Some((note, sent)) =
        need(tonestrand_core::device::write_slot_guarded(&mut s, 0, slot as i64, name, bytes, &folder), "writing the slot")
    else {
        return;
    };
    if let Some(note) = note {
        println!("{note}");
    }
    let back = need(s.fetch_slot(0, slot as i64), "reading it back").flatten();
    println!("wrote {file} to {label}; read back {}", if back.as_deref() == Some(sent.as_slice()) { "the same" } else { "DIFFERENT" });
}

/// A `.hlx` made for another unit than the slot's is converted to the slot's unit (`target`) first, as the app does
/// when a preset is sent to the pedal. Ok carries what was adjusted (empty if the unit already matches); Err says
/// why the preset doesn't fit, and the preset is left as it was.
fn hlx_for_unit(json: &mut serde_json::Value, target: i64, cat: Option<&catalog::Catalog>) -> Result<Vec<String>, Vec<String>> {
    if crate::snapshots::device(json) == target {
        return Ok(Vec::new());
    }
    crate::units::convert(json, target, cat)
}

/// `--send-hlx <box address> <slot like 42B> <file.hlx> <backup folder>`: WRITES a `.hlx` preset to a slot,
/// as the app does (the slot's own document is the template), after saving the slot's current document into
/// the folder. Reads the slot back and says whether it came back the same.
pub(super) fn send_hlx_tool(rest: &[String]) {
    let (Some(host), Some(label), Some(file), Some(folder)) = (rest.first(), rest.get(1), rest.get(2), rest.get(3)) else {
        bad!("usage: --send-hlx <box address> <slot like 42B> <file.hlx> <backup folder>");
        return;
    };
    let Some(slot) = crate::cmdtool::slot_index(label) else {
        bad!("{label}: not a slot like 42B");
        return;
    };
    let Some(cat) = tool_catalog() else { return };
    let Some(text) = need(std::fs::read_to_string(file), file) else { return };
    let Some(mut json) = need(hlx::parse_text(&text), file) else { return };
    let name = json.pointer("/data/meta/name").and_then(serde_json::Value::as_str).unwrap_or("Preset").to_owned();
    let Some(mut s) = open_session(Some(host)) else { return };
    let Some(Some(old)) = need(s.fetch_slot(0, slot as i64), "reading the slot") else {
        bad!("slot {label} is empty or can't be read; nothing written");
        return;
    };
    let _ = std::fs::create_dir_all(folder);
    // Never over an earlier backup: running this twice keeps the original.
    let backup = tonestrand_core::files::unique_path(std::path::Path::new(folder), &format!("{label} before.hxpreset"));
    if need(tonestrand_core::files::write_atomic(&backup, &old), "saving the backup").is_none() {
        return;
    }
    if let Some(n) = s.presets(0).ok().and_then(|p| p.get(slot).cloned()) {
        let _ = tonestrand_core::files::write_name_sidecar(&backup, &n);
    }
    println!("backed up {label} to {}", backup.display());
    let Some(template) = need(devpreset::DevicePreset::parse(&old), "the slot's document") else { return };
    // A .hlx made for another unit is converted to the slot's unit first (nothing has been written yet).
    let target = template.guess_device();
    let unit_notes = match hlx_for_unit(&mut json, target, Some(&cat)) {
        Ok(changes) => changes,
        Err(why) => {
            bad!("the .hlx doesn't fit the {} in slot {label}; nothing written:", crate::units::unit_name(target));
            for w in why {
                bad!("  - {w}");
            }
            return;
        }
    };
    for n in &unit_notes {
        println!("note: {n}");
    }
    let Some((doc, notes)) = need(devpreset::DevicePreset::from_hlx(&template, &json, &cat), "converting the .hlx") else { return };
    for n in &notes {
        println!("note: {n}");
    }
    let Some(bytes) = need(doc.encode_checked(), "encoding") else { return };
    let Some(sent) = need(s.write_slot(0, slot as i64, &name, bytes), "writing the slot") else { return };
    let back = need(s.fetch_slot(0, slot as i64), "reading it back").flatten();
    println!("wrote \"{name}\" to {label}; read back {}", if back.as_deref() == Some(sent.as_slice()) { "the same" } else { "DIFFERENT" });
}

/// `--op-raw <box address> <op> <key=value>...`: LAB tool, sends one request to the pedal as given and prints the reply, to find out
/// how the pedal wants something asked (it changes the edit buffer only if the request does). Values: true, false, a whole number, or a
/// number ending in `f` for a 32-bit float (`0.5f`). Keys are numbers.
pub(super) fn op_raw_tool(rest: &[String]) {
    let (Some(host), Some(op)) = (rest.first(), rest.get(1)) else {
        bad!("usage: --op-raw <box address> <op> <key=value>...   e.g. 30 98=8 29=true 26=0 28=6 119=false");
        return;
    };
    let Some(op) = need(op.parse::<i64>(), "op") else { return };
    let mut pairs = Vec::new();
    for kv in &rest[2..] {
        let Some((k, v)) = kv.split_once('=') else {
            bad!("{kv}: write key=value");
            return;
        };
        let Some(k) = need(k.parse::<i64>(), k) else { return };
        let value = match v {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            _ if v.ends_with('f') => match v.trim_end_matches('f').parse::<f32>() {
                Ok(f) => Value::F32(f),
                Err(_) => {
                    bad!("{v}: not a number");
                    return;
                }
            },
            _ => match v.parse::<i64>() {
                Ok(n) => Value::int(n),
                Err(_) => {
                    bad!("{v}: not a number");
                    return;
                }
            },
        };
        pairs.push((k, value));
    }
    let Some(mut s) = open_session(Some(host)) else { return };
    match s.request(op, Value::map(pairs)) {
        Ok((status, result)) => println!("status {status}, result {}", result.summary()),
        Err(e) => bad_println!("error: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hlx_is_converted_to_the_slots_unit_only_when_it_differs() {
        let (stomp, helix) = (2162694, 2162689);
        // Same unit: untouched, no notes.
        let mut same = hlx::blank_for("A", stomp);
        let before = same.clone();
        assert_eq!(hlx_for_unit(&mut same, stomp, None), Ok(Vec::new()));
        assert_eq!(same, before);
        // Another unit: made for the slot's.
        let mut other = hlx::blank_for("A", helix);
        assert!(hlx_for_unit(&mut other, stomp, None).is_ok());
        assert_eq!(crate::snapshots::device(&other), stomp);
    }
}
