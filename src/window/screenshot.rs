//! Screenshot mode (--screenshot): taking and saving the picture.

use super::*;

/// The picture the graphics layer handed back (set by the callback of `ViewportCommand::Screenshot`).
static SHOT: std::sync::Mutex<Option<std::sync::Arc<egui::ColorImage>>> = std::sync::Mutex::new(None);

fn save_png(path: &Path, image: &egui::ColorImage) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
    }
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let [w, h] = image.resolution();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    let mut data = Vec::with_capacity(w * h * 4);
    for c in image.pixels().iter() {
        let [r, g, b, _] = c.to_srgba_unmultiplied();
        data.extend_from_slice(&[r, g, b, 255]);
    }
    writer.write_image_data(&data).map_err(|e| e.to_string())
}

impl App {
    pub(super) fn screenshot_step(&mut self, ctx: &egui::Context) {
        let Some((path, frames, requested)) = &mut self.screenshot else { return };
        *frames += 1;
        ctx.request_repaint();
        // Only once the window really has a size: reading a zero-sized (or minimised)
        // window's pixels crashes the graphics layer.
        let drawable = ctx.input(|i| {
            let v = i.viewport();
            v.minimized != Some(true) && v.inner_rect.is_some_and(|r| r.width() >= 200.0 && r.height() >= 200.0)
        }) && ctx.content_rect().width() >= 200.0;
        if *frames >= 120 && !*requested && drawable {
            *requested = true;
            let repaint = ctx.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |image| {
                *SHOT.lock().unwrap_or_else(|e| e.into_inner()) = Some(image);
                repaint.request_repaint();
            })));
        }
        let path = path.clone();
        let too_long = *frames > 900;
        let shot = SHOT.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(image) = shot {
            if let Err(e) = save_png(&path, &image) {
                eprintln!("could not save the screenshot: {e}");
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if too_long {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}
