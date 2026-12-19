//! The .hlx editor's chain: the chips strip, and the signal chain with its gap menus and drops.

use super::*;

/// What the editor knows about the file's blocks: the catalogue, the unit, the blocks shown in the chain, the paths and each
/// block's DSP cost.
#[derive(Clone, Copy)]
pub(super) struct View<'a> {
    pub cat: Option<&'a Catalog>,
    pub unit: snapshots::Family,
    pub blocks: &'a [hlx::HlxBlock],
    pub dsps: &'a [String],
    pub costs: &'a [f64],
}

/// A model's name, its category and the category's colour.
pub(super) fn name_of(cat: Option<&Catalog>, model: &str) -> (String, String, Color32) {
    let fam = hlx::family(model);
    match cat {
        Some(c) => {
            let name = c.info_for_symbol(model).map(|i| crate::realnames::show(&i.name)).unwrap_or_else(|| hlx::pretty_model(model));
            let (cname, col) = c.category_of_symbol(model).map(|(n, c)| (n, theme::rgb(c))).unwrap_or((fam.to_owned(), family_colour(fam)));
            (name, cname, col)
        }
        None => (hlx::pretty_model(model), fam.to_owned(), family_colour(fam)),
    }
}

impl View<'_> {
    pub fn name_of(&self, model: &str) -> (String, String, Color32) {
        name_of(self.cat, model)
    }

    pub fn cost_of(&self, i: usize) -> f64 {
        self.costs.get(i).copied().unwrap_or(0.0)
    }
}

/// The DSP each block costs, with the cab that rides with it.
pub(super) fn block_costs(json: &serde_json::Value, cat: Option<&Catalog>, blocks: &[hlx::HlxBlock]) -> Vec<f64> {
    blocks
        .iter()
        .map(|b| {
            let own = cat
                .and_then(|c| {
                    c.number_for_hlx(
                        &b.model,
                        hlx::block(json, b).and_then(|o| o.get("@stereo")).and_then(|v| v.as_bool()).unwrap_or(false),
                    )
                    .map(|n| dsp_percent(c, n))
                })
                .unwrap_or(0.0);
            // A cab riding with an amp (or a dual cab's second cab) costs DSP too.
            let riding = hlx::block(json, b)
                .and_then(|o| o.get("@cab"))
                .and_then(|v| v.as_str())
                .and_then(|k| json.pointer(&format!("/data/tone/{}/{k}/@model", b.dsp)))
                .and_then(|m| m.as_str())
                .and_then(|m| cat.and_then(|c| c.number_for_hlx(m, false)).zip(cat))
                .map(|(n, c)| dsp_percent(c, n))
                .unwrap_or(0.0);
            own + riding
        })
        .collect()
}

/// The compact strip of chips (the top-bar view of the chain).
pub(super) fn strip(
    ui: &mut egui::Ui,
    json: &serde_json::Value,
    selected: &mut Option<usize>,
    cat: Option<&Catalog>,
    unit: snapshots::Family,
    blocks: &[hlx::HlxBlock],
) {
    let paths: Vec<String> = hlx::dsps(json).into_iter().take(unit.paths).collect();
    let mut items: Vec<(usize, usize, Chip)> = Vec::new();
    let mut split_cols: Vec<(usize, usize)> = Vec::new();
    for (pi, dsp) in paths.iter().enumerate() {
        let split = hlx::split_of(json, dsp).filter(|_| hlx::split_active(json, dsp) && unit.lanes);
        let mut mine: Vec<(usize, &hlx::HlxBlock)> =
            blocks.iter().enumerate().filter(|(_, b)| &b.dsp == dsp && b.key.starts_with("block")).collect();
        mine.sort_by_key(|(_, b)| (b.path, b.position));
        if let Some(sp) = &split {
            split_cols.push((pi, sp.1.max(0) as usize));
        }
        for (i, b) in mine {
            if b.path != 0 && split.is_none() {
                continue;
            }
            let (name, _, colour) = name_of(cat, &b.model);
            items.push((pi, usize::from(b.path != 0), Chip { sel: i, name, colour, col: b.position.max(0) as usize }));
        }
    }
    let chips = chip_rows(items, &split_cols);
    chip_strip(ui, &chips, selected);
}

