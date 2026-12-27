//! The .hlx editor's block panel: the selected block's title row, photo or Focus pad, footswitch, knobs and cab.

use super::paths::View;
use super::*;

/// The Focus tones of an effect: its symbol, its model, and the file's names for the pad's parameter numbers.
type FocusInfo = (String, &'static tonestrand_core::focus::FocusModel, Vec<(String, i64, f64)>);

/// The block being shown.
#[derive(Clone, Copy)]
struct Shown<'a> {
    b: &'a hlx::HlxBlock,
    sel: usize,
    name: &'a str,
    cname: &'a str,
    col: Color32,
    focus: Option<&'a FocusInfo>,
}

/// How the panel's body is laid out: the photo or the pad on the left, and the sizes.
#[derive(Clone, Copy)]
struct BlockLayout<'a> {
    focus: Option<&'a FocusInfo>,
    pad_id: Option<egui::Id>,
    pad: Vec2,
    left_w: f32,
    body_h: f32,
    paired: bool,
    cab_sym: Option<&'a str>,
    /// The mic pad stands in for the effect's photo / the cab's photo.
    mic_main: bool,
    mic_cab: bool,
}

/// The selected block's panel: title row, photo (or Focus pad), footswitch, knobs, and the cab's knobs.
pub(super) fn block_panel(
    ui: &mut egui::Ui,
    json: &mut serde_json::Value,
    selected: &mut Option<usize>,
    dirty: &mut bool,
    picker: &mut Option<PickerState>,
    view: View,
    doc_id: u64,
) {
    let View { cat, blocks, .. } = view;
    let Some(sel) = selected.filter(|s| *s < blocks.len()) else {
        ui.label(RichText::new("Pick a block above to see its knobs, or click + to add an effect.").color(muted()));
        return;
    };
    let b = blocks[sel].clone();
    let (name, cname, col) = view.name_of(&b.model);
    let is_stereo = hlx::block(json, &b).and_then(|o| o.get("@stereo")).and_then(|v| v.as_bool()).unwrap_or(false);
    let info = cat.and_then(|c| c.info_for_hlx(&b.model, is_stereo)).cloned();
    let mut switched = false;
    let fam = snapshots::family(json);
    // Focus tones for this effect, and the file's names for the pad's parameter numbers.
    let focus = cat.filter(|_| b.key.starts_with("block")).and_then(|c| {
        let number = c.number_for_hlx(&b.model, is_stereo)?;
        let symbol = c.symbol(number)?.to_owned();
        let model = focus_pad::model_for(&symbol)?;
        Some((symbol, model, c.default_values(number)))
    });
    theme::flat(ui, |ui| {
        let shown = Shown { b: &b, sel, name: &name, cname: &cname, col, focus: focus.as_ref() };
        let (removed, sw) = block_title_row(ui, json, selected, dirty, picker, view, &shown);
        switched = sw;
        if removed {
            return;
        }
        ui.add_space(8.0);
        // An amp + cab (or dual cab) shows the cab's photo under the amp's.
        let cab_sym: Option<String> = hlx::block(json, &b)
            .and_then(|o| o.get("@cab"))
            .and_then(|v| v.as_str())
            .and_then(|k| json.pointer(&format!("/data/tone/{}/{k}/@model", b.dsp)))
            .and_then(|m| m.as_str())
            .map(str::to_owned);
        let has_photo = |s: &str| crate::modelinfo::photo(ui.ctx(), s).is_some();
        let focus = focus.as_ref().filter(|(symbol, ..)| focus_pad::in_focus(symbol));
        let side = (has_photo(&b.model) || cab_sym.as_deref().is_some_and(has_photo)) && ui.available_width() > 700.0;
        let full = ui.available_width();
        let paired = cab_sym.is_some();
        // In Focus the pad takes the photo's place, and the effect's part of the panel grows to hold it.
        let touch = theme::touch();
        let pad = focus_pad::pad_size(full, ui.ctx().content_rect().height(), touch);
        let body_h = if focus.is_some() { focus_pad::panel_height(pad, touch) } else { super::BODY_H };
        let total_h = if paired { body_h + super::BODY_H + 13.0 } else { body_h };
        let left_w = if focus.is_some() { pad.x } else { SIDE_W };
        // One pad memory per file, block and snapshot, so Revert never carries values from one to another.
        let pad_id = focus.map(|(symbol, ..)| {
            let name = json.pointer("/data/meta/name").and_then(|v| v.as_str()).unwrap_or_default();
            focus_pad::hlx_pad_id(doc_id, name, &b.dsp, &b.key, symbol, snapshots::current(json))
        });
        let x0 = ui.cursor().left();
        let mut line_y: Option<f32> = None;
        let mic_main = side && focus.is_none() && super::super::mic_pad::hlx_has_pad(info.as_ref());
        let mic_cab =
            side && cab_sym.as_deref().is_some_and(|m| super::super::mic_pad::hlx_has_pad(cat.and_then(|c| c.info_for_hlx(m, false))));
        let layout = BlockLayout { focus, pad_id, pad, left_w, body_h, paired, cab_sym: cab_sym.as_deref(), mic_main, mic_cab };
        ui.horizontal_top(|ui| {
            ui.set_min_height(total_h);
            if side || focus.is_some() {
                ui.vertical(|ui| side_column(ui, json, &b, dirty, &layout, view));
                ui.add_space(10.0);
                let (r, _) = ui.allocate_exact_size(Vec2::new(1.0, total_h), egui::Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::ZERO, line());
                ui.add_space(10.0);
            }
            let rest = if side || focus.is_some() { full - left_w - 21.0 } else { full };
            ui.vertical(|ui| {
                ui.set_max_width(rest);
                ui.set_min_width(rest.min(200.0));
                let col_top = ui.cursor().top();
                footswitch_row(ui, json, &b, fam, &name, dirty);
                ui.add_space(8.0);
                if layout.focus.is_none() && !layout.mic_main {
                    super::super::mic_pad::hlx_mic_pad(ui, json, &b, &b.model, info.as_ref(), dirty, None);
                }
                knob_grid(ui, json, &b, info.as_ref(), &layout, dirty);
                line_y = cab_controls(ui, json, &b, view, &layout, col_top, dirty);
            });
        });
        if let Some(y) = line_y {
            ui.painter().hline(x0..=x0 + full, y, Stroke::new(1.0_f32, line()));
        }
    });
    if switched {
        snapshots::block_switched(json);
    }
}

