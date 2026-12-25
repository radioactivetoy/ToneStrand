//! The pedal-document editor's chain: the strip of chips, and the signal chain with its gap menus and drops.

use super::*;

/// The compact strip of chips (the top-bar view of the chain).
pub(super) fn strip(ui: &mut egui::Ui, preset: &DevicePreset, cat: Option<&Catalog>, selected: &mut Option<usize>) {
    let slots = preset.slots();
    let mut paths: Vec<i64> = slots.iter().map(|s| s.path).collect();
    paths.dedup();
    let mut items: Vec<(usize, usize, Chip)> = Vec::new();
    let mut splits: Vec<(usize, usize)> = Vec::new();
    for (pi, path) in paths.iter().enumerate() {
        let in_path: Vec<&SlotView> = slots.iter().filter(|s| s.path == *path).collect();
        let (_, main, lower) = cut(&in_path);
        let main_positions: Vec<usize> = main.iter().map(|s| s.position).collect();
        let split_col = in_path
            .iter()
            .find(|s| s.kind == Kind::Split)
            .and_then(|s| preset.attach(s.path, s.position))
            .map(|a| shared::columns_before(&main_positions, a));
        if let Some(c) = split_col {
            splits.push((pi, c));
        }
        let mut add = |s: &SlotView, lane: usize, col: usize| {
            if s.model.is_some() && !matches!(s.kind, Kind::Input | Kind::Output | Kind::Split | Kind::Join | Kind::Empty) {
                let (name, _, colour) = s.model.map(|m| describe(cat, m)).unwrap_or((s.kind.label().to_owned(), String::new(), muted()));
                items.push((pi, lane, Chip { sel: s.global, name, colour, col }));
            }
        };
        for (col, s) in main.iter().enumerate() {
            add(s, 0, col);
        }
        for (col, s) in lower.into_iter().enumerate() {
            add(s, 1, col);
        }
    }
    let chips = chip_rows(items, &splits);
    chip_strip(ui, &chips, selected);
}

/// One path's slots cut into the main lane and the lower lane (see `shared::partition`): the partition and the slots of each lane.
pub(super) fn cut<'a>(in_path: &[&'a SlotView]) -> (shared::Partition, Vec<&'a SlotView>, Vec<&'a SlotView>) {
    let placed: Vec<shared::Placed> = in_path
        .iter()
        .map(|s| shared::Placed {
            role: match s.kind {
                Kind::Input => shared::Role::Input,
                Kind::Output => shared::Role::Output,
                Kind::Split => shared::Role::Split,
                Kind::Join => shared::Role::Join,
                _ => shared::Role::Other,
            },
            position: s.position,
        })
        .collect();
    let part = shared::partition(&placed, chain::COLS);
    let main = part.main.iter().map(|&i| in_path[i]).collect();
    let lower = part.lower.iter().map(|&i| in_path[i]).collect();
    (part, main, lower)
}

/// A pedal document keeps the layout of the unit it came from; setting another unit does not convert it.
fn unit_note(ui: &mut egui::Ui, preset: &DevicePreset) {
    // This compares the document with the unit in use, so it is the connected unit that is read here.
    let fam = snapshots::family_of_device(crate::nam::unit());
    let have = preset.layout().len();
    if have != fam.paths && have > 0 {
        // Narrower than the row: the Maximize button floats over its right end.
        ui.scope(|ui| {
                    ui.set_max_width((ui.available_width() - 230.0).max(200.0));
                    ui.label(
                    RichText::new(format!(
                        "This pedal preset has {have} path{}; the unit is set to {}, which has {}. A pedal preset can't change unit here: it keeps its own layout. To fit it to {}, use 'Make .hlx' in the top bar (a new tab with the preset made for that unit, with a list of what changed), or start a new preset for it.",
                        if have == 1 { "" } else { "s" },
                        fam.name,
                        fam.paths,
                        fam.name
                    ))
                    .small()
                    .color(orange()),
                    );
                });
    }
}

/// What the chain asks for this frame; it is carried out after every path is drawn.
#[derive(Default)]
struct Actions {
    toggle: Option<usize>,
    menu_change: Option<usize>,
    menu_remove: Option<usize>,
    drop_cell: Option<(SlotDrag, i64, usize, usize)>,
}