/// What the chain asks for this frame; it is carried out after every path is drawn.
#[derive(Default)]
struct Actions {
    toggle: Option<usize>,
    menu_change: Option<usize>,
    menu_remove: Option<usize>,
    drop_to: Option<(HlxDrag, i64, i64)>,
    extend_dsp: Option<(String, f64)>,
    drop_extend: Option<HlxDrag>,
    move_marker: Option<(String, bool, i64)>,
    gap_split: Option<(String, i64, usize)>,
    open_room: Option<(String, shared::Room)>,
}

/// What the hits of one path need to know about it.
#[derive(Clone, Copy)]
struct PathFacts<'a> {
    dsp: &'a String,
    di: usize,
    used: f64,
    full: bool,
    can_add_lower: bool,
    main_cols: i64,
}

/// The cell at a lane and column of a path: the block there, or an empty one.
fn cell_at(v: View, json: &serde_json::Value, dsp: &String, lane: i64, col: i64) -> chain::Cell {
    let blocks = v.blocks;
    match blocks.iter().find(|b| &b.dsp == dsp && b.path == lane && b.position == col && b.key.starts_with("block")) {
        Some(b) => {
            let (title, cname, colour) = v.name_of(&b.model);
            // An amp carrying its cab (`@cab`) reads "Amp+Cab"; a dual cab "Dual Cab".
            let has_cab = hlx::block(json, b).and_then(|o| o.get("@cab")).is_some();
            let subtitle = crate::icons::kind_label(&cname, has_cab);
            let detail = crate::nam::is_nam_symbol(&b.model)
                .then(|| hlx::block(json, b).and_then(|o| o.get("MinFreq")).and_then(|v| v.as_f64()).map(nam_detail))
                .flatten();
            chain::Cell::Block {
                title,
                category: subtitle.clone(),
                subtitle,
                colour,
                on: b.enabled.unwrap_or(true),
                detail,
                symbol: b.model.clone(),
            }
        }
        None => chain::Cell::Empty,
    }
}

/// Which part of path di the selection is on.
fn selection_in(selected: Option<usize>, di: usize, dsp: &String, blocks: &[hlx::HlxBlock]) -> chain::Selected {
    match selected {
        Some(c) if c == 10_000 + di => chain::Selected::Input,
        Some(c) if c == 20_000 + di => chain::Selected::Output,
        Some(c) if c == 30_000 + di => chain::Selected::LowerOutput,
        Some(c) if c == 40_000 + di => chain::Selected::Split,
        Some(c) if c == 50_000 + di => chain::Selected::Merge,
        Some(i) if i < blocks.len() && blocks[i].dsp == *dsp => chain::Selected::Cell(blocks[i].path as usize, blocks[i].position as usize),
        _ => chain::Selected::None,
    }
}

