use super::*;
use crate::msgpack::Value;
use std::path::PathBuf;

#[derive(Clone)]
pub enum Target {
    Usb { pid: u16 },
    Box { host: String, token: String, label: String },
}

pub enum Cmd {
    Refresh,
    Presets(i64),
    Select(i64, i64),
    FetchSlot {
        setlist: i64,
        index: i64,
        purpose: Purpose,
    },
    /// `backup`: the folder the slot is kept in before it is written over.
    WriteSlot {
        setlist: i64,
        index: i64,
        name: String,
        doc: Vec<u8>,
        backup: PathBuf,
    },
    /// Copy, move or swap two preset slots (each slot that changes is backed up first).
    SlotOp {
        setlist: i64,
        from: i64,
        to: i64,
        op: SlotOp,
        backup: PathBuf,
    },
    Rename {
        setlist: i64,
        index: i64,
        name: String,
    },
    Clear {
        setlist: i64,
        index: i64,
        /// Where what the slot holds is kept first.
        backup: PathBuf,
    },
    /// Save the loaded preset into its slot. `backup`: the folder the slot's stored preset is kept in first.
    SaveCurrent {
        setlist: i64,
        index: i64,
        name: String,
        backup: PathBuf,
    },
    SetParam {
        block: i64,
        path: i64,
        index: i64,
        value: Value,
    },
    /// A value the pedal keeps after the parameters it can address one by one (a single cab's Mic, a delay's Trails): it refuses
    /// a parameter change for it ("no such block or setting"), so the document is read, changed and written back.
    SetHidden {
        block: i64,
        cab: bool,
        index: i64,
        value: Value,
    },
    SetEnabled {
        block: i64,
        enabled: bool,
    },
    SetModel {
        block: i64,
        model: i64,
        paired: Option<i64>,
    },
    ReplaceBlock {
        block: i64,
        slot: Value,
    },
    ClearBlock {
        block: i64,
    },
    AddBlock {
        block: i64,
        body: Value,
    },
    MoveBlock {
        from: i64,
        to: i64,
    },
    MoveSplit {
        block: i64,
    },
    MoveJoin {
        block: i64,
    },
    SetRoute {
        block: i64,
        input: bool,
        value: i64,
    },
    Snapshot(i64),
    RenameSnapshot {
        index: i64,
        name: String,
    },
    /// Change a whole-number preset setting of the loaded preset (guitar impedance 30, guitar pad 134): the
    /// pedal's current document with that setting changed is written back to its edit buffer (not saved to a slot).
    SetSetting {
        field: i64,
        value: i64,
    },
    /// Set a Command Center slot of the loaded preset: the pedal's current document with that slot
    /// changed is written back to its edit buffer (not saved to a slot).
    SetCommand {
        slot: usize,
        id: i64,
        args: Vec<i64>,
    },
    /// Change a command's values in one snapshot of the loaded preset (the other snapshots keep theirs).
    SetCommandValues {
        snapshot: usize,
        slot: usize,
        args: Vec<i64>,
    },
    /// Make a Command Center footswitch momentary or latching on the loaded preset.
    SetMomentary {
        slot: usize,
        momentary: bool,
    },
    /// Make a snapshot of the loaded preset the same as another (the pedal's own copy and paste).
    /// Lay out the loaded preset's controller table and the snapshots' values again when the pedal cannot recall them right (the preset
    /// is only changed on the pedal, not saved).
    RepairTable,
    CopySnapshot {
        from: i64,
        to: i64,
        /// The destination's name, kept.
        keep_name: String,
    },
    Backup {
        setlist: i64,
        count: usize,
        folder: std::path::PathBuf,
        names: Vec<String>,
    },
    /// Save every setlist's presets and all User IRs into a new folder inside `folder`.
    FullBackup {
        folder: std::path::PathBuf,
    },
    /// Write a whole-pedal backup back: presets as (setlist, slot, name, document) and IRs as
    /// (slot, name, audio). Every slot replaced is backed up into `backup` first.
    RestoreAll {
        presets: Vec<(i64, i64, String, Vec<u8>)>,
        irs: Vec<(i64, String, Vec<u8>)>,
        backup: PathBuf,
    },
    /// Read the names of the pedal's User IRs.
    ListIrs,
    /// Write IRs into slots: (slot from 0, name, 8,192 bytes of audio).
    /// `backup`: the folder replaced IRs are kept in first.
    ImportIrs {
        items: Vec<(i64, String, Vec<u8>)>,
        backup: PathBuf,
    },
    /// Save IRs from slots as .wav files in a folder: (slot, name).
    ExportIrs {
        slots: Vec<(i64, String)>,
        folder: std::path::PathBuf,
    },
    RenameIr {
        slot: i64,
        name: String,
    },
    DeleteIrs {
        slots: Vec<i64>,
        backup: PathBuf,
    },
    /// Look at slots' audio to tell IRs from NAM captures: (slot, name).
    IrKinds(Vec<(i64, String)>),
    /// Convert a .hlx preset to the pedal's format (using the loaded preset as the
    /// template) and write it into a slot, then read it back to check.
    WriteHlx {
        setlist: i64,
        index: i64,
        name: String,
        json: serde_json::Value,
        cat: std::sync::Arc<crate::catalog::Catalog>,
        backup: PathBuf,
    },
    /// Read every preset of a setlist and answer with the User IR slots each one uses (`Event::IrUsage`).
    ScanIrUsage {
        setlist: i64,
        cat: std::sync::Arc<crate::catalog::Catalog>,
    },
    /// Move the blocks of the listed presets (slots of the setlist) from User IR slot `from` to `to` (both 1 to
    /// 128). Each preset is backed up first and read back after.
    RelinkIr {
        setlist: i64,
        from: i64,
        to: i64,
        indices: Vec<i64>,
        cat: std::sync::Arc<crate::catalog::Catalog>,
        backup: PathBuf,
    },
    /// Live controller and footswitch changes on the loaded preset.
    AssignController {
        block: i64,
        cab: bool,
        index: i64,
        controller: i64,
        cc: i64,
    },
    /// An expression pedal on a knob, with its range: assign, set both ends, then read the preset back and check that
    /// the pedal kept exactly that (a wrong range is reported, never left silently).
    AssignExpression {
        block: i64,
        cab: bool,
        index: i64,
        controller: i64,
        min: Value,
        max: Value,
    },
    /// A knob on a MIDI controller with its CC number and range: assign it (or leave an existing MIDI assignment), confirm that
    /// the pedal shows it, set the ends and the number, then read the preset back and compare. A difference is reported with
    /// what the pedal holds, never left silently, and the window shows the pedal's own copy at the end.
    AssignKnobCc {
        block: i64,
        cab: bool,
        index: i64,
        controller: i64,
        cc: i64,
        min: Value,
        max: Value,
    },
    UnassignController {
        block: i64,
        cab: bool,
        index: i64,
    },
    /// Put a block's on/off on a MIDI CC (or take it off with `None`) on the loaded preset. The pedal has no request of its
    /// own for it: its current document with that one assignment changed is written back to the edit buffer (never to a slot),
    /// read again, and checked, so anything but that assignment changing is reported as an error.
    SetBlockCc {
        block: i64,
        cc: Option<i64>,
    },
    /// Load a whole preset document into the pedal's edit buffer to hear it (not saved to a slot; what was loaded is
    /// gone from the edit buffer, so the caller checks for unsaved changes first). Refused when it was made for another unit.
    Audition {
        doc: Vec<u8>,
        name: String,
    },
    /// Put one slot of the loaded preset back as it is in `saved` (an earlier copy of it), through the edit
    /// buffer: the effect, its knobs, controllers, footswitches and snapshot values.
    RestoreBlock {
        saved: Vec<u8>,
        path: i64,
        position: usize,
    },
    /// Put several knobs of a block on snapshots at once (Focus). The window has made the same change to its
    /// copy, so no fresh copy is sent back: one would put the knobs back mid-drag.
    SnapshotKnobs {
        block: i64,
        controller: i64,
        indices: Vec<i64>,
    },
    ControllerBound {
        max: bool,
        block: i64,
        cab: bool,
        index: i64,
        value: Value,
    },
    ControllerCc {
        block: i64,
        cab: bool,
        index: i64,
        cc: i64,
    },
    AssignFootswitch {
        block: i64,
        fs: i64,
    },
    UnassignFootswitch {
        block: i64,
        fs: i64,
    },
    /// The hidden Tests page's careful run of every operation.
    SelfTest(crate::selftest::Plan),
    Disconnect,
    /// Read the Input block's source of the loaded preset from the pedal (nothing is changed): answered with `Event::InputRoute`.
    ReadInput,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Purpose {
    /// The copy an edit sent from this app brings back (the window counts them, see `RefreshGuard`).
    Edit,
    /// A copy nobody asked for with an edit: the unit changed, or the link was picked up again. Always shown.
    Follow,
    /// The loaded preset read again because the pedal reported a change in its chain, or an edit failed (not a load, not a
    /// reload): the same preset with the edits made on it so far, so the window keeps it marked as unsaved.
    Reread,
    SaveToFile,
}

pub enum Event {
    /// The pedal's USB product id, sent just before `Connected`.
    ProductId(u16),
    Connected(String),
    Failed(String),
    Disconnected(String),
    /// The first path's Input block (its address, its source) as the pedal has it now (`None`: the preset has no Input block), or why it could not be read.
    InputRoute(Result<Option<(i64, i64)>, String>),
    Busy(String),
    Info(String),
    Error(String),
    /// "Save on pedal" did not go through: the live preset still differs from its slot.
    SaveFailed,
    /// An edit that was to bring a copy of the preset back failed, so none comes.
    EditFailed,
    /// The pedal refused a request (sent with the `Error` that says the same, for a message the person can't miss).
    Refused {
        code: i64,
        action: RefusedAction,
    },
    Setlists(Vec<String>),
    Presets(i64, Vec<String>),
    Current(i64, i64, String),
    /// The loaded preset was given a new name (setlist, slot, the name as the pedal stores it).
    Renamed(i64, i64, String),
    /// A block was switched on or off on the pedal itself: (wire block, on).
    BlockEnabled(i64, bool),
    /// A knob was turned on the pedal itself: (wire block, 1 when it is the paired cab's, value index, value).
    ParamChanged(i64, i64, usize, Value),
    /// Another snapshot was picked on the pedal itself (0-based).
    SnapshotPicked(usize),
    /// The tempo was changed on the pedal itself (BPM).
    TempoChanged(f64),
    /// A block was picked on the pedal's own screen (wire block).
    BlockSelected(i64),
    Document {
        setlist: i64,
        index: i64,
        live: bool,
        purpose: Purpose,
        blob: Option<Vec<u8>>,
    },
    Done(String),
    /// The pedal's User IRs that hold something: (slot from 0, name).
    Irs(Vec<(i64, String)>),
    /// Which slots hold NAM captures: (slot, name, is a NAM capture).
    IrKinds(Vec<(i64, String, bool)>),
    /// The presets of a setlist that point at User IR slots.
    IrUsage {
        setlist: i64,
        uses: Vec<IrUse>,
    },
    /// A self-test step: passed (Some(true)), failed (Some(false)) or a note (None).
    TestStep {
        name: String,
        ok: Option<bool>,
        detail: String,
    },
    TestDone {
        failures: usize,
    },
}

impl Cmd {
    /// A command that writes to, or moves between, the pedal's slots (or changes which preset is loaded or listed): none
    /// of these is started while a backup, restore or self-test is still going, so nothing lands in the middle of one.
    pub fn changes_slots(&self) -> bool {
        matches!(
            self,
            Cmd::Select(..)
                | Cmd::Presets(_)
                | Cmd::WriteSlot { .. }
                | Cmd::WriteHlx { .. }
                | Cmd::SlotOp { .. }
                | Cmd::Rename { .. }
                | Cmd::Clear { .. }
                | Cmd::SaveCurrent { .. }
                | Cmd::RelinkIr { .. }
        )
    }