/// One path's lanes: the main row between input and output, and the lower row between split and merge.
struct Lanes<'a> {
    inp: Option<usize>,
    out: Option<usize>,
    split_slot: Option<&'a SlotView>,
    join_slot: Option<&'a SlotView>,
    lower: Vec<&'a SlotView>,
    main: Vec<&'a SlotView>,
    main_positions: Vec<usize>,
    cols: usize,
    split_col: usize,
    merge_col: usize,
    show_lower: bool,
    path_full: bool,
    dev_fam: snapshots::Family,
    lower_view: Vec<&'a SlotView>,
    lower_end: usize,
    free: f64,
    in_global: Option<usize>,
    out_global: Option<usize>,
}

impl<'a> Lanes<'a> {
    fn new(preset: &DevicePreset, cat: Option<&Catalog>, slots: &'a [SlotView], path: i64, selected: Option<usize>) -> Self {
        let in_path: Vec<&SlotView> = slots.iter().filter(|s| s.path == path).collect();
        // The lower lane is the stretch between the split and merge slots; the
        // main lane is everything between input and output that is not in it.
        let (part, main, lower) = cut(&in_path);
        let (inp, out) = (part.input, part.output);
        let split_slot = in_path.iter().find(|s| s.kind == Kind::Split).copied();
        let join_slot = in_path.iter().find(|s| s.kind == Kind::Join).copied();
        let lower_used = lower.iter().any(|s| s.kind != Kind::Empty);
        // How much of this path's DSP the blocks use.
        let used = cat.map(|c| slots_dsp(c, &in_path)).unwrap_or(0.0);
        let free = 100.0 - used;
        // Split and merge columns, from the main-lane slot each attaches before.
        let main_positions: Vec<usize> = main.iter().map(|s| s.position).collect();
        let attach_of = |s: Option<&SlotView>| s.and_then(|s| preset.attach(s.path, s.position));
        let shared::Columns { cols, split_col, merge_col } =
            shared::columns(&main_positions, attach_of(split_slot), attach_of(join_slot), chain::COLS);
        let lower_selected = selected.is_some_and(|g| {
            lower.iter().any(|s| s.global == g) || split_slot.is_some_and(|s| s.global == g) || join_slot.is_some_and(|s| s.global == g)
        });
        // The lane shows while the path is split (the pedal's own flag), or holds or is being edited.
        let show_lower = !lower.is_empty() && (lower_used || lower_selected || preset.split_active(path));
        // On units whose two lanes share the slots, a full path has no room for a lower lane.
        let dev_fam = snapshots::family_of_device(preset.unit_for(crate::nam::unit(), false));
        let path_full = in_path.iter().filter(|s| s.kind == Kind::Block).count() as i64 >= dev_fam.max_blocks;
        // The lower lane is drawn packed: its effects in order from the split, then one free place.
        // (The pedal keeps them in numbered slots with gaps; only their order matters.)
        // The free place is the one after the last effect, so what is added there runs last. With the lane's last
        // slot taken it is an earlier one, drawn where it really is.
        let after = lower.iter().rposition(|s| s.kind != Kind::Empty).map_or(0, |i| i + 1);
        let free_place = lower[after..].iter().chain(&lower[..after]).copied().find(|s| s.kind == Kind::Empty);
        let mut lower_view: Vec<&SlotView> = lower.iter().copied().filter(|s| s.kind != Kind::Empty).chain(free_place).collect();
        lower_view.sort_by_key(|s| s.position);
        let lower_end = (split_col + lower_view.len()).max(split_col + 1);
        let in_global = in_path.iter().find(|s| s.kind == Kind::Input).map(|s| s.global);
        let out_global = in_path.iter().find(|s| s.kind == Kind::Output).map(|s| s.global);
        Lanes {
            inp,
            out,
            split_slot,
            join_slot,
            lower,
            main,
            main_positions,
            cols,
            split_col,
            merge_col,
            show_lower,
            path_full,
            dev_fam,
            lower_view,
            lower_end,
            free,
            in_global,
            out_global,
        }
    }