/// The signal chain of every path, with what a click, a drop or a gap menu asks for. Returns true when a block was
/// removed (nothing more is drawn this frame).
pub(super) fn chain_section(
    ui: &mut egui::Ui,
    json: &mut serde_json::Value,
    selected: &mut Option<usize>,
    dirty: &mut bool,
    picker: &mut Option<PickerState>,
    v: View,
) -> bool {
    let View { cat, unit, blocks, dsps, .. } = v;
    // Only a path that is really split shows its lower lane.
    let splits: Vec<Option<(String, i64, i64)>> =
        dsps.iter().map(|d| hlx::split_of(json, d).filter(|_| hlx::split_active(json, d))).collect();
    let cost_of = |i: usize| v.cost_of(i);
    let mut a = Actions::default();
    // Path 1 flowing into path 2 (see `shared::Feeds`).
    let mut feeds = shared::Feeds::default();
    for (di, dsp) in dsps.iter().enumerate() {
        let used: f64 = blocks.iter().enumerate().filter(|(_, b)| &b.dsp == dsp).map(|(i, _)| cost_of(i)).sum();
        let count = hlx::block_count(json, dsp);
        let full = count >= unit.max_blocks;
        // Every column, beside a lower lane too: a unit limits how many blocks a path holds, not where they sit.
        let main_cols = unit.positions;
        // The path as a diagram: main line, and when it splits the lower lane
        // starting at the split dot.
        let split = splits.get(di).cloned().flatten().filter(|_| unit.lanes);
        // The routes at both ends, and lane B's own output when the lanes don't merge again
        // (see `hlx::lanes_merge` for the rules).
        let separate = split.is_some() && !hlx::lanes_merge(json, dsp);
        let (ends, is_fed) = feeds.ends(
            unit,
            di,
            dsps.len(),
            hlx::input_route(json, dsp),
            hlx::output_route(json, dsp, false),
            separate.then(|| hlx::output_route(json, dsp, true)),
        );
        let (input, output, lower_output) = shared::terminals(&ends);
        shared::path_title(ui, di);
        let cell_of = |lane: i64, col: i64| cell_at(v, json, dsp, lane, col);
        let sel_now = selection_in(*selected, di, dsp, blocks);
        let sp_col = split.as_ref().map(|s| s.1.clamp(0, main_cols.max(0)) as usize).unwrap_or(0);
        let jp_col = split.as_ref().map(|s| s.2.clamp(sp_col as i64, main_cols) as usize).unwrap_or(main_cols as usize);
        let lower_slots = hlx::lower_slots_of(json, dsp).max(1);
        let lower_end = (sp_col + lower_slots as usize).min(unit.positions as usize);
        let can_extend_lower = split.is_some() && (sp_col as i64 + lower_slots) < unit.positions;
        let can_add_lower = can_extend_lower && cat.is_some() && !full;
        let diagram = chain::Chain {
            id: dsp,
            main: (0..main_cols).map(|c| cell_of(0, c)).collect(),
            lower: split.as_ref().map(|_| (0..lower_end).map(|c| cell_of(1, c as i64)).collect()),
            split: sp_col,
            merge: jp_col,
            selected: sel_now,
            can_add: cat.is_some() && !full,
            can_extend_lower,
            can_add_lower,
            cols: main_cols as usize,
            width: ui.available_width(),
            can_split: !full,
            unit: unit.name,
            input,
            output,
            lower_output,
        };
        let (hits, drawn) = egui::ScrollArea::horizontal().id_salt(format!("chain-{dsp}")).show(ui, |ui| diagram.show_ends(ui)).inner;
        feeds.after_draw(ui, di, is_fed, &ends, drawn);
        let facts = PathFacts { dsp, di, used, full, can_add_lower, main_cols };
        for hit in hits {
            on_hit(hit, ui, v, &facts, selected, picker, &mut a);
        }
        ui.add_space(6.0);
    }
    apply_actions(ui, json, selected, dirty, picker, v, a)
}

/// What one hit on a path's drawing does: a selection or picker now, or an entry in a for after the paths.
fn on_hit(
    hit: chain::Hit,
    ui: &egui::Ui,
    v: View,
    f: &PathFacts,
    selected: &mut Option<usize>,
    picker: &mut Option<PickerState>,
    a: &mut Actions,
) {
    let View { cat, unit, blocks, .. } = v;
    let PathFacts { dsp, di, used, full, can_add_lower, main_cols } = *f;
    let index_at = |lane: usize, col: usize| {
        blocks.iter().position(|b| &b.dsp == dsp && b.path == lane as i64 && b.position == col as i64 && b.key.starts_with("block"))
    };
    match hit {
        chain::Hit::Click(lane, col) => match index_at(lane, col) {
            Some(i) => *selected = Some(i),
            None if cat.is_some() && !full => {
                *picker = Some(PickerState {
                    path: lane as i64,
                    position: col,
                    hlx_dsp: Some(dsp.clone()),
                    free: 100.0 - used,
                    ..Default::default()
                })
            }
            None => {}
        },
        chain::Hit::DoubleClick(lane, col) | chain::Hit::Toggle(lane, col) => {
            if let Some(i) = index_at(lane, col) {
                a.toggle = Some(i);
            }
        }
        chain::Hit::Change(lane, col) => a.menu_change = index_at(lane, col),
        chain::Hit::Remove(lane, col) => a.menu_remove = index_at(lane, col),
        chain::Hit::GapSplit(col) => {
            if unit.lanes {
                a.gap_split = Some((dsp.clone(), col as i64, di));
            }
        }
        chain::Hit::GapAdd(col) | chain::Hit::GapSendReturn(col, _) => {
            // A place right where the line was clicked, moving effects along when both sides are taken.
            let (category, search) = shared::gap_request(&hit);
            let room = shared::room_at(main_cols.max(0) as usize, col, |c| index_at(0, c).is_none());
            if let (Some(room), false) = (room, full) {
                *picker = Some(PickerState {
                    path: 0,
                    position: room.col,
                    hlx_dsp: Some(dsp.clone()),
                    free: 100.0 - used,
                    category,
                    search,
                    ..Default::default()
                });
                if !room.moves.is_empty() {
                    a.open_room = Some((dsp.clone(), room));
                }
            } else {
                note(ui.ctx(), shared::NO_FREE_PLACE);
            }
        }
        chain::Hit::Drop(from, to) => {
            if let Some(i) = index_at(from.0, from.1) {
                a.drop_to = Some((HlxDrag { dsp: dsp.clone(), key: blocks[i].key.clone() }, to.0 as i64, to.1 as i64));
            }
        }
        chain::Hit::ExtendLower => {
            if can_add_lower {
                a.extend_dsp = Some((dsp.clone(), 100.0 - used));
            }
        }
        chain::Hit::DropExtend(from) => {
            if let Some(i) = index_at(from.0, from.1) {
                a.drop_extend = Some(HlxDrag { dsp: dsp.clone(), key: blocks[i].key.clone() });
            }
        }
        chain::Hit::MoveSplit(col) => {
            *selected = Some(40_000 + di);
            a.move_marker = Some((dsp.clone(), false, col as i64));
        }
        chain::Hit::MoveMerge(col) => {
            *selected = Some(50_000 + di);
            a.move_marker = Some((dsp.clone(), true, col as i64));
        }
        chain::Hit::Input => *selected = Some(10_000 + di),
        chain::Hit::Output => *selected = Some(20_000 + di),
        chain::Hit::LowerOutput => *selected = Some(30_000 + di),
        chain::Hit::Split => *selected = Some(40_000 + di),
        chain::Hit::Merge => *selected = Some(50_000 + di),
    }
}

