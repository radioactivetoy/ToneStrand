//! Tools that reach a pedal or a ToneStrand Box without changing the pedal's presets.

use super::{fail, need, open_session};
use crate::{boxes, catalog, devpreset, session, wire};

/// `--dump-loaded <box address> <file.hxpreset>`: save the loaded preset's edit buffer (what the pedal
/// holds right now, unsaved changes included) to a file. Reads only.
pub(super) fn dump_loaded_tool(rest: &[String]) {
    let (Some(host), Some(file)) = (rest.first(), rest.get(1)) else {
        bad!("usage: --dump-loaded <box address> <file.hxpreset>");
        return;
    };
    let Some(mut s) = open_session(Some(host)) else { return };
    let Some(blob) = need(s.read_current(), "reading the loaded preset") else { return };
    if let Some(dir) = std::path::Path::new(file).parent().filter(|d| !d.as_os_str().is_empty()) {
        let _ = std::fs::create_dir_all(dir);
    }
    match std::fs::write(file, &blob) {
        Ok(()) => println!("saved the loaded preset ({} bytes) to {file}", blob.len()),
        Err(e) => bad!("can't write {file}: {e}"),
    }
}

/// `--box-proxy <listen address:port> <box address[:port]> [folder for documents]`
pub(super) fn box_proxy_tool(rest: &[String]) {
    let (Some(listen), Some(target)) = (rest.first(), rest.get(1)) else {
        bad!("usage: --box-proxy <listen address:port, e.g. 127.0.0.1:8080> <box address[:port]> [folder for documents]");
        return;
    };
    let target = if target.rsplit_once(':').is_some_and(|(_, p)| p.chars().all(|c| c.is_ascii_digit())) && !target.contains("::") {
        target.clone()
    } else {
        format!("{target}:80")
    };
    let docs = rest.get(2).map(std::path::PathBuf::from);
    let log = docs.as_ref().map(|d| d.join("box-proxy.log"));
    if let Err(e) = crate::boxproxy::run(listen, &target, docs, log) {
        bad!("{e}");
    }
}

/// `--find-boxes`: look for ToneStrand Boxes for 6 seconds and print what answers.
pub(super) fn find_boxes_tool() {
    // Look for ToneStrand Boxes for 6 seconds and print what answers.
    let (tx, rx) = std::sync::mpsc::channel();
    let _d = boxes::start_discovery(tx.clone());
    boxes::lookup_local_names(tx);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(6);
    while let Ok(b) = rx.recv_timeout(until.saturating_duration_since(std::time::Instant::now())) {
        let status = boxes::relay_status(&b.host)
            .map(|s| format!("relay {} pedal {:?} in use {}", s.relay_only, s.pedal, s.client))
            .unwrap_or_else(|e| e);
        println!("{} at {} (id {}): {status}", b.name, b.host, b.id);
    }
}