    /// The attach position that puts a split or merge before a column of the main lane.
    fn attach_before(&self, col: usize) -> i64 {
        shared::attach_for(&self.main_positions, col, self.out)
    }

    /// The slot drawn at a column of the lower lane.
    fn lower_at(&self, col: usize) -> Option<&'a SlotView> {
        col.checked_sub(self.split_col).and_then(|i| self.lower_view.get(i).copied())
    }

    /// The slot drawn at a lane and column.
    fn slot_at(&self, lane: usize, col: usize) -> Option<&'a SlotView> {
        if lane == 0 {
            self.main.get(col).copied()
        } else {
            self.lower_at(col)
        }
    }
}

/// A slot as a cell of the chain.
fn slot_cell(cat: Option<&Catalog>, s: &SlotView) -> chain::Cell {
    if s.kind == Kind::Empty {
        return chain::Cell::Empty;
    }
    let (title, cname, colour) = s.model.map(|m| describe(cat, m)).unwrap_or((s.kind.label().to_owned(), String::new(), muted()));
    // An amp carrying its cab reads "Amp+Cab" (a cab carrying a second one, "Dual Cab").
    let kind = crate::icons::kind_label(&cname, s.paired.is_some());
    let cname_for_icon = kind.clone();
    let subtitle = kind;
    // The NAM block shows the capture it plays.
    let detail = match (s.model, cat) {
        (Some(m), Some(k)) if k.symbol(m).is_some_and(crate::nam::is_nam_symbol) => k
            .info(m)
            .and_then(|i| i.params.iter().position(|p| p.id == "MinFreq"))
            .and_then(|ix| s.values.get(ix))
            .and_then(|v| v.as_f64())
            .map(nam_detail),
        _ => None,
    };
    let symbol = s.model.zip(cat).and_then(|(m, k)| k.symbol(m)).unwrap_or_default().to_owned();
    chain::Cell::Block { title, subtitle, colour, on: s.enabled.unwrap_or(true), detail, category: cname_for_icon, symbol }
}

/// Which part of the path the selection is on.
fn selection_in(selected: Option<usize>, lanes: &Lanes, separate: bool) -> chain::Selected {
    let (in_global, out_global, split_slot, join_slot, split_col) =
        (lanes.in_global, lanes.out_global, lanes.split_slot, lanes.join_slot, lanes.split_col);
    let (main, lower_view) = (&lanes.main, &lanes.lower_view);
    match selected {
        Some(g) if Some(g) == in_global => chain::Selected::Input,
        Some(g) if Some(g) == out_global => chain::Selected::Output,
        Some(g) if split_slot.is_some_and(|s| s.global == g) => chain::Selected::Split,
        Some(g) if join_slot.is_some_and(|s| s.global == g) => {
            if separate {
                chain::Selected::LowerOutput
            } else {
                chain::Selected::Merge
            }
        }
        Some(g) => match main.iter().position(|s| s.global == g) {
            Some(c) => chain::Selected::Cell(0, c),
            None => match lower_view.iter().position(|s| s.global == g) {
                Some(i) => chain::Selected::Cell(1, i + split_col),
                None => chain::Selected::None,
            },
        },
        None => chain::Selected::None,
    }
}