/// The title row: the effect's icon and name, help, On/Off, Remove, Change effect and Focus. Returns (removed, switched).
fn block_title_row(
    ui: &mut egui::Ui,
    json: &mut serde_json::Value,
    selected: &mut Option<usize>,
    dirty: &mut bool,
    picker: &mut Option<PickerState>,
    view: View,
    s: &Shown,
) -> (bool, bool) {
    let View { cat, blocks, .. } = view;
    let Shown { b, sel, name, cname, col, focus } = *s;
    let cost_of = |i: usize| view.cost_of(i);
    let mut removed = false;
    let mut switched = false;
    ui.horizontal(|ui| {
        let kind = crate::icons::kind_label(cname, hlx::block(json, b).and_then(|o| o.get("@cab")).is_some());
        block_header_icon(ui, col, &kind, &b.model, name, &based_line(name, crate::modelinfo::based_on(&b.model)));
        if let Some(about) = crate::modelinfo::about(&b.model) {
            theme::help(ui, &about);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(obj) = hlx::block_mut(json, b) {
                let mut on = obj.get("@enabled").and_then(|v| v.as_bool()).unwrap_or(true);
                let label = if on { "ON" } else { "OFF" };
                if super::switch_response(ui, label, on).on_hover_text("On/off is kept in the current snapshot").clicked() {
                    on = !on;
                    obj.insert("@enabled".into(), serde_json::Value::Bool(on));
                    *dirty = true;
                    switched = true;
                }
            }
            if ui.button(RichText::new("Remove").color(bad())).clicked() {
                hlx::remove_block(json, b);
                *dirty = true;
                removed = true;
                *selected = None;
            }
            if cat.is_some() && ui.button("Change effect...").clicked() {
                let used: f64 = blocks.iter().enumerate().filter(|(_, x)| x.dsp == b.dsp).map(|(i, _)| cost_of(i)).sum();
                *picker = Some(PickerState {
                    path: b.path,
                    position: b.position as usize,
                    hlx_dsp: Some(b.dsp.clone()),
                    hlx_key: Some(b.key.clone()),
                    free: 100.0 - used + cost_of(sel),
                    replacing: true,
                    category: cat.and_then(|c| c.category_of_symbol(&b.model)).map(|x| x.0).unwrap_or_default(),
                    ..Default::default()
                });
            }
            if let Some((symbol, ..)) = focus {
                let on = focus_pad::in_focus(symbol);
                if super::switch_button(ui, "Focus", on) {
                    focus_pad::set_focus(symbol, !on);
                }
            }
        });
    });
    (removed, switched)
}

