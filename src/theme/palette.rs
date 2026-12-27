//! The dark and light palettes, the accent colour, family colours, and the egui style that follows them.

use super::*;

/// Whether the light palette is in use (the dark one is the default).
static LIGHT: AtomicBool = AtomicBool::new(false);
pub fn is_light() -> bool {
    LIGHT.load(Ordering::Relaxed)
}
/// Pick the palette (call apply() afterwards so widgets follow).
pub fn set_light(on: bool) {
    LIGHT.store(on, Ordering::Relaxed);
}

/// One colour of each palette: (dark, light).
fn pick(dark: u32, light: u32) -> Color32 {
    let v = if is_light() { light } else { dark };
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// The base colours: neutral greys with thin borders, dark or light.
pub fn bg() -> Color32 {
    pick(0x101114, 0xeceef3)
}
pub fn panel() -> Color32 {
    pick(0x15161a, 0xf6f7fa)
}
pub fn card_bg() -> Color32 {
    pick(0x1b1d22, 0xffffff)
}
pub fn card_hi() -> Color32 {
    pick(0x25282f, 0xe6e9f0)
}
pub fn line() -> Color32 {
    pick(0x2a2d34, 0xcfd4de)
}
/// A knob's cap, lighter than the card so that it shows (more so under the pointer), the rim
/// around it and the empty part of its ring.
pub fn knob_cap(active: bool) -> Color32 {
    if active {
        pick(0x3c4250, 0xe2e6ef)
    } else {
        pick(0x323742, 0xeef0f5)
    }
}
pub fn knob_rim() -> Color32 {
    pick(0x4a5160, 0xaab2c2)
}
pub fn knob_track() -> Color32 {
    pick(0x3b404b, 0xd3d8e2)
}
/// The fill of a hovered button.
pub fn hover_fill() -> Color32 {
    pick(0x353c4c, 0xd8deea)
}
pub fn ink() -> Color32 {
    pick(0xe6e9ef, 0x1a1d24)
}
pub fn muted() -> Color32 {
    pick(0x9aa2b6, 0x596176)
}
/// The accent as a fill (a button, the picked tab): on the light palette a deeper shade, so white
/// text sits on it and it stands out from the pale surfaces around it.
pub fn accent_fill() -> Color32 {
    if is_light() {
        let v = ACCENT_RGB.load(Ordering::Relaxed);
        let k = 0.62;
        Color32::from_rgb((((v >> 16) & 0xff) as f32 * k) as u8, (((v >> 8) & 0xff) as f32 * k) as u8, ((v & 0xff) as f32 * k) as u8)
    } else {
        accent()
    }
}

/// Text on the accent fill: dark or white, whichever reads better.
pub fn on_accent() -> Color32 {
    let dark = Color32::from_rgb(0x08, 0x1a, 0x18);
    if contrast(dark, accent_fill()) >= contrast(Color32::WHITE, accent_fill()) {
        dark
    } else {
        Color32::WHITE
    }
}

/// WCAG contrast ratio of two colours (1 to 21).
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let lum = |c: Color32| {
        let f = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    };
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}
/// A faint wash over the surface under it: light on dark, dark on light (a hover or a divider).
pub fn wash(alpha: u8) -> Color32 {
    if is_light() {
        Color32::from_black_alpha(alpha)
    } else {
        Color32::from_white_alpha(alpha)
    }
}
/// The colour a palette-independent colour is drawn in on the light palette: darkened until it reads as text on
/// every light surface (4.5:1 on the darkest, `card_hi`), so a coloured label or warning is as readable there as on
/// the dark palette. The dark palette uses the colour as it is.
fn for_palette(c: Color32) -> Color32 {
    if !is_light() {
        return c;
    }
    let darkest_surface = Color32::from_rgb(0xe6, 0xe9, 0xf0);
    let mut k = 0.78_f32;
    loop {
        let shaded = Color32::from_rgb((c.r() as f32 * k) as u8, (c.g() as f32 * k) as u8, (c.b() as f32 * k) as u8);
        if k <= 0.3 || contrast(shaded, darkest_surface) >= 4.5 {
            return shaded;
        }
        k -= 0.02;
    }
}
/// The accent colour, picked in Settings (teal by default).
static ACCENT_RGB: AtomicU32 = AtomicU32::new(0x2ec4b6);
pub const ACCENTS: [(u32, &str); 6] =
    [(0x2ec4b6, "Teal"), (0x4fb3ff, "Blue"), (0xc6e44a, "Lime"), (0xff5d8f, "Pink"), (0xff9f1c, "Orange"), (0xa879ff, "Violet")];
