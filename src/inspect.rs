//! Lets an inspector (the `egui_mcp` server, see docs/INSPECTION.md) read and drive the window of a **test build**.
//!
//! Built only with `--features inspect`; the release workflow never sets it. Even then nothing happens unless
//! `TONESTRAND_INSPECT` is set when the program starts:
//!
//! - `TONESTRAND_INSPECT=1` (or `offline`): the port is opened and the program goes **offline** (`tonestrand_core::offline`): it
//!   never opens a pedal or a Box, discovers none, does not start the assistant and does not save settings.
//! - `TONESTRAND_INSPECT=with-pedal`: the port is opened and a pedal or Box connects as usual. The inspector can then do
//!   anything a hand can do in the window, writes to the pedal included. Only for a check that needs a pedal, started by
//!   the person.
//!
//! The port is `TONESTRAND_INSPECT_PORT` (default 5719) and is always bound to 127.0.0.1: eframe's own
//! `EGUI_INSPECTION` variable (which could name a public address) is not used, because eframe's `inspection` feature is not
//! turned on. Anything on this computer that can connect to the port can drive the window; the port carries no password.

use std::env;

/// How the inspected run was asked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Offline,
    WithPedal,
}

fn parse(value: Option<&str>) -> Option<Mode> {
    match value?.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "offline" => Some(Mode::Offline),
        "with-pedal" => Some(Mode::WithPedal),
        _ => None,
    }
}

fn port(value: Option<&str>) -> u16 {
    value.and_then(|v| v.trim().parse::<u16>().ok()).filter(|p| *p >= 1024).unwrap_or(5719)
}

/// The mode asked for in the environment, if any. Call before the window is made: offline must be set before anything connects.
pub fn requested() -> Option<Mode> {
    parse(env::var("TONESTRAND_INSPECT").ok().as_deref())
}

/// Goes offline when asked (before the window state is built), so nothing can reach a pedal first.
pub fn prepare() -> Option<Mode> {
    let mode = requested()?;
    if mode == Mode::Offline {
        crate::offline::go();
    }
    Some(mode)
}

/// Opens the inspection port on this computer's loopback address. A failure is only logged: the program runs without it.
pub fn start(ctx: &eframe::egui::Context, mode: Mode) {
    let port = port(env::var("TONESTRAND_INSPECT_PORT").ok().as_deref());
    ctx.add_plugin(egui_inspection::InspectionPlugin::new(Some("ToneStrand".into())));
    match egui_inspection::serve(ctx, &format!("127.0.0.1:{port}")) {
        Ok(()) => eprintln!(
            "ToneStrand inspection: listening on 127.0.0.1:{port} ({})",
            if mode == Mode::Offline { "offline, no pedal" } else { "WITH PEDAL" }
        ),
        Err(e) => eprintln!("ToneStrand inspection: could not listen on 127.0.0.1:{port}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_variable_picks_the_mode_and_anything_else_is_off() {
        assert_eq!(parse(Some("1")), Some(Mode::Offline));
        assert_eq!(parse(Some(" Offline ")), Some(Mode::Offline));
        assert_eq!(parse(Some("with-pedal")), Some(Mode::WithPedal));
        assert_eq!(parse(Some("0.0.0.0:5719")), None);
        assert_eq!(parse(Some("")), None);
        assert_eq!(parse(None), None);
    }

    #[test]
    fn the_port_defaults_and_stays_out_of_the_system_range() {
        assert_eq!(port(None), 5719);
        assert_eq!(port(Some("6000")), 6000);
        assert_eq!(port(Some("80")), 5719);
        assert_eq!(port(Some("x")), 5719);
    }
}