/// The signal chain of every path, with what a click, a drop or a gap menu asks for.
pub(super) fn chain_section(ui: &mut egui::Ui, ed: &mut DeviceEdit, selected: &mut Option<usize>, picker: &mut Option<PickerState>) {
    unit_note(ui, ed.preset);
    let slots = ed.preset.slots();
    let mut act = Actions::default();

    // Each path: the main row between input and output, and a lower row
    // between split and merge when it holds anything.
    let mut paths: Vec<i64> = slots.iter().map(|s| s.path).collect();
    paths.dedup();
    let path_count = paths.len();
    // Path 1 flowing into path 2 (see `shared::Feeds`).
    let mut feeds = shared::Feeds::default();
    for path in paths {
        let preset: &DevicePreset = ed.preset;
        let cat = ed.cat;
        let lanes = Lanes::new(preset, cat, &slots, path, *selected);
        let (inp, out) = (lanes.inp, lanes.out);
        let (show_lower, dev_fam) = (lanes.show_lower, lanes.dev_fam);
        // The routes at both ends, and lane B's own output when the lanes don't merge again
        // (see `DevicePreset::lanes_merge` for the rules).
        let route_at = |p: Option<usize>| p.and_then(|p| preset.io_route(path, p));
        let separate = show_lower && !preset.lanes_merge(path);
        let index = path.max(0) as usize;
        let (ends, is_fed) =
            feeds.ends(dev_fam, index, path_count, route_at(inp), route_at(out), separate.then(|| preset.lane_b_output(path)));
        let (input, output, lower_output) = shared::terminals(&ends);
        shared::path_title(ui, index);
        let sel_now = selection_in(*selected, &lanes, separate);
        let to_cell = |s: &SlotView| slot_cell(cat, s);
        let diagram = chain::Chain {
            id: &format!("dev{path}"),
            main: lanes.main.iter().map(|s| to_cell(s)).collect(),
            lower: show_lower.then(|| (0..lanes.lower_end).map(|c| lanes.lower_at(c).map(to_cell).unwrap_or(chain::Cell::Empty)).collect()),
            split: lanes.split_col,
            merge: lanes.merge_col,
            selected: sel_now,
            can_add: cat.is_some(),
            can_extend_lower: false,
            can_add_lower: cat.is_some() && !lanes.path_full,
            cols: lanes.cols,
            width: ui.available_width(),
            can_split: !lanes.path_full,
            unit: dev_fam.name,
            input,
            output,
            lower_output,
        };
        let (hits, drawn) = egui::ScrollArea::horizontal().id_salt(format!("dchain-{path}")).show(ui, |ui| diagram.show_ends(ui)).inner;
        feeds.after_draw(ui, index, is_fed, &ends, drawn);
        for hit in hits {
            on_hit(hit, ui, ed, &lanes, selected, picker, &mut act);
        }
        ui.add_space(6.0);
    }
    apply_actions(ui.ctx(), ed, selected, picker, &slots, act);
}

/// Puts a split or merge slot before the main-lane position `attach`, and tells the pedal when the preset is live.
pub(super) fn put_marker(preset: &mut DevicePreset, live: bool, cmds: &mut Vec<Cmd>, slot: &SlotView, attach: i64, merge: bool) {
    preset.set_attach(slot.path, slot.position, attach);
    if live {
        let block = 20 * slot.path + attach;
        cmds.push(if merge { Cmd::MoveJoin { block } } else { Cmd::MoveSplit { block } });
    }
}

/// Opening a place one past the lower lane's end: a merge that sits at that end moves one column on to make room.
fn make_room_for_lane_end(preset: &mut DevicePreset, live: bool, cmds: &mut Vec<Cmd>, lanes: &Lanes) {
    if let Some(jp) = lanes.join_slot.filter(|_| lanes.merge_col == lanes.lower_end) {
        let next_col = (lanes.lower_end + 1).min(lanes.cols);
        put_marker(preset, live, cmds, jp, lanes.attach_before(next_col), true);
    }
}

/// Moves the effects that make room on the main lane, and the split and merge with them.
fn open_room(preset: &mut DevicePreset, live: bool, cmds: &mut Vec<Cmd>, lanes: &Lanes, room: &shared::Room) {
    for &(from, to) in &room.moves {
        let (a, b) = (lanes.main[from], lanes.main[to]);
        if live {
            cmds.push(Cmd::MoveBlock { from: a.wire_block(), to: b.wire_block() });
        }
        preset.swap_slots(a.path, a.position, b.position);
    }
    if !lanes.show_lower || room.moves.is_empty() {
        return;
    }
    let later = room.moves.first().is_some_and(|(from, to)| to > from);
    let split = lanes.split_slot.map(|s| (s, lanes.split_col, false));
    let merge = lanes.join_slot.filter(|s| preset.lanes_merge(s.path)).map(|s| (s, lanes.merge_col, true));
    // The pedal refuses a split after its merge, even for a moment: the one in front of the move goes first.
    let order = if later { [merge, split] } else { [split, merge] };
    for (slot, col, is_merge) in order.into_iter().flatten() {
        let new = room.marker(col).min(lanes.cols);
        if new != col {
            put_marker(preset, live, cmds, slot, lanes.attach_before(new), is_merge);
        }
    }
}

