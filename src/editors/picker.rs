//! The effect chooser: what fits a path's DSP, the state of the picker and its window and panel.

use super::*;

pub use crate::catalog::DSP_BUDGET;

/// Share of the path's DSP a model costs, in percent.
pub(super) fn dsp_percent(cat: &Catalog, model: i64) -> f64 {
    cat.dsp_cost(model) / DSP_BUDGET * 100.0
}

/// How a choice in the effect picker fits its path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    Fits,
    /// The path would end up between `CLOSE_TO_FULL` and 100%: offered, in orange (the estimate is close, not exact).
    Close,
    /// The path would go over 100%.
    TooMuch,
    /// A Poly effect where the path already has one (Line 6: one per path).
    PolyTaken,
}

/// From this share of a path (after the change) on, a choice may not fit.
pub const CLOSE_TO_FULL: f64 = 95.0;

/// How a choice fits: `cost` is its share of the path, `free` what is free once the block it replaces is gone (so a
/// replacement counts what the old block gives back), `poly` whether it is a Poly effect and `poly_taken` whether the path
/// already has one (not counting the block it replaces).
pub fn pick_fit(cost: f64, free: f64, poly: bool, poly_taken: bool) -> Fit {
    if poly && poly_taken {
        return Fit::PolyTaken;
    }
    let total = 100.0 - free + cost;
    if total > 100.0 + 0.01 {
        Fit::TooMuch
    } else if total >= CLOSE_TO_FULL {
        Fit::Close
    } else {
        Fit::Fits
    }
}

impl Fit {
    /// Whether the choice can be picked.
    pub fn usable(self) -> bool {
        matches!(self, Fit::Fits | Fit::Close)
    }

    /// The few words shown on the choice's row (none when it fits).
    pub fn reason(self) -> &'static str {
        match self {
            Fit::Fits => "",
            Fit::Close => "may not fit",
            Fit::TooMuch => "not enough DSP",
            Fit::PolyTaken => "one Poly effect per path",
        }
    }

    /// The pointer's tip for the choice.
    pub fn tip(self) -> &'static str {
        match self {
            Fit::Fits => "Click to use this effect",
            Fit::Close => "Click to use this effect. It may not fit: the path would be nearly full, and the DSP figures are an estimate.",
            Fit::TooMuch => "Not enough DSP left in this path",
            Fit::PolyTaken => "This path already has a Poly effect, and the pedal runs one per path",
        }
    }
}

/// Whether a path already has a Poly effect, from the models on it (leave out the block being replaced).
pub fn poly_taken(cat: &Catalog, models: impl IntoIterator<Item = i64>) -> bool {
    models.into_iter().any(|m| cat.is_poly(m))
}

/// The effect chooser for one of the pedal preset's slots: what it costs now comes back if replaced.
pub(super) fn change_picker(c: &Catalog, slots: &[SlotView], s: &SlotView) -> PickerState {
    let own = s.model.map(|m| dsp_percent(c, m)).unwrap_or(0.0) + s.paired.map(|m| dsp_percent(c, m)).unwrap_or(0.0);
    let used: f64 = slots
        .iter()
        .filter(|x| x.path == s.path)
        .map(|x| x.model.map(|m| dsp_percent(c, m)).unwrap_or(0.0) + x.paired.map(|m| dsp_percent(c, m)).unwrap_or(0.0))
        .sum();
    let cname = s.model.and_then(|m| c.category(m)).map(|x| x.0).unwrap_or_default();
    PickerState {
        block: s.wire_block(),
        slot: s.global,
        path: s.path,
        position: s.position,
        free: 100.0 - used + own,
        replacing: s.kind == Kind::Block,
        category: cname,
        current: s.model.map(|m| (m, s.paired.is_some())),
        ..Default::default()
    }
}

/// The effect chooser for slot `index` of a pedal preset (`DevicePreset::slots()`), as "Change effect..." opens it.
pub fn change_picker_for(c: &Catalog, preset: &DevicePreset, index: usize) -> Option<PickerState> {
    let slots = preset.slots();
    slots.get(index).map(|s| change_picker(c, &slots, s))
}

