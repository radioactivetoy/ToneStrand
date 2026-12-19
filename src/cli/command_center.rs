//! Command Center tools: print and compare commands, and the lab edits of the pedal's edit buffer.

use super::{fail, load_source, need, open_session};
use crate::{devpreset, hlx};

/// `--commands <file|slot> [box address]`
pub(super) fn commands_tool(rest: &[String]) {
    let Some(src) = rest.first() else {
        bad!("usage: --commands <file.hxpreset | slot like 42B> [box address]");
        return;
    };
    let Some(p) = load_source(src, rest.get(1).map(String::as_str)) else { return };
    for l in crate::cmdtool::describe(&p, &crate::cmdtool::unit_slots(p.guess_device())) {
        println!("{l}");
    }
}

/// `--cc-compare <file|slot> <file.hlx> [box address]`
pub(super) fn cc_compare_tool(rest: &[String]) {
    let (Some(src), Some(hlx_path)) = (rest.first(), rest.get(1)) else {
        bad!("usage: --cc-compare <file.hxpreset | slot like 42B> <file.hlx> [box address]");
        return;
    };
    let Some(text) = need(std::fs::read_to_string(hlx_path), hlx_path) else { return };
    let Some(json) = need(hlx::parse_text(&text), hlx_path) else { return };
    let Some(p) = load_source(src, rest.get(2).map(String::as_str)) else { return };
    let slots = crate::cmdtool::unit_slots(p.guess_device());
    let dev = crate::cmdtool::device_commands(&p);
    let hlx_cmds = crate::cmdtool::hlx_commands(&json);
    println!("pedal: {} command(s) set in {} slots; .hlx: {} command(s)", dev.len(), p.command_count(), hlx_cmds.len());
    for l in crate::cmdtool::compare(&dev, &hlx_cmds, &slots) {
        println!("{l}");
    }
    let (d, h) = (crate::cmdtool::device_overrides(&p), crate::cmdtool::hlx_overrides(&json));
    if !d.is_empty() || !h.is_empty() {
        println!("per-snapshot command entries");
        for (n, what, v) in d {
            println!("  pedal: snapshot {} {what}: {v}", n + 1);
        }
        for (n, key, v) in h {
            println!("  .hlx:  snapshot {n} {key}: {v}");
        }
    }
}

/// `--cc-raw <box address> <slot> <id> [args]`: change one Command Center slot of the loaded preset in the
/// pedal's edit buffer (nothing is saved to a slot; `--cc-reload` or loading the preset drops it).
pub(super) fn cc_raw_tool(rest: &[String]) {
    let (Some(host), Some(slot), Some(id)) = (rest.first(), rest.get(1), rest.get(2)) else {
        bad!("usage: --cc-raw <box address> <slot 0-12> <command id> [arg1 .. arg6]");
        return;
    };
    let (Some(slot), Some(id)) = (need(slot.parse::<usize>(), "slot"), need(id.parse::<i64>(), "command id")) else { return };
    let Some(args) = rest[3..].iter().map(|a| need(a.parse::<i64>(), a)).collect::<Option<Vec<i64>>>() else { return };
    let Some(mut s) = open_session(Some(host)) else { return };
    let Some(blob) = need(s.read_current(), "reading the loaded preset") else { return };
    let Some(mut doc) = need(devpreset::DevicePreset::parse(&blob), "the loaded preset") else { return };
    if !doc.set_command(slot, id, &args) {
        bad!("the loaded preset has no Command Center slot {slot}");
        return;
    }
    let Some(bytes) = need(doc.encode_checked(), "the document") else { return };
    if need(s.write_edit_buffer(bytes), "writing the edit buffer").is_none() {
        return;
    }
    let Some(back) = need(s.read_current(), "reading it back").and_then(|b| need(devpreset::DevicePreset::parse(&b), "it")) else { return };
    println!("written to the pedal's edit buffer (not saved). The loaded preset now has:");
    for l in crate::cmdtool::describe(&back, &crate::cmdtool::unit_slots(back.guess_device())) {
        println!("{l}");
    }
}