/// What one hit on a path's drawing does: a selection or picker now, or an entry in act for after the paths.
fn on_hit(
    hit: chain::Hit,
    ui: &egui::Ui,
    ed: &mut DeviceEdit,
    lanes: &Lanes,
    selected: &mut Option<usize>,
    picker: &mut Option<PickerState>,
    act: &mut Actions,
) {
    let DeviceEdit { preset, live, cmds, cat, dirty, .. } = lend(ed);
    let (main, lower) = (&lanes.main, &lanes.lower);
    let (split_slot, join_slot) = (lanes.split_slot, lanes.join_slot);
    let (cols, split_col, merge_col, lower_end, free) = (lanes.cols, lanes.split_col, lanes.merge_col, lanes.lower_end, lanes.free);
    let (in_global, out_global) = (lanes.in_global, lanes.out_global);
    let slot_at = |lane: usize, col: usize| lanes.slot_at(lane, col);
    match hit {
        chain::Hit::Click(lane, col) => {
            if let Some(s) = slot_at(lane, col) {
                *selected = Some(s.global);
                if s.kind == Kind::Empty && cat.is_some() {
                    *picker = Some(PickerState {
                        block: s.wire_block(),
                        slot: s.global,
                        path: s.path,
                        position: s.position,
                        free,
                        ..Default::default()
                    });
                }
            }
        }
        chain::Hit::DoubleClick(lane, col) | chain::Hit::Toggle(lane, col) => {
            if let Some(s) = slot_at(lane, col).filter(|s| s.enabled.is_some()) {
                act.toggle = Some(s.global);
            }
        }
        chain::Hit::Change(lane, col) => act.menu_change = slot_at(lane, col).map(|s| s.global),
        chain::Hit::Remove(lane, col) => act.menu_remove = slot_at(lane, col).map(|s| s.global),
        chain::Hit::GapSplit(col) => {
            // Split before this column, merging again one place later.
            if let (Some(sp), Some(jp)) = (split_slot, join_slot) {
                let sa = lanes.attach_before(col);
                let ja = lanes.attach_before((col + 1).min(cols));
                // The pedal refuses a split that would sit after the merge, even for a
                // moment: move whichever keeps the split before the merge first.
                let old_join = preset.attach(jp.path, jp.position).unwrap_or(i64::MAX);
                let join_first = sa >= old_join;
                preset.set_attach(sp.path, sp.position, sa);
                preset.set_attach(jp.path, jp.position, ja);
                if live {
                    if join_first {
                        cmds.push(Cmd::MoveJoin { block: 20 * jp.path + ja });
                        cmds.push(Cmd::MoveSplit { block: 20 * sp.path + sa });
                    } else {
                        cmds.push(Cmd::MoveSplit { block: 20 * sp.path + sa });
                        cmds.push(Cmd::MoveJoin { block: 20 * jp.path + ja });
                    }
                }
                *dirty = true;
                *selected = Some(sp.global);
            }
        }
        chain::Hit::GapAdd(col) | chain::Hit::GapSendReturn(col, _) => {
            // A place right where the line was clicked, moving effects along when both sides are taken.
            let (category, search) = shared::gap_request(&hit);
            match shared::room_at(main.len(), col, |c| main[c].kind == Kind::Empty) {
                Some(room) => {
                    open_room(preset, live, cmds, lanes, &room);
                    *dirty |= !room.moves.is_empty();
                    let s = main[room.col];
                    *selected = Some(s.global);
                    *picker = Some(PickerState {
                        block: s.wire_block(),
                        slot: s.global,
                        path: s.path,
                        position: s.position,
                        free,
                        category,
                        search,
                        ..Default::default()
                    });
                }
                None => note(ui.ctx(), shared::NO_FREE_PLACE),
            }
        }
        chain::Hit::Drop(from, to) => {
            if let (Some(a), Some(b)) = (slot_at(from.0, from.1), slot_at(to.0, to.1)) {
                act.drop_cell = Some((SlotDrag { path: a.path, position: a.position, global: a.global }, b.path, b.position, b.global));
            }
        }
        chain::Hit::ExtendLower => {
            if let Some(s) = lower.get(lower_end.saturating_sub(split_col)) {
                make_room_for_lane_end(preset, live, cmds, lanes);
                *dirty = true;
                *selected = Some(s.global);
                if s.kind == Kind::Empty && cat.is_some() {
                    *picker = Some(PickerState {
                        block: s.wire_block(),
                        slot: s.global,
                        path: s.path,
                        position: s.position,
                        free,
                        ..Default::default()
                    });
                }
            }
        }
        chain::Hit::DropExtend(from) => {
            if let (Some(a), Some(b)) = (slot_at(from.0, from.1), lower.get(lower_end.saturating_sub(split_col)).copied()) {
                make_room_for_lane_end(preset, live, cmds, lanes);
                act.drop_cell = Some((SlotDrag { path: a.path, position: a.position, global: a.global }, b.path, b.position, b.global));
            }
        }
        chain::Hit::MoveSplit(col) => {
            if let Some(sp) = split_slot {
                let target = col.min(merge_col).min(cols.saturating_sub(1));
                put_marker(preset, live, cmds, sp, lanes.attach_before(target), false);
                *selected = Some(sp.global);
                *dirty = true;
            }
        }
        chain::Hit::MoveMerge(col) => {
            if let Some(jp) = join_slot {
                let target = col.clamp(split_col, cols);
                put_marker(preset, live, cmds, jp, lanes.attach_before(target), true);
                *selected = Some(jp.global);
                *dirty = true;
            }
        }
        chain::Hit::Input => *selected = in_global,
        chain::Hit::Output => *selected = out_global,
        // Lane B's own output lives inside the merge slot, so that slot's panel holds its route.
        chain::Hit::LowerOutput => *selected = join_slot.map(|s| s.global),
        chain::Hit::Split => *selected = split_slot.map(|s| s.global),
        chain::Hit::Merge => *selected = join_slot.map(|s| s.global),
    }
}

