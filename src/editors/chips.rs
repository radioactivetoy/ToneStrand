//! The strips: block chips, one row per lane, and the footswitch row.

use super::*;

/// One tappable block in the chip strip. `sel` is what the editor's `selected` holds for this block.
pub struct Chip {
    pub sel: usize,
    pub name: String,
    pub colour: Color32,
    /// The block's column in the chain (empty slots count), used to place a lane's split point.
    pub col: usize,
}

/// One line of the strip: a lane of a path ("1A" the main lane, "1B" the lower lane after a split, "2A"...).
/// `label` is empty when the preset is a single plain lane.
pub struct ChipRow {
    pub label: String,
    pub chips: Vec<Chip>,
    /// For a lower (B) row: how many chips of the path's A row come before the split point, so the row
    /// can start under the A chip where the split happens. 0 for an A row.
    pub split_col: usize,
}

/// Group blocks given as (path index, lane, chip) into the strip's rows: 1A, 1B, 2A, 2B in that order,
/// leaving out lanes with no blocks. A lone 1A row gets no label. Chips keep their given order within a row.
/// `splits` gives, per path index, the chain column where its lane splits; a B row records how many of its
/// A row's chips sit before that column (never more than the A row has).
pub fn chip_rows(items: impl IntoIterator<Item = (usize, usize, Chip)>, splits: &[(usize, usize)]) -> Vec<ChipRow> {
    let mut by: std::collections::BTreeMap<(usize, usize), Vec<Chip>> = std::collections::BTreeMap::new();
    for (path, lane, chip) in items {
        by.entry((path, lane)).or_default().push(chip);
    }
    let lone_plain = by.len() == 1 && by.contains_key(&(0, 0));
    let split_cols: Vec<((usize, usize), usize)> = by
        .keys()
        .filter(|(_, lane)| *lane != 0)
        .map(|&(path, lane)| {
            let at = splits.iter().find(|(p, _)| *p == path).map_or(0, |s| s.1);
            let n = by.get(&(path, 0)).map_or(0, |a| a.iter().filter(|c| c.col < at).count());
            ((path, lane), n)
        })
        .collect();
    by.into_iter()
        .map(|((path, lane), chips)| ChipRow {
            label: if lone_plain { String::new() } else { format!("{}{}", path + 1, if lane == 0 { 'A' } else { 'B' }) },
            chips,
            split_col: split_cols.iter().find(|(k, _)| *k == (path, lane)).map_or(0, |x| x.1),
        })
        .collect()
}

const CHIP_TEXT: f32 = 12.0;
/// Side padding inside a chip, and the gap between chips.
const CHIP_PAD: f32 = 6.0;
const CHIP_GAP: f32 = 4.0;
/// A chip is at most this wide; a longer name is cut short with an ellipsis.
const CHIP_MAX_W: f32 = 100.0;

fn chip_font() -> egui::FontId {
    egui::FontId::proportional(CHIP_TEXT)
}

/// The name as it fits a chip: whole if it fits `CHIP_MAX_W`, else cut short with "…".
fn fit_chip_name(ui: &egui::Ui, name: &str) -> String {
    let max_text = CHIP_MAX_W - 2.0 * CHIP_PAD;
    let width = |s: &str| ui.fonts_mut(|f| f.layout_no_wrap(s.to_owned(), chip_font(), Color32::WHITE).size().x);
    if width(name) <= max_text {
        return name.to_owned();
    }
    let chars: Vec<char> = name.chars().collect();
    for keep in (0..chars.len()).rev() {
        let cand = format!("{}…", chars[..keep].iter().collect::<String>().trim_end());
        if width(&cand) <= max_text {
            return cand;
        }
    }
    "…".to_owned()
}

