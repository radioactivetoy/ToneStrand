//! The block panel's frame: headers, photo-and-knobs sections, cab menu, the knob grid.

use super::*;

pub(super) fn block_header(ui: &mut egui::Ui, colour: Color32, title: &str, extra: &str) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(4.0, 26.0), egui::Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::same(2), colour);
    ui.add_space(2.0);
    ui.label(RichText::new(title).size(19.0).strong().color(ink()));
    block_extra(ui, extra);
}

/// The "based on ..." line after a block's name: cut short, with "...", before it reaches the buttons that
/// share the row (Focus, Change effect, Remove and on/off need about this much).
fn block_extra(ui: &mut egui::Ui, extra: &str) {
    if extra.is_empty() {
        return;
    }
    // The buttons need about 350; in less room than a few words, a "?" carries the line instead of "based ...".
    let room = ui.available_width() - 370.0;
    if room < 110.0 {
        theme::help(ui, extra);
        return;
    }
    ui.scope(|ui| {
        ui.set_max_width(room);
        ui.add(egui::Label::new(RichText::new(extra).color(muted())).truncate()).on_hover_text(extra);
    });
}

/// A block panel's title with the effect type's icon (or its colour bar when the type has none).
pub(super) fn block_header_icon(ui: &mut egui::Ui, colour: Color32, category: &str, symbol: &str, title: &str, extra: &str) {
    if crate::icons::show_model(ui, category, symbol, title, 34.0) {
        ui.add_space(4.0);
        ui.label(RichText::new(title).size(19.0).strong().color(ink()));
        block_extra(ui, extra);
    } else {
        block_header(ui, colour, title, extra);
    }
}

/// "based on ..." under a block's name, unless the name already says it (real gear names).
pub(super) fn based_line(name: &str, based: Option<String>) -> String {
    let Some(b) = based else { return String::new() };
    let (n, bl) = (name.to_lowercase(), b.to_lowercase());
    let first = bl.split_whitespace().next().unwrap_or("");
    if bl.contains(&n) || (first.len() > 2 && n.contains(first)) {
        return String::new();
    }
    format!("based on {b}")
}

/// Name and colour for a model number.
pub(super) fn describe(cat: Option<&Catalog>, model: i64) -> (String, String, Color32) {
    match cat {
        Some(c) => {
            let (cname, col) =
                c.category(model).map(|(n, c)| (n, theme::rgb(c))).unwrap_or_else(|| ("Effect".into(), theme::number_colour(model)));
            (c.model_name(model), cname, col)
        }
        None => (format!("Model {model}"), "effect".into(), theme::number_colour(model)),
    }
}

/// Width of the photo-and-notes column beside a block's knobs.
pub(super) const SIDE_W: f32 = 210.0;

/// The height of a block panel's body: the same for an input, an output and every effect, so the editor
/// doesn't jump as blocks are picked; an amp with a cab (or a dual cab) gets two of them.
pub(super) const BODY_H: f32 = 190.0;

/// One section of a block panel: the photo tile on the left, a divider, the settings on the right, all at the
/// panel's body height. An amp with a cab has two of these, one above the other.
pub(super) fn body_section(ui: &mut egui::Ui, side: bool, full: f32, h: f32, photo: Option<&str>, content: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal_top(|ui| {
        ui.set_min_height(h);
        if side {
            ui.vertical(|ui| {
                ui.set_width(SIDE_W);
                crate::modelinfo::photo_tile(ui, photo, SIDE_W, h);
            });
            ui.add_space(10.0);
            let (r, _) = ui.allocate_exact_size(Vec2::new(1.0, h), egui::Sense::hover());
            ui.painter().rect_filled(r, CornerRadius::ZERO, line());
            ui.add_space(10.0);
        }
        let rest = if side { full - SIDE_W - 21.0 } else { full };
        ui.vertical(|ui| {
            ui.set_max_width(rest);
            ui.set_min_width(rest.min(200.0));
            content(ui);
        });
    });
}
/// Like `body_section`, but the left column can be the Focus pad instead of the photo: `pad_w` is its width. `content` is called with
/// `true` to draw the pad in the left column and `false` for the settings on the right (one closure, so both can use the same preset).
pub(super) fn body_section_pad(ui: &mut egui::Ui, pad_w: f32, full: f32, h: f32, mut content: impl FnMut(&mut egui::Ui, bool)) {
    ui.horizontal_top(|ui| {
        ui.set_min_height(h);
        ui.vertical(|ui| {
            ui.set_width(pad_w);
            content(ui, true);
        });
        ui.add_space(10.0);
        let (r, _) = ui.allocate_exact_size(Vec2::new(1.0, h), egui::Sense::hover());
        ui.painter().rect_filled(r, CornerRadius::ZERO, line());
        ui.add_space(10.0);
        let rest = full - pad_w - 21.0;
        ui.vertical(|ui| {
            ui.set_max_width(rest);
            ui.set_min_width(rest.min(200.0));
            content(ui, false);
        });
    });
}