/// The left column: the effect's photo, or the Focus pad, and under it the paired cab's photo.
fn side_column(ui: &mut egui::Ui, json: &mut serde_json::Value, b: &hlx::HlxBlock, dirty: &mut bool, layout: &BlockLayout, view: View) {
    let BlockLayout { focus, pad_id, pad, left_w, body_h, paired, cab_sym, mic_main, mic_cab } = *layout;
    let cat = view.cat;
    ui.set_width(left_w);
    if let (Some((symbol, model, params)), Some(id)) = (focus, pad_id) {
        let mut target = HlxTarget { json: &mut *json, block: b, params };
        let before = focus_pad::PadTarget::values(&target);
        // A file has nothing to send: the window's undo covers the pad too.
        let mut cmds = Vec::new();
        focus_pad::focus_pad(ui, &mut target, id, false, &mut cmds, &mut *dirty, symbol, model, pad);
        let after = focus_pad::PadTarget::values(&target);
        // Snapshots keep what the pad moved, just as for a knob turned by hand.
        for ((old, new), (knob, ..)) in before.iter().zip(&after).zip(params) {
            if old != new {
                snapshots::knob_moved(json, b, knob, &json_value(old));
            }
        }
        if paired {
            ui.add_space(13.0);
        }
    } else {
        ui.spacing_mut().item_spacing.y = 0.0;
        if mic_main {
            let is_stereo = hlx::block(json, b).and_then(|o| o.get("@stereo")).and_then(|v| v.as_bool()).unwrap_or(false);
            let info = cat.and_then(|c| c.info_for_hlx(&b.model, is_stereo));
            super::super::mic_pad::hlx_mic_pad(ui, json, b, &b.model, info, dirty, Some(super::super::mic_pad::tile_size(SIDE_W, body_h)));
        } else {
            crate::modelinfo::photo_tile(ui, Some(&b.model), SIDE_W, body_h);
        }
        if paired {
            ui.add_space(13.0);
        }
    }
    if paired {
        let cab_key = hlx::block(json, b).and_then(|o| o.get("@cab")).and_then(|v| v.as_str()).map(str::to_owned);
        match (mic_cab, cab_key, cab_sym) {
            (true, Some(key), Some(model)) => {
                let cab_block = hlx::HlxBlock {
                    dsp: b.dsp.clone(),
                    key,
                    model: String::new(),
                    path: b.path,
                    position: b.position,
                    enabled: Some(true),
                };
                let info = cat.and_then(|c| c.info_for_hlx(model, false));
                let size = super::super::mic_pad::tile_size(SIDE_W, super::BODY_H);
                super::super::mic_pad::hlx_mic_pad(ui, json, &cab_block, model, info, dirty, Some(size));
            }
            _ => crate::modelinfo::photo_tile(ui, cab_sym, SIDE_W, super::BODY_H),
        }
    }
}

/// The footswitch for this block's on/off.
fn footswitch_row(
    ui: &mut egui::Ui,
    json: &mut serde_json::Value,
    b: &hlx::HlxBlock,
    fam: snapshots::Family,
    name: &str,
    dirty: &mut bool,
) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Footswitch").color(muted()));
        let current = snapshots::footswitch(json, b);
        let mut fs = current.map(|c| c.0).unwrap_or(0);
        let mut choices: Vec<(i64, String)> = vec![(0, "None".into())];
        for n in 1..=fam.fs_count {
            choices.push((n, format!("FS {n}")));
        }
        let named: Vec<(i64, &str)> = choices.iter().map(|(v, n)| (*v, n.as_str())).collect();
        let mut momentary = current.map(|c| c.1).unwrap_or(false);
        let mut changed = choice_combo(ui, &format!("fs-{}-{}", b.dsp, b.key), &mut fs, &named);
        if fs > 0 {
            changed |= crate::theme::checkbox(ui, &mut momentary, "Momentary").on_hover_text("On only while the switch is held").changed();
        }
        if changed {
            snapshots::set_footswitch(json, b, (fs > 0).then_some(fs), momentary, name);
            *dirty = true;
        }
        theme::help(ui, "The footswitch that turns this block on and off. Momentary keeps it on only while you hold the switch.");
    });
}

