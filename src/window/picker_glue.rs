//! The effect picker's result applied to a document.

use super::*;

impl App {
    /// Put the effect picked in the "Add a block" window into the open preset.
    /// On a live preset it also goes to the pedal at once.
    /// Whether the path the effect picker fills already has a Poly effect, not counting the block it replaces.
    pub(super) fn picker_poly_taken(&self, cat: &Catalog, st: &editors::PickerState) -> bool {
        let Some(doc) = pick_target(&self.docs, st).map(|i| &self.docs[i]) else { return false };
        match &doc.kind {
            DocKind::Device { preset, .. } => editors::poly_taken(
                cat,
                preset
                    .slots()
                    .into_iter()
                    .filter(|s| s.path == st.path && s.kind == crate::devpreset::Kind::Block)
                    .filter(|s| !(st.replacing && s.position == st.position))
                    .flat_map(|s| s.model.into_iter().chain(s.paired)),
            ),
            DocKind::Hlx { json } => {
                let Some(dsp) = st.hlx_dsp.as_deref() else { return false };
                editors::poly_taken(
                    cat,
                    hlx::blocks(json)
                        .into_iter()
                        .filter(|b| b.dsp == dsp && st.hlx_key.as_deref() != Some(b.key.as_str()))
                        .filter_map(|b| cat.number_for_hlx(&b.model, false)),
                )
            }
        }
    }

    /// For a picture (`TONESTRAND_PICK`): once the effects list is there, open the picker on the selected block of the
    /// open pedal preset, searching for the given text.
    pub(super) fn open_picture_pick(&mut self) {
        let (Some(cat), Some(search)) = (self.catalog.clone(), self.picture_pick.clone()) else { return };
        let Some(doc) = self.docs.get(self.active.min(self.docs.len().saturating_sub(1))) else { return };
        let id = doc.id;
        if let (DocKind::Device { preset, .. }, Some(sel)) = (&doc.kind, doc.selected) {
            self.picker = editors::change_picker_for(&cat, preset, sel).map(|mut st| {
                st.search = search;
                st.doc_id = Some(id);
                st
            });
        }
        self.picture_pick = None;
    }

    pub(super) fn apply_pick(&mut self, cat: &Catalog, st: editors::PickerState, model: i64, cab: Option<i64>) {
        let connected = self.connected.is_some();
        // The pick goes to the document the picker was opened for; if that tab is gone, it is dropped.
        let Some(i) = pick_target(&self.docs, &st) else {
            self.note(LogLevel::Info, "The effect was not placed: the preset it was picked for is no longer open");
            return;
        };
        let mut cmd = None;
        let doc = &mut self.docs[i];
        let before = doc.before_edit();
        match &mut doc.kind {
            DocKind::Device { preset, origin } => {
                let other = preset.slots().into_iter().any(|s| s.path == st.path && s.position == st.position && s.model != Some(model));
                if matches!(origin, Origin::Live { .. }) && connected {
                    let old = preset.slots().into_iter().find(|s| s.path == st.path && s.position == st.position);
                    let old_looper = old.as_ref().and_then(|s| s.model).is_some_and(|m| cat.kind_code(m) == 22);
                    let new_looper = cat.kind_code(model) == 22;
                    let same_pairing = old.as_ref().is_some_and(|s| s.paired.is_some() == cab.is_some());
                    cmd = Some(if st.replacing && same_pairing && !old_looper && !new_looper {
                        Cmd::SetModel { block: st.block, model, paired: cab }
                    } else if st.replacing {
                        Cmd::ReplaceBlock { block: st.block, slot: crate::devpreset::block_slot(cat, model, cab, true, false) }
                    } else {
                        Cmd::AddBlock { block: st.block, body: crate::devpreset::block_slot(cat, model, cab, true, false) }
                    });
                }
                if st.replacing && other {
                    preset.drop_knob_controllers(st.block);
                }
                preset.place_model(cat, st.path, st.position, model, cab);
                doc.selected = Some(st.slot);
            }
            DocKind::Hlx { json } => {
                let Some(dsp) = st.hlx_dsp.clone() else { return };
                let Some((hlx_model, stereo)) = cat.hlx_model(model) else { return };
                let params = cat.default_values(model);
                let cab_model = cab.and_then(|c| cat.hlx_model(c).map(|(m, _)| (m, cat.default_values(c))));
                let cab_ref = cab_model.as_ref().map(|(m, p)| (m.as_str(), p.as_slice()));
                if let Some(old) = st.hlx_key.as_deref() {
                    let was = json.pointer(&format!("/data/tone/{dsp}/{old}/@model")).and_then(|v| v.as_str());
                    if was.is_some_and(|w| w != hlx_model) {
                        hlx::drop_knob_controllers(json, &dsp, old);
                    }
                }
                if let Some(key) = hlx::place_model(
                    json,
                    &dsp,
                    st.path,
                    st.position as i64,
                    st.hlx_key.as_deref(),
                    &hlx::NewModel { model: &hlx_model, stereo, params: &params, cab: cab_ref },
                ) {
                    // Select the new block in the chain.
                    let shown: Vec<hlx::HlxBlock> = hlx::blocks(json);
                    doc.selected = shown.iter().filter(|b| !b.key.starts_with("cab")).position(|b| b.dsp == dsp && b.key == key);
                }
            }
        }
        doc.dirty = true;
        self.track_history(i, before, None);
        self.note(LogLevel::Good, format!("{} placed", cat.model_name(model)));
        if let Some(c) = cmd {
            self.send(c);
        }
    }
}

/// The tab an effect picked in the picker belongs to: the one it was opened for, if it is still open.
fn pick_target(docs: &[Doc], st: &editors::PickerState) -> Option<usize> {
    picks::doc_index(docs, st.doc_id?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> Doc {
        Doc {
            id: next_doc_id(),
            title: String::new(),
            name: String::new(),
            path: None,
            kind: DocKind::Hlx { json: crate::hlx::blank_for("x", 0) },
            dirty: false,
            selected: None,
            example: false,
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: None,
            snap: None,
        }
    }

    #[test]
    fn a_pick_goes_to_the_tab_it_was_opened_for_or_nowhere() {
        let mut docs = vec![doc(), doc(), doc()];
        let st = editors::PickerState { doc_id: Some(docs[2].id), ..Default::default() };
        assert_eq!(pick_target(&docs, &st), Some(2));
        // Another tab closes: the same document is found where it moved to.
        docs.remove(0);
        assert_eq!(pick_target(&docs, &st), Some(1));
        // Its own tab closes: the pick has no target, whatever tab is active.
        docs.remove(1);
        assert_eq!(pick_target(&docs, &st), None);
        // A picker that was never tied to a document is not applied anywhere.
        assert_eq!(pick_target(&docs, &editors::PickerState::default()), None);
    }
}