/// The rows of block chips, sideways-scrolling together as one. True when a chip was tapped.
pub fn chip_strip(ui: &mut egui::Ui, rows: &[ChipRow], selected: &mut Option<usize>) -> bool {
    if rows.is_empty() {
        ui.label(RichText::new("No blocks").color(muted()));
        return false;
    }
    let mut tapped = false;
    let labelled = rows.iter().any(|r| !r.label.is_empty());
    egui::ScrollArea::horizontal().id_salt("chip-strip").auto_shrink([false, true]).show(ui, |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            // Left x of each A row's chips (and its right end), so a B row can start under its split.
            let mut a_xs: Vec<(char, Vec<f32>, f32)> = Vec::new();
            for row in rows {
                let is_b = row.label.ends_with('B');
                let key = row.label.chars().next().unwrap_or(' ');
                let start = if is_b {
                    a_xs.iter().find(|(k, _, _)| *k == key).map(|(_, xs, end)| xs.get(row.split_col).copied().unwrap_or(*end))
                } else {
                    None
                };
                let mut xs: Vec<f32> = Vec::new();
                let mut end = 0.0_f32;
                ui.horizontal(|ui| {
                    if labelled {
                        let (rect, _) = ui.allocate_exact_size(Vec2::new(26.0, 32.0), egui::Sense::hover());
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            &row.label,
                            egui::FontId::proportional(13.0),
                            muted(),
                        );
                    }
                    if let Some(x) = start {
                        let gap = x - ui.cursor().min.x;
                        if gap > 0.0 {
                            ui.add_space(gap);
                        }
                    }
                    ui.spacing_mut().item_spacing.x = CHIP_GAP;
                    for chip in &row.chips {
                        let shown = fit_chip_name(ui, &chip.name);
                        let text_w = ui.fonts_mut(|f| f.layout_no_wrap(shown.clone(), chip_font(), Color32::WHITE).size().x);
                        let size = Vec2::new(text_w + 2.0 * CHIP_PAD, 32.0);
                        let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
                        let resp = resp.on_hover_text(chip.name.as_str());
                        xs.push(rect.min.x);
                        end = rect.max.x + ui.spacing().item_spacing.x;
                        let is_sel = *selected == Some(chip.sel);
                        let p = ui.painter();
                        p.rect_filled(rect, CornerRadius::same(8), chip.colour);
                        if is_sel {
                            p.rect_stroke(rect, CornerRadius::same(8), Stroke::new(2.0_f32, accent()), egui::StrokeKind::Inside);
                        } else if resp.hovered() {
                            p.rect_stroke(rect, CornerRadius::same(8), Stroke::new(1.0_f32, theme::wash(90)), egui::StrokeKind::Inside);
                        }
                        let bright = theme::is_light()
                            && (0.299 * chip.colour.r() as f32 + 0.587 * chip.colour.g() as f32 + 0.114 * chip.colour.b() as f32) > 140.0;
                        let tc = if bright { Color32::from_rgb(0x14, 0x17, 0x1c) } else { Color32::WHITE };
                        p.text(rect.center(), egui::Align2::CENTER_CENTER, &shown, chip_font(), tc);
                        if resp.clicked() {
                            *selected = Some(chip.sel);
                            tapped = true;
                        }
                    }
                });
                if !is_b {
                    a_xs.push((key, xs, end));
                }
            }
        });
    });
    tapped
}

/// What one footswitch does, for [`footswitch_strip`]: (switch number from 1, text, on now).
pub type FootswitchItem = (usize, String, Option<bool>);

/// A row of footswitch cells, "FS 1" to "FS n", each listing what it switches (an effect's
/// on/off, with its state, or a knob it moves); a free switch says so.
pub fn footswitch_strip(ui: &mut egui::Ui, count: usize, items: &[FootswitchItem]) {
    if count == 0 {
        return;
    }
    let gap = 6.0;
    let w = ((ui.available_width() - gap * (count as f32 - 1.0)) / count as f32).max(84.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for n in 1..=count {
            let mine: Vec<&FootswitchItem> = items.iter().filter(|i| i.0 == n).collect();
            ui.allocate_ui(Vec2::new(w, 0.0), |ui| {
                egui::Frame::new()
                    .fill(card_bg())
                    .stroke(Stroke::new(1.0_f32, if mine.is_empty() { line() } else { orange().gamma_multiply(0.5) }))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        ui.set_width(w - 18.0);
                        ui.set_min_height(48.0);
                        // (the strip itself is a row, so each cell stacks its own lines)
                        ui.vertical(|ui| {
                            ui.label(RichText::new(format!("FS {n}")).strong().color(if mine.is_empty() { muted() } else { orange() }));
                            if mine.is_empty() {
                                ui.label(RichText::new("free").small().color(muted()));
                            }
                            for (_, text, on) in mine {
                                ui.horizontal(|ui| {
                                    if let Some(on) = on {
                                        let (r, _) = ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
                                        if *on {
                                            ui.painter().circle_filled(r.center(), 3.5, good());
                                        } else {
                                            ui.painter().circle_stroke(r.center(), 3.0, Stroke::new(1.0_f32, muted()));
                                        }
                                    }
                                    ui.add(egui::Label::new(RichText::new(text).small()).truncate());
                                });
                            }
                        });
                    });
            });
        }
    });
    ui.add_space(6.0);
}