/// The estimated DSP use of each path of a .hlx preset, in percent (cabs riding with an amp included).
pub fn hlx_dsp_use(cat: &Catalog, json: &serde_json::Value) -> Vec<(String, f64)> {
    hlx::dsps(json)
        .into_iter()
        .map(|dsp| {
            let used: f64 = hlx::blocks(json)
                .iter()
                .filter(|b| b.dsp == dsp)
                .filter_map(|b| {
                    let stereo = hlx::block(json, b).and_then(|o| o.get("@stereo")).and_then(|v| v.as_bool()).unwrap_or(false);
                    cat.number_for_hlx(&b.model, stereo).map(|n| dsp_percent(cat, n))
                })
                .sum();
            (dsp, used)
        })
        .collect()
}

/// The "Add a block" window's state: which block it fills, and what the person is browsing.
#[derive(Clone, Default)]
pub struct PickerState {
    /// The id of the document the picker was opened for (set by the window), so a pick lands in that
    /// document or nowhere, never in whichever one is active by then.
    pub doc_id: Option<u64>,
    /// The pedal's slot number (`20 * path + position`, for live changes).
    pub block: i64,
    /// Index in `DevicePreset::slots()` (for selecting the slot in the editor).
    pub slot: usize,
    /// Where the block goes in the document: path and position.
    pub path: i64,
    pub position: usize,
    /// For a .hlx file: the DSP section and, when replacing, the block's key.
    pub hlx_dsp: Option<String>,
    pub hlx_key: Option<String>,
    pub free: f64,
    pub replacing: bool,
    pub category: String,
    pub sub: String,
    pub search: String,
    /// The effect the pointer was last over (symbol and names; its description shows under the list).
    pub hover: Option<(String, String)>,
    /// The search box has been given the focus (once, when the window opens).
    pub focused: bool,
    /// For a .hlx file: how many FX loops its own unit has (else the connected unit's count).
    pub fx_loops: Option<i64>,
    /// The path already has a Poly effect, not counting the block being replaced (worked out by the window each frame).
    pub poly_taken: bool,
    /// The effect there now (and whether it has a paired cab), marked in the list.
    pub current: Option<(i64, bool)>,
    /// Scroll the marked effect into view on the next frame.
    pub scroll_to_current: bool,
    /// "Pin" was pressed: keep the list beside the editor.
    pub pin_clicked: bool,
}

/// The effect chooser for block `index` of a .hlx preset (the editor's block list), as "Change effect..." opens it.
pub fn hlx_change_picker_for(c: &Catalog, json: &serde_json::Value, index: usize) -> Option<PickerState> {
    let blocks: Vec<hlx::HlxBlock> = hlx::blocks(json).into_iter().filter(|b| !b.key.starts_with("cab")).collect();
    let b = blocks.get(index)?;
    let cost = |x: &hlx::HlxBlock| {
        let stereo = hlx::block(json, x).and_then(|o| o.get("@stereo")).and_then(|v| v.as_bool()).unwrap_or(false);
        let own = c.number_for_hlx(&x.model, stereo).map(|n| dsp_percent(c, n)).unwrap_or(0.0);
        let riding = hlx::block(json, x)
            .and_then(|o| o.get("@cab"))
            .and_then(|v| v.as_str())
            .and_then(|k| json.pointer(&format!("/data/tone/{}/{k}/@model", x.dsp)))
            .and_then(|m| m.as_str())
            .and_then(|m| c.number_for_hlx(m, false))
            .map(|n| dsp_percent(c, n))
            .unwrap_or(0.0);
        own + riding
    };
    let used: f64 = blocks.iter().filter(|x| x.dsp == b.dsp).map(cost).sum();
    let stereo = hlx::block(json, b).and_then(|o| o.get("@stereo")).and_then(|v| v.as_bool()).unwrap_or(false);
    let paired = hlx::block(json, b).is_some_and(|o| o.contains_key("@cab"));
    Some(PickerState {
        path: b.path,
        position: b.position as usize,
        hlx_dsp: Some(b.dsp.clone()),
        hlx_key: Some(b.key.clone()),
        free: 100.0 - used + cost(b),
        replacing: true,
        category: c.category_of_symbol(&b.model).map(|x| x.0).unwrap_or_default(),
        current: c.number_for_hlx(&b.model, stereo).map(|n| (n, paired)),
        ..Default::default()
    })
}

