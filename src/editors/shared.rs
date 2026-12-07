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

/// The free column nearest the line that was clicked, for a block added from a gap menu: ties go to the later column. A
/// return only goes at or after the clicked line (before it, it could land ahead of its own send).
pub(super) fn nearest_free(cols: usize, clicked: usize, is_return: bool, is_free: impl Fn(usize) -> bool) -> Option<usize> {
    (0..cols)
        .filter(|c| is_free(*c) && (!is_return || *c >= clicked))
        .min_by_key(|c| (*c as i64 - clicked as i64).abs() * 2 + if *c < clicked { 1 } else { 0 })
}

/// The note for a gap that has no free place.
pub(super) fn no_free_place_note(is_return: bool) -> &'static str {
    if is_return {
        "No free place for a return after this point: put it further right, or free a place."
    } else {
        "No free place on this path: remove or move an effect first."
    }
}

/// What a gap hit asks the picker for: whether it is a return, the category and the search text.
pub(super) fn gap_request(hit: &chain::Hit) -> (bool, String, String) {
    match hit {
        chain::Hit::GapSendReturn(_, kind) => (*kind == 2, "Send/Return".to_owned(), super::loop_search(*kind)),
        _ => (false, String::new(), String::new()),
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

    #[test]
    fn the_nearest_free_place_prefers_the_right_on_a_tie() {
        let free = |c: usize| [1, 3, 6].contains(&c);
        // Clicked at 2: 1 and 3 are both one away; the later one wins.
        assert_eq!(nearest_free(8, 2, false, free), Some(3));
        assert_eq!(nearest_free(8, 3, false, free), Some(3));
        assert_eq!(nearest_free(8, 0, false, free), Some(1));
        assert_eq!(nearest_free(8, 7, false, free), Some(6));
    }

    #[test]
    fn a_return_never_goes_before_the_clicked_line() {
        let free = |c: usize| [1, 3, 6].contains(&c);
        assert_eq!(nearest_free(8, 4, true, free), Some(6));
        assert_eq!(nearest_free(8, 7, true, free), None);
        assert_eq!(nearest_free(8, 4, false, free), Some(3));
        assert_eq!(nearest_free(8, 2, false, |_| false), None);
    }

    #[test]
    fn the_no_free_place_notes_differ_for_a_return() {
        assert!(no_free_place_note(true).starts_with("No free place for a return"));
        assert!(no_free_place_note(false).starts_with("No free place on this path"));
    }

    #[test]
    fn a_gap_hit_names_its_picker_search() {
        assert_eq!(gap_request(&chain::Hit::GapAdd(2)), (false, String::new(), String::new()));
        assert_eq!(gap_request(&chain::Hit::GapSendReturn(2, 1)), (false, "Send/Return".into(), "Send".into()));
        assert_eq!(gap_request(&chain::Hit::GapSendReturn(2, 2)), (true, "Send/Return".into(), "Return".into()));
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