    /// Whether the pedal thread answers this command with a fresh copy of the loaded preset. The window
    /// counts these so that an older copy, still on its way when the next edit is made, doesn't put the
    /// previous state back on screen.
    /// Whether this is an edit of the loaded preset on the pedal (a knob, a block, a controller, a snapshot). Edits sent
    /// together depend on each other (a swap is three moves), so when one fails the ones queued behind it are dropped.
    pub fn is_live_edit(&self) -> bool {
        self.refreshes_live()
            || matches!(
                self,
                Cmd::SetParam { .. }
                    | Cmd::SetHidden { .. }
                    | Cmd::SetEnabled { .. }
                    | Cmd::SetRoute { .. }
                    | Cmd::RenameSnapshot { .. }
                    | Cmd::SetCommandValues { .. }
                    | Cmd::SetMomentary { .. }
                    | Cmd::SetCommand { .. }
                    | Cmd::SnapshotKnobs { .. }
                    | Cmd::ControllerBound { .. }
                    | Cmd::AssignExpression { .. }
                    | Cmd::AssignKnobCc { .. }
                    | Cmd::SetBlockCc { .. }
                    | Cmd::ControllerCc { .. }
            )
    }

    pub fn refreshes_live(&self) -> bool {
        matches!(
            self,
            Cmd::SetModel { .. }
                | Cmd::ReplaceBlock { .. }
                | Cmd::AddBlock { .. }
                | Cmd::MoveBlock { .. }
                | Cmd::MoveSplit { .. }
                | Cmd::MoveJoin { .. }
                | Cmd::ClearBlock { .. }
                | Cmd::Snapshot(_)
                | Cmd::SetSetting { .. }
                | Cmd::RestoreBlock { .. }
                | Cmd::Audition { .. }
                | Cmd::CopySnapshot { .. }
                | Cmd::RepairTable
                | Cmd::AssignController { .. }
                | Cmd::AssignExpression { .. }
                | Cmd::AssignKnobCc { .. }
                | Cmd::UnassignController { .. }
                | Cmd::AssignFootswitch { .. }
                | Cmd::UnassignFootswitch { .. }
        )
    }
}
