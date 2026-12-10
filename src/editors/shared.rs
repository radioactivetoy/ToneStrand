//! Logic the two editors (`.hlx` files and pedal documents) both need and that does not depend on the document
//! model: plain functions over positions, columns and routes. Nothing here reads a document or draws a block; the
//! editors turn their own slots into these simple inputs. (Anything that needs to know whether a slot lives in JSON
//! or in a `DevicePreset` stays in the editor.)

use eframe::egui::{self, RichText};

use crate::chain;
use crate::routes::PathEnds;
use crate::theme::muted;

// ------------------------------------------------------------------ lanes ---

/// What a slot of a path is, as far as the lane partition cares.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Role {
    Input,
    Output,
    Split,
    Join,
    /// A block or an empty slot.
    Other,
}

/// A slot of one path: its role and its position in the path's own numbering.
#[derive(Clone, Copy, Debug)]
pub(super) struct Placed {
    pub role: Role,
    pub position: usize,
}

/// One path cut into its lanes. Every list holds indexes into the slice that was cut.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Partition {
    /// Positions of the input, output, split and merge slots, when the path has them.
    pub input: Option<usize>,
    pub output: Option<usize>,
    pub split: Option<usize>,
    pub join: Option<usize>,
    /// The lower lane: every slot strictly between the split and the merge (none unless the split comes first).
    pub lower: Vec<usize>,
    /// The main lane: the blocks and empty slots between input and output that are not in the lower lane, at most
    /// `max_main` of them.
    pub main: Vec<usize>,
}

/// Cuts a path's slots (in their stored order) into the main lane between input and output and the lower lane between
/// split and merge.
pub(super) fn partition(items: &[Placed], max_main: usize) -> Partition {
    let pos = |r: Role| items.iter().find(|s| s.role == r).map(|s| s.position);
    let (input, output, split, join) = (pos(Role::Input), pos(Role::Output), pos(Role::Split), pos(Role::Join));
    let lower: Vec<usize> = match (split, join) {
        (Some(a), Some(b)) if a < b => (0..items.len()).filter(|&i| items[i].position > a && items[i].position < b).collect(),
        _ => Vec::new(),
    };
    let main: Vec<usize> = (0..items.len())
        .filter(|&i| {
            let s = items[i];
            let inside = match (input, output) {
                (Some(a), Some(b)) => s.position > a && s.position < b,
                _ => true,
            };
            inside && s.role == Role::Other && !lower.contains(&i)
        })
        .take(max_main)
        .collect();
    Partition { input, output, split, join, lower, main }
}

/// How many main-lane slots come before an attach position: the column a split or merge sits before.
pub(super) fn columns_before(main_positions: &[usize], attach: i64) -> usize {
    main_positions.iter().filter(|p| (**p as i64) < attach).count()
}

/// The columns of a path drawn with a lower lane.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Columns {
    pub cols: usize,
    pub split_col: usize,
    pub merge_col: usize,
}

/// The drawn columns: how many the main lane has (1 to `max_cols`), and the split and merge columns from the positions
/// they attach before. A split with no attach sits at column 0 and is kept inside the lane; a merge with none sits at the
/// end and never before the split.
pub(super) fn columns(main_positions: &[usize], split_attach: Option<i64>, join_attach: Option<i64>, max_cols: usize) -> Columns {
    let cols = main_positions.len().clamp(1, max_cols);
    let split_col = split_attach.map(|a| columns_before(main_positions, a)).unwrap_or(0).min(cols.saturating_sub(1));
    let merge_col = join_attach.map(|a| columns_before(main_positions, a)).unwrap_or(cols).clamp(split_col, cols);
    Columns { cols, split_col, merge_col }
}

/// The attach position that puts a split or merge before a column: that column's own position, or at the output (9 when
/// the path has none) when the column is past the last slot.
pub(super) fn attach_for(main_positions: &[usize], col: usize, output: Option<usize>) -> i64 {
    main_positions.get(col).map(|p| *p as i64).unwrap_or_else(|| output.unwrap_or(9) as i64)
}

