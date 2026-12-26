//! Listening to the pedal. The audio work runs in a separate helper process (this same program started with
//! `--ears-helper`): the pedal's multichannel driver is somebody else's code, and if it, or anything in the audio
//! path, ever crashes, only the helper ends and the window (with its unsaved drafts) carries on.

use std::io::{BufRead, BufReader};

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tonestrand_core::ears::progress;

/// Longest a listen may take before the helper is stopped (the longest recording is 15 s; two sweeps are about 14 s).
const HELPER_LIMIT: Duration = Duration::from_secs(60);

/// Listens in a helper process and returns what it measured, or why it could not.
pub fn listen_now(test_signal: bool, seconds: u32, level_dbfs: Option<f64>) -> Result<serde_json::Value, String> {
    let exe = std::env::current_exe().map_err(|e| format!("could not start the listening helper: {e}"))?;
    let mut cmd = Command::new(exe);
    cmd.arg("--ears-helper").arg(if test_signal { "test_signal" } else { "played" }).arg(seconds.to_string());
    if let Some(l) = level_dbfs.filter(|_| test_signal) {
        cmd.arg(l.to_string());
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // no console window
    }
    let mut child = cmd.spawn().map_err(|e| format!("could not start the listening helper: {e}"))?;
    let out = child.stdout.take().ok_or("could not read the listening helper")?;
    // The helper prints what it is doing as it goes ({"progress": ...}); those lines go on to the window.
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if let Some(u) = serde_json::from_str::<serde_json::Value>(&line).ok().and_then(|v| v.get("progress").cloned()) {
                if let Ok(u) = serde_json::from_value(u) {
                    progress::report(u);
                }
            }
            s.push_str(&line);
            s.push('\n');
        }
        s
    });
    let t0 = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            // Cancelled by the player: the helper is stopped (it only holds the audio driver; nothing else).
            Ok(None) if progress::cancelled() => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return Err(progress::CANCELLED.into());
            }
            Ok(None) if t0.elapsed() > HELPER_LIMIT => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(format!("lost the listening helper: {e}")),
        }
    };
    let text = reader.join().unwrap_or_default();
    parse_helper(status.map(|s| s.code()), &text)
}

/// What the helper printed (its last line), or a plain account of how it ended without one.
/// `code`: None = it had to be stopped for taking too long; Some(None) = it was ended by the system.
pub(crate) fn parse_helper(code: Option<Option<i32>>, text: &str) -> Result<serde_json::Value, String> {
    let line = text.lines().rev().find(|l| l.trim_start().starts_with('{'));
    if let Some(v) = line.and_then(|l| serde_json::from_str::<serde_json::Value>(l).ok()) {
        if let Some(e) = v.get("err").and_then(|e| e.as_str()) {
            return Err(e.to_owned());
        }
        if let Some(ok) = v.get("ok") {
            return Ok(ok.clone());
        }
    }
    Err(match code {
        None => "the pedal's audio did not answer in time, so listening was stopped. ToneStrand itself is fine and nothing was changed on the pedal.".into(),
        Some(c) => format!(
            "the audio helper ended without an answer (exit code {}): the pedal's audio driver or the audio path failed. ToneStrand itself is fine and nothing was changed on the pedal.",
            c.map_or("none".to_owned(), |c| c.to_string())
        ),
    })
}

/// `tonestrand --ears-helper <test_signal|played> <seconds>`: does the listening here and prints one line of JSON,
/// `{"ok": ...}` or `{"err": "..."}`. A panic is caught and reported the same way.
pub fn helper_tool(args: &[String], at: usize) {
    let test_signal = args.get(at + 1).is_some_and(|a| a == "test_signal");
    let seconds = args.get(at + 2).and_then(|s| s.parse().ok()).unwrap_or(5);
    let level = args.get(at + 3).and_then(|s| s.parse::<f64>().ok());
    let r = std::panic::catch_unwind(|| listen_here(test_signal, seconds, level))
        .unwrap_or_else(|_| Err("the audio path failed unexpectedly".into()));
    let line = match r {
        Ok(v) => serde_json::json!({"ok": v}),
        Err(e) => serde_json::json!({"err": e}),
    };
    println!("{line}");
}

