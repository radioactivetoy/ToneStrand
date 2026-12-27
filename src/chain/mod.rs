//! Drawing a signal path as a diagram: input, eight positions and output on
//! the main line; when the path splits, a dot where it splits, a lower lane
//! underneath the positions it spans, and a dot where it merges again.

mod block;
mod cells;
mod geometry;
mod jacks;
mod keys;
mod line_controls;
mod terminals;

use eframe::egui::{self, Color32, Pos2};

pub use jacks::loop_jacks;
pub use terminals::{draw_feed, FED_TITLE_INDENT};

pub const COLS: usize = 8;
thread_local! {
    /// Block width: grows with the window so the chain uses the space it has.
    static BW: std::cell::Cell<f32> = const { std::cell::Cell::new(108.0) };
}
fn bw() -> f32 {
    BW.with(|c| c.get())
}
const IO_W: f32 = 56.0;
/// The narrowest a block gets before the chain scrolls sideways: eight columns plus IN and OUT then fit a 1280-point
/// tablet beside the preset list, which a 86-point block did not.
const MIN_BW: f32 = 76.0;
/// Block height.
fn bh() -> f32 {
    96.0
}
const GAP: f32 = 16.0;
const ROW_GAP: f32 = 26.0;

/// What sits in one cell of the diagram.
#[derive(Clone)]
pub enum Cell {
    Empty,
    /// `detail`: one more line under the name (e.g. the NAM capture it plays).
    /// category and symbol pick its icon.
    Block {
        title: String,
        subtitle: String,
        colour: Color32,
        on: bool,
        detail: Option<String>,
        category: String,
        symbol: String,
    },
}

/// Something the person did in the diagram.
pub enum Hit {
    /// Clicked a cell: lane (0 main, 1 lower) and column (0..8).
    Click(usize, usize),
    DoubleClick(usize, usize),
    /// Switch the block on or off (its light, or the right-click menu).
    Toggle(usize, usize),
    /// Right-click menu: choose another effect for it.
    Change(usize, usize),
    /// Right-click menu: take it out.
    Remove(usize, usize),
    /// The line before main-lane column `col`: split the path there.
    GapSplit(usize),
    /// The line before column `col`: add an effect there.
    GapAdd(usize),
    /// The line before column `col`: add an FX loop (0), a send (1) or a return (2) there.
    GapSendReturn(usize, u8),
    /// Dragged the block at (lane, col) onto (lane, col).
    Drop((usize, usize), (usize, usize)),
    Input,
    Output,
    /// Lane B's own output (a split that does not merge again).
    LowerOutput,
    Split,
    Merge,
    /// Dragged the split dot to sit before column `col`.
    MoveSplit(usize),
    /// Dragged the merge dot to sit before column `col`.
    MoveMerge(usize),
    /// The "+" after the lower lane: add an effect there and widen the lane.
    ExtendLower,
    /// A block dropped on that "+".
    DropExtend((usize, usize)),
}

#[derive(Clone, Copy)]
struct DragCell(usize, usize);

pub struct Chain<'a> {
    pub id: &'a str,
    pub main: Vec<Cell>,
    /// The lower lane, when the path splits: cells indexed by column (`split..lower.len()`).
    pub lower: Option<Vec<Cell>>,
    /// The split sits before column `split`, the merge before column `merge` (`cols` = before the output).
    pub split: usize,
    pub merge: usize,
    /// Which cell is selected: (lane, col), or the input/output/split/merge.
    pub selected: Selected,
    pub can_add: bool,
    pub can_extend_lower: bool,
    pub can_add_lower: bool,
    /// How many positions the main lane shows (the unit decides).
    pub cols: usize,
    /// The width the diagram may use (blocks grow to fill it).
    pub width: f32,
    /// A split can be added (the path has a free slot for the lower lane).
    pub can_split: bool,
    /// The unit's name, for the jack hints on sends and returns.
    pub unit: &'static str,
    /// The IN and OUT terminals: the route each one names, and its hover text.
    pub input: Terminal,
    pub output: Terminal,
    /// Lane B's own OUT when the lanes don't merge again (see `DevicePreset::lanes_merge`,
    /// `hlx::lanes_merge`): lane B then runs to it instead of back up to lane A.
    pub lower_output: Option<Terminal>,
}

/// What a round IN/OUT terminal says beside "IN"/"OUT": the route, short (under it), and hover text.
#[derive(Clone, Default)]
pub struct Terminal {
    pub label: String,
    pub tip: String,
}

/// Where a diagram's terminals were drawn (their centres, on the screen) and its bottom edge,
/// so an editor can draw path 1 flowing into path 2 (`draw_feed`).
#[derive(Clone, Copy, Debug)]
pub struct Ends {
    pub input: Pos2,
    pub output: Pos2,
    pub lower_output: Option<Pos2>,
    pub bottom: f32,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Selected {
    None,
    Cell(usize, usize),
    Input,
    Output,
    LowerOutput,
    Split,
    Merge,
}

/// The sideways scroll area a chain sits in. Its bar is always drawn when the chain is wider than the room (the
/// floating bar is invisible until touched, so on a tablet nothing said that OUT was out of sight).
pub fn scrolling<R>(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        egui::ScrollArea::horizontal().id_salt(id).show(ui, add).inner
    })
    .inner
}

impl Chain<'_> {
    pub fn show(&self, ui: &mut egui::Ui) -> Vec<Hit> {
        self.show_ends(ui).0
    }

    /// `show`, also saying where the terminals were drawn.
    pub fn show_ends(&self, ui: &mut egui::Ui) -> (Vec<Hit>, Ends) {
        let g = self.geometry(ui);
        let mut hits = Vec::new();
        // The main line, cleanly connecting the right edge of IN to the left edge of OUT.
        let p = ui.painter().clone();
        self.draw_lines(&p, &g);
        let ends = self.terminals(ui, &g, &mut hits);
        self.gap_menus(ui, &p, &g, &mut hits);
        self.cells(ui, &g, &mut hits);
        self.return_warnings(&p, &g);
        self.keys(ui, &g, &mut hits);
        self.extend_slot(ui, &g, &mut hits);
        self.split_dots(ui, &g, &mut hits);
        (hits, ends)
    }
}
