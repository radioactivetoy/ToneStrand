//! Shared widgets: flat and card panels, section titles, help icon, segmented control, pill, search box.

use super::*;

/// Content on the page itself, as wide as the page, with no card around it (the effects list on the right is
/// like this too).
pub fn flat<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(4, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// A rounded card around some content.
pub fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(card_bg())
        .stroke(Stroke::new(1.0_f32, line()))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// The title of a page, the same on every page (Library, IRs, Settings, self-test): 22 points, bold.
pub fn page_title(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.label(egui::RichText::new(text).size(22.0).strong())
}

/// Adds a button whose stroke is set on the button itself (or none) without the hover shift. egui 0.38 takes the
/// state's own stroke width out of the button's margin, so a button whose stroke is replaced afterwards moves its
/// text by a point when the mouse is over it. With no stroke in the hovered, pressed and open states the margin is
/// the same in every state.
pub fn add_steady(ui: &mut egui::Ui, button: egui::Button<'_>) -> egui::Response {
    let w = &ui.visuals().widgets;
    let old = (w.hovered.bg_stroke, w.active.bg_stroke, w.open.bg_stroke);
    {
        let w = &mut ui.visuals_mut().widgets;
        w.hovered.bg_stroke = Stroke::NONE;
        w.active.bg_stroke = Stroke::NONE;
        w.open.bg_stroke = Stroke::NONE;
    }
    let r = ui.add(button);
    let w = &mut ui.visuals_mut().widgets;
    (w.hovered.bg_stroke, w.active.bg_stroke, w.open.bg_stroke) = old;
    r
}

/// A choice in a list or a row of chips, picked or not: the picked one has the same look as the page switch at the
/// top and the segmented controls (accent fill, `on_accent()` text), the others are plain. `ui.selectable_label` takes
/// its look from egui's text selection colours instead, which is not the same.
pub fn choice(ui: &mut egui::Ui, on: bool, text: impl Into<String>) -> egui::Response {
    let text = egui::RichText::new(text.into()).color(if on { on_accent() } else { ink() });
    add_steady(
        ui,
        egui::Button::new(text)
            .fill(if on { accent_fill() } else { Color32::TRANSPARENT })
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(7)),
    )
}

/// `ui.selectable_value` with `choice`'s look.
pub fn choice_value<V: PartialEq>(ui: &mut egui::Ui, current: &mut V, value: V, text: impl Into<String>) -> egui::Response {
    let mut r = choice(ui, *current == value, text);
    if r.clicked() && *current != value {
        *current = value;
        r.mark_changed();
    }
    r
}

/// A small section title.
pub fn section(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).small().strong().color(muted()));
}

/// A small round "?" that explains something when hovered, instead of a line of text on screen.
pub fn help(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
    let hot = resp.hovered();
    let p = ui.painter();
    let c = rect.center();
    if hot {
        p.circle_filled(c, 7.5, accent().linear_multiply(0.25));
    }
    p.circle_stroke(c, 7.0, Stroke::new(1.2_f32, if hot { accent() } else { muted().linear_multiply(0.8) }));
    p.text(
        c + egui::vec2(0.0, 0.5),
        egui::Align2::CENTER_CENTER,
        "?",
        egui::FontId::proportional(10.5),
        if hot { accent() } else { muted() },
    );
    resp.on_hover_ui(|ui| {
        ui.set_max_width(300.0);
        ui.label(text);
    })
}

/// Beside a name that goes to the pedal: how much of its limit is used ("12/16"), and, when
/// the pedal will show it differently (accents lost, odd symbols dropped, cut short), how.
pub fn name_hint(ui: &mut egui::Ui, text: &str, max: usize) {
    let n = text.chars().count();
    ui.label(egui::RichText::new(format!("{n}/{max}")).small().monospace().color(if n >= max { orange() } else { muted() }));
    let shown = crate::session::pedal_name(text, max);
    if shown != crate::session::clean(text) {
        ui.label(egui::RichText::new(format!("reads \"{shown}\" on the pedal")).small().color(muted()));
    }
}

/// A section title with a "?" beside it.
pub fn section_help(ui: &mut egui::Ui, title: &str, text: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        section(ui, title);
        help(ui, text);
    });
}

/// A row of page tabs drawn as one rounded segmented control. Returns the clicked index.
pub fn segmented(ui: &mut egui::Ui, labels: &[&str], current: usize) -> Option<usize> {
    let mut clicked = None;
    egui::Frame::new()
        .fill(panel())
        .stroke(Stroke::new(1.0_f32, line()))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(egui::Margin::same(3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (i, l) in labels.iter().enumerate() {
                    let on = i == current;
                    let text = egui::RichText::new(*l).size(14.5).strong().color(if on { on_accent() } else { muted() });
                    let b = egui::Button::new(text)
                        .fill(if on { accent_fill() } else { Color32::TRANSPARENT })
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(7))
                        .min_size(egui::vec2(78.0, 26.0));
                    if add_steady(ui, b).clicked() && !on {
                        clicked = Some(i);
                    }
                }
            });
        });
    clicked
}