/// Carries out what the paths asked for.
fn apply_actions(
    ctx: &egui::Context,
    ed: &mut DeviceEdit,
    selected: &mut Option<usize>,
    picker: &mut Option<PickerState>,
    slots: &[SlotView],
    act: Actions,
) {
    let DeviceEdit { preset, live, cmds, cat, dirty, .. } = lend(ed);
    let Actions { toggle, menu_change, menu_remove, mut drop_cell } = act;
    if let Some((from, path, pos, global)) = drop_cell.take() {
        if from.path == path && from.global != global {
            // On the pedal two effects trade through a spare place: a move onto an effect can replace it.
            let sent = if live { crate::device::swap_commands(preset, path, from.position, pos) } else { Ok(Vec::new()) };
            match sent {
                Ok(list) => {
                    cmds.extend(list);
                    preset.swap_slots(path, from.position, pos);
                    *selected = Some(global);
                    *dirty = true;
                }
                Err(why) => note(ctx, why),
            }
        }
    }
    if let Some(g) = menu_remove.filter(|g| *g < slots.len()) {
        let s = &slots[g];
        if s.kind == Kind::Block {
            if live {
                cmds.push(Cmd::ClearBlock { block: s.wire_block() });
            }
            preset.clear_slot(s.path, s.position);
            *selected = Some(g);
            *dirty = true;
        }
    }
    if let (Some(g), Some(c)) = (menu_change.filter(|g| *g < slots.len()), cat) {
        *selected = Some(g);
        *picker = Some(change_picker(c, slots, &slots[g]));
    }
    if let Some(g) = toggle {
        let s = &slots[g];
        let on = !s.enabled.unwrap_or(true);
        preset.set_enabled(s.path, s.position, on);
        *dirty = true;
        if live {
            cmds.push(Cmd::SetEnabled { block: s.wire_block(), enabled: on });
        }
    }
}
