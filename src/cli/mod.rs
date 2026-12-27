//! The command-line tools: read-only checks and helpers run as `tonestrand --<tool> ...`.
//! Anything else opens the window. `tonestrand --help` lists them.

use crate::{boxes, catalog, devpreset, session, wire};

/// The command-line tools (everything else opens the window).
pub const CLI_FLAGS: [&str; 28] = [
    "--mcp",
    "--export-catalog",
    "--export-focus",
    "--to-hlx",
    "--cc-live",
    "--put-slot",
    "--cc-snap",
    "--send-hlx",
    "--dump-loaded",
    "--box-proxy",
    "--cc-raw",
    "--op-raw",
    "--cc-reload",
    "--commands",
    "--cc-compare",
    "--probe",
    "--nam2ir",
    "--read-backup",
    "--fmt-check",
    "--find-blocks",
    "--attach-check",
    "--dsp-report",
    "--ctl-check",
    "--dump-doc",
    "--hlx-check",
    "--list-models",
    "--find-boxes",
    "--ears-helper",
];

/// Set when any tool reported a problem: the program then exits with status 1 (the messages are unchanged).
static FAILED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn fail() {
    FAILED.store(true, std::sync::atomic::Ordering::Relaxed);
}

fn failed() -> bool {
    FAILED.load(std::sync::atomic::Ordering::Relaxed)
}

/// `eprintln!` for a problem: also makes the tool exit with status 1.
macro_rules! bad {
    ($($a:tt)*) => {{
        fail();
        eprintln!($($a)*)
    }};
}

/// `println!` for a problem (some tools print their failures on standard output).
macro_rules! bad_println {
    ($($a:tt)*) => {{
        fail();
        println!($($a)*)
    }};
}

mod checks;
mod command_center;
mod connect;
mod convert;
mod mcp;
mod write;

use checks::{
    attach_check_tool, ctl_check_tool, dsp_report_tool, dump_doc_tool, find_blocks_tool, fmt_check_tool, hlx_check_tool, list_models_tool,
    read_backup_tool,
};
use command_center::{cc_compare_tool, cc_live_tool, cc_raw_tool, cc_reload_tool, cc_snap_tool, commands_tool};
use connect::{box_proxy_tool, dump_loaded_tool, find_boxes_tool, probe};
pub use convert::{export_catalog, export_focus};
use convert::{export_catalog_tool, export_focus_tool, nam2ir_tool, to_hlx_tool};
use write::{op_raw_tool, put_slot_tool, send_hlx_tool};