/// A "Change cab" menu for the second model of a block: the cabs of the same kind
/// (dual cabs for a dual cab's second cab, single mic cabs for an amp's cab; legacy
/// cabs for legacy ones). Returns the cab picked.
pub(super) fn cab_menu(ui: &mut egui::Ui, cat: &Catalog, current: i64, dual: bool) -> Option<i64> {
    let sym = cat.symbol(current).unwrap_or("").to_owned();
    let legacy = !sym.starts_with("HD2_CabMicIr");
    let mut picked = None;
    ui.menu_button("Change cab...", |ui| {
        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
            for g in cat.picker_groups().iter().filter(|g| g.category == "Cab") {
                let sub = g.sub.to_lowercase();
                let fits = sub.contains("legacy") == legacy && (sub.contains("dual") == dual || legacy);
                if !fits {
                    continue;
                }
                for m in &g.models {
                    // A dual cab's second cab must be a dual (with pan) cab too.
                    if dual && !legacy && !cat.symbol(m.number).is_some_and(|x| x.ends_with("WithPan")) {
                        continue;
                    }
                    if ui.selectable_label(m.number == current, crate::realnames::show(&m.name)).clicked() {
                        picked = Some(m.number);
                        ui.close();
                    }
                }
            }
        });
    })
    .response
    .on_hover_text(if dual { "Pick the second cab of this dual cab on its own" } else { "Pick another cab for this amp" });
    picked.filter(|p| *p != current)
}

/// What editing a pedal preset needs: the document, whether it is the live one (changes
/// also go to the pedal as `cmds`), the effect catalog, and the unsaved-changes flag.
pub struct DeviceEdit<'a> {
    pub preset: &'a mut DevicePreset,
    pub live: bool,
    pub cmds: &'a mut Vec<Cmd>,
    pub cat: Option<&'a Catalog>,
    pub dirty: &'a mut bool,
    /// The document's own id (`Doc::id`): what the Focus pad remembers is kept per document, so two tabs never share it.
    pub doc_id: u64,
}

/// The knobs of a block (or of its paired cab), two columns wide.
/// The vertical gap between two rows of knobs, so a row's value text does not touch the next row's names.
pub(crate) const ROW_GAP: f32 = 16.0;

/// In Focus mode: the knobs the pad moves (by value index) and the block's values before the first pad gesture, for ordering and marking the grid.
pub(crate) struct FocusKnobs {
    pub moved: Vec<usize>,
    pub originals: Vec<(usize, Value)>,
}