/// Brings a block's values into range and adds the knobs the file lacks.
fn normalize_block(obj: &mut serde_json::Map<String, serde_json::Value>, minfo: Option<&catalog::ModelInfo>) {
    let Some(mi) = minfo else { return };
    for p in &mi.params {
        if p.id.starts_with('@') && !matches!(p.id.as_str(), "@mic" | "@trails") {
            continue;
        }
        if let Some(v) = obj.get_mut(&p.id) {
            if let Some(f) = v.as_f64() {
                if p.value_type == 1 && p.max > p.min {
                    let mut nf = f;
                    if p.min == 0.0 && p.max == 1.0 && nf > 1.0 && nf <= 10.0 {
                        nf /= 10.0;
                    }
                    nf = nf.clamp(p.min, p.max);
                    if (nf - f).abs() > 1e-9 {
                        *v = serde_json::json!(nf);
                    }
                }
            }
        } else {
            let dv = match p.value_type {
                2 => serde_json::Value::Bool(p.default == 1.0),
                0 => serde_json::json!(p.default.round() as i64),
                _ => serde_json::json!(p.default),
            };
            obj.insert(p.id.clone(), dv);
        }
    }
}

/// The knobs to show: the model's own order first, then any others.
fn ordered_keys(obj: &serde_json::Map<String, serde_json::Value>, minfo: Option<&catalog::ModelInfo>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(mi) = minfo {
        for p in &mi.params {
            if (!p.id.starts_with('@') || matches!(p.id.as_str(), "@mic" | "@trails")) && obj.contains_key(&p.id) {
                out.push(p.id.clone());
            }
        }
    }
    for k in obj.keys() {
        if !k.starts_with('@') && !out.contains(k) {
            out.push(k.clone());
        }
    }
    out
}

fn to_msg_val(v: &serde_json::Value, meta: Option<&Param>) -> Option<Value> {
    msg_value(v, meta.map(|m| m.value_type))
}

/// The block's knobs in rows, with the Focus order and dots when the pad is up.
fn knob_grid(
    ui: &mut egui::Ui,
    json: &mut serde_json::Value,
    b: &hlx::HlxBlock,
    info: Option<&catalog::ModelInfo>,
    layout: &BlockLayout,
    dirty: &mut bool,
) {
    let BlockLayout { focus, pad_id, .. } = *layout;
    if let Some(obj) = hlx::block_mut(json, b) {
        normalize_block(obj, info);
    }
    let keys: Vec<String> = hlx::block(json, b).map(|o| ordered_keys(o, info)).unwrap_or_default();
    let mut moved: Option<(String, serde_json::Value)> = None;
    let to_msg_val = |v: &serde_json::Value, meta: Option<&Param>| msg_value(v, meta.map(|m| m.value_type));
    let per_row = shared::knobs_per_row(ui.available_width());
    // In Focus the knobs the pad moves come first, the rest after them (dimmed), and a knob changed since the first pad
    // gesture gets a dot.
    let mut moved_ids: Vec<&str> = Vec::new();
    let mut changed_ids: Vec<&str> = Vec::new();
    if let (Some((_, model, params)), Some(id)) = (focus, pad_id) {
        let knobs = focus_pad::knobs_for(ui.ctx(), id, model);
        let values = focus_pad::PadTarget::values(&HlxTarget { json: &mut *json, block: b, params });
        for k in focus_pad::knob_order(values.len(), &knobs.moved, &knobs.originals, &values) {
            let Some((knob, ..)) = params.get(k.index) else { continue };
            if k.moved {
                moved_ids.push(knob);
            }
            if k.changed {
                changed_ids.push(knob);
            }
        }
    }
    let (first, rest_keys): (Vec<&String>, Vec<&String>) =
        keys.iter().partition(|k| moved_ids.is_empty() || moved_ids.contains(&k.as_str()));
    let rows = first.chunks(per_row).map(|r| (false, r)).chain(rest_keys.chunks(per_row).map(|r| (true, r)));
    let mut dim_titled = false;
    for (row_no, (dim, row)) in rows.enumerate() {
        if row_no > 0 {
            ui.add_space(ROW_GAP);
        }
        if dim && !dim_titled {
            dim_titled = true;
            ui.label(RichText::new("Not moved by Focus").small().color(muted()));
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 12.0);
            for &k in row.iter() {
                let meta = info.and_then(|i| i.params.iter().find(|p| &p.id == k)).cloned();
                let label = meta.as_ref().map(|m| m.name.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| k.clone());
                let cell = ui.vertical(|ui| {
                    ui.set_width(104.0);
                    if dim {
                        ui.set_opacity(0.55);
                    }
                    let Some(v) = hlx::block_mut(json, b).and_then(|o| o.get_mut(k)) else { return };
                    match to_msg_val(v, meta.as_ref()) {
                        Some(val) => {
                            if let (Some(nv), _) = param_cell(ui, &label, meta.as_ref(), &val) {
                                let old = v.clone();
                                *v = json_value(&nv);
                                *dirty = true;
                                moved = Some((k.clone(), old));
                            }
                            ui.vertical_centered(|ui| assign_menu(ui, json, b, k, meta.as_ref(), dirty));
                        }
                        None => {
                            ui.label(RichText::new(&label).small().color(muted()));
                            if let serde_json::Value::String(s) = v {
                                if ui.add(egui::TextEdit::singleline(s).desired_width(100.0)).changed() {
                                    *dirty = true;
                                }
                            } else {
                                ui.label(RichText::new(v.to_string()).small().color(muted()));
                            }
                        }
                    }
                });
                if changed_ids.contains(&k.as_str()) {
                    let at = cell.response.rect.left_top() + Vec2::new(4.0, 7.0);
                    ui.painter().circle_filled(at, 3.0, accent());
                }
            }
        });
    }
    if let Some((k, old)) = moved {
        snapshots::knob_moved(json, b, &k, &old);
    }
}

