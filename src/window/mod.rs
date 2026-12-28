//! The window: connections on the left, the pedal's presets and the local
//! library below them, and open presets as tabs in the middle.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke, Vec2};

use crate::boxes::{self, BoxInfo, PairPoll, RelayStatus, Settings};
use crate::catalog::Catalog;
use crate::device::{self, Cmd, Event, Link, Purpose, Target};
use crate::devpreset::DevicePreset;
use crate::editors;
use crate::hlx;
use crate::library::{self, Library};
use crate::proto::slot_label;
use crate::theme::{self, *};
use crate::wire::{self, UsbPedal};
use std::sync::Arc;

mod backups;
mod bars;
mod box_update_window;
mod cards;
mod compare_window;
mod connection;
mod dialogs;
mod doc;
mod doc_bar;
mod dock;
mod docs;
mod drop;
mod echo;
mod gig_window;
mod helpers;
mod init;
mod irs;
mod irusage_window;
mod library_page;
mod llm;
mod llm_audition;
mod llm_hlx;
mod llm_listen;
mod llm_match;
mod llm_preset;
mod llm_saved;
mod llm_settings;
mod llm_slot;
mod llm_slotops;
mod llm_sweep;
mod meter_window;
mod picker_glue;
mod picks;
mod pinned;
mod refresh;
mod restore_all;
mod screenshot;
mod settings;
mod shortcuts;
mod state;
mod storage;
mod t3k;
mod t3k_images;
mod tests_page;
mod unsaved;
mod update;

use doc::*;
use helpers::*;
pub use state::App;
use state::*;
pub(crate) use t3k::OPEN_REQUEST as T3K_OPEN_REQUEST;

/// How long a refusal from the pedal stays over the block panel.
const REFUSAL_SHOWN: Duration = Duration::from_secs(8);
/// Where the block panel was drawn this frame (egui temp data), for the refusal banner.
const BLOCK_PANEL_RECT: &str = "block-panel-rect";

