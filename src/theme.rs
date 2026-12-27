//! Colours and spacing for the whole window.

use eframe::egui::{self, Color32, CornerRadius, Stroke};

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

mod palette;
mod touch;
mod widgets;

pub use palette::*;
pub use touch::*;
pub use widgets::*;

/// The ToneStrand logos (the person's own artwork, in assets/logos).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Logo {
    /// The helix mark from the square logo, for the top bar.
    MarkSquare,
    /// The helix with "ToneStrand" under it.
    WithName,
    /// The square logo, for the window icon.
    Square,
}

pub fn logo_bytes(which: Logo) -> &'static [u8] {
    match which {
        Logo::MarkSquare => include_bytes!("../assets/logos/mark-square.png"),
        Logo::WithName => include_bytes!("../assets/logos/logo-name.png"),
        Logo::Square => include_bytes!("../assets/logos/icon-256.png"),
    }
}

/// A logo as a texture (decoded once).
pub fn logo(ctx: &egui::Context, which: Logo) -> Option<egui::TextureHandle> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<Logo, Option<egui::TextureHandle>>>> = OnceLock::new();
    let mut c = CACHE.get_or_init(|| Mutex::new(HashMap::new())).lock().ok()?;
    c.entry(which)
        .or_insert_with(|| {
            let img = crate::modelinfo::decode(logo_bytes(which))?;
            Some(ctx.load_texture(format!("logo-{}", which as u8), img, egui::TextureOptions::LINEAR))
        })
        .clone()
}

/// The square logo as the window's icon.
pub fn window_icon() -> Option<egui::IconData> {
    let img = crate::modelinfo::decode(logo_bytes(Logo::Square))?;
    let [w, h] = img.resolution();
    let rgba = img.pixels().iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
    Some(egui::IconData { rgba, width: w as u32, height: h as u32 })
}