/// The effect list's categories, one under the other.
fn picker_categories(ui: &mut egui::Ui, st: &mut PickerState, categories: &[(String, Color32, usize)]) {
    egui::ScrollArea::vertical().id_salt("pick-cats").max_height(470.0).show(ui, |ui| {
        for (name, col, count) in categories {
            let sel = *name == st.category && st.search.is_empty();
            ui.horizontal(|ui| {
                // The effect type's icon, or its colour for types without one (amps, cabs...).
                if !crate::icons::show(ui, name, 22.0) {
                    ui.add_space(9.0);
                    let (r, _) = ui.allocate_exact_size(Vec2::new(4.0, 18.0), egui::Sense::hover());
                    ui.painter().rect_filled(r, CornerRadius::same(2), *col);
                    ui.add_space(9.0);
                }
                if ui.selectable_label(sel, name.as_str()).clicked() {
                    st.category = name.clone();
                    st.sub.clear();
                    st.search.clear();
                    st.hover = None;
                }
                // The counts line up on the right.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(count.to_string()).small().color(muted()));
                });
            });
        }
    });
}

/// Variant tabs and the effects with their DSP cost; with `details`, a few words under them on the one pointed
/// at. Returns the model and paired cab clicked, and leaves in `listed` the effects that fit, in the order shown.
fn picker_list(
    ui: &mut egui::Ui,
    st: &mut PickerState,
    cat: &Catalog,
    enter: bool,
    list_height: f32,
    details: bool,
    listed: &mut Vec<(i64, Option<i64>)>,
) -> Option<(i64, Option<i64>)> {
    let all_groups = cat.picker_groups();
    let mut picked = None;
    let search = st.search.to_lowercase();
    let groups: Vec<&catalog::PickGroup> =
        if search.is_empty() { all_groups.iter().filter(|g| g.category == st.category).collect() } else { all_groups.iter().collect() };
    // Variant tabs (Mono, Stereo, Legacy...).
    if search.is_empty() && groups.len() > 1 {
        if !groups.iter().any(|g| g.sub == st.sub) {
            st.sub = groups[0].sub.clone();
        }
        // Wrapped: the cabs' three tabs are wider than the pinned panel.
        ui.horizontal_wrapped(|ui| {
            for g in &groups {
                let label = if g.sub.is_empty() { "All".to_owned() } else { format!("{}  {}", g.sub, g.models.len()) };
                let tip = match g.sub.as_str() {
                    "Mono" => "Mono versions: one signal in, one out",
                    "Stereo" => "Stereo versions: two signals in and out",
                    "Legacy" => "Older versions of these effects",
                    _ => "",
                };
                let r = ui.selectable_label(g.sub == st.sub, label);
                let r = if tip.is_empty() { r } else { r.on_hover_text(tip) };
                if r.clicked() {
                    st.sub = g.sub.clone();
                }
            }
        });
        ui.add_space(4.0);
    }
    // The first effect that fits: Enter takes it while searching.
    let mut first: Option<(i64, Option<i64>)> = None;
    let mut first_pane: Option<(String, String)> = None;
    // The effect in the block, whose words show while nothing is pointed at.
    let mut current_pane: Option<(String, String)> = None;
    egui::ScrollArea::vertical().id_salt("pick-models").max_height(list_height).auto_shrink([false, false]).show(ui, |ui| {
        for g in groups.iter().filter(|g| !search.is_empty() || groups.len() == 1 || g.sub == st.sub) {
            let loops = st.fx_loops.unwrap_or_else(|| snapshots::family_of_device(crate::nam::unit()).fx_loops);
            for m in g
                .models
                .iter()
                .filter(|m| {
                    // Only the sends and returns this unit has jacks for.
                    g.category != "Send/Return" || loop_numbers(&m.name).into_iter().all(|n| n <= loops)
                })
                .filter(|m| {
                    search.is_empty()
                        || m.name.to_lowercase().contains(&search)
                        || crate::realnames::real(&m.name).is_some_and(|r| r.to_lowercase().contains(&search))
                })
            {
                let shown = crate::realnames::show(&m.name);
                let with_cab = g.category.contains("Amp") && g.category.contains("Cab");
                // A dual cab is two cabs in one block; it starts with the same cab twice,
                // and the second can be changed on its own in the block's panel.
                let dual = !with_cab && g.category.contains("Cab") && g.sub.to_lowercase().contains("dual");
                let paired = if with_cab {
                    cat.paired_cab(m.number)
                } else if dual {
                    Some(m.number)
                } else {
                    None
                };
                let cost = dsp_percent(cat, m.number) + paired.map(|p| dsp_percent(cat, p)).unwrap_or(0.0);
                let fit = pick_fit(cost, st.free, cat.is_poly(m.number), st.poly_taken);
                let fits = fit.usable();
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), egui::Sense::click());
                crate::theme::focus_ring(ui, &resp, 6);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, crate::realnames::show(&m.name)));
                let p = ui.painter();
                if resp.hovered() && fits {
                    p.rect_filled(rect, CornerRadius::same(6), card_hi());
                }
                // The names for the details pane: the one in the list and its other name.
                let pane_names = match crate::realnames::other(&m.name) {
                    Some(o) => format!("{}  ·  {o}", crate::realnames::show(&m.name)),
                    None => crate::realnames::show(&m.name),
                };
                if fits {
                    listed.push((m.number, paired));
                }
                // The effect that is there now (or about to be), outlined.
                if is_current(st.current, m.number, paired) {
                    if search.is_empty() {
                        current_pane = cat.symbol(m.number).map(|s| (s.to_owned(), pane_names.clone()));
                    }
                    p.rect_filled(rect, CornerRadius::same(6), card_hi());
                    p.rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.5_f32, accent()), egui::StrokeKind::Inside);
                    if st.scroll_to_current {
                        resp.scroll_to_me(Some(egui::Align::Center));
                        st.scroll_to_current = false;
                    }
                }
                if first.is_none() && fits {
                    first = Some((m.number, paired));
                    first_pane = cat.symbol(m.number).map(|s| (s.to_owned(), pane_names.clone()));
                    if !search.is_empty() {
                        p.rect_stroke(
                            rect,
                            CornerRadius::same(6),
                            Stroke::new(1.0_f32, accent().gamma_multiply(0.6)),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
                if resp.hovered() {
                    st.hover = cat.symbol(m.number).map(|s| (s.to_owned(), pane_names.clone()));
                }
                // The effect's own kind (Fuzz, Tape, Plate, Chorus...) from the Stadium icons;
                // a colour square only when its type has none.
                let sw = egui::Rect::from_min_size(rect.left_top() + Vec2::new(5.0, 5.0), Vec2::splat(24.0));
                let sym_now = cat.symbol(m.number).unwrap_or("");
                // Amps listed under "Amp+Cab" get the amp + cab icon.
                let kind = if g.category.contains("Amp") && g.category.contains("Cab") { "Amp+Cab" } else { g.category.as_str() };
                let tint = if fits { Color32::WHITE } else { Color32::from_white_alpha(90) };
                if !crate::icons::paint_model(p, ui.ctx(), sw, kind, sym_now, &m.name, tint) {
                    p.rect_filled(
                        sw,
                        CornerRadius::same(5),
                        if fits { theme::rgb(g.colour) } else { theme::rgb(g.colour).linear_multiply(0.35) },
                    );
                }
                let tc = if fits { ink() } else { muted() };
                let title = if search.is_empty() || g.sub.is_empty() { shown.clone() } else { format!("{}  ·  {}", shown, g.sub) };
                p.text(rect.left_center() + Vec2::new(38.0, 0.0), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(14.0), tc);
                let warn = match fit {
                    Fit::Fits => muted(),
                    Fit::Close => orange(),
                    Fit::TooMuch | Fit::PolyTaken => bad(),
                };
                // The cost, and why a choice may not fit or is greyed out.
                let mut right = rect.right_center() - Vec2::new(10.0, 0.0);
                if cost > 0.0 {
                    let r = p.text(right, egui::Align2::RIGHT_CENTER, format!("{cost:.0}%"), egui::FontId::monospace(12.0), warn);
                    right.x = r.left() - 10.0;
                }
                if fit != Fit::Fits {
                    p.text(right, egui::Align2::RIGHT_CENTER, fit.reason(), egui::FontId::proportional(12.0), warn);
                }
                let tip = fit.tip();
                let other = crate::realnames::other(&m.name);
                let sym = cat.symbol(m.number).map(str::to_owned);
                let resp = resp.on_hover_ui(|ui| {
                    ui.set_max_width(260.0);
                    if let Some(s) = &sym {
                        crate::modelinfo::hover(ui, s);
                    }
                    if let Some(o) = &other {
                        ui.label(RichText::new(o).small());
                    }
                    ui.label(RichText::new(tip).small().color(muted()));
                });
                if resp.clicked() && fits {
                    picked = Some((m.number, paired));
                }
            }
        }
    });
    // Enter takes the first match of a search.
    if enter && !search.is_empty() && picked.is_none() {
        if let Some((n, p)) = first {
            picked = Some((n, p));
        }
    }
    if !details {
        return picked;
    }
    // What the effect under the pointer is, in a few lines.
    ui.separator();
    let shown = st.hover.clone().or(current_pane).or(first_pane);
    ui.allocate_ui(Vec2::new(ui.available_width(), 84.0), |ui| {
        ui.set_min_height(84.0);
        match shown.as_ref() {
            Some((sym, names)) => crate::modelinfo::summary(ui, sym, names),
            None => {
                ui.label(RichText::new("Point at an effect to see what it is.").small().color(muted()));
            }
        }
    });
    picked
}

