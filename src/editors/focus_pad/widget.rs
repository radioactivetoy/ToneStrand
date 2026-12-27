//! The widget itself: one frame of the pad, its tone name and its buttons.

use std::sync::atomic::Ordering;

use eframe::egui::{self, Align2, CornerRadius, FontId, RichText, Sense, Stroke, Vec2};
use tonestrand_core::focus::{self, FocusModel, Kind as FocusKind, RegionKey};

use crate::device::Cmd;
use crate::theme::{self, *};

use super::geometry::{inner_rect, nearest_tone, Look};
use super::input::{decide, Gesture, Input, GESTURE_ACTIVE, GESTURE_START};
use super::paint::paint_pad;
use super::send::{should_flush, take_flush, worth_sending, FLUSH_STEP, SEND_SWITCHES_WHILE_DRAGGING};
use super::state::{shown, PadState, Shown, Step};
use super::target::PadTarget;
use super::values::{apply_at, focus_values, relocate, same_vals, to_value, write_values};

/// For pictures only: `TONESTRAND_FOCUS_AT=x,y` puts the puck there and applies it on a block's first frame.
fn preview_at() -> Option<(f64, f64)> {
    let v = std::env::var("TONESTRAND_FOCUS_AT").ok()?;
    let (x, y) = v.split_once(',')?;
    Some((x.trim().parse::<f64>().ok()?.clamp(-1.0, 1.0), y.trim().parse::<f64>().ok()?.clamp(-1.0, 1.0)))
}

/// For pictures only: `TONESTRAND_FOCUS_GHOST=x,y` writes the values at that point into the block as if the preset had been saved
/// from the pad: no gesture, no undo step.
fn ghost_at() -> Option<(f64, f64)> {
    let v = std::env::var("TONESTRAND_FOCUS_GHOST").ok()?;
    let (x, y) = v.split_once(',')?;
    Some((x.trim().parse::<f64>().ok()?.clamp(-1.0, 1.0), y.trim().parse::<f64>().ok()?.clamp(-1.0, 1.0)))
}