pub(super) fn knob_grid(ui: &mut egui::Ui, ed: DeviceEdit, s: &SlotView, sel: usize, cab: bool, focus: Option<&FocusKnobs>) {
    let DeviceEdit { preset, live, cmds, cat, dirty, .. } = ed;
    // Read the preset now, not the snapshot from the start of the frame, so the knobs follow the Focus pad in the same frame.
    let values = if cab {
        preset.paired_values(s.path, s.position)
    } else {
        preset.slot_at(s.global).map(|x| x.values).unwrap_or_else(|| s.values.clone())
    };
    let model = if cab { s.paired } else { s.model };
    // For splits, merges, inputs and outputs the parameter names come from the same table.
    let per_row = super::shared::knobs_per_row(ui.available_width());
    // In Focus mode the knobs the pad moves come first, the rest after them (dimmed); a knob changed since the first pad gesture gets a dot.
    let mut all = match focus {
        Some(f) => focus_pad::knob_order(values.len(), &f.moved, &f.originals, &values),
        None => focus_pad::knob_order(values.len(), &[], &[], &values),
    };
    // A single cab keeps its Mic last in the pedal's list, but it is the first control of a cab block (and in HX Edit): show it first.
    if let (Some(m), Some(c)) = (model, cat) {
        if let Some(at) = all.iter().position(|k| c.param(m, k.index).1.is_some_and(|p| p.id == "@mic")) {
            let mic = all.remove(at);
            all.insert(0, mic);
        }
    }
    // Sections: the moved knobs (or all of them), then, in Focus mode, a caption and the others.
    let first_dim = focus.and_then(|_| all.iter().position(|k| !k.moved));
    let mut sections: Vec<&[focus_pad::KnobSlot]> = Vec::new();
    match first_dim {
        Some(at) if at > 0 => {
            sections.push(&all[..at]);
            sections.push(&all[at..]);
        }
        _ => sections.push(&all[..]),
    }
    let mut row_no = 0;
    for (sec_no, section) in sections.iter().enumerate() {
        let dim = focus.is_some() && !section[0].moved;
        if dim && sec_no > 0 {
            ui.add_space(ROW_GAP);
            ui.label(RichText::new("Not moved by Focus").small().color(muted()));
        }
        for row in section.chunks(per_row) {
            if row_no > 0 {
                ui.add_space(ROW_GAP);
            }
            row_no += 1;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 12.0);
                for k in row.iter() {
                    let (vi, v) = (k.index, &values[k.index]);
                    let (name, meta) = match (model, cat) {
                        (Some(m), Some(c)) => c.param(m, vi),
                        _ => (format!("Setting {}", vi + 1), None),
                    };
                    let sc = ui.scope(|ui| {
                        if dim {
                            ui.set_opacity(0.55);
                        }
                        param_cell(ui, &name, meta.as_ref(), v)
                    });
                    let (nv, commit) = sc.inner;
                    // A small accent dot at the cell's top-left for a knob changed since the first pad gesture.
                    if k.changed {
                        let at = sc.response.rect.left_top() + Vec2::new(4.0, 7.0);
                        ui.painter().circle_filled(at, 3.0, accent());
                    }
                    if let Some(nv) = &nv {
                        if cab {
                            preset.set_paired_value(s.path, s.position, vi, nv.clone());
                        } else {
                            preset.set_value(s.path, s.position, vi, nv.clone());
                        }
                        *dirty = true;
                    }
                    let hidden = model.zip(cat).is_some_and(|(m, c)| c.is_hidden_value(m, vi));
                    // A hidden value writes the pedal's edit buffer: it goes on commit only, never paced mid-drag.
                    let go = live && if hidden { commit } else { pacing::live_send(ui, ("blk", s.global, cab, vi), nv.is_some(), commit) };
                    if go {
                        let cur = if cab {
                            preset.paired_values(s.path, s.position).get(vi).cloned()
                        } else {
                            preset.slot_at(sel).and_then(|x| x.values.get(vi).cloned())
                        };
                        if let Some(value) = cur {
                            // Key 26 picks the block's own knobs (0) or its cab's (1). The Mic and Trails are not settable that way.
                            cmds.push(if hidden {
                                Cmd::SetHidden { block: s.wire_block(), cab, index: vi as i64, value }
                            } else {
                                Cmd::SetParam { block: s.wire_block(), path: cab as i64, index: vi as i64, value }
                            });
                        }
                    }
                }
            });
        }
    }
}