/// The categories the effects list has, with their colour and how many effects each holds.
fn picker_category_list(cat: &Catalog) -> Vec<(String, Color32, usize)> {
    let mut categories: Vec<(String, Color32, usize)> = Vec::new();
    for g in &cat.picker_groups() {
        match categories.iter_mut().find(|c| c.0 == g.category) {
            Some(c) => c.2 += g.models.len(),
            None => categories.push((g.category.clone(), theme::rgb(g.colour), g.models.len())),
        }
    }
    categories
}

/// Whether list entry `number` (with the cab `paired` it brings, if any) is the effect marked as current: the same
/// effect AND the same kind of entry, so an amp is marked in "Amp" or in "Amp+Cab", not both.
fn is_current(current: Option<(i64, bool)>, number: i64, paired: Option<i64>) -> bool {
    current == Some((number, paired.is_some()))
}

/// Set the list to the category and variant that hold the effect marked as current.
pub fn picker_show_current(st: &mut PickerState, cat: &Catalog) {
    let Some((model, paired)) = st.current else { return };
    let with_cab = |c: &str| c.contains("Amp") && c.contains("Cab");
    let groups = cat.picker_groups();
    let holds = |g: &&catalog::PickGroup| g.models.iter().any(|m| m.number == model);
    let found = groups
        .iter()
        .filter(holds)
        .find(|g| !g.category.contains("Amp") || with_cab(&g.category) == paired)
        .or_else(|| groups.iter().find(|g| holds(g)));
    if let Some(g) = found {
        st.category = g.category.clone();
        st.sub = g.sub.clone();
        st.search.clear();
        st.scroll_to_current = true;
    }
}