// ------------------------------------------------------------------- gaps ---

/// A place opened on the main lane for a block added from a gap menu.
#[derive(Debug)]
pub(super) struct Room {
    /// The column that is free once `moves` are done.
    pub col: usize,
    /// Blocks to move first, each `(from, to)` into a column that is free by then.
    pub moves: Vec<(usize, usize)>,
}

impl Room {
    /// Where a split or merge that sat before column `m` belongs now, so the same blocks stay on each side of it.
    pub(super) fn marker(&self, m: usize) -> usize {
        match (self.moves.first(), self.moves.last()) {
            // Blocks moved later: columns `col..end` are now `col + 1..=end`.
            (Some(&(from, end)), _) if end > from => m + usize::from(m > self.col && m <= end),
            // Blocks moved earlier: columns `start + 1..=col` are now `start..col`.
            (Some(&(_, start)), _) => m - usize::from(m > start && m <= self.col),
            _ => m,
        }
    }
}

/// A free column right at the line before column `gap`: the one beside it when there is one, otherwise the blocks after
/// the line move along to the next free column (or, with none after it, the blocks before it move back). None when the
/// lane is full.
pub(super) fn room_at(cols: usize, gap: usize, is_free: impl Fn(usize) -> bool) -> Option<Room> {
    let here = |col| Some(Room { col, moves: Vec::new() });
    if gap < cols && is_free(gap) {
        return here(gap);
    }
    if gap > 0 && is_free(gap - 1) {
        return here(gap - 1);
    }
    if let Some(end) = (gap..cols).find(|c| is_free(*c)) {
        return Some(Room { col: gap, moves: (gap..end).rev().map(|c| (c, c + 1)).collect() });
    }
    let start = (0..gap.min(cols)).rev().find(|c| is_free(*c))?;
    Some(Room { col: gap - 1, moves: (start + 1..gap).map(|c| (c, c - 1)).collect() })
}

/// The note for a path with no free place.
pub(super) const NO_FREE_PLACE: &str = "No free place on this path: remove or move an effect first.";

/// What a gap hit asks the picker for: the category and the search text.
pub(super) fn gap_request(hit: &chain::Hit) -> (String, String) {
    match hit {
        chain::Hit::GapSendReturn(_, kind) => ("Send/Return".to_owned(), super::loop_search(*kind)),
        _ => (String::new(), String::new()),
    }
}

// ------------------------------------------------------------------- path ---

/// A path's terminals as the chain draws them: input, output and, when the lanes stay apart, lane B's output.
pub(super) fn terminals(ends: &PathEnds) -> (chain::Terminal, chain::Terminal, Option<chain::Terminal>) {
    let terminal = |(label, tip): &(String, String)| chain::Terminal { label: label.clone(), tip: tip.clone() };
    (terminal(&ends.input), terminal(&ends.output), ends.lower_output.as_ref().map(terminal))
}

/// The "Path N" title above a path; every title starts at the same place, clear of the line that feeds path 2.
pub(super) fn path_title(ui: &mut egui::Ui, index: usize) {
    ui.horizontal(|ui| {
        ui.add_space(chain::FED_TITLE_INDENT);
        ui.label(RichText::new(format!("Path {}", index + 1)).strong().color(muted()));
    });
}

/// Path 1 flowing into path 2: where path 1's terminals were drawn and which of its Output blocks send into path 2
/// (lane A's and, with no merge, lane B's; each decides alone), and the routes they send to.
#[derive(Default)]
pub(super) struct Feeds {
    drawn: Option<(chain::Ends, bool, bool)>,
    fed_by: Vec<i64>,
}

