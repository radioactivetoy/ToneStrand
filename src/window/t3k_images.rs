//! Tone pictures for the TONE3000 page: fetched in the background (a few at a time), shrunk, and kept as textures
//! while the program runs. Nothing is written to disk.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};

use eframe::egui;

use crate::tone3000::api::fetch_picture;
use crate::tone3000::http::UreqHttp;

/// The longest side kept, in pixels.
const MAX_SIDE: u32 = 360;
/// The largest picture read.
const MAX_BYTES: usize = 4 << 20;
/// The widest or tallest picture decoded (a real cover is far smaller), and the most memory one decode may use.
const MAX_DIMENSION: u32 = 8192;
const MAX_ALLOC: u64 = 128 << 20;
/// Downloads at once.
const AT_ONCE: usize = 4;
/// When this many are kept, the oldest are let go (all of them: they are fetched again when needed).
const KEEP: usize = 300;

enum Slot {
    Loading,
    Ready(egui::TextureHandle),
    Failed,
}

pub(super) struct Thumbs {
    slots: HashMap<String, Slot>,
    tx: Sender<(String, Result<egui::ColorImage, String>)>,
    rx: Receiver<(String, Result<egui::ColorImage, String>)>,
    in_flight: usize,
}

impl Default for Thumbs {
    fn default() -> Self {
        let (tx, rx) = channel();
        Thumbs { slots: HashMap::new(), tx, rx, in_flight: 0 }
    }
}

fn decode(bytes: &[u8]) -> Result<egui::ColorImage, String> {
    // A small file can claim huge dimensions (a decompression bomb): refuse those before any pixels are allocated.
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    let img = reader.decode().map_err(|e| e.to_string())?;
    let small = img.thumbnail(MAX_SIDE, MAX_SIDE).to_rgba8();
    let size = [small.width() as usize, small.height() as usize];
    Ok(egui::ColorImage::from_rgba_unmultiplied(size, small.as_raw()))
}

impl Thumbs {
    /// Take the pictures that arrived.
    pub(super) fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((url, r)) = self.rx.try_recv() {
            self.in_flight = self.in_flight.saturating_sub(1);
            let slot = match r {
                Ok(img) => Slot::Ready(ctx.load_texture(format!("t3k:{url}"), img, egui::TextureOptions::LINEAR)),
                Err(_) => Slot::Failed,
            };
            self.slots.insert(url, slot);
        }
        if self.slots.len() > KEEP {
            self.slots.retain(|_, s| matches!(s, Slot::Loading));
        }
    }

    /// The picture at this address when it is here; otherwise start getting it (if there is room) and give nothing.
    pub(super) fn get(&mut self, ctx: &egui::Context, url: &str) -> Option<&egui::TextureHandle> {
        if url.is_empty() {
            return None;
        }
        // "demo:<n>" is a plain gradient made here, for pictures of the page with made-up results (`TONESTRAND_T3K=demo`).
        if let Some(n) = url.strip_prefix("demo:").and_then(|n| n.parse::<u32>().ok()) {
            if !self.slots.contains_key(url) {
                let (w, h) = (240usize, 160usize);
                let hue = (n * 47 % 360) as f32;
                let px = (0..w * h)
                    .map(|i| {
                        let (x, y) = ((i % w) as f32 / w as f32, (i / w) as f32 / h as f32);
                        let c: egui::Color32 =
                            egui::ecolor::Hsva::new(hue / 360.0 + 0.08 * x, 0.35, 0.28 + 0.3 * (1.0 - y) * (0.4 + 0.6 * x), 1.0).into();
                        c
                    })
                    .collect();
                let img = egui::ColorImage::new([w, h], px);
                self.slots.insert(url.to_owned(), Slot::Ready(ctx.load_texture(format!("t3k:{url}"), img, egui::TextureOptions::LINEAR)));
            }
            return match self.slots.get(url) {
                Some(Slot::Ready(t)) => Some(t),
                _ => None,
            };
        }
        if !self.slots.contains_key(url) {
            if self.in_flight >= AT_ONCE {
                return None;
            }
            self.in_flight += 1;
            self.slots.insert(url.to_owned(), Slot::Loading);
            let (tx, ctx, url) = (self.tx.clone(), ctx.clone(), url.to_owned());
            std::thread::spawn(move || {
                let r = fetch_picture(&UreqHttp::default(), &url, MAX_BYTES).map_err(|e| e.to_string()).and_then(|b| decode(&b));
                let _ = tx.send((url, r));
                ctx.request_repaint();
            });
        }
        match self.slots.get(url) {
            Some(Slot::Ready(t)) => Some(t),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_and_shrinks_a_picture() {
        let mut png = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png, 800, 400);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&vec![200u8; 800 * 400 * 4]).unwrap();
        }
        let img = decode(&png).unwrap();
        assert_eq!(img.resolution(), [360, 180]);
        assert!(decode(b"not a picture").is_err());
    }

    #[test]
    fn a_picture_that_claims_huge_dimensions_is_refused() {
        // 20000 x 20000 grey pixels compress to a few KB, but would need 400 MB of memory to decode.
        let mut png = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png, 20000, 20000);
            enc.set_color(png::ColorType::Grayscale);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            let mut stream = w.stream_writer().unwrap();
            let row = vec![0u8; 20000];
            for _ in 0..20000 {
                std::io::Write::write_all(&mut stream, &row).unwrap();
            }
            stream.finish().unwrap();
        }
        assert!(png.len() < MAX_BYTES, "small enough to be accepted for download");
        assert!(decode(&png).is_err());
    }

    #[test]
    fn an_empty_address_gives_nothing_and_starts_nothing() {
        let mut t = Thumbs::default();
        assert!(t.get(&egui::Context::default(), "").is_none());
        assert_eq!(t.in_flight, 0);
    }
}