/// The list in a narrow panel: search, a category drop-down and the effects.
pub fn picker_panel(
    ui: &mut egui::Ui,
    st: &mut PickerState,
    cat: &Catalog,
    enter: bool,
    listed: &mut Vec<(i64, Option<i64>)>,
) -> Option<(i64, Option<i64>)> {
    let categories = picker_category_list(cat);
    if st.category.is_empty() {
        st.category = categories.first().map(|c| c.0.clone()).unwrap_or_default();
    }
    let col = if st.free < 15.0 { bad() } else { good() };
    ui.label(RichText::new(format!("{:.0}% DSP free", st.free.max(0.0))).color(col));
    if theme::search_box(ui, &mut st.search, "Search effects", ui.available_width()).changed() {
        st.hover = None;
    }
    egui::ComboBox::from_id_salt("pin-category")
        .width(ui.available_width() - 8.0)
        .selected_text(st.category.as_str())
        .height(420.0)
        .show_ui(ui, |ui| {
            for (name, ..) in &categories {
                if ui.selectable_label(*name == st.category, name.as_str()).clicked() {
                    st.category = name.clone();
                    st.sub.clear();
                    st.search.clear();
                    st.hover = None;
                }
            }
        });
    // The list takes all that is left: the effect clicked shows beside it, with its picture.
    picker_list(ui, st, cat, enter, f32::INFINITY, false, listed)
}

