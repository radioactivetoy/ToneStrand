//! The effects list pinned beside the editor: a click, or Up and Down, puts another effect in the selected
//! block, and "Back to ..." returns the one that was there first, with its knobs and assignments.

use super::*;

/// How long Up or Down must rest on an effect before it is put in, so that holding a key does not send every
/// effect on the way to the pedal.
const STEP_REST: f64 = 0.3;

/// Which block of which preset.
#[derive(Clone, PartialEq, Eq)]
struct Place {
    doc: u64,
    preset: String,
    path: i64,
    position: usize,
    hlx: Option<(String, String)>,
}

/// The preset as it was before the first effect tried in a block.
struct Original {
    place: Place,
    kind: DocKind,
    model: (i64, bool),
    /// The last effect the list put there. "Back to" is offered only while it is still the one, so a block
    /// that has since moved into this position is not written over.
    last: (i64, bool),
}

#[derive(Default)]
pub(super) struct Pinned {
    browse: editors::PickerState,
    place: Option<Place>,
    original: Option<Original>,
    /// Chosen with Up or Down and not put in yet: the effect, its cab and when.
    pending: Option<(i64, Option<i64>, f64)>,
    /// The last press was in the panel, so Up and Down step through it (elsewhere they move along the chain).
    armed: bool,
}

/// The effect after (or before) `from` in the list; the first one when `from` is not in it.
fn step(listed: &[(i64, Option<i64>)], from: Option<(i64, bool)>, down: bool) -> Option<(i64, Option<i64>)> {
    let at = listed.iter().position(|(m, p)| Some((*m, p.is_some())) == from);
    let next = match at {
        Some(i) if down => (i + 1).min(listed.len().saturating_sub(1)),
        Some(i) => i.saturating_sub(1),
        None => 0,
    };
    listed.get(next).copied()
}

impl App {
    /// Where the pinned list would put an effect: the selected block of the preset shown, if it is one.
    fn pinned_target(&self, cat: &Catalog, i: usize) -> Option<(Place, editors::PickerState)> {
        let doc = self.docs.get(i)?;
        let sel = doc.selected?;
        let mut st = match &doc.kind {
            DocKind::Device { preset, .. } => {
                preset.slots().get(sel).filter(|s| s.kind == crate::devpreset::Kind::Block)?;
                editors::change_picker_for(cat, preset, sel)?
            }
            DocKind::Hlx { json } => editors::hlx_change_picker_for(cat, json, sel)?,
        };
        st.doc_id = Some(doc.id);
        let place = Place {
            doc: doc.id,
            preset: doc.name.clone(),
            path: st.path,
            position: st.position,
            hlx: st.hlx_dsp.clone().zip(st.hlx_key.clone()),
        };
        Some((place, st))
    }