/// A rounded coloured tag.
pub fn pill(ui: &mut egui::Ui, text: &str, colour: Color32) {
    pill_response(ui, text, colour);
}

/// `pill`, giving back its response (for a tooltip).
pub fn pill_response(ui: &mut egui::Ui, text: &str, colour: Color32) -> egui::Response {
    egui::Frame::new()
        .fill(colour.linear_multiply(0.18))
        .stroke(Stroke::new(1.0_f32, colour.linear_multiply(0.7)))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            let shown = if is_light() {
                Color32::from_rgb(colour.r() / 2, colour.g() / 2, colour.b() / 2)
            } else {
                Color32::from_rgb(colour.r() / 2 + 128, colour.g() / 2 + 128, colour.b() / 2 + 128)
            };
            ui.label(egui::RichText::new(text).small().strong().color(shown));
        })
        .response
}

pub fn primary_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(text).strong().color(on_accent())).fill(accent_fill()).corner_radius(CornerRadius::same(6)),
    )
}

/// A one-line search box with a visible frame (egui's own frame vanishes on this background).
pub fn search_box(ui: &mut egui::Ui, text: &mut String, hint: &str, width: f32) -> egui::Response {
    egui::Frame::new()
        .fill(bg())
        .stroke(Stroke::new(1.0_f32, line()))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(text)
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::symmetric(4, 2))
                    .align(egui::Align2::LEFT_CENTER)
                    .hint_text(hint)
                    .desired_width(width),
            )
        })
        .inner
}

/// A search box that suggests names from `vocab` while typing: the arrow keys move through them, Enter or Tab (or a
/// click) puts the one chosen in the box, Escape closes the list. The box filters as before; this only saves typing.
/// `id_salt` tells boxes apart. Names are collected by the caller, when the box is clicked into (see `suggest`).
/// Returns the box's response and whether it was just clicked into (time to refresh the names).
pub fn search_box_suggest(
    ui: &mut egui::Ui,
    id_salt: &str,
    text: &mut String,
    hint: &str,
    width: f32,
    vocab: &crate::suggest::Vocab,
) -> (egui::Response, bool) {
    let id = ui.make_persistent_id(id_salt);
    let out = egui::Frame::new()
        .fill(bg())
        .stroke(Stroke::new(1.0_f32, line()))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            egui::CompletionPopup::new(id).word_boundary(|_| false).align(egui::RectAlign::BOTTOM_START).max_height(260.0).show(
                ui,
                egui::TextEdit::singleline(text)
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::symmetric(4, 2))
                    .align(egui::Align2::LEFT_CENTER)
                    .hint_text(hint)
                    .desired_width(width),
                |q| vocab.find(q.word).into_iter().map(|it| egui::Suggestion::new(it.text.clone()).description(it.kind)).collect(),
            )
        })
        .inner;
    let resp = out.text_edit.response.response;
    // Compared with the last frame by hand: `gained_focus()` misses focus that was asked for from code.
    let had = ui.data(|d| d.get_temp::<bool>(id.with("had-focus")).unwrap_or(false));
    let has = resp.has_focus();
    let gained = has && !had;
    ui.data_mut(|d| d.insert_temp(id.with("had-focus"), has));
    (resp, gained)
}

/// A small painted folder (the font's folder symbol draws as an unclear speck).
pub fn folder_icon(ui: &mut egui::Ui, colour: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 11.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(egui::Rect::from_min_size(rect.min, egui::vec2(6.0, 4.0)), CornerRadius::same(1), colour);
    p.rect_filled(egui::Rect::from_min_max(rect.min + egui::vec2(0.0, 2.0), rect.max), CornerRadius::same(2), colour);
}

/// Make a check box or radio button readable: an outline when off, and (check box) an accent fill with a tick in
/// `on_accent()` when on. egui draws both from the generic "inactive widget" look, which here has no outline and the
/// same fill as the card behind it, so an unchecked box was nearly invisible. Only the stroke and fills are changed,
/// for one widget, then put back, so buttons are untouched.
fn with_toggle_look<R>(ui: &mut egui::Ui, on: bool, fill_on: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let before = ui.visuals().widgets.clone();
    let outline = Stroke::new(1.0_f32, muted());
    {
        let w = &mut ui.visuals_mut().widgets;
        for state in [&mut w.inactive, &mut w.hovered, &mut w.active] {
            state.bg_stroke = outline;
            if on {
                state.fg_stroke = Stroke::new(2.0_f32, if fill_on { on_accent() } else { accent_fill() });
            }
        }
        if on && fill_on {
            w.inactive.bg_fill = accent_fill();
            w.hovered.bg_fill = accent_fill();
            w.active.bg_fill = accent_fill();
        }
    }
    let r = add(ui);
    ui.visuals_mut().widgets = before;
    r
}