pub fn accent() -> Color32 {
    let v = ACCENT_RGB.load(Ordering::Relaxed);
    for_palette(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}
pub fn accent_rgb() -> u32 {
    ACCENT_RGB.load(Ordering::Relaxed)
}
/// Change the accent colour (call apply() afterwards so widgets follow).
pub fn set_accent(rgb: u32) {
    ACCENT_RGB.store(rgb & 0xffffff, Ordering::Relaxed);
}
pub fn orange() -> Color32 {
    for_palette(Color32::from_rgb(0xff, 0x9f, 0x1c))
}
pub fn pink() -> Color32 {
    for_palette(Color32::from_rgb(0xff, 0x5d, 0x8f))
}
pub fn blue() -> Color32 {
    for_palette(Color32::from_rgb(0x3a, 0x86, 0xff))
}
pub fn good() -> Color32 {
    for_palette(Color32::from_rgb(0x4c, 0xd1, 0x7a))
}
pub fn bad() -> Color32 {
    for_palette(Color32::from_rgb(0xff, 0x5c, 0x5c))
}

/// The one place a catalog colour becomes an egui colour.
pub fn rgb(c: crate::catalog::Rgb) -> Color32 {
    Color32::from_rgb(c.0, c.1, c.2)
}

pub fn family_colour(family: &str) -> Color32 {
    for_palette(family_base(family))
}

fn family_base(family: &str) -> Color32 {
    match family {
        "amp" => Color32::from_rgb(0xff, 0x8a, 0x3d),
        "cab" => Color32::from_rgb(0xc7, 0x8b, 0x5a),
        "drive" => Color32::from_rgb(0xff, 0xc1, 0x3d),
        "dynamics" => Color32::from_rgb(0x4c, 0xd1, 0x7a),
        "delay" => Color32::from_rgb(0x2e, 0xc4, 0xb6),
        "reverb" => Color32::from_rgb(0x3a, 0x86, 0xff),
        "modulation" => Color32::from_rgb(0xb3, 0x6b, 0xff),
        "filter" => Color32::from_rgb(0xff, 0x5d, 0x8f),
        "eq" => Color32::from_rgb(0x9a, 0xa5, 0xb8),
        "pitch" => Color32::from_rgb(0xd0, 0x9c, 0xff),
        "volume" => Color32::from_rgb(0x7f, 0x8c, 0xa3),
        "io" => Color32::from_rgb(0x55, 0x5e, 0x72),
        _ => Color32::from_rgb(0x6c, 0x7a, 0x99),
    }
}

/// A stable colour for a model number when its name is not known.
pub fn number_colour(n: i64) -> Color32 {
    const SET: [&str; 9] = ["amp", "drive", "dynamics", "delay", "reverb", "modulation", "filter", "pitch", "cab"];
    family_colour(SET[(n.unsigned_abs() as usize * 7) % SET.len()])
}

pub fn apply(ctx: &egui::Context) {
    let mut v = if is_light() { egui::Visuals::light() } else { egui::Visuals::dark() };
    v.panel_fill = panel();
    v.window_fill = panel();
    v.extreme_bg_color = bg();
    v.faint_bg_color = card_bg();
    v.override_text_color = Some(ink());
    v.selection.bg_fill = accent().linear_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0_f32, accent());
    v.hyperlink_color = accent();
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    v.window_stroke = Stroke::new(1.0_f32, line());
    let r = CornerRadius::same(6);
    v.widgets.noninteractive.bg_fill = card_bg();
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, line());
    v.widgets.noninteractive.corner_radius = r;
    v.widgets.inactive.bg_fill = card_hi();
    // Hint text in fields (egui 0.38 draws it with the weak text colour, fainter than 0.31 did).
    v.weak_text_alpha = 0.95;
    v.widgets.inactive.weak_bg_fill = card_hi();
    v.widgets.inactive.corner_radius = r;
    v.widgets.hovered.bg_fill = hover_fill();
    v.widgets.hovered.weak_bg_fill = hover_fill();
    v.widgets.hovered.corner_radius = r;
    v.widgets.active.bg_fill = accent().linear_multiply(0.6);
    v.widgets.active.weak_bg_fill = accent().linear_multiply(0.6);
    v.widgets.active.corner_radius = r;
    v.widgets.open.corner_radius = r;
    // Buttons and links show a pointing hand, so what can be clicked is obvious.
    v.interact_cursor = Some(egui::CursorIcon::PointingHand);
    v.popup_shadow =
        egui::epaint::Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(if is_light() { 50 } else { 110 }) };
    v.window_shadow =
        egui::epaint::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(if is_light() { 60 } else { 120 }) };
    ctx.set_visuals(v);

    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.spacing.interact_size.y = 26.0;
        s.spacing.tooltip_width = 320.0;
        s.interaction.tooltip_delay = 0.25;
        use egui::{FontId, TextStyle};
        s.text_styles.insert(TextStyle::Body, FontId::proportional(14.0));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(14.0));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(11.5));
        s.text_styles.insert(TextStyle::Heading, FontId::proportional(20.0));
        s.text_styles.insert(TextStyle::Monospace, FontId::monospace(13.0));
    });
}

