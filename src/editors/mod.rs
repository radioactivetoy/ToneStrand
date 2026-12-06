//! The preset editor: the signal chain as tiles, and the selected block's
//! effect and knobs. Works on the pedal's live preset (every change is sent
//! at once), on presets read from a slot or a file, and on .hlx files.

use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke, Vec2};

use crate::catalog::{self, Catalog, Param};
use crate::chain;
use crate::device::Cmd;
use crate::devpreset::{DevicePreset, Kind, SlotView};
use crate::hlx;
use crate::msgpack::Value;
use crate::snapshots;
use crate::theme::{self, *};

mod chips;
mod device;
mod doc;
mod focus_pad;
mod hlx_file;
mod io;
mod pacing;
mod panel_layout;
mod picker;
mod studio;
mod widgets;

pub use chips::*;
use io::*;
pub use panel_layout::*;
pub use picker::*;
use widgets::*;

pub use device::{device_controllers, device_editor};
use doc::slots_dsp;
pub use doc::PresetDoc;
pub use hlx_file::{hlx_editor, hlx_prepare};
pub use studio::{studio_strip_device, studio_strip_hlx, studio_strip_hxtra};

/// A short message for the person, shown for a few seconds above the chain.
pub fn note(ctx: &egui::Context, msg: &str) {
    let now = ctx.input(|i| i.time);
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("editor-note"), (msg.to_owned(), now)));
}

/// The message from note(), while it's recent.
pub fn current_note(ctx: &egui::Context) -> Option<String> {
    let now = ctx.input(|i| i.time);
    ctx.data(|d| d.get_temp::<(String, f64)>(egui::Id::new("editor-note"))).filter(|(_, t)| now - t < 6.0).map(|(m, _)| m)
}

/// Which part of an editor to draw: 0 everything, 1 only the chain (and what's above it),
/// 2 only the selected block's panel, 4 only a one-row strip of chips (one per block).
/// The panel is docked at the bottom.
static PART: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
pub fn set_part(p: u8) {
    PART.store(p, std::sync::atomic::Ordering::Relaxed);
}

/// Path 1 flowing into path 2: a line from each of path 1's Output blocks that sends into path 2
/// (lane A's, and lane B's when the lanes don't merge; `feeds`) down into path 2's IN.
fn draw_feeds(ui: &egui::Ui, from: chain::Ends, feeds: (bool, bool), to: chain::Ends) {
    let p = ui.painter();
    if feeds.0 {
        chain::draw_feed(p, from.output, from.bottom, to.input);
    }
    if let Some(o) = from.lower_output.filter(|_| feeds.1) {
        chain::draw_feed(p, o, from.bottom, to.input);
    }
}

fn chain_part() -> bool {
    let p = PART.load(std::sync::atomic::Ordering::Relaxed);
    p != 2 && p != 4
}
fn panel_part() -> bool {
    let p = PART.load(std::sync::atomic::Ordering::Relaxed);
    p != 1 && p != 4
}
fn strip_part() -> bool {
    PART.load(std::sync::atomic::Ordering::Relaxed) == 4
}

#[cfg(test)]
mod part_tests {
    use super::*;

    #[test]
    fn part_flags() {
        set_part(4);
        assert!(!chain_part() && !panel_part() && strip_part());
        set_part(1);
        assert!(chain_part() && !panel_part() && !strip_part());
        set_part(2);
        assert!(!chain_part() && panel_part() && !strip_part());
        set_part(0);
        assert!(chain_part() && panel_part() && !strip_part());
    }

    fn chip(n: usize) -> Chip {
        Chip { sel: n, name: format!("b{n}"), colour: Color32::GRAY, col: n }
    }

    #[test]
    fn rows_follow_paths_and_lanes() {
        let rows = chip_rows([(0, 0, chip(0)), (1, 0, chip(3)), (0, 1, chip(2)), (0, 0, chip(1))], &[]);
        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["1A", "1B", "2A"]);
        assert_eq!(rows[0].chips.iter().map(|c| c.sel).collect::<Vec<_>>(), [0, 1]);
        let plain = chip_rows([(0, 0, chip(0)), (0, 0, chip(1))], &[]);
        assert_eq!(plain.len(), 1);
        assert!(plain[0].label.is_empty());
        assert!(chip_rows([], &[]).is_empty());
    }

    #[test]
    fn lower_row_knows_its_split_column() {
        let items = || [(0, 0, chip(0)), (0, 0, chip(1)), (0, 0, chip(2)), (0, 0, chip(3)), (0, 1, chip(9))];
        // Split before column 3: three A chips come first.
        assert_eq!(chip_rows(items(), &[(0, 3)])[1].split_col, 3);
        // Past the last A chip: clamps to the A count.
        assert_eq!(chip_rows(items(), &[(0, 40)])[1].split_col, 4);
        // Empty slots count as columns: chips at columns 0, 1, 5 with a split at column 4.
        let gap = [(0, 0, Chip { col: 5, ..chip(2) }), (0, 0, chip(0)), (0, 0, chip(1)), (0, 1, chip(9))];
        assert_eq!(chip_rows(gap, &[(0, 4)])[1].split_col, 2);
        assert_eq!(chip_rows(items(), &[])[1].split_col, 0);
        assert_eq!(chip_rows(items(), &[(0, 3)])[0].split_col, 0);
    }
}

/// What is being dragged in a pedal preset's chain: a slot.
#[derive(Clone, Copy)]
struct SlotDrag {
    path: i64,
    position: usize,
    global: usize,
}

/// The window's undo asks about the Focus pad's gestures, so that a drag, a click, Centre or Revert is one undo step.
pub fn focus_gesture_start_pending() -> bool {
    focus_pad::gesture_start_pending()
}

pub fn focus_gesture_started() {
    focus_pad::gesture_started()
}

pub fn focus_gesture_active() -> bool {
    focus_pad::gesture_active()
}

/// Focus on/off choices, kept in the settings: handed over at start, and read back when one changed.
pub fn focus_load_choices(models: std::collections::BTreeMap<String, bool>, default_on: bool) {
    focus_pad::load_choices(models, default_on)
}

pub fn focus_set_default(on: bool) {
    focus_pad::set_default(on)
}

pub fn focus_take_changed_choices() -> Option<std::collections::BTreeMap<String, bool>> {
    focus_pad::take_changed_choices()
}
