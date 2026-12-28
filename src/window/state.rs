//! The window's state: App, the page (View), log levels, pairing, the Tests page state, the IR import plan.

use super::*;

// --------------------------------------------------------------------- state ---

#[derive(Clone, PartialEq)]
pub(super) enum Pick {
    Usb(usize),
    Box(usize),
}

pub(super) struct Pairing {
    pub(super) host: String,
    pub(super) key: String,
    pub(super) rx: Receiver<Result<String, String>>,
    pub(super) started: Instant,
}

/// A paired box seen at an address other than the one we know. Nothing is sent there until the person agrees.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct MovedBox {
    pub(super) name: String,
    pub(super) id: String,
    pub(super) host: String,
}

#[derive(PartialEq, Clone, Copy)]
pub(super) enum View {
    Editor,
    Library,
    Irs,
    Settings,
    /// Hidden: Ctrl+Shift+T.
    Tests,
}

#[derive(PartialEq, Clone, Copy)]
pub(super) enum LogLevel {
    Info,
    Good,
    Bad,
}

pub struct App {
    pub(super) settings: Settings,
    /// TONESTRAND_LAYOUT (for pictures): wins over the saved layout, never saved; a layout button clears it.
    pub(super) layout_override: Option<u8>,
    /// TONESTRAND_PIN (for pictures): show the effects list pinned, never saved.
    pub(super) pin_override: bool,
    /// The Settings category shown (until the app closes).
    pub(super) settings_tab: settings::SettingsTab,
    pub(super) usb: Vec<UsbPedal>,
    pub(super) usb_scanned: Option<Instant>,
    /// The USB list being read on another thread (see `poll`).
    pub(super) usb_job: Option<Receiver<Vec<UsbPedal>>>,
    /// "Turn relay mode on" being sent to a box on another thread: the box and the answer.
    pub(super) relay_job: Option<(String, Receiver<Result<(), String>>)>,
    pub(super) boxes: Vec<BoxInfo>,
    pub(super) box_rx: Receiver<BoxInfo>,
    pub(super) box_tx: std::sync::mpsc::Sender<BoxInfo>,
    pub(super) box_lookup_at: Option<Instant>,
    /// Paired boxes seen at a new address, waiting for the person's answer.
    pub(super) moved_boxes: Vec<MovedBox>,
    /// New addresses the person said "Not now" to (id, host), until the app restarts.
    pub(super) moved_declined: Vec<(String, String)>,
    pub(super) _mdns: Option<mdns_sd::ServiceDaemon>,
    pub(super) pick: Option<Pick>,
    /// The person picked a pedal or box themselves (otherwise one is picked for them).
    pub(super) pick_manual: bool,
    pub(super) status_rx: Option<(String, Receiver<Result<RelayStatus, String>>)>,
    pub(super) status: Option<(String, Result<RelayStatus, String>)>,
    pub(super) pairing: Option<Pairing>,
    pub(super) add_box_text: String,

    pub(super) link: Option<Link>,
    pub(super) connected: Option<String>,
    pub(super) connecting: bool,
    pub(super) busy: Option<String>,

    pub(super) setlists: Vec<String>,
    pub(super) setlist: i64,
    pub(super) presets: Vec<String>,
    pub(super) current: Option<(i64, i64, String)>,
    pub(super) chosen: Option<usize>,
    pub(super) filter: String,
    pub(super) rename: Option<(i64, usize, String)>,
    pub(super) confirm: Option<(String, Cmd)>,
    /// A command that would drop the loaded preset's unsaved changes, waiting for the answer (`unsaved.rs`).
    pub(super) unsaved_ask: Option<super::unsaved::UnsavedAsk>,

    pub(super) library_dir: PathBuf,
    pub(super) library: Vec<PathBuf>,

    pub(super) docs: Vec<Doc>,
    pub(super) active: usize,

    pub(super) log: VecDeque<(LogLevel, String)>,
    pub(super) screenshot: Option<(PathBuf, u32, bool)>,