/// Moves the effects that make room on the main lane, and the split and merge with them.
fn make_room(json: &mut serde_json::Value, dsp: &str, room: &shared::Room, positions: i64) {
    let split = hlx::split_of(json, dsp).map(|(_, sp, jp)| (sp, jp));
    for &(from, to) in &room.moves {
        let block =
            hlx::blocks(json).into_iter().find(|b| b.dsp == dsp && b.path == 0 && b.position == from as i64 && b.key.starts_with("block"));
        if let Some(b) = block {
            hlx::move_to(json, &b, 0, to as i64);
        }
    }
    if let Some((sp, jp)) = split {
        let moved = |m: i64| room.marker(m.max(0) as usize) as i64;
        // The one in front of the move goes first, so the split never passes the merge.
        let later = room.moves.first().is_some_and(|(from, to)| to > from);
        let order = if later { [(true, jp), (false, sp)] } else { [(false, sp), (true, jp)] };
        for (merge, at) in order {
            if moved(at) != at {
                hlx::move_split_or_join(json, dsp, merge, moved(at), positions);
            }
        }
    }
    hlx::fit_lanes(json, dsp, positions);
}

/// Carries out what the paths asked for. Returns true when a block was removed. The picked block stays picked when
/// moves reorder the list it is an index into.
fn apply_actions(
    ui: &egui::Ui,
    json: &mut serde_json::Value,
    selected: &mut Option<usize>,
    dirty: &mut bool,
    picker: &mut Option<PickerState>,
    v: View,
    a: Actions,
) -> bool {
    let (cat, unit) = (v.cat, v.unit);
    let kept = selected.filter(|i| *i < 10_000).and_then(|i| v.blocks.get(i)).map(|b| (b.dsp.clone(), b.key.clone()));
    let before = *selected;
    let removed = apply_actions_inner(ui, json, selected, dirty, picker, v, a);
    if let (false, Some((dsp, key)), true) = (removed, kept, *selected == before) {
        // Same selection as before the actions: find that block again where it is now.
        let mut probe = Some(0);
        let now = super::shown_blocks(json, &mut probe, cat, unit);
        if let Some(i) = now.iter().position(|b| b.dsp == dsp && b.key == key) {
            *selected = Some(i);
        }
    }
    removed
}