/// The cab's knobs below an amp that carries one. Returns where the dividing line is to be drawn, if there is a cab.
fn cab_controls(
    ui: &mut egui::Ui,
    json: &mut serde_json::Value,
    b: &hlx::HlxBlock,
    view: View,
    layout: &BlockLayout,
    col_top: f32,
    dirty: &mut bool,
) -> Option<f32> {
    let cat = view.cat;
    let body_h = layout.body_h;
    let mut line_y: Option<f32> = None;
    let cab_key = hlx::block(json, b).and_then(|o| o.get("@cab")).and_then(|v| v.as_str()).map(str::to_owned);
    if let Some(ck) = cab_key {
        let cab_block =
            hlx::HlxBlock { dsp: b.dsp.clone(), key: ck, model: String::new(), path: b.path, position: b.position, enabled: Some(true) };
        if let Some(cab_model) = hlx::block(json, &cab_block).and_then(|o| o.get("@model")).and_then(|v| v.as_str()).map(str::to_owned) {
            let (cab_name, _, cab_col) = view.name_of(&cab_model);
            let cab_info = cat.and_then(|c| c.info_for_hlx(&cab_model, false)).cloned();
            let cab_keys: Vec<String> = hlx::block(json, &cab_block).map(|o| ordered_keys(o, cab_info.as_ref())).unwrap_or_default();
            if !cab_keys.is_empty() {
                let used = ui.cursor().top() - col_top;
                if used < body_h {
                    ui.add_space(body_h - used);
                }
                ui.add_space(6.0);
                line_y = Some(ui.cursor().top());
                ui.add_space(7.0);
                let dual = b.model.starts_with("HD2_Cab");
                let mut pick = None;
                ui.horizontal(|ui| {
                    block_header(ui, cab_col, &cab_name, if dual { "second cab" } else { "cab in this block" });
                    if let (Some(c), Some(cur)) = (cat, cat.and_then(|c| c.number_for_hlx(&cab_model, false))) {
                        pick = cab_menu(ui, c, cur, dual);
                    }
                });
                // A new second cab: its model, with its own default knobs.
                if let (Some(new), Some(c)) = (pick, cat) {
                    if let (Some((hlx_model, _)), Some(obj)) = (c.hlx_model(new), hlx::block_mut(json, &cab_block)) {
                        obj.retain(|k, _| k.starts_with('@'));
                        obj.insert("@model".into(), serde_json::Value::String(hlx_model));
                        for (id, vt, d) in c.default_values(new) {
                            let v = match vt {
                                2 => serde_json::Value::Bool(d != 0.0),
                                0 => serde_json::json!(d.round() as i64),
                                _ => serde_json::json!(d),
                            };
                            obj.insert(id, v);
                        }
                        *dirty = true;
                    }
                }
                ui.add_space(4.0);
                if !layout.mic_cab {
                    super::super::mic_pad::hlx_mic_pad(ui, json, &cab_block, &cab_model, cab_info.as_ref(), dirty, None);
                }
                let mut cab_moved: Option<(String, serde_json::Value)> = None;
                ui.push_id(&cab_block.key, |ui| {
                    let per_row = shared::knobs_per_row(ui.available_width());
                    for (row_no, row) in cab_keys.chunks(per_row).enumerate() {
                        if row_no > 0 {
                            ui.add_space(ROW_GAP);
                        }
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 12.0);
                            for k in row.iter() {
                                let meta = cab_info.as_ref().and_then(|i| i.params.iter().find(|p| &p.id == k)).cloned();
                                let label = meta.as_ref().map(|m| m.name.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| k.clone());
                                ui.vertical(|ui| {
                                    ui.set_width(104.0);
                                    let Some(v) = hlx::block_mut(json, &cab_block).and_then(|o| o.get_mut(k)) else { return };
                                    if let Some(val) = to_msg_val(v, meta.as_ref()) {
                                        if let (Some(nv), _) = param_cell(ui, &label, meta.as_ref(), &val) {
                                            let old = v.clone();
                                            *v = match nv {
                                                Value::Bool(x) => serde_json::Value::Bool(x),
                                                Value::Int(i, _) => serde_json::json!(i),
                                                other => serde_json::json!(other.as_f64().unwrap_or(0.0)),
                                            };
                                            *dirty = true;
                                            cab_moved = Some((k.clone(), old));
                                        }
                                        ui.vertical_centered(|ui| assign_menu(ui, json, &cab_block, k, meta.as_ref(), dirty));
                                    }
                                });
                            }
                        });
                    }
                });
                if let Some((k, old)) = cab_moved {
                    snapshots::knob_moved(json, &cab_block, &k, &old);
                }
            }
        }
    }
    line_y
}