/// Records from the pedal (or plays the sweep through it) and returns the measurements. Runs in the helper.
pub fn listen_here(test_signal: bool, seconds: u32, level_dbfs: Option<f64>) -> Result<serde_json::Value, String> {
    use tonestrand_core::ears::session::{listen_played, listen_signal, InputRoute};
    /// The player sets the Input block themselves for now: nothing is switched, so nothing needs putting back.
    struct ByHand;
    impl InputRoute for ByHand {
        fn to_usb(&mut self) -> Result<(), String> {
            Ok(())
        }
        fn restore(&mut self) -> Result<(), String> {
            Ok(())
        }
    }
    // On Windows the pedal's own multichannel driver comes first: it has the processed sound (USB 1/2), the dry guitar
    // (USB 5/6) and the re-amp input. Without it, Windows' normal audio path is the fallback (one channel, no sweep).
    #[cfg(all(windows, target_pointer_width = "64"))]
    let note: Option<String> = {
        use tonestrand_core::ears::session::{listen_played_pair, listen_signal_pair};
        // The audio device's own name says which pedal is connected ("... (Line 6 HX Stomp)"), which picks the driver.
        let hint = crate::audio::find().map(|a| a.name).unwrap_or_default();
        match crate::asio::Asio::open(!test_signal, test_signal, &hint) {
            Ok(mut a) => {
                let heard = if test_signal {
                    listen_signal_pair(&mut a, &mut ByHand, level_dbfs)?
                } else {
                    listen_played_pair(&mut a, seconds as f64)?
                };
                let mut out = heard.to_json();
                out["path"] = format!("the pedal's multichannel driver '{}' (see recorded_from for the channels)", a.driver).into();
                return Ok(out);
            }
            Err(e) if test_signal => {
                return Err(format!(
                    "the test sweep needs the pedal's multichannel driver (USB 5/6 is the input that goes through the preset): {e}"
                ))
            }
            Err(e) => Some(e),
        }
    };
    #[cfg(not(all(windows, target_pointer_width = "64")))]
    let note: Option<String> = None;
    let mut io = crate::audio::find()?;
    let heard = if test_signal { listen_signal(&mut io, &mut ByHand, level_dbfs)? } else { listen_played(&mut io, seconds as f64)? };
    let mut out = heard.to_json();
    out["path"] = "normal system audio".into();
    out["recorded_from"] = io.description.clone().into();
    if let Some(e) = note {
        out["note"] = format!(
            "Recorded through Windows' normal audio (one channel, which one the pedal sends is not certain), without the dry-guitar comparison, because the pedal's multichannel driver could not be used: {e}"
        )
        .into();
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_helpers_last_json_line_is_the_answer() {
        let r = parse_helper(Some(Some(0)), "noise\n{\"ok\":{\"lufs\":-20.0}}\n").unwrap();
        assert_eq!(r["lufs"], -20.0);
        assert_eq!(parse_helper(Some(Some(0)), "{\"err\":\"no pedal\"}\n").unwrap_err(), "no pedal");
    }

    #[test]
    fn a_helper_that_died_gives_a_plain_error_not_a_crash() {
        // 0xc0000409 is what Windows reports for the abort that ended the whole program before.
        let e = parse_helper(Some(Some(-1073740791)), "").unwrap_err();
        assert!(e.contains("ToneStrand itself is fine") && e.contains("-1073740791"), "{e}");
        let e = parse_helper(None, "").unwrap_err();
        assert!(e.contains("did not answer in time"), "{e}");
        assert!(parse_helper(Some(Some(0)), "garbage {").is_err());
    }
}