/// The "Add a block" window: categories on the left, variants as tabs,
/// a search box, and each effect's DSP cost (greyed when it will not fit).
/// Returns where it goes, the model and the paired cab once one is picked.
pub fn picker_window(ctx: &egui::Context, state: &mut Option<PickerState>, cat: &Catalog) -> Option<(PickerState, i64, Option<i64>)> {
    let st = state.as_mut()?;
    let enter = ctx.input(|i| i.key_pressed(egui::Key::Enter));
    let mut picked = None;
    let mut open = true;
    let categories = picker_category_list(cat);
    if st.category.is_empty() {
        st.category = categories.first().map(|c| c.0.clone()).unwrap_or_default();
    }
    egui::Window::new(if st.replacing { "Change the effect" } else { "Add a block" })
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_size([760.0, 560.0])
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("Path {}, slot {}", st.path + 1, st.position + 1)).color(muted()));
                let col = if st.free < 15.0 { bad() } else { good() };
                ui.label(RichText::new(format!("{:.0}% DSP free", st.free.max(0.0))).color(col));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Keeping the list open beside the editor needs the room.
                    if st.replacing
                        && can_pin(ui.ctx())
                        && ui.button("Pin").on_hover_text("Keep this list beside the editor, to try one effect after another").clicked()
                    {
                        st.pin_clicked = true;
                    }
                    // A visible box, and the cursor in it from the start: type to search,
                    // Enter takes the first match, Esc closes.
                    let r = theme::search_box(ui, &mut st.search, "Search effects", 210.0);
                    if !st.focused {
                        r.request_focus();
                        st.focused = true;
                    }
                    if r.changed() {
                        st.hover = None;
                    }
                });
            });
            ui.separator();
            ui.horizontal_top(|ui| {
                // Categories.
                ui.vertical(|ui| {
                    ui.set_width(170.0);
                    picker_categories(ui, st, &categories);
                });
                ui.separator();
                ui.vertical(|ui| {
                    if let Some((m, p)) = picker_list(ui, st, cat, enter, 340.0, true, &mut Vec::new()) {
                        picked = Some((st.clone(), m, p));
                    }
                });
            });
        });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        open = false;
    }
    if !open || picked.is_some() {
        *state = None;
    }
    picked
}

/// Whether there is room for the effects list beside the editor: a wide window, and not Android, where
/// the list stays a pop-up.
pub fn can_pin(ctx: &egui::Context) -> bool {
    !cfg!(target_os = "android") && ctx.screen_rect().width() >= 1250.0
}

/// What the effect list is filtered to for an FX loop (0), a send (1) or a return (2).
/// The loop numbers a Send/Return/FX Loop name mentions ("Send 3/4" -> [3, 4]).
fn loop_numbers(name: &str) -> Vec<i64> {
    name.chars().filter_map(|c| c.to_digit(10)).map(i64::from).collect()
}

pub(super) fn loop_search(kind: u8) -> String {
    match kind {
        1 => "Send".into(),
        2 => "Return".into(),
        _ => "FX Loop".into(),
    }
}

#[cfg(test)]
mod fit_tests {
    use super::*;

