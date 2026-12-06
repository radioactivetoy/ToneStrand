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
        Doc {
            id: 1,
            title: String::new(),
            name: String::new(),
            path: None,
            kind: DocKind::Hlx { json },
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

    #[test]
    fn same_json_sees_a_change_of_key_order() {
        let a: serde_json::Value = serde_json::from_str(r#"{"x":1,"y":2}"#).unwrap();
        let b: serde_json::Value = serde_json::from_str(r#"{"y":2,"x":1}"#).unwrap();
        assert!(same_json(&a, &a.clone()));
        assert_eq!(a, b, "plain == ignores the order");
        assert!(!same_json(&a, &b));
    }
}
