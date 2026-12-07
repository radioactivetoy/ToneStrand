//! Offline checks and listings: read files or the effects list; no pedal involved.

use super::{fail, need, read_preset, tool_catalog};
use crate::{backup, catalog, devpreset, hlx, msgpack, proto, realnames};

/// `--read-backup`: list what a .hxb or .hls holds.
pub(super) fn read_backup_tool(args: &[String], i: usize) {
    // Read-only: list what a .hxb or .hls holds.
    for f in &args[i + 1..] {
        let Some(b) = need(std::fs::read(f), f) else { continue };
        let r = if f.to_ascii_lowercase().ends_with(".hls") {
            backup::read_hls(&b).map(|s| (vec![s], 0))
        } else {
            backup::read_hxb(&b).map(|c| (c.setlists, c.irs.len()))
        };
        match r {
            Ok((sets, irs)) => {
                println!("{f}: {} setlists, {irs} IRs", sets.len());
                for s in &sets {
                    let first: Vec<String> = s
                        .presets
                        .iter()
                        .take(4)
                        .map(|p| format!("{} {} ({} blocks)", proto::slot_label(p.slot), p.name, hlx::blocks(&p.hlx).len()))
                        .collect();
                    println!("  {}: {} presets, {} skipped; {}", s.name, s.presets.len(), s.skipped, first.join(", "));
                }
            }
            Err(e) => bad_println!("{f}: {e}"),
        }
    }
}

/// `--fmt-check`: how a dual cab's knobs read at their edges.
pub(super) fn fmt_check_tool() {
    // Read-only: how a dual cab's knobs read at their edges.
    let Some(cat) = tool_catalog() else { return };
    let Some(n) = cat.number_for_hlx("HD2_CabMicIr_1x12USDeluxeWithPan", false) else {
        bad!("this HX Edit has no HD2_CabMicIr_1x12USDeluxeWithPan");
        return;
    };
    for (k, (id, _, _)) in cat.default_values(n).into_iter().enumerate() {
        let (name, meta) = cat.param(n, k);
        let (lo, hi) = meta.as_ref().map(|m| (m.min, m.max)).unwrap_or((0.0, 1.0));
        let mid = (lo + hi) / 2.0;
        let seg = meta.as_ref().is_some_and(|m| m.spec.segmented);
        println!(
            "{id} ({name}): min {lo} -> {}, mid -> {}, max {hi} -> {}{}",
            catalog::format_value(meta.as_ref(), lo),
            catalog::format_value(meta.as_ref(), mid),
            catalog::format_value(meta.as_ref(), hi),
            if seg { "  [two choices]" } else { "" }
        );
    }
}

/// `--find-blocks`: every block whose model contains a text, from .hxb backups.
pub(super) fn find_blocks_tool(args: &[String], i: usize) {
    // Read-only: print every block (and what rides with it) whose model contains a text, from .hxb backups.
    let needle = args.get(i + 1).cloned().unwrap_or_default();
    let mut shown = 0;
    for f in &args[i + 2..] {
        let Ok(c) = std::fs::read(f).map_err(|e| e.to_string()).and_then(|b| backup::read_hxb(&b)) else { continue };
        for s in &c.setlists {
            for p in &s.presets {
                for dsp in hlx::dsps(&p.hlx) {
                    let Some(sec) = p.hlx.pointer(&format!("/data/tone/{dsp}")).and_then(serde_json::Value::as_object) else {
                        continue;
                    };
                    for (k, v) in sec {
                        let m = v.get("@model").and_then(serde_json::Value::as_str).unwrap_or("");
                        if m.contains(&needle) && shown < 6 {
                            shown += 1;
                            println!("== {} / {} {dsp}.{k}: {v}", p.name, s.name);
                            if let Some(c) = v.get("@cab").and_then(serde_json::Value::as_str) {
                                println!("   rides with {c}: {}", sec.get(c).cloned().unwrap_or_default());
                            }
                        }
                    }
                }
            }
        }
    }
    println!("{shown} shown");
}

/// `--attach-check`: move each path's split and merge in memory and read the positions back.
pub(super) fn attach_check_tool(args: &[String], i: usize) {
    // Read-only: move each path's split and merge in memory and read the positions back.
    for f in &args[i + 1..] {
        let Ok(b) = std::fs::read(f) else { continue };
        let Ok(mut d) = devpreset::DevicePreset::parse(&b) else { continue };
        let slots = d.slots();
        for s in slots.iter().filter(|s| matches!(s.kind, devpreset::Kind::Split | devpreset::Kind::Join)) {
            let before = d.attach(s.path, s.position);
            d.set_attach(s.path, s.position, 3);
            let after = d.attach(s.path, s.position);
            println!("{:?} path {} pos {}: {:?} -> {:?}", s.kind, s.path, s.position, before, after);
        }
    }
}

/// `--dsp-report`: the DSP estimate of pedal presets, path by path.
pub(super) fn dsp_report_tool(args: &[String], i: usize) {
    // Read-only: the DSP estimate of pedal presets, path by path, with each block's load.
    let Some(cat) = tool_catalog() else { return };
    for f in &args[i + 1..] {
        let Ok(b) = std::fs::read(f) else { continue };
        let Ok(d) = devpreset::DevicePreset::parse(&b) else { continue };
        let slots = d.slots();
        for path in [0i64, 1] {
            let mut total = 0.0;
            let mut parts = Vec::new();
            for s in slots.iter().filter(|s| s.path == path) {
                for m in [s.model, s.paired].into_iter().flatten() {
                    let c = cat.dsp_cost(m);
                    total += c;
                    parts.push(format!("{}={:.2}", cat.symbol(m).unwrap_or("?"), c));
                }
            }
            if !parts.is_empty() {
                println!(
                    "{:.2}\t{}\tpath {path}\t{}",
                    total,
                    std::path::Path::new(f).file_name().and_then(|x| x.to_str()).unwrap_or("?"),
                    parts.join(" ")
                );
            }
        }
    }
}