    #[test]
    fn issue_1_poly_sustain_over_glitch_delay_does_not_fit() {
        // A path at 48% with a Glitch Delay (6.5 of 75): 52% plus what the delay gives back is free; Poly Sustain is 40 of 75.
        let free = 52.0;
        let cost = 40.0 / DSP_BUDGET * 100.0;
        assert_eq!(pick_fit(cost, free, true, false), Fit::TooMuch);
        assert!(!Fit::TooMuch.usable());
    }

    #[test]
    fn near_full_may_not_fit_and_over_full_does_not() {
        assert_eq!(pick_fit(10.0, 50.0, false, false), Fit::Fits);
        assert_eq!(pick_fit(45.0, 50.0, false, false), Fit::Close, "95%");
        assert_eq!(pick_fit(50.0, 50.0, false, false), Fit::Close, "exactly full");
        assert_eq!(pick_fit(50.5, 50.0, false, false), Fit::TooMuch);
        assert!(Fit::Close.usable() && Fit::Fits.usable());
        assert_eq!(Fit::Close.reason(), "may not fit");
    }

    #[test]
    fn one_poly_effect_per_path() {
        assert_eq!(pick_fit(10.0, 80.0, true, true), Fit::PolyTaken);
        assert_eq!(pick_fit(10.0, 80.0, true, false), Fit::Fits);
        assert_eq!(pick_fit(10.0, 80.0, false, true), Fit::Fits, "other effects are not held back");
        assert!(!Fit::PolyTaken.usable());
        assert_eq!(Fit::PolyTaken.reason(), "one Poly effect per path");
    }

    #[test]
    fn poly_taken_looks_at_the_path() {
        let cat = Catalog::load(&crate::catalog::test_support::mini_hx_edit_dir()).unwrap();
        let poly = cat.number_of_symbol("TS_PolyThing").unwrap();
        let amp = cat.number_of_symbol("TS_TestAmp").unwrap();
        assert!(poly_taken(&cat, [amp, poly]));
        assert!(!poly_taken(&cat, [amp]));
        assert!(!poly_taken(&cat, []));
    }
}

#[cfg(test)]
mod current_tests {
    use super::*;

    fn mini() -> Catalog {
        Catalog::load(&crate::catalog::test_support::mini_hx_edit_dir()).unwrap()
    }

    #[test]
    fn the_current_effect_is_marked_only_in_the_kind_of_entry_it_is() {
        assert!(is_current(Some((5, false)), 5, None));
        assert!(is_current(Some((5, true)), 5, Some(9)));
        assert!(!is_current(Some((5, false)), 5, Some(9)), "an amp alone is not the amp+cab entry");
        assert!(!is_current(Some((5, true)), 5, None));
        assert!(!is_current(Some((5, false)), 6, None));
        assert!(!is_current(None, 5, None));
    }

    #[test]
    fn showing_the_current_opens_its_category_and_amp_or_amp_cab_list() {
        let cat = mini();
        let amp = cat.number_of_symbol("TS_TestAmp").unwrap();
        let delay = cat.number_of_symbol("TS_TestDelayStereo").unwrap();
        let mut st = PickerState { current: Some((delay, false)), search: "zzz".into(), ..Default::default() };
        picker_show_current(&mut st, &cat);
        assert_eq!((st.category.as_str(), st.sub.as_str()), ("Delay", "Stereo"));
        assert!(st.search.is_empty() && st.scroll_to_current);
        let mut st = PickerState { current: Some((amp, false)), ..Default::default() };
        picker_show_current(&mut st, &cat);
        assert_eq!(st.category, "Amp");
        let mut st = PickerState { current: Some((amp, true)), ..Default::default() };
        picker_show_current(&mut st, &cat);
        assert_eq!(st.category, "Amp+Cab");
        // Nothing marked: the list stays where it is.
        let mut st = PickerState { category: "Cab".into(), ..Default::default() };
        picker_show_current(&mut st, &cat);
        assert_eq!(st.category, "Cab");
        assert!(!st.scroll_to_current);
    }
}