    pub(super) catalog: Option<Arc<Catalog>>,
    /// Why the built-in list is in use (worked out when the list is loaded, not every frame).
    pub(super) catalog_why: Option<BuiltinWhy>,
    pub(super) picker: Option<editors::PickerState>,
    pub(super) pinned: pinned::Pinned,
    /// For a picture (`TONESTRAND_PICK`): open the effect picker on the selected block, searching for this, once the list is loaded.
    pub(super) picture_pick: Option<String>,
    /// A refusal from the pedal shown over the block panel, and since when (it goes after `REFUSAL_SHOWN` or a click).
    pub(super) refusal: Option<(String, Instant)>,
    pub(super) view: View,
    pub(super) lib: Library,
    /// Library scans on another thread (see `scan_library`).
    pub(super) scan: storage::ScanState,
    pub(super) pending_delete: Option<PathBuf>,
    /// Where the preset list on the left was drawn last frame (F2 renames what the pointer is over).
    pub(super) left_rect: egui::Rect,
    /// The window as last seen, to keep for next time: (x, y, width, height), maximized.
    pub(super) window_seen: Option<([f32; 4], bool)>,
    /// Problems logged since the Activity log was last opened (marks the button red).
    pub(super) errors_unseen: usize,
    /// The keyboard shortcuts window is open (F1).
    pub(super) show_shortcuts: bool,
    /// A unit connected for the first time: shows what has been checked on it.
    pub(super) unit_notice: Option<i64>,
    /// The connected pedal's USB product id.
    pub(super) product_id: Option<u16>,
    /// The connected pedal does not say which Helix it is: the person picks.
    pub(super) ask_helix: bool,
    /// A preset dropped on another slot, waiting for "copy, swap or move" (from, to).
    pub(super) slot_drop: Option<(usize, usize)>,
    /// The setlist just picked, until its presets arrive (`setlist` and `presets` are the one on show until then).
    pub(super) setlist_asked: Option<i64>,
    /// A backup or a whole-pedal restore has been sent and has not answered yet.
    pub(super) long_op: bool,
    /// When a live change was last sent to the pedal (shows "sent" for a moment).
    pub(super) last_live_send: Option<Instant>,
    /// Knob values sent a moment ago: the pedal's repeats of them are skipped, its other knob messages are shown.
    pub(super) sent_knobs: echo::SentKnobs,
    /// A send found the pedal thread gone; `poll` ends the link once the events already waiting are handled.
    pub(super) link_dead: bool,
    /// Live copies of the preset still due from the pedal (one per edit sent that gets one back), and when the
    /// last such edit was sent; only the newest copy is shown.
    pub(super) refresh: refresh::RefreshGuard,
    pub(super) close_ask: Option<CloseAsk>,
    /// The person chose to quit even with unsaved changes.
    pub(super) quit_ok: bool,
    pub(super) last_error: Option<String>,
    /// How the last pairing with a box ended (its address, how it went, what to say), shown in the box's details.
    pub(super) pair_note: Option<(String, LogLevel, String)>,
    /// The unit presets are made and converted for: detected from the pedal,
    /// or picked by the person when none is connected.
    pub(super) unit: i64,
    /// A conversion report to show: title, lines, and whether it is a refusal.
    pub(super) unit_report: Option<(String, Vec<String>, bool)>,
    /// What changing the unit converted, to put back with "Undo" in the report card: the unit before, and for each
    /// converted .hlx tab its id, path, selection, unsaved mark and content as they were.
    pub(super) unit_undo: Option<UnitUndo>,
    /// The pedal's User IRs in use (slot from 0, name), once read.
    pub(super) irs: Option<Vec<(i64, String)>>,
    pub(super) ir_sel: std::collections::BTreeSet<i64>,
    /// Which pedal slots hold NAM captures, by (slot, name).
    pub(super) ir_kinds: std::collections::HashMap<(i64, String), bool>,
    /// The pedal IR view: 0 all slots, 1 IRs, 2 NAM captures, 3 empty.
    pub(super) ir_view: usize,
    pub(super) ir_rename: Option<(i64, String)>,
    /// Files about to be sent to IR slots, waiting for the person to pick slots.
    pub(super) ir_plan: Option<IrPlan>,
    pub(super) tests: TestsState,
    /// The IR and NAM library on this computer.
    pub(super) tones: crate::tonelib::ToneLib,
    /// The IRs page shows this computer's library instead of the pedal.
    pub(super) irs_local: bool,
    /// The IR list was asked for from the library view.
    pub(super) tones_list_asked: bool,
    /// The "Restore from a backup" window, when open.
    pub(super) restore: Option<backups::RestoreState>,
    pub(super) restore_all: Option<restore_all::RestoreAllState>,
    pub(super) compare: Option<compare_window::CompareState>,
    pub(super) gig: Option<gig_window::GigState>,
    /// The live level meter through a Box, while its window is open.
    pub(super) meter: Option<meter_window::MeterState>,
    pub(super) box_update: Option<box_update_window::BoxUpdateState>,
    /// Settings: each saved box's Bluetooth MIDI switch, by host.
    pub(super) ble_midi: std::collections::HashMap<String, settings::BleRow>,
    /// The "IR slots in use" window, when it is open.
    pub(super) ir_usage: Option<irusage_window::IrUsageState>,
    /// What the current (or last) link was made to: a USB pedal or a ToneStrand Box.
    pub(super) last_target: Option<Target>,
    /// A link that dropped and is being made again: tries so far and when the next one is due.
    pub(super) reconnect: Option<connection::Reconnect>,
    /// The live tab has taken the focus once on this connection (a tab the person closed and the follow brings back doesn't).
    pub(super) live_focused: bool,
    /// The slot (setlist, index) the person asked the pedal to load: when its live copy comes, show the live tab.
    pub(super) show_loaded: Option<(i64, i64)>,
    /// The person pressed Disconnect: never reconnect by itself after that.
    pub(super) user_disconnected: bool,
    /// "Not now" was clicked on the card that explains HX Edit is missing.
    pub(super) catalog_card_hidden: bool,
    /// File dialogs in progress, by request id (`platform::FileDialog`), and what each is for.
    pub(super) pending: std::collections::HashMap<u64, picks::Pick>,
    /// Where a save dialog said to write, until the platform has delivered the file.
    pub(super) saved_to: std::collections::HashMap<u64, PathBuf>,
    /// A close or quit waiting for a save dialog to finish.
    pub(super) after_save: Option<CloseAsk>,
    /// Ask the window to close at the end of this frame (after a save that was needed to quit).
    pub(super) close_requested: bool,
    /// Looking for, and installing, a newer version.
    pub(super) update: update::UpdateState,
    /// The TONE3000 sign-in and capture browser.
    pub(super) t3k: t3k::T3k,
    /// The AI assistant (MCP): its listener, waiting asks and applied edits.
    pub(super) llm: llm::Llm,
    /// Android: the whole-pedal backups to choose from, when that list is open.
    pub(super) restore_all_folders: Option<Vec<PathBuf>>,
    /// Android: the app's private library folder (None on the desktop).
    pub(super) private_library: Option<PathBuf>,
    /// Android: the background copy into the shared folder, while it runs.
    pub(super) copy_job: Option<Receiver<crate::files::CopyReport>>,
    /// Android: the shared folder a copy was started for.
    pub(super) copied_for: Option<PathBuf>,
    /// Android: a shared folder that failed its write test.
    pub(super) shared_failed: Option<PathBuf>,
    /// `platform::storage_epoch()` last seen by `follow_storage`.
    pub(super) storage_epoch: u64,
    /// Android: the shared folder last used (its backups stay listed on the private library).
    pub(super) last_shared: Option<PathBuf>,
}