impl Feeds {
    /// The terminals of path `index` (0 = path 1) of a chart with `count` paths; for path 1 it also notes where its
    /// outputs go. Returns the ends and whether path 2 is fed by path 1. `lower_output`: `Some(route)` when the lanes
    /// stay apart (`route` is lane B's own output; `None` inside when it can't be read).
    #[allow(clippy::too_many_arguments)]
    pub fn ends(
        &mut self,
        unit: crate::snapshots::Family,
        index: usize,
        count: usize,
        input: Option<i64>,
        output: Option<i64>,
        lower_output: Option<Option<i64>>,
    ) -> (PathEnds, bool) {
        let is_fed = index == 1 && !self.fed_by.is_empty();
        let ends = crate::routes::path_ends(unit, index, input, output, lower_output, if index == 1 { &self.fed_by } else { &[] });
        if index == 0 && count >= 2 {
            if ends.feeds.0 {
                self.fed_by.extend(output);
            }
            if ends.feeds.1 {
                self.fed_by.extend(lower_output.flatten());
            }
        }
        (ends, is_fed)
    }

    /// After a path was drawn: path 1 keeps where its terminals are; a fed path 2 gets the lines from path 1.
    pub fn after_draw(&mut self, ui: &egui::Ui, index: usize, is_fed: bool, ends: &PathEnds, drawn: chain::Ends) {
        if index == 0 {
            self.drawn = Some((drawn, ends.feeds.0, ends.feeds.1));
        } else if let Some((from, a, b)) = self.drawn.filter(|_| is_fed) {
            draw_feeds(ui, from, (a, b), drawn);
        }
    }
}

/// A line from each of path 1's Output blocks that sends into path 2 (lane A's, and lane B's when the lanes don't
/// merge; `feeds`) down into path 2's IN.
fn draw_feeds(ui: &egui::Ui, from: chain::Ends, feeds: (bool, bool), to: chain::Ends) {
    let p = ui.painter();
    if feeds.0 {
        chain::draw_feed(p, from.output, from.bottom, to.input);
    }
    if let Some(o) = from.lower_output.filter(|_| feeds.1) {
        chain::draw_feed(p, o, from.bottom, to.input);
    }
}

// ----------------------------------------------------------------- widgets ---

/// A "move earlier" button, a number to type or drag, and a "move later" button, for where a split or merge sits.
/// Returns the new value when the person changed it. Draws into the current row.
pub(super) fn position_stepper(ui: &mut egui::Ui, value: i64, min: i64, max: i64) -> Option<i64> {
    let mut cur = value;
    let mut moved = false;
    if ui.add_enabled(cur > min, egui::Button::new("◀").small()).on_hover_text("Move earlier in the chain").clicked() {
        cur -= 1;
        moved = true;
    }
    if ui
        .add(egui::DragValue::new(&mut cur).range(min..=max))
        .on_hover_text("Which chain position it sits before (or drag the dot on the path)")
        .changed()
    {
        moved = true;
    }
    if ui.add_enabled(cur < max, egui::Button::new("▶").small()).on_hover_text("Move later in the chain").clicked() {
        cur += 1;
        moved = true;
    }
    moved.then_some(cur)
}