/// What `knob_grid` does to the selected block when it draws it, done without a window: see `hlx_prepare`.
pub(super) fn normalize_selected(json: &mut serde_json::Value, b: &hlx::HlxBlock, cat: Option<&Catalog>) {
    let is_stereo = hlx::block(json, b).and_then(|o| o.get("@stereo")).and_then(|v| v.as_bool()).unwrap_or(false);
    let info = cat.and_then(|c| c.info_for_hlx(&b.model, is_stereo)).cloned();
    if let Some(obj) = hlx::block_mut(json, b) {
        normalize_block(obj, info.as_ref());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn param(id: &str, value_type: i64, min: f64, max: f64, default: f64) -> catalog::Param {
        catalog::Param {
            id: id.into(),
            name: id.into(),
            value_type,
            display: String::new(),
            min,
            max,
            default,
            choices: Vec::new(),
            spec: Default::default(),
        }
    }

    #[test]
    fn normalising_a_block_settles_and_then_changes_nothing() {
        let info = catalog::ModelInfo {
            name: "X".into(),
            load: 0.0,
            load_stereo: 0.0,
            load_320: None,
            params: vec![param("Drive", 1, 0.0, 1.0, 0.5), param("Mode", 0, 0.0, 3.0, 2.0), param("Bright", 2, 0.0, 1.0, 1.0)],
            cablink: None,
            devices: Vec::new(),
        };
        let mut obj = serde_json::json!({"@model": "X", "Drive": 5.0}).as_object().unwrap().clone();
        normalize_block(&mut obj, Some(&info));
        assert_eq!(obj.get("Drive"), Some(&serde_json::json!(0.5)), "a 0-10 value is brought to 0-1");
        assert_eq!(obj.get("Mode"), Some(&serde_json::json!(2)));
        assert_eq!(obj.get("Bright"), Some(&serde_json::json!(true)));
        // A second pass finds nothing to do, so doing it before the editor's copy is taken leaves the editor nothing to change.
        let settled = obj.clone();
        normalize_block(&mut obj, Some(&info));
        assert_eq!(obj, settled);
    }
}