/// The pad, its tone name and its buttons. Writes into the block (so the knobs drawn after it show the change in the same frame)
/// and, on the live preset, sends the changed parameters in paced batches. Nothing is written until the person clicks or drags on
/// the pad or presses a button.
#[allow(clippy::too_many_arguments)]
pub fn focus_pad(
    ui: &mut egui::Ui,
    t: &mut dyn PadTarget,
    id: egui::Id,
    live: bool,
    cmds: &mut Vec<Cmd>,
    dirty: &mut bool,
    symbol: &str,
    model: &FocusModel,
    size: Vec2,
) {
    let look = Look::new(theme::touch());
    let mut st: PadState = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let mut input = Input::default();
    let mut preview = None;
    if !st.started {
        st.started = true;
        // Pictures only (environment variables): a puck placed on the first frame, or values written as if saved from the pad.
        preview = preview_at();
        if let Some((x, y)) = ghost_at().filter(|_| preview.is_none()) {
            let cur = t.values();
            for (index, fv) in model.evaluate(x, y) {
                if let Some(old) = cur.get(index) {
                    t.set(index, to_value(old, fv));
                }
            }
        }
    }
    relocate(&mut st, model, &t.values());

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let inner = inner_rect(rect, look.inset);
        if resp.dragged() {
            input.dragging = resp.interact_pointer_pos();
            GESTURE_ACTIVE.store(true, Ordering::Relaxed);
        } else if resp.clicked() {
            input.clicked = resp.interact_pointer_pos();
        }
        input.drag_stopped = resp.drag_stopped();
        if resp.drag_started() {
            GESTURE_START.store(true, Ordering::Relaxed);
        }
        if resp.dragged() || resp.is_pointer_button_down_on() {
            ui.ctx().request_repaint();
        }

        // The caption (the centre tone's name), the readout, then the buttons (their gestures count this frame too).
        let (crect, _) = ui.allocate_exact_size(Vec2::new(size.x, look.row_h), Sense::hover());
        let (srect, _) = ui.allocate_exact_size(Vec2::new(size.x, look.row_h), Sense::hover());
        let now_vals = focus_values(model, &t.values());
        ui.horizontal(|ui| {
            let button = |ui: &mut egui::Ui, text: &str, enabled: bool| {
                ui.add_enabled_ui(enabled, |ui| {
                    crate::theme::add_steady(
                        ui,
                        egui::Button::new(RichText::new(text).color(ink()))
                            .min_size(Vec2::new(48.0, look.button_h))
                            .corner_radius(CornerRadius::same(6))
                            .fill(card_hi())
                            .stroke(Stroke::new(1.0_f32, line())),
                    )
                })
                .inner
                .clicked()
            };
            input.centre = button(ui, "Centre", true);
            input.revert = button(ui, "Revert", !st.originals.is_empty() && !same_vals(&st.originals, &now_vals));
            if live {
                input.undo = button(ui, "Undo", !st.history.undo.is_empty());
                input.redo = button(ui, "Redo", !st.history.redo.is_empty());
            }
        });
        let mut gesture = decide(input, inner, look.snap);
        if let Some((x, y)) = preview {
            gesture = Some(Gesture::Jump(x, y));
        }
        if matches!(gesture, Some(Gesture::Jump(..) | Gesture::Revert | Gesture::Undo | Gesture::Redo)) {
            GESTURE_START.store(true, Ordering::Relaxed);
        }

        let mut ended = false;
        match gesture {
            Some(Gesture::Move(x, y)) => {
                if st.drag_before.is_none() {
                    st.last_sent.clear();
                    st.drag_before = Some(now_vals.clone());
                }
                apply_at(t, &mut st, model, live, dirty, x, y);
            }
            Some(Gesture::Jump(x, y)) => {
                apply_at(t, &mut st, model, live, dirty, x, y);
                let after = focus_values(model, &t.values());
                st.history.push(Step { before: now_vals.clone(), after });
                ended = true;
            }
            Some(Gesture::Revert) => {
                let originals = st.originals.clone();
                write_values(t, &mut st, live, dirty, originals);
                let after = focus_values(model, &t.values());
                st.history.push(Step { before: now_vals.clone(), after });
                st.solid = false;
                st.seen.clear();
                ended = true;
            }
            Some(Gesture::Undo) => {
                if let Some(v) = st.history.undo() {
                    write_values(t, &mut st, live, dirty, v);
                }
                st.solid = false;
                st.seen.clear();
                ended = true;
            }
            Some(Gesture::Redo) => {
                if let Some(v) = st.history.redo() {
                    write_values(t, &mut st, live, dirty, v);
                }
                st.solid = false;
                st.seen.clear();
                ended = true;
            }
            Some(Gesture::Release) => ended = true,
            None => {}
        }
        // A drag is one step: from where it began to where it ended.
        if matches!(gesture, Some(Gesture::Release)) || (st.drag_before.is_some() && !resp.dragged()) {
            if let Some(before) = st.drag_before.take() {
                let after = focus_values(model, &t.values());
                st.history.push(Step { before, after });
            }
        }
        relocate(&mut st, model, &t.values());

        // Before any value goes out: the knobs that are now on snapshots.
        if !st.assign.is_empty() {
            let indices = std::mem::take(&mut st.assign);
            if live {
                cmds.extend(t.snapshots_command(indices));
            }
        }

        // Live sending: newest value per parameter, at most every FLUSH_STEP while dragging, everything at the end.
        if live && !st.pending.is_empty() {
            let now = ui.ctx().input(|i| i.time);
            if should_flush(st.last_flush, now, ended) {
                let deferred = |i: usize| model.params.iter().any(|p| p.index == i && (p.quantize || p.kind == FocusKind::Bool));
                for (index, value) in take_flush(&mut st.pending, deferred, ended || SEND_SWITCHES_WHILE_DRAGGING) {
                    let range =
                        model.params.iter().find(|p| p.index == index).map_or(1.0, |p| if p.max > p.min { p.max - p.min } else { 1.0 });
                    if worth_sending(st.last_sent.get(&index), &value, range, ended) {
                        st.last_sent.insert(index, value.clone());
                        cmds.extend(t.command(index, value));
                    } else {
                        // Not worth a round trip yet: keep it for the next flush (and the end of the gesture sends it).
                        st.pending.insert(index, value);
                    }
                }
                st.last_flush = Some(now);
            }
            if !st.pending.is_empty() {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(FLUSH_STEP));
            }
        }

        let what = shown(st.solid, st.pos, st.located);
        paint_pad(ui, rect, inner, model, symbol, what, look);
        let dominant = |x: f64, y: f64| {
            let k = nearest_tone(x, y);
            let share = focus::weights(x, y)[RegionKey::ALL.iter().position(|r| *r == k).unwrap_or(0)] * 100.0;
            (model.region_name(k).to_owned(), share)
        };
        let (text, col) = match what {
            Shown::Solid(x, y) => {
                let (n, share) = dominant(x, y);
                (format!("{n}  {share:.0}%"), ink())
            }
            Shown::Ghost(x, y) => {
                let (n, share) = dominant(x, y);
                (format!("On the pad: {n} {share:.0}%"), muted())
            }
            Shown::Hand(x, y) => (format!("Set by hand: closest tone {}", model.region_name(nearest_tone(x, y))), muted()),
            Shown::Nothing => ("Drag to change the character".to_owned(), muted()),
        };
        ui.painter().text(srect.left_center(), Align2::LEFT_CENTER, text, FontId::proportional(look.text), col);
        // "Centre: <name>", the name in the accent colour while the centre is the leading tone.
        let centre_leads = matches!(what, Shown::Solid(x, y) | Shown::Ghost(x, y) if nearest_tone(x, y) == RegionKey::Origin);
        let font = FontId::proportional(look.text);
        let head = ui.painter().layout_no_wrap("Centre: ".to_owned(), font.clone(), muted());
        let name = ui.painter().layout_no_wrap(
            model.region_name(RegionKey::Origin).to_owned(),
            font,
            if centre_leads { accent() } else { muted() },
        );
        let at = crect.left_center() - Vec2::new(0.0, head.size().y / 2.0);
        let name_at = at + Vec2::new(head.size().x, 0.0);
        ui.painter().galley(at, head, muted());
        ui.painter().galley(name_at, name, muted());
    });
    ui.data_mut(|d| d.insert_temp(id, st));
}