/// How many knobs fit in a row of the given width.
pub(super) fn knobs_per_row(width: f32) -> usize {
    ((width + 6.0) / 116.0).floor().max(1.0) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(role: Role, position: usize) -> Placed {
        Placed { role, position }
    }

    /// Input 0, blocks at 1..=n, output n+1.
    fn single(n: usize) -> Vec<Placed> {
        let mut v = vec![p(Role::Input, 0)];
        v.extend((1..=n).map(|i| p(Role::Other, i)));
        v.push(p(Role::Output, n + 1));
        v
    }

    /// A split at 10, lane B at 11..=10+b, a merge at 20, and a main lane of positions 1..=a between input 0 and output 30.
    fn split_path(a: usize, b: usize) -> Vec<Placed> {
        let mut v = vec![p(Role::Input, 0)];
        v.extend((1..=a).map(|i| p(Role::Other, i)));
        v.push(p(Role::Split, 10));
        v.extend((0..b).map(|i| p(Role::Other, 11 + i)));
        v.push(p(Role::Join, 20));
        v.push(p(Role::Output, 30));
        v
    }

    #[test]
    fn a_single_lane_has_no_lower_lane() {
        let items = single(4);
        let part = partition(&items, 8);
        assert_eq!((part.input, part.output, part.split, part.join), (Some(0), Some(5), None, None));
        assert!(part.lower.is_empty());
        assert_eq!(part.main, vec![1, 2, 3, 4]);
    }

    #[test]
    fn the_main_lane_stops_at_the_column_limit() {
        assert_eq!(partition(&single(6), 4).main, vec![1, 2, 3, 4]);
    }

    #[test]
    fn a_split_with_a_lane_b_takes_the_slots_between_split_and_merge() {
        // Order: input, 3 main blocks, split, 2 lane B blocks, merge, output.
        let items = split_path(3, 2);
        let part = partition(&items, 8);
        assert_eq!((part.split, part.join), (Some(10), Some(20)));
        assert_eq!(part.main, vec![1, 2, 3]);
        assert_eq!(part.lower, vec![5, 6]);
        // The lower lane's slots are never in the main lane.
        assert!(part.main.iter().all(|i| !part.lower.contains(i)));
    }

    #[test]
    fn an_empty_lower_lane_has_no_slots_and_leaves_the_main_lane_alone() {
        let items =
            vec![p(Role::Input, 0), p(Role::Other, 1), p(Role::Other, 2), p(Role::Split, 10), p(Role::Join, 11), p(Role::Output, 20)];
        let part = partition(&items, 8);
        assert!(part.lower.is_empty());
        assert_eq!(part.main, vec![1, 2]);
    }

    #[test]
    fn a_merge_before_the_split_makes_no_lower_lane() {
        let items = vec![p(Role::Input, 0), p(Role::Join, 5), p(Role::Other, 6), p(Role::Split, 8), p(Role::Output, 20)];
        let part = partition(&items, 8);
        assert!(part.lower.is_empty());
        assert_eq!(part.main, vec![2]);
    }

    #[test]
    fn slots_outside_input_and_output_are_not_in_the_main_lane() {
        let items = vec![p(Role::Other, 0), p(Role::Input, 1), p(Role::Other, 2), p(Role::Output, 3), p(Role::Other, 4)];
        assert_eq!(partition(&items, 8).main, vec![2]);
        // A path with no input or output takes every block.
        assert_eq!(partition(&[p(Role::Other, 0), p(Role::Other, 1)], 8).main, vec![0, 1]);
    }

    #[test]
    fn columns_follow_the_attach_positions() {
        let main = [1, 2, 3, 4, 5];
        assert_eq!(columns_before(&main, 3), 2);
        // Split before the block at position 3, merge before the one at 5.
        assert_eq!(columns(&main, Some(3), Some(5), 8), Columns { cols: 5, split_col: 2, merge_col: 4 });
        // A single lane's path still has one column at least.
        assert_eq!(columns(&[], None, None, 8), Columns { cols: 1, split_col: 0, merge_col: 1 });
        // No attach: the split sits first and the merge at the end.
        assert_eq!(columns(&main, None, None, 8), Columns { cols: 5, split_col: 0, merge_col: 5 });
    }

    #[test]
    fn a_split_beyond_the_unit_is_kept_inside_the_lane() {
        let main = [1, 2, 3];
        // Attached past the last block: the split stays on the last column, the merge at the end.
        assert_eq!(columns(&main, Some(40), Some(50), 8), Columns { cols: 3, split_col: 2, merge_col: 3 });
        // More blocks than columns: the lane is cut at the limit.
        assert_eq!(columns(&[1, 2, 3, 4, 5, 6], Some(2), Some(9), 4).cols, 4);
        // A merge attached before the split is pulled up to it.
        assert_eq!(columns(&main, Some(3), Some(1), 8), Columns { cols: 3, split_col: 2, merge_col: 2 });
    }

    #[test]
    fn attach_for_a_column_is_its_position_or_the_output() {
        let main = [1, 2, 4];
        assert_eq!(attach_for(&main, 1, Some(7)), 2);
        assert_eq!(attach_for(&main, 3, Some(7)), 7);
        assert_eq!(attach_for(&main, 3, None), 9);
    }

    /// Eight columns with effects in the ones listed.
    fn taken(used: &[usize]) -> impl Fn(usize) -> bool + '_ {
        move |c| !used.contains(&c)
    }

    #[test]
    fn a_free_place_beside_the_line_is_used_as_it_is() {
        let room = room_at(8, 3, taken(&[0, 1, 2])).unwrap();
        assert_eq!((room.col, room.moves), (3, vec![]));
        let room = room_at(8, 2, taken(&[0, 2])).unwrap();
        assert_eq!((room.col, room.moves), (1, vec![]));
    }

    #[test]
    fn between_two_effects_the_later_ones_move_along_to_open_a_place() {
        // The line between the first and second of three: not the free place at the end.
        let room = room_at(8, 1, taken(&[0, 1, 2])).unwrap();
        assert_eq!((room.col, room.moves), (1, vec![(2, 3), (1, 2)]));
    }

    #[test]
    fn with_nothing_free_after_the_line_the_earlier_ones_move_back() {
        let room = room_at(8, 3, taken(&[1, 2, 3, 4, 5, 6, 7])).unwrap();
        assert_eq!((room.col, room.moves), (2, vec![(1, 0), (2, 1)]));
        // At the very end of the path too.
        let room = room_at(8, 8, taken(&[0, 1, 2, 3, 4, 5, 7])).unwrap();
        assert_eq!((room.col, room.moves), (7, vec![(7, 6)]));
        assert!(room_at(8, 4, taken(&[0, 1, 2, 3, 4, 5, 6, 7])).is_none());
    }

    #[test]
    fn the_split_and_merge_stay_with_their_effects() {
        // Columns 1 and 2 move right into column 3: a line after either moves with it.
        let right = room_at(8, 1, taken(&[0, 1, 2])).unwrap();
        assert_eq!([1, 2, 3, 4].map(|m| right.marker(m)), [1, 3, 4, 4]);
        // Columns 1 and 2 move left into column 0.
        let left = room_at(8, 3, taken(&[1, 2, 3, 4, 5, 6, 7])).unwrap();
        assert_eq!([0, 1, 2, 3].map(|m| left.marker(m)), [0, 0, 1, 3]);
    }

    #[test]
    fn a_gap_hit_names_its_picker_search() {
        assert_eq!(gap_request(&chain::Hit::GapAdd(2)), (String::new(), String::new()));
        assert_eq!(gap_request(&chain::Hit::GapSendReturn(2, 1)), ("Send/Return".into(), "Send".into()));
        assert_eq!(gap_request(&chain::Hit::GapSendReturn(2, 2)), ("Send/Return".into(), "Return".into()));
    }

    #[test]
    fn path_1_feeds_path_2_only_when_its_outputs_say_so() {
        let unit = crate::snapshots::family_of_device(2162694);
        let mut feeds = Feeds::default();
        let (_, fed) = feeds.ends(unit, 0, 2, Some(1), Some(2), None);
        assert!(!fed, "path 1 is never fed");
        let (ends, fed) = feeds.ends(unit, 1, 2, Some(1), Some(2), None);
        assert_eq!(fed, !feeds.fed_by.is_empty());
        let _ = ends;
        // One path never feeds another.
        let mut alone = Feeds::default();
        alone.ends(unit, 0, 1, Some(1), Some(2), None);
        assert!(alone.fed_by.is_empty());
    }

    #[test]
    fn a_row_holds_at_least_one_knob() {
        assert_eq!(knobs_per_row(0.0), 1);
        assert_eq!(knobs_per_row(110.0), 1);
        assert_eq!(knobs_per_row(116.0), 1);
        assert_eq!(knobs_per_row(226.0), 2);
        assert_eq!(knobs_per_row(1000.0), 8);
    }
}