/// Release builds are windowed programs on Windows, with no console: borrow the console of
/// the shell that started us so the tools' output shows up there.
fn attach_console() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn AttachConsole(process_id: u32) -> i32;
        }
        const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
        // Fails harmlessly when there already is a console (debug builds) or no parent one.
        unsafe {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

/// A value or, for the tools, a printed reason and None.
fn need<T, E: std::fmt::Display>(r: Result<T, E>, what: &str) -> Option<T> {
    match r {
        Ok(v) => Some(v),
        Err(e) => {
            bad!("{what}: {e}");
            None
        }
    }
}

/// The effects list for the tools that need it.
fn tool_catalog() -> Option<catalog::Catalog> {
    let cat = catalog::load_best(boxes::Settings::load().hx_edit.as_deref());
    if cat.is_none() {
        bad!("no effects list found; install HX Edit or set its folder in Settings");
    }
    cat
}

fn read_preset(f: &str) -> Option<devpreset::DevicePreset> {
    let b = need(std::fs::read(f), f)?;
    need(devpreset::DevicePreset::parse(&b), f)
}

/// A session to the first USB pedal, or to a paired ToneStrand Box at `host`.
fn open_session(host: Option<&str>) -> Option<session::Session> {
    type Make = Box<dyn FnMut() -> Result<Box<dyn wire::Wire>, String>>;
    let (make, pause): (Make, std::time::Duration) = if let Some(host) = host {
        let settings = boxes::Settings::load();
        // A box behind a forwarder ("192.168.1.5:8080") uses the pairing saved for its address.
        let bare = host.rsplit_once(':').filter(|(h, _)| !h.contains(':')).map_or(host, |(h, _)| h);
        // TONESTRAND_BOX_PAIRING=<address> names the pairing to use when the address is a forwarder's.
        let named = std::env::var("TONESTRAND_BOX_PAIRING").unwrap_or_default();
        let token = [host, bare, named.as_str()].iter().filter(|h| !h.is_empty()).find_map(|h| settings.token_for_address(h));
        let Some(token) = token else {
            bad!("no saved pairing for {host}");
            return None;
        };
        let host = host.to_owned();
        (
            Box::new(move || {
                wire::BoxWire::open(&host, &token, "box").map(|w| Box::new(w) as Box<dyn wire::Wire>).map_err(|e| format!("the box: {e}"))
            }),
            std::time::Duration::from_millis(2000),
        )
    } else {
        let pedals = wire::list_usb_pedals();
        let Some(p) = pedals.first() else {
            bad!("no USB pedal found (name a ToneStrand Box address as the last argument to use one)");
            return None;
        };
        let pid = p.pid;
        (
            Box::new(move || wire::UsbWire::open(pid).map(|w| Box::new(w) as Box<dyn wire::Wire>).map_err(|e| format!("the pedal: {e}"))),
            std::time::Duration::from_millis(500),
        )
    };
    need(session::Session::open_retrying(make, pause), "the session")
}

/// A pedal document from a file, or from a slot of the pedal ("42B").
fn load_source(src: &str, host: Option<&str>) -> Option<devpreset::DevicePreset> {
    if src.to_ascii_lowercase().ends_with(".hxpreset") {
        return read_preset(src);
    }
    let Some(slot) = crate::cmdtool::slot_index(src) else {
        bad!("{src}: not a .hxpreset file or a slot like 42B");
        return None;
    };
    let mut s = open_session(host)?;
    let blob = need(s.fetch_slot(0, slot as i64), "reading the slot")?;
    let Some(blob) = blob else {
        bad!("slot {src} is empty");
        return None;
    };
    need(devpreset::DevicePreset::parse(&blob), "the slot's document")
}

const HELP: &str = "\
ToneStrand command-line tools. The first group only reads; the second WRITES to the pedal and is for testing.

Read and convert (nothing is written to a pedal):
  --probe [box address]            connect to the first USB pedal (or a paired box), list presets and IRs
  --nam2ir <out folder> <file.nam>...  convert NAM captures to User IR .wav files (writes files on this computer)
  --read-backup <file.hxb|.hls>...  list what an HX Edit backup or setlist holds
  --find-blocks <text> <file.hxb>...  print blocks whose model contains <text>
  --attach-check <file.hxpreset>...  move each split/merge in memory and read it back
  --dsp-report <file.hxpreset>...   DSP estimate per path, block by block
  --ctl-check <file.hxpreset>...    controllers must round-trip unchanged
  --dump-doc <file.hxpreset>        print a pedal preset document's structure
  --to-hlx <file.hxpreset> <out.hlx> [device number]  a pedal preset as a .hlx, optionally made for another unit (writes the .hlx only)
  --commands <file.hxpreset|slot like 42B> [box address]  print a preset's Command Center as the pedal stores it
  --cc-compare <file.hxpreset|slot> <file.hlx> [box address]  line an HX Edit export up with the pedal's Command Center
  --dump-loaded <box address> <file.hxpreset>  save the loaded preset (edit buffer, unsaved changes included) to a file
  --box-proxy <listen address:port> <box address> [folder for documents]  log what another editor sends the pedal through the box
  --hlx-check <template.hxpreset> [file.hlx]  try the .hlx -> pedal conversion offline
  --fmt-check                       how a dual cab's knobs read at their edges
  --list-models                     every effect in the picker, with real-gear names
  --export-catalog <hx edit res folder> <catalogs folder> <version>  convert HX Edit's effects list into catalogs/<version>/ (writes files on this computer)
  --export-focus <focus-view-xy-defaults folder> <focus folder> <version>  convert Helix Stadium Native's Focus mode tones into focus/<version>/ (writes files on this computer)
  --find-boxes                      look for ToneStrand Boxes for 6 seconds
  --screenshot <file.png>           open the window, save a picture of it and quit

Lab tools (WRITE to the pedal; use a spare preset and keep a backup):
  --cc-raw <box address> <slot 0-12> <id> [arg1 .. arg6]  one Command Center slot of the loaded preset (edit buffer only)
  --cc-live <box address> type <slot> <id> [args] | value <snapshot> <slot> <args> | momentary <slot> <0|1>  an edit the way the app makes it (the pedal's own requests; edit buffer only)
  --cc-snap <box address> <snapshot 1-based> <slot 0-12> [arg1 .. arg6]  one command's values in one snapshot (edit buffer only)
  --mcp                             the MCP server for an AI assistant (an LLM app starts it; ToneStrand must be open with Settings > Assistant on)
  --cc-reload <box address>         reload the loaded preset from flash, dropping edit-buffer changes
  --op-raw <box address> <op> <key=value>...  one raw request to the pedal, printing the reply (lab: to find out how the pedal wants something asked)
  --send-hlx <box address> <slot like 42B> <file.hlx> <backup folder>  a .hlx to a slot, after saving the slot's document
  --put-slot <box address> <slot like 42B> <file.hxpreset> <name> [backup folder]  a saved pedal document to a slot (undo a test; the slot is backed up first)
";

/// A tool: gets the arguments and the position of its flag.
type Tool = fn(&[String], usize);

/// The command-line tools, in the order they are looked for: the first flag found in the arguments runs.
const TOOLS: &[(&str, Tool)] = &[
    ("--mcp", mcp::mcp_tool),
    ("--export-catalog", export_catalog_tool),
    ("--export-focus", export_focus_tool),
    ("--box-proxy", |a, i| box_proxy_tool(&a[i + 1..])),
    ("--cc-raw", |a, i| cc_raw_tool(&a[i + 1..])),
    ("--send-hlx", |a, i| send_hlx_tool(&a[i + 1..])),
    ("--cc-snap", |a, i| cc_snap_tool(&a[i + 1..])),
    ("--put-slot", |a, i| put_slot_tool(&a[i + 1..])),
    ("--cc-live", |a, i| cc_live_tool(&a[i + 1..])),
    ("--to-hlx", |a, i| to_hlx_tool(&a[i + 1..])),
    ("--dump-loaded", |a, i| dump_loaded_tool(&a[i + 1..])),
    ("--op-raw", |a, i| op_raw_tool(&a[i + 1..])),
    ("--cc-reload", |a, i| cc_reload_tool(&a[i + 1..])),
    ("--commands", |a, i| commands_tool(&a[i + 1..])),
    ("--cc-compare", |a, i| cc_compare_tool(&a[i + 1..])),
    ("--probe", |a, i| probe(a.get(i + 1).cloned())),
    ("--nam2ir", nam2ir_tool),
    ("--read-backup", read_backup_tool),
    ("--fmt-check", |_, _| fmt_check_tool()),
    ("--find-blocks", find_blocks_tool),
    ("--attach-check", attach_check_tool),
    ("--dsp-report", dsp_report_tool),
    ("--ctl-check", ctl_check_tool),
    ("--dump-doc", dump_doc_tool),
    ("--hlx-check", hlx_check_tool),
    ("--list-models", |_, _| list_models_tool()),
    ("--find-boxes", |_, _| find_boxes_tool()),
    ("--ears-helper", ears_helper_tool),
];

/// Run the tool named in `args`, if any. Returns true when one ran (the program then exits).
pub fn run(args: &[String]) -> bool {
    let wants_help = args.iter().skip(1).any(|a| a == "--help" || a == "-h" || a == "/?");
    if !wants_help && !args.iter().any(|a| CLI_FLAGS.contains(&a.as_str())) {
        return false;
    }
    // `--mcp` talks on standard input and output as they are: no console is attached.
    if !args.iter().any(|a| a == "--mcp") {
        attach_console();
    }
    if wants_help {
        print!("{HELP}");
        return true;
    }
    for (flag, tool) in TOOLS {
        if let Some(i) = args.iter().position(|a| a == flag) {
            tool(args, i);
            if failed() {
                std::process::exit(1);
            }
            return true;
        }
    }
    true
}

/// Hidden: the window starts this to listen to the pedal (see `listen.rs`); not meant to be typed.
fn ears_helper_tool(args: &[String], at: usize) {
    #[cfg(any(windows, target_os = "macos", feature = "linux-audio"))]
    crate::listen::helper_tool(args, at);
    #[cfg(not(any(windows, target_os = "macos", feature = "linux-audio")))]
    {
        let _ = (args, at);
        println!("{}", serde_json::json!({"err": "this build of ToneStrand cannot listen to the pedal's audio"}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_step_makes_the_tool_exit_nonzero() {
        // `failed()` is read by `run` after the tool; a value and a problem both pass through `need` unchanged.
        assert_eq!(need(Ok::<i32, String>(3), "x"), Some(3));
        assert_eq!(need(Err::<i32, String>("boom".into()), "x"), None);
        assert!(failed());
    }
}
