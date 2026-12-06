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
}

#[derive(Clone)]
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
}

impl Doc {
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