/// `ui.checkbox`, with a clear off and on look (see `with_toggle_look`).
pub fn checkbox(ui: &mut egui::Ui, checked: &mut bool, text: impl Into<egui::WidgetText>) -> egui::Response {
    let on = *checked;
    with_toggle_look(ui, on, true, |ui| ui.checkbox(checked, text))
}

/// `ui.radio_value`, with a clear off and on look (see `with_toggle_look`).
pub fn radio_value<V: PartialEq>(ui: &mut egui::Ui, current: &mut V, alternative: V, text: impl Into<egui::WidgetText>) -> egui::Response {
    let on = *current == alternative;
    with_toggle_look(ui, on, false, |ui| ui.radio_value(current, alternative, text))
}

/// A small button with a chevron, pointing left (`left`) or right: hides or brings back a side panel.
pub fn chevron_button(ui: &mut egui::Ui, left: bool, tip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(24.0, 22.0), egui::Sense::click());
    paint_chevron(ui, rect, left, resp.hovered());
    resp.on_hover_text(tip)
}

fn paint_chevron(ui: &egui::Ui, rect: egui::Rect, left: bool, hot: bool) {
    let p = ui.painter();
    if hot {
        p.rect_filled(rect, 5.0, accent().linear_multiply(0.2));
    }
    let c = rect.center();
    let d = if left { -1.0 } else { 1.0 };
    let col = if hot { accent() } else { muted() };
    let st = Stroke::new(1.8_f32, col);
    p.line_segment([c + egui::vec2(-3.0 * d, -5.0), c + egui::vec2(3.0 * d, 0.0)], st);
    p.line_segment([c + egui::vec2(3.0 * d, 0.0), c + egui::vec2(-3.0 * d, 5.0)], st);
}

/// The slim strip at the left edge of the window that brings a hidden preset list back (the whole strip is the
/// button, so it is easy to hit; a finger gets a wider one).
pub fn list_tab(ui: &mut egui::Ui, touch: bool) -> egui::Response {
    let w = if touch { 36.0 } else { 24.0 };
    egui::Panel::left("list-rail")
        .resizable(false)
        .exact_size(w)
        .frame(egui::Frame::new().fill(panel()).stroke(Stroke::new(1.0_f32, line())))
        .show(ui, |ui| {
            let rect = ui.available_rect_before_wrap();
            let resp = ui.interact(rect, ui.scope_id().with("rail"), egui::Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(rect, 0.0, accent().linear_multiply(0.12));
            }
            let chev = egui::Rect::from_center_size(egui::pos2(rect.center().x, rect.top() + 24.0), egui::vec2(24.0, 22.0));
            paint_chevron(ui, chev, false, resp.hovered());
            resp.on_hover_text("Show the preset list")
        })
        .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where a `choice`'s text and box are drawn, with the mouse over it or away.
    fn drawn(hover: bool, steady: bool) -> (egui::Pos2, egui::Rect) {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut seen = None;
        let mut last = None;
        for i in 0..3 {
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 200.0))),
                time: Some(f64::from(i) * 0.1),
                ..Default::default()
            };
            if hover {
                raw.events.push(egui::Event::PointerMoved(egui::pos2(30.0, 28.0)));
            }
            let mut rect = egui::Rect::NOTHING;
            let mut out = ctx.run_ui(raw, |ui| {
                ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                    ui.spacing_mut().button_padding = egui::vec2(10.0, 7.0);
                    ui.add_space(10.0);
                    rect = if steady {
                        choice(ui, false, "Editor").rect
                    } else {
                        ui.add(egui::Button::new("Editor").fill(Color32::TRANSPARENT).stroke(Stroke::NONE)).rect
                    };
                });
            });
            out.textures_delta.clear();
            for s in &out.shapes {
                if let egui::epaint::Shape::Text(t) = &s.shape {
                    if t.galley.text() == "Editor" {
                        seen = Some(t.pos);
                    }
                }
            }
            last = Some(rect);
        }
        (seen.expect("the text was drawn"), last.unwrap())
    }

    #[test]
    fn a_choice_does_not_move_when_hovered() {
        assert_eq!(drawn(false, true), drawn(true, true), "text and box stay put under the mouse");
    }
}