/// Edit a controller bound (min or max) keeping the value's type; Some(new) when changed.
pub(super) fn bound_cell(ui: &mut egui::Ui, v: &Value, meta: Option<&crate::catalog::Param>) -> Option<Value> {
    match v {
        Value::Bool(b) => {
            let mut x = *b;
            crate::theme::checkbox(ui, &mut x, "").changed().then_some(Value::Bool(x))
        }
        _ => {
            let mut x = v.as_f64().unwrap_or(0.0);
            let (lo, hi) = meta.map(|m| (m.min, m.max)).filter(|(a, b)| b > a).unwrap_or((0.0, 1.0));
            let int = matches!(v, Value::Int(..));
            let speed = if int { 0.2 } else { catalog::drag_speed(meta, x, lo, hi) };
            let r = ui.add(
                egui::DragValue::new(&mut x)
                    .range(lo..=hi)
                    .speed(speed)
                    .custom_formatter(|n, _| crate::catalog::format_value(meta, n))
                    .custom_parser(|s| crate::catalog::parse_shown(meta, s)),
            );
            r.changed().then(|| edited_value(v, x))
        }
    }
}

/// The heel-to-toe slider for a controller on the live pedal preset (or any preset held as a pedal document): the same widget
/// as the draft editor's, over the two stored bounds. Returns the new (min, max) when a handle moved or Flip was pressed;
/// only a bound that really changed differs from what was given. Bounds that are on/off values have no slider.
pub(super) fn bound_slider(
    ui: &mut egui::Ui,
    id: egui::Id,
    min: &Value,
    max: &Value,
    meta: Option<&crate::catalog::Param>,
) -> Option<(Value, Value)> {
    if matches!(min, Value::Bool(_)) || matches!(max, Value::Bool(_)) {
        return None;
    }
    let (lo, hi) = meta.map(|m| (m.min, m.max)).filter(|(a, b)| b > a).unwrap_or((0.0, 1.0));
    let (mut a, mut z) = (min.as_f64().unwrap_or(0.0), max.as_f64().unwrap_or(0.0));
    crate::controllers::heel_toe_slider(ui, id, &mut a, &mut z, lo, hi, meta).then(|| bounds_after_slider(min, max, a, z))
}

/// The two stored bounds after the slider set them to `a` and `z`, each keeping its own stored type and left as it was when
/// the slider did not move it (so a bound the slider only rounded is not sent to the pedal again).
fn bounds_after_slider(min: &Value, max: &Value, a: f64, z: f64) -> (Value, Value) {
    let same = |old: &Value, x: f64| old.as_f64().is_some_and(|o| (o - x).abs() < 1e-9);
    (if same(min, a) { min.clone() } else { edited_value(min, a) }, if same(max, z) { max.clone() } else { edited_value(max, z) })
}

/// The value a cell stores after an edit to `x`: in the type the cell already has (a whole number stays whole, a 64-bit
/// float stays 64-bit; anything else is a 32-bit float).
fn edited_value(old: &Value, x: f64) -> Value {
    match old {
        Value::Int(..) => Value::int(x.round() as i64),
        Value::F64(_) => Value::F64(x),
        _ => Value::F32(x as f32),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_changes_only_the_bound_it_moved_and_keeps_types() {
        let (min, max) = (Value::F32(0.0), Value::F32(0.6));
        assert_eq!(bounds_after_slider(&min, &max, 0.0, 0.8), (min.clone(), Value::F32(0.8)));
        // A reversed sweep: heel above toe.
        assert_eq!(bounds_after_slider(&Value::int(8), &Value::int(2), 8.0, 3.0), (Value::int(8), Value::int(3)));
        // Flip swaps both.
        assert_eq!(bounds_after_slider(&min, &max, 0.6, 0.0), (Value::F32(0.6), Value::F32(0.0)));
    }

    #[test]
    fn an_edited_cell_keeps_its_stored_type() {
        assert_eq!(edited_value(&Value::int(3), 4.6), Value::int(5));
        assert_eq!(edited_value(&Value::F64(0.1), 0.3), Value::F64(0.3));
        assert_eq!(edited_value(&Value::F32(0.1), 0.5), Value::F32(0.5));
    }
}
