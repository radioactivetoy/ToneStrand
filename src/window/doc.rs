//! A tab's document (DocKind, Origin, Doc) and what a close question is about.

use super::*;

// ----------------------------------------------------------------- documents ---

#[derive(Clone)]
pub(super) enum DocKind {
    /// A JSON preset file on this computer.
    Hlx { json: serde_json::Value },
    /// The pedal's own document: from a slot, the loaded preset, or a file.
    Device { preset: DevicePreset, origin: Origin },
}

impl DocKind {
    /// The open preset as the trait both kinds share (saving, tempo, path meters).
    pub(super) fn doc(&self) -> &dyn editors::PresetDoc {
        match self {
            DocKind::Hlx { json } => json,
            DocKind::Device { preset, .. } => preset,
        }
    }

    pub(super) fn doc_mut(&mut self) -> &mut dyn editors::PresetDoc {
        match self {
            DocKind::Hlx { json } => json,
            DocKind::Device { preset, .. } => preset,
        }
    }

    /// Exactly the same document (a .hlx also in key order, a pedal document byte for byte, and its origin).
    pub(super) fn same_as(&self, other: &DocKind) -> bool {
        match (self, other) {
            (DocKind::Hlx { json: a }, DocKind::Hlx { json: b }) => same_json(a, b),
            (DocKind::Device { preset: a, origin: x }, DocKind::Device { preset: b, origin: y }) => x == y && a.same_as(b),
            _ => false,
        }
    }
}

/// Equal values with the same key order in every object (`==` on a JSON object ignores the order).
fn same_json(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    use serde_json::Value::{Array, Object};
    match (a, b) {
        (Object(x), Object(y)) => x.len() == y.len() && x.iter().zip(y).all(|((k1, v1), (k2, v2))| k1 == k2 && same_json(v1, v2)),
        (Array(x), Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(v1, v2)| same_json(v1, v2)),
        _ => a == b,
    }
}

#[derive(Clone, PartialEq)]
pub(super) enum Origin {
    Live { setlist: i64, index: i64 },
    Slot { setlist: i64, index: i64 },
    File,
}

/// A tab's number that stays the same while other tabs open and close.
pub(super) fn next_doc_id() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// What changing the unit converted, for "Undo" (see `App::set_unit`).
pub(super) struct UnitUndo {
    pub(super) unit: i64,
    pub(super) docs: Vec<SavedDoc>,
}

/// A converted tab as it was: id, path, selection, unsaved mark, content.
pub(super) type SavedDoc = (u64, Option<PathBuf>, Option<usize>, bool, DocKind);

pub(super) struct Doc {
    pub(super) id: u64,
    pub(super) title: String,
    /// The preset's name on the pedal, for device documents.
    pub(super) name: String,
    pub(super) path: Option<PathBuf>,
    pub(super) kind: DocKind,
    pub(super) dirty: bool,
    pub(super) selected: Option<usize>,
    pub(super) example: bool,
    /// Earlier states, for undo (newest last), and undone ones, for redo.
    pub(super) undo: Vec<DocKind>,
    pub(super) redo: Vec<DocKind>,
    /// When the last edit happened, to group a drag into one step.
    pub(super) last_edit: Option<Instant>,
    /// A copy of `kind` kept between frames, so "what it was before this frame's edits" costs no deep clone on a
    /// frame without edits (see `before_edit`).
    pub(super) snap: Option<Arc<DocKind>>,
}

impl Doc {
    /// A new tab holding `kind`, with no history and nothing selected. The place where a tab's fields are listed: the callers
    /// say only what differs.
    pub(super) fn new(title: impl Into<String>, name: impl Into<String>, path: Option<PathBuf>, kind: DocKind, dirty: bool) -> Doc {
        Doc {
            id: next_doc_id(),
            title: title.into(),
            name: name.into(),
            path,
            kind,
            dirty,
            selected: None,
            example: false,
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: None,
            snap: None,
        }
    }

    /// The preset as it is now, for undo: the copy kept from an earlier frame when it is still exactly the same,
    /// else a fresh one (kept for the next call). Costs a comparison, not a clone, on a frame with no edits.
    pub(super) fn before_edit(&mut self) -> Arc<DocKind> {
        if let Some(s) = &self.snap {
            if s.same_as(&self.kind) {
                return s.clone();
            }
        }
        let fresh = Arc::new(self.kind.clone());
        self.snap = Some(fresh.clone());
        fresh
    }