fn apply_actions_inner(
    ui: &egui::Ui,
    json: &mut serde_json::Value,
    selected: &mut Option<usize>,
    dirty: &mut bool,
    picker: &mut Option<PickerState>,
    v: View,
    a: Actions,
) -> bool {
    let View { cat, unit, blocks, .. } = v;
    let cost_of = |i: usize| v.cost_of(i);
    let Actions { toggle, menu_change, menu_remove, drop_to, extend_dsp, drop_extend, move_marker, gap_split, open_room } = a;
    if let Some(p) = picker.as_mut().filter(|p| p.hlx_dsp.is_some()) {
        p.fx_loops = Some(unit.fx_loops);
    }
    const NO_ROOM: &str = "No room to widen the parallel lane here: free a place before the split or after the merge.";
    if let Some((dsp, free)) = extend_dsp {
        if let Some(col) = hlx::extend_lower(json, &dsp, unit.positions) {
            *dirty = true;
            *picker =
                Some(PickerState { path: 1, position: col, hlx_dsp: Some(dsp), free, fx_loops: Some(unit.fx_loops), ..Default::default() });
        } else {
            note(ui.ctx(), NO_ROOM);
        }
    }
    if let Some(p) = drop_extend {
        if let Some(b) = hlx::blocks(json).into_iter().find(|b| b.dsp == p.dsp && b.key == p.key) {
            if hlx::move_to_extend_lower(json, &b, unit.positions) {
                *dirty = true;
            } else {
                note(ui.ctx(), NO_ROOM);
            }
        }
    }
    if let Some((dsp, at, di)) = gap_split {
        let defaults = |m: &str| cat.and_then(|c| c.number_for_hlx(m, false).map(|n| c.default_values(n))).unwrap_or_default();
        hlx::add_split_at(json, &dsp, Some(at), &defaults);
        *selected = Some(40_000 + di);
        *dirty = true;
    }
    if let Some((dsp, room)) = open_room {
        make_room(json, &dsp, &room, unit.positions);
        *dirty = true;
    }
    if let Some((dsp, merge, pos)) = move_marker {
        hlx::move_split_or_join(json, &dsp, merge, pos, unit.positions);
        *dirty = true;
    }
    if let Some(b) = menu_change.and_then(|i| blocks.get(i).map(|b| (i, b))).filter(|_| cat.is_some()) {
        let (i, b) = b;
        let used: f64 = blocks.iter().enumerate().filter(|(_, x)| x.dsp == b.dsp).map(|(k, _)| cost_of(k)).sum();
        *selected = Some(i);
        *picker = Some(PickerState {
            path: b.path,
            position: b.position as usize,
            hlx_dsp: Some(b.dsp.clone()),
            hlx_key: Some(b.key.clone()),
            free: 100.0 - used + cost_of(i),
            replacing: true,
            category: cat.and_then(|c| c.category_of_symbol(&b.model)).map(|x| x.0).unwrap_or_default(),
            ..Default::default()
        });
    }
    if let Some(b) = menu_remove.and_then(|i| blocks.get(i)) {
        hlx::remove_block(json, b);
        *dirty = true;
        *selected = None;
        return true;
    }
    if let Some(i) = toggle {
        if let Some(obj) = blocks.get(i).and_then(|b| hlx::block_mut(json, b)) {
            let on = obj.get("@enabled").and_then(|v| v.as_bool()).unwrap_or(true);
            obj.insert("@enabled".into(), serde_json::Value::Bool(!on));
            *dirty = true;
        }
        snapshots::block_switched(json);
    }
    // A block dropped on another position moves there (swapping with what was there).
    if let Some((p, lane, pos)) = drop_to {
        if let Some(b) = blocks.iter().find(|b| b.dsp == p.dsp && b.key == p.key) {
            hlx::move_to(json, b, lane, pos);
            hlx::fit_lanes(json, &p.dsp, unit.positions);
            *dirty = true;
        }
    }
    false
}

#[cfg(test)]
mod room_tests {
    use super::*;

    #[test]
    fn making_room_between_two_effects_keeps_their_order() {
        let block = |pos: i64| serde_json::json!({"@model": format!("M{pos}"), "@position": pos, "@path": 0});
        let mut json = serde_json::json!({"data": {"tone": {"dsp0": {"block0": block(0), "block1": block(1), "block2": block(2)}}}});
        let room = shared::room_at(8, 1, |c| c > 2).unwrap();
        make_room(&mut json, "dsp0", &room, 8);
        let at = |key: &str| json["data"]["tone"]["dsp0"][key]["@position"].as_i64().unwrap();
        assert_eq!((at("block0"), at("block1"), at("block2")), (0, 2, 3), "column {} is free", room.col);
    }
}