    pub(super) fn pinned_panel(&mut self, ui: &mut egui::Ui, i: usize) {
        let Some(cat) = self.catalog.clone() else { return };
        let mut unpin = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Effects").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                theme::help(
                    ui,
                    "Click an effect to put it in the selected block, or click in this list and step with Up and Down. \
                     \"Back to\" returns the effect that was there before, with its knobs and assignments.",
                );
                unpin = ui.button("Unpin").on_hover_text("Close the list; \"Change effect...\" opens it as before").clicked();
            });
        });
        if unpin {
            self.pinned = Pinned::default();
            self.settings.pin_effects = false;
            self.settings.save();
            return;
        }
        let area = ui.max_rect();
        if let Some(at) = ui.input(|x| x.pointer.any_pressed().then(|| x.pointer.interact_pos()).flatten()) {
            self.pinned.armed = area.contains(at);
        }
        let Some((place, target)) = self.pinned_target(&cat, i) else {
            self.pinned.pending = None;
            self.pinned.place = None;
            ui.label(RichText::new("Select an effect in the chain to try others in its place.").color(muted()));
            return;
        };
        let taken = self.picker_poly_taken(&cat, &target);
        let browse = &mut self.pinned.browse;
        let current = target.current;
        let moved = self.pinned.place.as_ref() != Some(&place);
        let changed = browse.current != current && self.pinned.pending.is_none();
        let kept = (browse.category.clone(), browse.sub.clone(), browse.search.clone(), browse.hover.clone());
        let scroll = browse.scroll_to_current;
        *browse = target.clone();
        (browse.category, browse.sub, browse.search, browse.hover) = kept;
        browse.scroll_to_current = scroll;
        browse.poly_taken = taken;
        browse.focused = true;
        if let Some((m, p, _)) = self.pinned.pending {
            browse.current = Some((m, p.is_some()));
        }
        if moved {
            self.pinned.pending = None;
            self.pinned.place = Some(place.clone());
            browse.current = current;
            browse.hover = None;
            editors::picker_show_current(browse, &cat);
        } else if changed {
            browse.scroll_to_current = true;
        }

        let mut back = false;
        if let Some(o) = self.pinned.original.as_ref().filter(|o| o.place == place && current == Some(o.last)) {
            let name = crate::realnames::show(&cat.model_name(o.model.0));
            back = ui
                .button(format!("Back to {name}"))
                .on_hover_text("The effect that was here first, with its knobs, footswitch and controller assignments")
                .clicked();
        }

        // Up and Down, before the chain sees them.
        let typing = ui.ctx().egui_wants_keyboard_input();
        let (up, down) = if self.pinned.armed && !typing {
            ui.input_mut(|x| {
                (x.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp), x.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown))
            })
        } else {
            (false, false)
        };
        let enter = typing && self.pinned.armed && ui.input(|x| x.key_pressed(egui::Key::Enter));
        let mut listed = Vec::new();
        let clicked = editors::picker_panel(ui, &mut self.pinned.browse, &cat, enter, &mut listed);
        if enter {
            // Not also the chain's Enter, once the search box has let go of the cursor.
            ui.input_mut(|x| x.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        }

        if back {
            self.pinned_back(&cat, i, &place);
            return;
        }
        let now = ui.input(|x| x.time);
        let mut choose = clicked;
        if up || down {
            if let Some((m, p)) = step(&listed, self.pinned.browse.current, down) {
                self.pinned.pending = Some((m, p, now + STEP_REST));
                self.pinned.browse.current = Some((m, p.is_some()));
                self.pinned.browse.scroll_to_current = true;
                self.pinned.browse.hover = None;
                ui.ctx().request_repaint();
            }
        }
        if choose.is_none() {
            match self.pinned.pending {
                Some((m, p, due)) if now >= due => choose = Some((m, p)),
                Some((.., due)) => ui.ctx().request_repaint_after(Duration::from_secs_f64(due - now)),
                None => {}
            }
        }
        let Some((model, cab)) = choose else { return };
        self.pinned.pending = None;
        if current == Some((model, cab.is_some())) {
            return;
        }
        if self.pinned.original.as_ref().is_none_or(|o| o.place != place) {
            if let (Some(doc), Some(was)) = (self.docs.get(i), current) {
                self.pinned.original = Some(Original { place: place.clone(), kind: doc.kind.clone(), model: was, last: was });
            }
        }
        if let Some(o) = &mut self.pinned.original {
            o.last = (model, cab.is_some());
        }
        self.apply_pick(&cat, target, model, cab);
    }

    /// Put the first effect back, as it was.
    fn pinned_back(&mut self, cat: &Catalog, i: usize, place: &Place) {
        let Some(original) = self.pinned.original.take_if(|o| o.place == *place) else { return };
        self.pinned.pending = None;
        let connected = self.connected.is_some();
        let mut cmd = None;
        let Some(doc) = self.docs.get_mut(i) else { return };
        let before = doc.before_edit();
        let done = match (&mut doc.kind, &original.kind) {
            (DocKind::Device { preset, origin }, DocKind::Device { preset: old, .. }) => {
                if matches!(origin, Origin::Live { .. }) && connected {
                    cmd = Some(Cmd::RestoreBlock { saved: old.encode(), path: place.path, position: place.position });
                }
                preset.restore_block(old, place.path, place.position)
            }
            (DocKind::Hlx { json }, DocKind::Hlx { json: old }) => {
                place.hlx.as_ref().is_some_and(|(dsp, key)| hlx::restore_block(json, old, dsp, key))
            }
            _ => false,
        };
        if !done {
            return;
        }
        doc.dirty = true;
        self.track_history(i, before, None);
        self.pinned.browse.current = Some(original.model);
        self.pinned.browse.scroll_to_current = true;
        self.note(LogLevel::Good, format!("{} is back", cat.model_name(original.model.0)));
        if let Some(c) = cmd {
            self.send(c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::step;

    #[test]
    fn up_and_down_walk_the_list_and_stop_at_its_ends() {
        let list = [(1, None), (2, None), (2, Some(9))];
        assert_eq!(step(&list, Some((1, false)), true), Some((2, None)));
        assert_eq!(step(&list, Some((2, false)), true), Some((2, Some(9))), "with a cab is another entry");
        assert_eq!(step(&list, Some((2, true)), true), Some((2, Some(9))));
        assert_eq!(step(&list, Some((1, false)), false), Some((1, None)));
        assert_eq!(step(&list, Some((7, false)), false), Some((1, None)), "not listed: start at the top");
        assert_eq!(step(&[], None, true), None);
    }
}