    /// After undo or redo the file may hold fewer blocks than the picked block's number: pick the last one then
    /// (the markers for splits, merges and jacks are far above any block number and are left as they are).
    fn keep_selection_in_range(&mut self) {
        if let (DocKind::Hlx { json }, Some(sel)) = (&self.kind, self.selected) {
            let n = crate::hlx::blocks(json).len();
            if sel < 10_000 && sel >= n {
                self.selected = n.checked_sub(1);
            }
        }
    }

    /// The decision part of `App::track_history`: `before` is the preset as it was before this frame's edits,
    /// `history` asks to undo (true) or redo (false). `gesture_active` says a Focus pad gesture is going on;
    /// `start_pending` asks whether a new one has just begun, and `started` is called when this edit takes it.
    pub(super) fn track_history(
        &mut self,
        before: Arc<DocKind>,
        history: Option<bool>,
        gesture_active: bool,
        start_pending: impl FnOnce() -> bool,
        started: impl FnOnce(),
    ) {
        if self.is_live() {
            self.undo.clear();
            self.redo.clear();
            return;
        }
        match history {
            Some(true) => {
                if let Some(prev) = self.undo.pop() {
                    self.redo.push(std::mem::replace(&mut self.kind, prev));
                    self.dirty = true;
                    self.last_edit = None;
                    self.keep_selection_in_range();
                }
                return;
            }
            Some(false) => {
                if let Some(next) = self.redo.pop() {
                    self.undo.push(std::mem::replace(&mut self.kind, next));
                    self.dirty = true;
                    self.last_edit = None;
                    self.keep_selection_in_range();
                }
                return;
            }
            None => {}
        }
        let changed = match (&*before, &self.kind) {
            (DocKind::Hlx { json: a }, DocKind::Hlx { json: b }) => a != b,
            (DocKind::Device { preset: a, .. }, DocKind::Device { preset: b, .. }) => !a.same_as(b),
            _ => true,
        };
        if !changed {
            return;
        }
        // A Focus pad gesture is one step however long it takes (a slow drag must not be split by the pause timer), and a
        // new gesture is always a new step.
        let new_step = if start_pending() {
            started();
            true
        } else if gesture_active {
            false
        } else {
            self.last_edit.is_none_or(|t| t.elapsed() > Duration::from_millis(700))
        };
        if new_step {
            self.undo.push((*before).clone());
            if self.undo.len() > 100 {
                self.undo.drain(..1);
            }
            self.redo.clear();
        }
        self.last_edit = Some(Instant::now());
    }

    pub(super) fn is_live(&self) -> bool {
        matches!(self.kind, DocKind::Device { origin: Origin::Live { .. }, .. })
    }

    /// Closing it would lose edits. A live preset's edits are already on the pedal (its
    /// edit buffer), so closing its tab loses nothing.
    pub(super) fn needs_save(&self) -> bool {
        self.dirty && !self.is_live()
    }
}

/// What is waiting for "save your changes?" to be answered.
pub(super) enum CloseAsk {
    /// A tab, by its `Doc::id`.
    Tab(u64),
    Quit,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hlx_doc(json: serde_json::Value) -> Doc {
        Doc { id: 1, ..Doc::new(String::new(), String::new(), None, DocKind::Hlx { json }, false) }
    }

    #[test]
    fn before_edit_reuses_its_copy_until_the_preset_changes() {
        let mut d = hlx_doc(serde_json::json!({"a": 1, "b": [1, 2]}));
        let first = d.before_edit();
        assert!(Arc::ptr_eq(&first, &d.before_edit()), "no edit: the same copy, no new clone");
        if let DocKind::Hlx { json } = &mut d.kind {
            json["a"] = serde_json::json!(2);
        }
        let second = d.before_edit();
        assert!(!Arc::ptr_eq(&first, &second));
        assert!(second.same_as(&d.kind), "the new copy is the preset as it is now");
        assert!(!first.same_as(&d.kind));
    }

    fn set_a(d: &mut Doc, v: i64) {
        if let DocKind::Hlx { json } = &mut d.kind {
            json["a"] = serde_json::json!(v);
        }
    }

    fn a_of(d: &Doc) -> i64 {
        match &d.kind {
            DocKind::Hlx { json } => json["a"].as_i64().unwrap(),
            _ => unreachable!(),
        }
    }