/// The hidden Tests page (Ctrl+Shift+T).
#[derive(Default)]
pub(super) struct TestsState {
    pub(super) preset_slot: Option<i64>,
    pub(super) ir_slot: Option<i64>,
    pub(super) preset_writes: bool,
    pub(super) live_edit: bool,
    pub(super) ir_writes: bool,
    pub(super) understood: bool,
    pub(super) running: bool,
    pub(super) log: Vec<(String, Option<bool>, String)>,
    pub(super) done: Option<usize>,
    pub(super) folder: Option<PathBuf>,
}

/// One file waiting to go into an IR slot.
pub(super) struct IrPlanRow {
    pub(super) file: String,
    pub(super) name: String,
    pub(super) audio: Vec<u8>,
    pub(super) slot: i64,
    pub(super) nam: bool,
    pub(super) notes: String,
}

pub(super) struct IrPlan {
    pub(super) rows: Vec<IrPlanRow>,
    pub(super) problems: Vec<String>,
    /// The person says their pedal runs the NAM A2 Lite firmware (needed for captures).
    pub(super) firmware_ok: bool,
}

impl App {
    /// HXtra's snapshots 4-6 are shown (Settings, or `TONESTRAND_HXTRA=1` for pictures).
    pub(super) fn hxtra_on(&self) -> bool {
        static ENV: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        self.settings.hxtra || *ENV.get_or_init(|| std::env::var("TONESTRAND_HXTRA").is_ok_and(|v| v == "1"))
    }