/// `--cc-snap <box address> <snapshot 1-based> <slot 0-12> [arg1 .. arg6]`: WRITES one command's values in one
/// snapshot of the loaded preset into the pedal's edit buffer (not saved), as the app's snapshot selector does.
pub(super) fn cc_snap_tool(rest: &[String]) {
    let (Some(host), Some(snap), Some(slot)) = (rest.first(), rest.get(1), rest.get(2)) else {
        bad!("usage: --cc-snap <box address> <snapshot 1-based> <slot 0-12> [arg1 .. arg6]");
        return;
    };
    let (Some(snap), Some(slot)) = (need(snap.parse::<usize>(), "snapshot"), need(slot.parse::<usize>(), "slot")) else { return };
    let Some(args) = rest[3..].iter().map(|a| need(a.parse::<i64>(), a)).collect::<Option<Vec<i64>>>() else { return };
    let Some(mut s) = open_session(Some(host)) else { return };
    let Some(blob) = need(s.read_current(), "reading the loaded preset") else { return };
    let Some(mut doc) = need(devpreset::DevicePreset::parse(&blob), "the loaded preset") else { return };
    if !doc.set_command_values(snap.saturating_sub(1), slot, &args) {
        bad!("the loaded preset has no command in slot {slot}");
        return;
    }
    let Some(bytes) = need(doc.encode_checked(), "the document") else { return };
    if need(s.write_edit_buffer(bytes), "writing the edit buffer").is_none() {
        return;
    }
    let Some(back) = need(s.read_current(), "reading it back").and_then(|b| need(devpreset::DevicePreset::parse(&b), "it")) else { return };
    println!("written to the pedal's edit buffer (not saved). The loaded preset now has:");
    for l in crate::cmdtool::describe(&back, &crate::cmdtool::unit_slots(back.guess_device())) {
        println!("{l}");
    }
}

/// `--cc-live <box address> type <slot> <id> [args]`, `value <snapshot 1-based> <slot> <arg1..>` or
/// `momentary <slot> <0|1>`: a Command Center edit on the loaded preset the way the app makes it (the pedal's own
/// requests, then a check, falling back to writing the edit buffer). Says which way it went. Edit buffer only.
pub(super) fn cc_live_tool(rest: &[String]) {
    let (Some(host), Some(kind)) = (rest.first(), rest.get(1)) else {
        bad!("usage: --cc-live <box address> type <slot> <id> [args] | value <snapshot> <slot> <args> | momentary <slot> <0|1>");
        return;
    };
    let nums: Option<Vec<i64>> = rest[2..].iter().map(|a| need(a.parse::<i64>(), a)).collect();
    let Some(n) = nums else { return };
    // The slot and the snapshot are positions: a negative one (or snapshot 0) would wrap around to a huge index.
    let first_ok = match (kind.as_str(), n.as_slice()) {
        ("type" | "momentary", [slot, ..]) => *slot >= 0,
        ("value", [snap, slot, ..]) => *snap >= 1 && *slot >= 0,
        _ => true,
    };
    if !first_ok {
        bad!("the slot must be 0 or more and the snapshot 1 or more");
        return;
    }
    let change = match (kind.as_str(), n.as_slice()) {
        ("type", [slot, id, args @ ..]) => crate::device::CcChange::Type { slot: *slot as usize, id: *id, args: args.to_vec() },
        ("value", [snap, slot, args @ ..]) => {
            crate::device::CcChange::Values { snapshot: (*snap as usize).saturating_sub(1), slot: *slot as usize, args: args.to_vec() }
        }
        ("momentary", [slot, m]) => crate::device::CcChange::Momentary { slot: *slot as usize, momentary: *m != 0 },
        _ => {
            bad!("not understood; see the usage");
            return;
        }
    };
    let Some(mut s) = open_session(Some(host)) else { return };
    match crate::device::change_command_center(&mut s, &|_| {}, change) {
        Ok(true) => println!("done with the pedal's own requests"),
        Ok(false) => println!("done by writing the edit buffer (the pedal's own requests were not enough)"),
        Err(e) => {
            bad!("failed: {e}");
            return;
        }
    }
    let Some(back) = need(s.read_current(), "reading it back").and_then(|b| need(devpreset::DevicePreset::parse(&b), "it")) else { return };
    for l in crate::cmdtool::describe(&back, &crate::cmdtool::unit_slots(back.guess_device())) {
        println!("{l}");
    }
}

/// `--cc-reload <box address>`: load the loaded preset again from flash.
pub(super) fn cc_reload_tool(rest: &[String]) {
    let Some(host) = rest.first() else {
        bad!("usage: --cc-reload <box address>");
        return;
    };
    let Some(mut s) = open_session(Some(host)) else { return };
    let Some((sl, idx, name)) = need(s.preset_info(), "the loaded preset") else { return };
    let other = if idx > 0 { idx - 1 } else { idx + 1 };
    if need(s.select_preset(sl.max(0), other), "loading another preset").is_none()
        || need(s.select_preset(sl.max(0), idx), "loading it again").is_none()
    {
        return;
    }
    println!("reloaded \"{name}\" from flash");
}