    /// One frame: take the "before" copy, let the edit happen, track it (no Focus gesture).
    fn frame(d: &mut Doc, edit: Option<i64>, history: Option<bool>) {
        let before = d.before_edit();
        if let Some(v) = edit {
            set_a(d, v);
        }
        d.track_history(before, history, false, || false, || {});
    }

    fn pause(d: &mut Doc) {
        d.last_edit = Instant::now().checked_sub(Duration::from_secs(2));
    }

    #[test]
    fn history_no_change_pushes_no_step() {
        let mut d = hlx_doc(serde_json::json!({"a": 1}));
        frame(&mut d, None, None);
        assert!(d.undo.is_empty() && d.last_edit.is_none());
    }

    #[test]
    fn history_an_edit_pushes_one_step_and_clears_redo() {
        let mut d = hlx_doc(serde_json::json!({"a": 1}));
        d.redo.push(DocKind::Hlx { json: serde_json::json!({"a": 9}) });
        frame(&mut d, Some(2), None);
        assert_eq!(d.undo.len(), 1);
        assert!(d.redo.is_empty());
        assert!(d.undo[0].same_as(&DocKind::Hlx { json: serde_json::json!({"a": 1}) }), "the step is the state before the edit");
        assert!(d.last_edit.is_some());
    }

    #[test]
    fn history_rapid_edits_coalesce_and_a_pause_starts_a_new_step() {
        let mut d = hlx_doc(serde_json::json!({"a": 1}));
        frame(&mut d, Some(2), None);
        frame(&mut d, Some(3), None);
        frame(&mut d, Some(4), None);
        assert_eq!(d.undo.len(), 1, "a drag is one step");
        pause(&mut d);
        frame(&mut d, Some(5), None);
        assert_eq!(d.undo.len(), 2);
        assert!(d.undo[1].same_as(&DocKind::Hlx { json: serde_json::json!({"a": 4}) }));
    }

    #[test]
    fn history_focus_gesture_is_one_step_however_long() {
        let mut d = hlx_doc(serde_json::json!({"a": 1}));
        let before = d.before_edit();
        set_a(&mut d, 2);
        let mut started = false;
        d.track_history(before, None, true, || true, || started = true);
        assert!(started && d.undo.len() == 1);
        pause(&mut d);
        let before = d.before_edit();
        set_a(&mut d, 3);
        d.track_history(before, None, true, || false, || panic!("not a new gesture"));
        assert_eq!(d.undo.len(), 1, "the pause timer does not split a gesture");
    }

    #[test]
    fn history_undo_then_redo_round_trip() {
        let mut d = hlx_doc(serde_json::json!({"a": 1}));
        frame(&mut d, Some(2), None);
        pause(&mut d);
        frame(&mut d, Some(3), None);
        assert_eq!(d.undo.len(), 2);
        frame(&mut d, None, Some(true));
        assert_eq!(a_of(&d), 2);
        assert!(d.dirty && d.last_edit.is_none());
        frame(&mut d, None, Some(true));
        assert_eq!(a_of(&d), 1);
        frame(&mut d, None, Some(true));
        assert_eq!(a_of(&d), 1, "nothing left to undo");
        frame(&mut d, None, Some(false));
        frame(&mut d, None, Some(false));
        assert_eq!(a_of(&d), 3);
        assert!(d.redo.is_empty() && d.undo.len() == 2);
        // A new edit after an undo drops the redo steps.
        frame(&mut d, None, Some(true));
        assert_eq!(d.redo.len(), 1);
        frame(&mut d, Some(7), None);
        assert!(d.redo.is_empty());
    }

    #[test]
    fn history_keeps_at_most_100_steps() {
        let mut d = hlx_doc(serde_json::json!({"a": 0}));
        for v in 1..=105 {
            pause(&mut d);
            frame(&mut d, Some(v), None);
        }
        assert_eq!(d.undo.len(), 100);
    }

    #[test]
    fn same_json_sees_a_change_of_key_order() {
        let a: serde_json::Value = serde_json::from_str(r#"{"x":1,"y":2}"#).unwrap();
        let b: serde_json::Value = serde_json::from_str(r#"{"y":2,"x":1}"#).unwrap();
        assert!(same_json(&a, &a.clone()));
        assert_eq!(a, b, "plain == ignores the order");
        assert!(!same_json(&a, &b));
    }
}