/// Whether a theme setting ("dark", "light", "system") means the light palette now.
pub fn wants_light(setting: &str, ctx: &egui::Context) -> bool {
    match setting {
        "light" => true,
        "system" => ctx.system_theme() == Some(egui::Theme::Light),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_reads_on_every_surface_of_both_palettes() {
        for light in [false, true] {
            set_light(light);
            for surface in [bg(), panel(), card_bg(), card_hi()] {
                assert!(contrast(ink(), surface) >= 7.0, "ink on a surface, light={light}");
                assert!(contrast(muted(), surface) >= 4.5, "muted on a surface, light={light}");
            }
            // Text on the accent colour (a primary button, the picked tab), for every accent.
            for (rgb, name) in ACCENTS {
                set_accent(rgb);
                assert!(contrast(on_accent(), accent_fill()) >= 4.5, "{name} accent, light={light}");
            }
        }
        set_light(false);
        set_accent(0x2ec4b6);
        coloured_text_reads_on_every_light_surface();
    }

    /// Coloured text (warnings, labels in the accent) on the light palette; called from the test above, since the
    /// palette is a global the tests must not flip at the same time.
    fn coloured_text_reads_on_every_light_surface() {
        set_light(true);
        let mut colours = vec![("orange", orange()), ("pink", pink()), ("blue", blue()), ("good", good()), ("bad", bad())];
        for (rgb, name) in ACCENTS {
            set_accent(rgb);
            colours.push((name, accent()));
            for surface in [bg(), panel(), card_bg(), card_hi()] {
                assert!(contrast(accent(), surface) >= 4.5, "{name} accent as text");
            }
        }
        for (name, c) in colours {
            for surface in [bg(), panel(), card_bg(), card_hi()] {
                assert!(contrast(c, surface) >= 4.5, "{name} as text on a light surface");
            }
        }
        set_light(false);
        set_accent(0x2ec4b6);
    }
}