    pub(super) fn note(&mut self, level: LogLevel, text: impl Into<String>) {
        if level == LogLevel::Bad {
            self.errors_unseen += 1;
        }
        self.log.push_back((level, text.into()));
        while self.log.len() > 200 {
            self.log.pop_front();
        }
    }

    pub(super) fn send(&mut self, cmd: Cmd) {
        // A backup, a restore or the self-test is working through the pedal's slots: another write or a preset switch
        // would only queue up behind it, to run later on a list that has changed under it.
        if cmd.changes_slots() && (self.long_op || self.tests.running) {
            self.note(LogLevel::Info, "The pedal is busy with a backup, a restore or a test; try again when it has finished.");
            return;
        }
        if matches!(
            cmd,
            Cmd::Backup { .. } | Cmd::FullBackup { .. } | Cmd::RestoreAll { .. } | Cmd::RelinkIr { .. } | Cmd::ScanIrUsage { .. }
        ) && self.link.is_some()
        {
            self.long_op = true;
        }
        // Every edit of the loaded preset leaves it unsaved on the pedal (its edit buffer differs from its slot), whichever
        // editor made it: the mark is set here so that none can forget it. Switching snapshot only moves the pedal.
        if self.link.is_some() && cmd.is_live_edit() && !matches!(cmd, Cmd::Snapshot(_) | Cmd::Audition { .. }) {
            if let Some(d) = self.docs.iter_mut().find(|d| d.is_live()) {
                d.dirty = true;
            }
        }
        if let Some(l) = &self.link {
            if matches!(
                cmd,
                Cmd::SetParam { .. }
                    | Cmd::SetEnabled { .. }
                    | Cmd::SetModel { .. }
                    | Cmd::AddBlock { .. }
                    | Cmd::ReplaceBlock { .. }
                    | Cmd::ClearBlock { .. }
                    | Cmd::MoveBlock { .. }
                    | Cmd::Snapshot(_)
            ) {
                self.last_live_send = Some(Instant::now());
            }
            if cmd.refreshes_live() {
                self.refresh.sent(Instant::now());
            }
            if let Cmd::Select(setlist, index) = cmd {
                self.show_loaded = Some((setlist.max(0), index));
            }
            if let Cmd::SetParam { block, path, index, value } = &cmd {
                self.sent_knobs.sent(Instant::now(), *block, *path, *index, value);
            }
            if l.tx.send(cmd).is_err() {
                self.link_dead = true;
            }
        } else {
            self.note(LogLevel::Bad, "Not connected to a pedal.");
        }
    }

    pub(super) fn nam_opts(&self) -> crate::nam::Options {
        crate::nam::Options { use_level: self.settings.nam_use_level, use_loudness: self.settings.nam_use_loudness }
    }
}
