#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;

/// Keep a note of a crash beside the settings (`crash.log`), so a report can say what happened after the window is
/// gone. It holds the panic message, the place in the code and the version; the file is started over past 64 KB.
fn install_panic_log() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(dir) = dirs::config_dir().map(|d| d.join("ToneStrand")) {
            let path = dir.join("crash.log");
            let big = std::fs::metadata(&path).map(|m| m.len() > 64 * 1024).unwrap_or(false);
            let _ = std::fs::create_dir_all(&dir);
            let mut open = std::fs::OpenOptions::new();
            open.create(true);
            if big {
                open.write(true).truncate(true);
            } else {
                open.append(true);
            }
            if let Ok(mut f) = open.open(&path) {
                use std::io::Write;
                let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                let _ = writeln!(f, "[{secs}] ToneStrand {}: {info}", env!("CARGO_PKG_VERSION"));
            }
        }
        previous(info);
    }));
}

fn main() -> eframe::Result<()> {
    install_panic_log();
    // Test builds with `--features inspect`: offline mode must be on before anything can connect.
    #[cfg(feature = "inspect")]
    let inspect_mode = tonestrand::inspect::prepare();
    let args: Vec<String> = std::env::args().collect();
    if tonestrand::cli::run(&args) {
        return Ok(());
    }
    let screenshot = args.iter().position(|a| a == "--screenshot").and_then(|i| args.get(i + 1)).map(std::path::PathBuf::from);

    // TONESTRAND_SIZE=WxH sets the window size (points) for a picture that needs more room.
    let size = std::env::var("TONESTRAND_SIZE")
        .ok()
        .and_then(|v| v.split_once('x').and_then(|(w, h)| Some([w.parse::<f32>().ok()?, h.parse::<f32>().ok()?])))
        .unwrap_or([1320.0, 820.0]);
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("ToneStrand")
        .with_app_id("tonestrand")
        .with_inner_size(size)
        .with_min_inner_size([960.0, 600.0]);
    // Back where it was left (kept sane: a window never starts tiny or far off screen).
    if screenshot.is_none() {
        if let Some(([x, y, w, h], _)) = tonestrand::boxes::saved_window() {
            if (400.0..=8000.0).contains(&w) && (300.0..=5000.0).contains(&h) {
                viewport = viewport.with_inner_size([w, h]);
                if (-20.0..=6000.0).contains(&x) && (-20.0..=3000.0).contains(&y) {
                    viewport = viewport.with_position([x, y]);
                }
            }
        }
    }
    if let Some(icon) = tonestrand::theme::window_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }
    // Filling the screen happens once the window is up (see App::update): asking while it is
    // created leaves it flagged maximized but at its first size on some Windows setups.
    if screenshot.is_some() {
        // Open quietly behind other windows; it keeps drawing there.
        viewport = viewport.with_active(false);
        #[cfg(windows)]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    let result = eframe::run_native(
        "ToneStrand",
        options,
        Box::new(move |cc| {
            #[cfg(feature = "inspect")]
            if let Some(mode) = inspect_mode {
                tonestrand::inspect::start(&cc.egui_ctx, mode);
            }
            Ok(Box::new(tonestrand::window::App::new(cc, screenshot)))
        }),
    );
    // Background helpers (network search, a pedal link mid-answer) must not
    // keep the program alive once its window is closed.
    if result.is_ok() {
        std::process::exit(0);
    }
    result
}