/// `--probe`: connect to the first USB pedal, list its setlists and presets,
/// print them and disconnect. Read-only; nothing on the pedal changes.
pub(super) fn probe(host: Option<String>) {
    let w: Box<dyn wire::Wire> = if let Some(host) = host {
        // The pairing ToneStrand saved for that box (pair it in the app first).
        let settings = boxes::Settings::load();
        let Some(token) = settings
            .tokens
            .get(&host)
            .cloned()
            .or_else(|| settings.saved.iter().find(|b| b.host == host).and_then(|b| settings.token_for(b)))
        else {
            return bad_println!("no saved pairing for {host}");
        };
        match wire::BoxWire::open(&host, &token, "box") {
            Ok(w) => Box::new(w),
            Err(e) => return bad_println!("box open failed: {e}"),
        }
    } else {
        let pedals = wire::list_usb_pedals();
        println!("USB pedals: {pedals:?}");
        let Some(p) = pedals.first() else {
            fail();
            return;
        };
        match wire::UsbWire::open(p.pid) {
            Ok(w) => Box::new(w),
            Err(e) => return bad_println!("open failed: {e}"),
        }
    };
    let mut s = match session::Session::open(w) {
        Ok(s) => s,
        Err(e) => return bad_println!("session failed: {e}"),
    };
    println!("connected: {}", s.describe());
    match s.preset_info() {
        Ok(i) => println!("current: {i:?}"),
        Err(e) => bad_println!("preset_info: {e}"),
    }
    match s.setlists() {
        Ok(l) => println!("setlists: {l:?}"),
        Err(e) => bad_println!("setlists: {e}"),
    }
    match s.presets(0) {
        Ok(l) => println!("presets ({}): {:?}", l.len(), &l[..l.len().min(12)]),
        Err(e) => bad_println!("presets: {e}"),
    }
    // Read-only: one stored slot and the IR list, the two reads that were timing out.
    let slot = s.preset_info().map(|i| i.1.max(0)).unwrap_or(0);
    match s.fetch_slot(0, slot) {
        Ok(Some(b)) => println!("fetch slot {slot}: {} bytes", b.len()),
        Ok(None) => println!("fetch slot {slot}: empty"),
        Err(e) => bad_println!("fetch slot {slot}: {e}"),
    }
    match s.list_irs() {
        Ok(l) => println!("irs ({}): {:?}", l.len(), &l[..l.len().min(8)]),
        Err(e) => bad_println!("irs: {e}"),
    }
    match s.read_current() {
        Ok(b) => match devpreset::DevicePreset::parse(&b) {
            Ok(d) => {
                let same = d.encode() == b;
                println!("current preset document: {} bytes, round trip identical: {same}, slots {}", b.len(), d.slots().len());
                if let Some(cat) = catalog::load_best(None) {
                    println!("catalog: {} models, {} picker groups", cat.sym.len(), cat.groups.len());
                    let total: f64 = d
                        .slots()
                        .iter()
                        .map(|s| s.model.map(|m| cat.dsp_cost(m)).unwrap_or(0.0) + s.paired.map(|m| cat.dsp_cost(m)).unwrap_or(0.0))
                        .sum();
                    println!("dsp load total {total:.2}");
                    for s in d.slots() {
                        let name = s.model.map(|m| cat.model_name(m)).unwrap_or_default();
                        let params: Vec<String> = s
                            .values
                            .iter()
                            .enumerate()
                            .take(4)
                            .map(|(i, v)| {
                                let (n, meta) = s.model.map(|m| cat.param(m, i)).unwrap_or_default();
                                format!("{n}={}", catalog::format_value(meta.as_ref(), v.as_f64().unwrap_or(0.0)))
                            })
                            .collect();
                        println!(
                            "  #{} path {} {:?} {name} on={:?} paired={:?} {}",
                            s.global,
                            s.path,
                            s.kind,
                            s.enabled,
                            s.paired.map(|p| cat.model_name(p)),
                            params.join(", ")
                        );
                    }
                }
            }
            Err(e) => bad_println!("document: {e}"),
        },
        Err(e) => bad_println!("read_current: {e}"),
    }
    // The app's order: a live read, then idling like the window's worker does, then the reads.
    for round in 0..2 {
        // Long enough for the pedal's "still there?" messages to need answering.
        let until = std::time::Instant::now() + std::time::Duration::from_secs(8);
        while std::time::Instant::now() < until {
            let _ = s.idle(std::time::Duration::from_millis(30));
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        let t = std::time::Instant::now();
        match s.fetch_slot(0, slot) {
            Ok(b) => println!("after idle {round}: fetch slot {slot}: {:?} bytes in {:?}", b.map(|x| x.len()), t.elapsed()),
            Err(e) => bad_println!("after idle {round}: fetch slot {slot}: {e} after {:?}", t.elapsed()),
        }
        let t = std::time::Instant::now();
        match s.list_irs() {
            Ok(l) => println!("after idle {round}: irs {} in {:?}", l.len(), t.elapsed()),
            Err(e) => bad_println!("after idle {round}: irs: {e} after {:?}", t.elapsed()),
        }
        let _ = s.read_current();
    }
    let _ = s.idle(std::time::Duration::from_millis(300));
}