/// `--ctl-check`: read each preset's controllers and write them back unchanged.
pub(super) fn ctl_check_tool(args: &[String], i: usize) {
    // Read-only: read each preset's controllers and write them back unchanged; it must stay identical.
    let (mut same, mut differ) = (0, 0);
    for f in &args[i + 1..] {
        let Some(d) = read_preset(f) else { continue };
        let list = d.controllers();
        let mut d2 = d.clone();
        d2.set_controllers(&list);
        if d2.encode() == d.encode() {
            same += 1;
        } else {
            differ += 1;
            println!("differs: {f} ({} assignments)", list.len());
        }
    }
    println!("round trip: {same} identical, {differ} different");
}

/// `--dump-doc`: print a pedal preset document's structure.
pub(super) fn dump_doc_tool(args: &[String], i: usize) {
    // Read-only: print a pedal preset document's structure (to learn its layout).
    let Some(f) = args.get(i + 1) else {
        bad!("usage: --dump-doc <file.hxpreset>");
        return;
    };
    let Some(d) = read_preset(f) else { return };
    fn show(v: &msgpack::Value) -> String {
        use msgpack::Value as V;
        match v {
            V::Nil => "nil".into(),
            V::Bool(b) => b.to_string(),
            V::Int(n, _) => n.to_string(),
            V::F32(f) => format!("{f}f"),
            V::F64(f) => format!("{f}d"),
            V::Str(s, _) => format!("{:?}", s.trim_end_matches('\0')),
            V::Bin(b, _) => format!("bin({})", b.len()),
            V::Array(a, _) => format!("[{}]", a.iter().map(show).collect::<Vec<_>>().join(", ")),
            V::Map(m, _) => {
                format!("{{{}}}", m.iter().map(|(k, v)| format!("{}: {}", show(k), show(v))).collect::<Vec<_>>().join(", "))
            }
            #[allow(unreachable_patterns)]
            _ => "ext".into(),
        }
    }
    if let msgpack::Value::Map(m, _) = &d.tone {
        for (k, v) in m {
            println!("== {} ==\n{}\n", show(k), show(v));
        }
    }
}

/// `--hlx-check`: offline check of the .hlx to pedal conversion.
pub(super) fn hlx_check_tool(args: &[String], i: usize) {
    // Offline check of the .hlx -> pedal conversion: --hlx-check <template.hxpreset> [file.hlx]
    let Some(cat) = tool_catalog() else { return };
    let Some(f) = args.get(i + 1) else {
        bad!("usage: --hlx-check <template.hxpreset> [file.hlx]");
        return;
    };
    let Some(template) = read_preset(f) else { return };
    let json = match args.get(i + 2) {
        Some(p) => {
            let Some(text) = need(std::fs::read_to_string(p), p) else { return };
            let Some(j) = need(serde_json::from_str(&text), p) else { return };
            j
        }
        None => hlx::sample(),
    };
    match devpreset::DevicePreset::from_hlx(&template, &json, &cat) {
        Ok((d, notes)) => {
            let bytes = d.encode();
            let again = devpreset::DevicePreset::parse(&bytes).map(|x| x.encode() == bytes);
            println!("converted: {} bytes, parses back identical: {again:?}", bytes.len());
            for s in d.slots() {
                let name = s.model.map(|m| cat.model_name(m)).unwrap_or_default();
                let vals: Vec<String> = s
                    .values
                    .iter()
                    .take(4)
                    .enumerate()
                    .map(|(k, v)| {
                        let (n, meta) = s.model.map(|m| cat.param(m, k)).unwrap_or_default();
                        format!("{n}={}", catalog::format_value(meta.as_ref(), v.as_f64().unwrap_or(0.0)))
                    })
                    .collect();
                let attach = d.attach(s.path, s.position).map(|a| format!(" attach={a}")).unwrap_or_default();
                let snaps: String = (0..d.snapshot_names().len())
                    .map(|k| match d.snapshot_enabled(k, s.wire_block().max(0) as usize) {
                        Some(true) => '1',
                        Some(false) => '0',
                        None => '-',
                    })
                    .collect();
                println!(
                    "  #{} {:?} {name} on={:?} snaps={snaps} paired={:?}{attach} {}",
                    s.global,
                    s.kind,
                    s.enabled,
                    s.paired.map(|p| cat.model_name(p)),
                    vals.join(", ")
                );
            }
            for c in d.controllers() {
                println!(
                    "  controller {} kind {} slot {} knob {} cab {} min {:?} max {:?} cc {} snaps {:?}",
                    c.controller, c.kind, c.wire, c.index, c.cab, c.min, c.max, c.cc, c.snaps
                );
            }
            for w in 0..20 {
                if let Some(fs) = d.block_footswitch(w) {
                    println!("  slot {w} on/off is on footswitch {fs}");
                }
            }
            for n in notes {
                println!("note: {n}");
            }
        }
        Err(e) => bad_println!("refused: {e}"),
    }
}

/// `--list-models`: every effect in the picker with its real-gear name, if known.
pub(super) fn list_models_tool() {
    // Print every effect in the picker with its real-gear name, if known.
    if let Some(cat) = tool_catalog() {
        for g in &cat.groups {
            for m in &g.models {
                println!("{}\t{}\t{}\t{}", g.category, g.sub, m.name, realnames::real(&m.name).unwrap_or_else(|| "-".into()));
            }
        }
    }
}