impl eframe::App for App {
    /// A picture is taken without the computer's mouse pointer: it would show tooltips and highlights.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if self.screenshot.is_some() {
            raw_input.events.retain(|e| {
                !matches!(e, egui::Event::PointerMoved(_) | egui::Event::PointerButton { .. } | egui::Event::MouseWheel { .. })
            });
            raw_input.events.push(egui::Event::PointerGone);
            raw_input.focused = true;
            // TONESTRAND_TABS=n presses Tab n times (for a picture of where the keyboard focus goes).
            if let Some(n) = std::env::var("TONESTRAND_TABS").ok().and_then(|v| v.parse::<u64>().ok()) {
                let frame = _ctx.cumulative_pass_nr();
                if frame >= 20 && frame < 20 + 2 * n && frame.is_multiple_of(2) {
                    for pressed in [true, false] {
                        raw_input.events.push(egui::Event::Key {
                            key: egui::Key::Tab,
                            physical_key: None,
                            pressed,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        });
                    }
                }
            }
        }
    }

    /// Everything that listens (the pedal and the Box, the assistant, background jobs): eframe calls this on every
    /// frame and also while the window is minimized or hidden, when it draws nothing. Nothing here may draw.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Answers of the file dialogs, before anything is drawn.
        self.poll_picks();
        self.poll_updates(ctx);
        self.poll_t3k(ctx);
        self.poll_llm(ctx);
        self.poll_scan();
        self.poll_imports();
        self.watch_library(ctx);
        self.tones.poll_scan();
        self.poll(ctx);
        self.auto_pick();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        theme::track_keyboard_nav(ctx);
        // A Focus on/off choice made in the editor is kept in the settings (never in a picture run).
        if let Some(choices) = crate::editors::focus_take_changed_choices() {
            if self.screenshot.is_none() {
                self.settings.focus_models = choices;
                self.settings.save();
            }
        }
        if cfg!(target_os = "android") {
            self.follow_storage(ctx);
        }
        self.update_notes_window(ctx);
        if std::mem::take(&mut self.close_requested) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        // Fill the monitor on start (asking at window creation isn't always honoured on Windows),
        // unless the window was left smaller last time: then it comes back as it was.
        let fill = self.settings.window.is_none() || self.settings.window_maximized;
        if self.screenshot.is_none() && fill {
            let pass = ctx.cumulative_pass_nr();
            if pass == 3 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
            }
            // Still at the small first size a moment later: size it to the monitor ourselves.
            if pass == 20 {
                let (monitor, maximized) = ctx.input(|i| (i.viewport().monitor_size, i.viewport().maximized));
                let inner = ctx.content_rect().size() * ctx.zoom_factor();
                if let Some(m) = monitor {
                    if inner.x < m.x * 0.85 || inner.y < m.y * 0.75 {
                        if maximized == Some(true) {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
                        }
                        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(0.0, 0.0)));
                        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(m.x, m.y - 48.0)));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
                    }
                }
            }
            if pass < 25 {
                ctx.request_repaint();
            }
        }
        // Remember the window for next time (written when the program closes).
        if self.screenshot.is_none() {
            let (maximized, outer, inner) =
                ctx.input(|i| (i.viewport().maximized == Some(true), i.viewport().outer_rect, i.viewport().inner_rect));
            match (maximized, outer, inner) {
                (false, Some(o), Some(n)) => self.window_seen = Some(([o.min.x, o.min.y, n.width(), n.height()], false)),
                (true, ..) => {
                    let rect = self.window_seen.map(|(r, _)| r);
                    self.window_seen = rect.map(|r| (r, true)).or(Some(([0.0, 0.0, 1320.0, 820.0], true)));
                }
                _ => {}
            }
        }
        self.guard_quit(ctx);
        self.shortcuts(ctx);
        self.drop_files(ctx);
        // The hidden Tests page.
        if !cfg!(target_os = "android") && ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::T)) {
            self.view = if self.view == View::Tests { View::Editor } else { View::Tests };
        }
        self.phone_notice(ui);
        self.studio_top_bar(ui);
        self.status_bar(ui);
        self.left_panel(ui);
        ctx.data_mut(|d| d.remove::<egui::Rect>(egui::Id::unique(BLOCK_PANEL_RECT)));
        self.central(ui);
        self.dialogs(ctx);
        self.llm_windows(ctx);
        self.close_dialog(ctx);
        self.slot_drop_dialog(ctx);
        self.shortcuts_window(ctx);
        self.unit_notice_window(ctx);
        self.refusal_banner(ctx);
        self.open_picture_pick();
        if let Some(cat) = self.catalog.clone() {
            if let Some(st) = self.picker.as_ref() {
                let taken = self.picker_poly_taken(&cat, st);
                if let Some(st) = self.picker.as_mut() {
                    st.poly_taken = taken;
                }
            }
            if let Some((st, model, cab)) = editors::picker_window(ctx, &mut self.picker, &cat) {
                self.apply_pick(&cat, st, model, cab);
            }
            if self.picker.as_ref().is_some_and(|st| st.pin_clicked) {
                self.picker = None;
                self.settings.pin_effects = true;
                self.settings.save();
            }
        }
        // A dialog still open (or one just started) is looked at again soon.
        if !self.pending.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        self.screenshot_step(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some((rect, maximized)) = self.window_seen.filter(|_| self.screenshot.is_none()) {
            self.settings.window = Some(rect);
            self.settings.window_maximized = maximized;
            self.settings.save();
        }
        if self.screenshot.is_none() {
            let tabs = self.open_file_paths();
            if tabs != self.settings.last_tabs {
                self.settings.last_tabs = tabs;
                self.settings.save();
            }
        }
        // The assistant's own changes to the pedal (Input block, snapshot, preset) are put back before the link closes.
        self.llm_stop();
        // Let a write in progress finish (the thread takes Disconnect after its current
        // command) rather than cutting it off when the program exits.
        if let Some(link) = &mut self.link {
            link.shut_down(Duration::from_secs(8));
        }
    }
}
