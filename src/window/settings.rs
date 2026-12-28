//! The Settings page: the categories on the left, the chosen one's settings on the right
//! (in a narrow window the categories are a row above).

use super::*;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) enum SettingsTab {
    #[default]
    General,
    Display,
    Editor,
    Libraries,
    Pedal,
    Effects,
    Assistant,
    About,
}

/// What Settings knows about one box's Bluetooth MIDI switch (read from the box when the page shows it).
#[derive(Default)]
pub(super) struct BleRow {
    state: Option<Result<boxes::BleMidi, String>>,
    job: Option<std::sync::mpsc::Receiver<BleJob>>,
    asked: bool,
    msg: Option<String>,
    /// After a change the box restarts; ask again once it has had time to.
    recheck_at: Option<Instant>,
}

enum BleJob {
    Status(Result<boxes::BleMidi, String>),
    Set(bool, Result<(), String>),
}

impl BleRow {
    fn poll(&mut self) {
        if let Some(rx) = &self.job {
            match rx.try_recv() {
                Ok(BleJob::Status(r)) => {
                    self.state = Some(r);
                    self.job = None;
                }
                Ok(BleJob::Set(on, Ok(()))) => {
                    self.msg = Some(format!(
                        "The Box is restarting. Bluetooth MIDI will be {} in about 20 seconds.",
                        if on { "on" } else { "off" }
                    ));
                    self.state = Some(Ok(boxes::BleMidi::Known { enabled: on, running: false }));
                    self.recheck_at = Some(Instant::now() + Duration::from_secs(25));
                    self.job = None;
                }
                Ok(BleJob::Set(_, Err(e))) => {
                    self.msg = Some(e);
                    self.asked = false;
                    self.state = None;
                    self.job = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.job = None,
            }
        }
        if self.job.is_none() && self.recheck_at.is_some_and(|t| Instant::now() >= t) {
            self.recheck_at = None;
            self.asked = false;
        }
    }

    fn ask(&mut self, host: &str) {
        self.asked = true;
        let (tx, rx) = std::sync::mpsc::channel();
        let h = host.to_owned();
        std::thread::spawn(move || {
            let _ = tx.send(BleJob::Status(boxes::ble_midi_status(&h)));
        });
        self.job = Some(rx);
    }

    fn set(&mut self, host: &str, token: &str, on: bool) {
        let (tx, rx) = std::sync::mpsc::channel();
        let (h, t) = (host.to_owned(), token.to_owned());
        std::thread::spawn(move || {
            let _ = tx.send(BleJob::Set(on, boxes::set_ble_midi(&h, &t, on)));
        });
        self.job = Some(rx);
        self.msg = None;
    }
}

impl SettingsTab {
    const ALL: [SettingsTab; 8] = [
        SettingsTab::General,
        SettingsTab::Display,
        SettingsTab::Editor,
        SettingsTab::Libraries,
        SettingsTab::Pedal,
        SettingsTab::Effects,
        SettingsTab::Assistant,
        SettingsTab::About,
    ];

    fn name(self) -> &'static str {
        match self {
            SettingsTab::General => "General",
            SettingsTab::Display => "Display",
            SettingsTab::Editor => "Editor",
            SettingsTab::Libraries => "Libraries",
            SettingsTab::Pedal => "Pedal",
            SettingsTab::Effects => "Effects",
            SettingsTab::Assistant => "Assistant",
            SettingsTab::About => "About",
        }
    }

    /// The category with this name, whatever the case (`TONESTRAND_SETTINGS`, for pictures).
    pub(super) fn named(name: &str) -> Option<SettingsTab> {
        Self::ALL.into_iter().find(|t| t.name().eq_ignore_ascii_case(name))
    }
}

/// The narrowest window with the categories on the left.
const TWO_PANELS: f32 = 620.0;

impl App {
    pub(super) fn settings_page(&mut self, ui: &mut egui::Ui) {
        let wide = ui.available_rect_before_wrap().width() >= TWO_PANELS;
        let nav = egui::Frame::new().fill(bg()).inner_margin(egui::Margin::same(14));
        if wide {
            egui::Panel::left("settings-nav").resizable(false).exact_size(190.0).frame(nav).show(ui, |ui| {
                theme::page_title(ui, "Settings");
                ui.add_space(10.0);
                ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                    ui.spacing_mut().button_padding = egui::vec2(10.0, 7.0);
                    for t in SettingsTab::ALL {
                        theme::choice_value(ui, &mut self.settings_tab, t, t.name());
                    }
                });
            });
        } else {
            egui::Panel::top("settings-tabs").frame(nav).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for t in SettingsTab::ALL {
                        theme::choice_value(ui, &mut self.settings_tab, t, t.name());
                    }
                });
            });
        }
        let tab = self.settings_tab;
        egui::CentralPanel::default().frame(egui::Frame::new().fill(bg()).inner_margin(egui::Margin::same(18))).show(ui, |ui| {
            // Each category keeps its own place in the scroll.
            egui::ScrollArea::vertical().id_salt(("settings", tab.name())).auto_shrink([false, false]).show(ui, |ui| {
                // A column of at most 760 points, in the middle of a wide window.
                let column = ui.available_width().min(760.0);
                let pad = ((ui.available_width() - column) / 2.0).max(0.0);
                ui.horizontal_top(|ui| {
                    ui.add_space(pad);
                    ui.vertical(|ui| {
                        ui.set_width(column);
                        theme::page_title(ui, tab.name());
                        ui.label(RichText::new("Changes are saved right away.").color(muted()));
                        ui.add_space(12.0);
                        match tab {
                            SettingsTab::General => self.general_settings(ui),
                            SettingsTab::Display => self.display_settings(ui),
                            SettingsTab::Editor => self.editor_settings(ui),
                            SettingsTab::Libraries => self.library_settings(ui),
                            SettingsTab::Pedal => self.pedal_settings(ui),
                            SettingsTab::Effects => self.effect_settings(ui),
                            SettingsTab::Assistant => self.assistant_settings(ui),
                            SettingsTab::About => self.about_settings(ui),
                        }
                    });
                });
            });
        });
    }

    fn general_settings(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        theme::card(ui, |ui| {
            theme::section(ui, "At start");
            changed |= crate::theme::checkbox(ui, &mut self.settings.start_in_library, "Start on the library page").changed();
            ui.horizontal(|ui| {
                changed |= crate::theme::checkbox(ui, &mut self.settings.reopen_tabs, "Reopen last session's presets at start").changed();
                theme::help(
                    ui,
                    "Opens the preset files that were open when you last closed ToneStrand. Presets read from the pedal aren't included: they have no file.",
                );
            });
            changed |= crate::theme::checkbox(ui, &mut self.settings.show_sample, "Open the sample preset at every start").changed();
        });
        ui.add_space(10.0);
        theme::card(ui, |ui| {
            theme::section(ui, "Ask before");
            changed |= crate::theme::checkbox(ui, &mut self.settings.confirm_pedal, "Writing to or clearing a slot on the pedal").changed();
            changed |= crate::theme::checkbox(
                ui,
                &mut self.settings.confirm_unsaved_switch,
                "Loading another preset, or writing over the loaded one, when the loaded preset has unsaved changes",
            )
            .changed();
            changed |= crate::theme::checkbox(ui, &mut self.settings.confirm_delete, "Deleting a preset file").changed();
        });
        if changed {
            self.settings.save();
        }
    }

    fn display_settings(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        let mut names_changed = false;
        theme::card(ui, |ui| {
            theme::section(ui, "Look");
            ui.horizontal(|ui| {
                ui.label("Theme");
                for (label, value) in [("Dark", "dark"), ("Light", "light"), ("Follow the computer", "system")] {
                    if ui.selectable_label(self.settings.theme == value, label).clicked() && self.settings.theme != value {
                        self.settings.theme = value.to_owned();
                        theme::set_light(theme::wants_light(value, ui.ctx()));
                        theme::apply(ui.ctx());
                        changed = true;
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label("Accent colour");
                for (rgb, name) in theme::ACCENTS.iter() {
                    let col = egui::Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, *rgb as u8);
                    let (rect, r) = ui.allocate_exact_size(egui::Vec2::splat(20.0), egui::Sense::click());
                    ui.painter().circle_filled(rect.center(), 8.0, col);
                    if theme::accent_rgb() == *rgb {
                        ui.painter().circle_stroke(rect.center(), 10.0, egui::Stroke::new(1.5_f32, theme::ink()));
                    }
                    if r.on_hover_text(*name).clicked() && theme::accent_rgb() != *rgb {
                        theme::set_accent(*rgb);
                        theme::apply(ui.ctx());
                        self.settings.accent = *rgb;
                        changed = true;
                    }
                }
                theme::help(ui, "The colour of selected items, buttons and the signal chain's highlights.");
            });
            ui.horizontal(|ui| {
                ui.label("Size");
                for (label, s) in [("Small", 0.9f32), ("Normal", 1.0), ("Large", 1.15), ("Extra large", 1.3)] {
                    if ui.selectable_label((self.settings.ui_scale - s).abs() < 0.01, label).clicked() {
                        self.settings.ui_scale = s;
                        ui.ctx().set_zoom_factor(s);
                        changed = true;
                    }
                }
            });
        });
        ui.add_space(10.0);
        theme::card(ui, |ui| {
            theme::section(ui, "Names");
            ui.horizontal(|ui| {
                ui.label("Effect names");
                for (label, real) in [("Pedal names", false), ("Real gear names", true)] {
                    if ui.selectable_label(self.settings.real_names == real, label).clicked() && self.settings.real_names != real {
                        self.settings.real_names = real;
                        crate::realnames::set(real);
                        names_changed = true;
                    }
                }
                theme::help(ui, "Real gear names show what each effect is modelled on, e.g. \"Klon Centaur\" instead of \"Minotaur\". Hover an effect in the picker to see the other name. Effects with no real-world model keep the pedal's name. These names are trademarks of their owners, who have nothing to do with Line 6 or ToneStrand; they are used only to describe the sound.");
            });
        });
        if names_changed {
            // The library cards keep names from their last look.
            self.scan_library();
        }
        if changed || names_changed {
            self.settings.save();
        }
    }

    fn editor_settings(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        theme::card(ui, |ui| {
            theme::section(ui, "Effects");
            ui.horizontal(|ui| {
                if crate::theme::checkbox(ui, &mut self.settings.focus_default, "Open effects in Focus mode when available").changed() {
                    crate::editors::focus_set_default(self.settings.focus_default);
                    changed = true;
                }
                theme::help(
                    ui,
                    "Focus mode steers an effect's character on an X-Y pad over its photo, instead of turning its knobs one by one. \
                     This opens every effect that has Focus tones that way; the Focus button in the block's header still switches one effect, \
                     and ToneStrand remembers that choice for that effect.",
                );
            });
            // Android keeps the list a pop-up.
            if !cfg!(target_os = "android") {
                ui.horizontal(|ui| {
                    changed |=
                        crate::theme::checkbox(ui, &mut self.settings.pin_effects, "Pin the effects list beside the editor").changed();
                    theme::help(
                        ui,
                        "Keeps the list of effects open next to the selected block, to try one after another. It needs a wide window. \
                         Pin and Unpin in the list change this too.",
                    );
                });
            }
        });
        if changed {
            self.settings.save();
        }
    }

    fn library_settings(&mut self, ui: &mut egui::Ui) {
        let mut new_dir: Option<Option<PathBuf>> = None;
        theme::card(ui, |ui| {
            theme::section_help(ui, "Preset library", "The folder where your presets and setlists are kept on this computer.");
            ui.add_space(4.0);
            egui::Frame::new().fill(bg()).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::symmetric(10, 6)).show(
                ui,
                |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(self.library_dir.to_string_lossy()).monospace());
                },
            );
            ui.add_space(4.0);
            // Android's picker cannot give a folder path: the folder is fixed there.
            ui.horizontal(|ui| {
                if cfg!(target_os = "android") {
                    return;
                }
                if theme::primary_button(ui, "Choose folder...").clicked() {
                    let id = crate::platform::FileDialog::new().set_directory(&self.library_dir).pick_folder();
                    self.start_pick(id, picks::Pick::LibraryFolder);
                }
                if ui.button("Show in Explorer").clicked() {
                    let _ = std::fs::create_dir_all(&self.library_dir);
                    crate::folders::open_in_explorer(&self.library_dir);
                }
                if ui
                    .add_enabled(self.settings.library.is_some(), egui::Button::new("Use the default"))
                    .on_hover_text(Self::default_library_dir().to_string_lossy())
                    .clicked()
                {
                    new_dir = Some(None);
                }
            });
            if cfg!(target_os = "android") {
                let allowed = matches!(self.effective_storage(), crate::platform::Storage::Shared(_));
                ui.label(format!("Storage access: {}", if allowed { "allowed" } else { "not allowed" }));
                if crate::platform::android_api() >= 30 {
                    ui.label(RichText::new("On Android 11 and newer, files put in this folder by other apps (a sync app, a PC over USB) or by an earlier install of ToneStrand are not visible here.").small().color(muted()));
                }
            }
            let files = self.library.len();
            ui.label(
                RichText::new(format!("{files} preset file{} in the top folder", if files == 1 { "" } else { "s" })).small().color(muted()),
            );
        });
        if let Some(d) = new_dir {
            self.set_library_dir(d);
        }
        ui.add_space(10.0);

        let mut tone_change: Option<Option<String>> = None;
        theme::card(ui, |ui| {
            theme::section_help(ui, "IR and NAM library", "The folder where your IRs (.wav) and NAM captures (.nam) are kept, with their converted files. By default it's \"IRs and NAM\" inside your preset library; it's left out of the preset folders.");
            ui.add_space(4.0);
            egui::Frame::new().fill(bg()).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::symmetric(10, 6)).show(
                ui,
                |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(self.tone_dir().to_string_lossy()).monospace());
                },
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if cfg!(target_os = "android") {
                    return;
                }
                if ui.button("Choose folder...").clicked() {
                    let id = crate::platform::FileDialog::new().set_directory(self.tone_dir()).pick_folder();
                    self.start_pick(id, picks::Pick::ToneFolder);
                }
                if ui.button("Show in Explorer").clicked() {
                    crate::folders::open_in_explorer(&self.tone_dir());
                }
                if ui.add_enabled(self.settings.tone_library.is_some(), egui::Button::new("Use the default")).clicked() {
                    tone_change = Some(None);
                }
            });
        });
        if let Some(t) = tone_change {
            self.settings.tone_library = t;
            self.settings.save();
            self.scan_tones();
            self.scan_library();
        }
        ui.add_space(10.0);
        self.t3k_settings_card(ui);
    }

    fn pedal_settings(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        let mut pick = None;
        theme::card(ui, |ui| {
            theme::section_help(
                ui,
                "Unit",
                "New presets are made for this unit when no pedal is connected. A connected pedal always decides.",
            );
            ui.add_enabled_ui(self.connected.is_none(), |ui| {
                egui::ComboBox::from_id_salt("settings-unit").width(260.0).selected_text(crate::units::unit_name(self.unit)).show_ui(
                    ui,
                    |ui| {
                        for (d, n) in crate::snapshots::UNITS {
                            if ui.selectable_label(d == self.unit, n).clicked() && d != self.unit {
                                pick = Some(d);
                            }
                        }
                    },
                );
            });
        });
        if let Some(d) = pick {
            self.set_unit(d);
        }
        ui.add_space(10.0);

        theme::card(ui, |ui| {
            theme::section(ui, "Connection");
            ui.horizontal(|ui| {
                changed |= crate::theme::checkbox(ui, &mut self.settings.auto_reconnect, "Connect again when the link drops").changed();
                theme::help(ui, "After the link drops (the pedal unplugged, it stopped answering, or the ToneStrand Box went away), ToneStrand tries again a few times, a little later each time; a USB pedal that has left the list is waited for. It does not do this after you press Disconnect.");
            });
            ui.horizontal(|ui| {
                if crate::theme::checkbox(ui, &mut self.settings.record_pedal_messages, "Write the pedal's own messages to Activity").changed() {
                    crate::device::set_record_messages(self.settings.record_pedal_messages);
                    changed = true;
                }
                theme::help(ui, "For finding out what a pedal says when you press a footswitch or turn a knob on it, to report a problem or help add support. Turn it on, do it on the pedal, then copy the Activity list (Activity, Copy). Leave it off otherwise.");
            });
        });
        ui.add_space(10.0);

        theme::card(ui, |ui| {
            theme::section(ui, "Backups made before a write");
            let mut kept = false;
            let s = &mut self.settings;
            ui.horizontal(|ui| {
                kept |= crate::theme::radio_value(ui, &mut s.backup_by_age, false, "Keep the newest of each slot:").changed();
                kept |= ui.add_enabled(!s.backup_by_age, egui::DragValue::new(&mut s.backup_per_slot).range(1..=999)).changed();
            });
            ui.horizontal(|ui| {
                kept |= crate::theme::radio_value(ui, &mut s.backup_by_age, true, "Keep this many days:").changed();
                kept |= ui.add_enabled(s.backup_by_age, egui::DragValue::new(&mut s.backup_days).range(1..=3650)).changed();
            });
            let old = if crate::files::HAS_RECYCLE_BIN { "go to the Recycle Bin" } else { "are deleted for good" };
            ui.label(
                RichText::new(format!(
                    "Only for the copies ToneStrand makes by itself before a write: old ones {old}. Backups you start yourself are never deleted."
                ))
                .small()
                .color(muted()),
            );
            if kept {
                crate::device::set_backup_retention(self.settings.backup_retention());
                changed = true;
            }
        });
        ui.add_space(10.0);

        theme::card(ui, |ui| {
            theme::section_help(
                ui,
                "ToneStrand Boxes",
                "Boxes this computer is paired with. Forgetting one means pairing it again before you can connect.",
            );
            changed |= crate::theme::checkbox(ui, &mut self.settings.discover_boxes, "Look for boxes on the network")
                .on_hover_text("Takes effect the next time the app starts")
                .changed();
            ui.add_space(4.0);
            if self.settings.saved.is_empty() && self.settings.tokens.is_empty() {
                ui.label(RichText::new("No paired boxes yet. Pair one from the left panel.").color(muted()));
            }
            let mut forget = None;
            for (i, b) in self.settings.saved.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&b.name).strong());
                    ui.label(RichText::new(&b.host).small().color(muted()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Forget").clicked() {
                            forget = Some(i);
                        }
                    });
                });
                // The box's Bluetooth MIDI switch: read when the page shows it, changed with the pairing token.
                let connected_here =
                    self.link.is_some() && matches!(&self.last_target, Some(crate::device::Target::Box { host, .. }) if *host == b.host);
                let token = self.settings.token_for(b);
                let row = self.ble_midi.entry(b.host.clone()).or_default();
                row.poll();
                if !row.asked && row.job.is_none() {
                    row.ask(&b.host);
                }
                if row.job.is_some() || row.recheck_at.is_some() {
                    ui.ctx().request_repaint_after(Duration::from_millis(300));
                }
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    match &row.state {
                        _ if row.job.is_some() => {
                            ui.add(egui::Spinner::new().size(12.0));
                            ui.label(RichText::new("Bluetooth MIDI ...").small().color(muted()));
                        }
                        Some(Ok(boxes::BleMidi::Known { enabled, .. })) => {
                            let mut on = *enabled;
                            if crate::theme::checkbox(ui, &mut on, "Bluetooth MIDI").changed() {
                                if connected_here {
                                    row.msg = Some("Disconnect from this Box first: it restarts when you change this.".into());
                                } else if let Some(t) = &token {
                                    row.set(&b.host, t, on);
                                } else {
                                    row.msg = Some("Pair with this Box first (left panel).".into());
                                }
                            }
                            theme::help(
                                ui,
                                "Lets a setlist app (OnSong and others) change presets on the pedal over Bluetooth. Off unless you switch it on. \
                                 The Box restarts when you change it, so ToneStrand must not be connected to it. While it is on, anyone within \
                                 Bluetooth range can pair with the Box, and the Box's Wi-Fi gets slower (in one test, replies took about 48 ms instead of 7 ms).",
                            );
                        }
                        Some(Ok(boxes::BleMidi::Unsupported)) => {
                            ui.label(RichText::new("Bluetooth MIDI: needs newer Box firmware").small().color(muted()));
                        }
                        Some(Err(_)) | None => {
                            ui.label(RichText::new("Bluetooth MIDI: the Box did not answer").small().color(muted()));
                            if row.recheck_at.is_none() && ui.small_button("Check again").clicked() {
                                row.asked = false;
                            }
                        }
                    }
                });
                if let Some(m) = &row.msg {
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.label(RichText::new(m).small().color(orange()));
                    });
                }
            }
            if let Some(i) = forget {
                let b = self.settings.saved.remove(i);
                self.settings.tokens.remove(&boxes::box_key(&b));
                self.settings.tokens.remove(&b.host);
                changed = true;
            }
            if !self.settings.tokens.is_empty() {
                ui.add_space(4.0);
                // Two steps: it cannot be undone, and every Box has to be paired again with its button.
                let ask_id = egui::Id::unique("forget-all-pairings-asked");
                let asked = ui.ctx().data(|d| d.get_temp::<bool>(ask_id)).unwrap_or(false);
                if !asked {
                    if ui.button(RichText::new("Forget all pairings").color(bad())).clicked() {
                        ui.ctx().data_mut(|d| d.insert_temp(ask_id, true));
                    }
                } else {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Forget every pairing? Each Box has to be paired again with its button.").color(orange()));
                        if ui.button(RichText::new("Yes, forget all").color(bad())).clicked() {
                            self.settings.tokens.clear();
                            self.settings.saved.clear();
                            changed = true;
                            self.note(LogLevel::Info, "All box pairings forgotten.");
                            ui.ctx().data_mut(|d| d.insert_temp(ask_id, false));
                        }
                        if ui.button("Cancel").clicked() {
                            ui.ctx().data_mut(|d| d.insert_temp(ask_id, false));
                        }
                    });
                }
            }
        });
        if changed {
            self.settings.save();
        }
    }

    fn effect_settings(&mut self, ui: &mut egui::Ui) {
        let mut reload = false;
        theme::card(ui, |ui| {
            theme::section_help(ui, "Effects list", "Effect and amp names, knob ranges and colours come from HX Edit's files when it is installed and up to date, otherwise from the list built into ToneStrand.");
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                match &self.catalog {
                    Some(c) => theme::pill(ui, &format!("Loaded  •  {} models", c.model_count()), good()),
                    None => theme::pill(ui, "Not found", orange()),
                }
                let custom = self.settings.hx_edit.clone();
                let text = match self.catalog.as_ref().map(|c| c.source()) {
                    Some(crate::catalog::CatalogSource::HxEdit(dir)) => format!("From HX Edit ({})", dir.display()),
                    Some(crate::catalog::CatalogSource::Builtin { hx_edit_version }) => {
                        use super::BuiltinWhy::*;
                        let base = format!("Built into ToneStrand (HX Edit {hx_edit_version})");
                        match (self.catalog_why.unwrap_or(NotInstalled), custom) {
                            (FolderHasNoFiles, Some(p)) => format!("{base}. The folder {p} is not used: no HX Edit files there."),
                            (FolderOlder, Some(p)) => format!("{base}. The folder {p} is not used: the built-in list is newer."),
                            (InstalledOlder, _) => format!("{base}. HX Edit's list is older."),
                            _ => format!("{base}. HX Edit not found."),
                        }
                    }
                    None => custom.unwrap_or_else(|| "Looking in the usual place".into()),
                };
                ui.label(RichText::new(text).small().color(muted()));
            });
            ui.horizontal(|ui| {
                // Android has no HX Edit: the built-in list is used.
                if !cfg!(target_os = "android") {
                    if ui.button("Choose folder...").clicked() {
                        let id = crate::platform::FileDialog::new().pick_folder();
                        self.start_pick(id, picks::Pick::HxEditFolder);
                    }
                    if ui.add_enabled(self.settings.hx_edit.is_some(), egui::Button::new("Use the usual place")).clicked() {
                        self.settings.hx_edit = None;
                        self.settings.save();
                        reload = true;
                    }
                }
                if ui.button("Load again").clicked() {
                    reload = true;
                }
            });
        });
        if reload {
            self.reload_catalog();
        }
        ui.add_space(10.0);

        // ---- NAM A2 Lite (optional community firmware).
        let mut changed = false;
        let mut convert = false;
        theme::card(ui, |ui| {
            theme::section_help(
                ui,
                "NAM captures (optional firmware)",
                "For pedals running the community \"NAM A2 Lite\" firmware (HX Stomp, HX Stomp XL and HX Effects, firmware 3.80). \
                 That firmware plays Neural Amp Modeler captures in a block that takes the place of the mono Xenomorph Fuzz. \
                 It is unofficial: install it only if you accept the risk. This app doesn't install firmware.",
            );
            ui.horizontal(|ui| {
                if crate::theme::checkbox(ui, &mut self.settings.nam_lite, "My pedal runs the NAM A2 Lite firmware").changed() {
                    crate::nam::set_enabled(self.settings.nam_lite);
                    changed = true;
                }
                theme::help(
                    ui,
                    "When on, the editor shows the block as \"NAM A2 Lite\" with its own knobs (Input, Treble, Output, Polarity, Bass, Mid, Model, Mid Freq, Q, High Cut). \
                     On the HX Stomp and XL it is under Amp -> NAM; on the HX Effects under Distortion -> Mono. \
                     Presets store it as the mono Xenomorph Fuzz, as the firmware does. Up to 3 per preset, about 23% of the DSP each.",
                );
            });
            if self.settings.nam_lite && !crate::nam::UNITS.contains(&self.unit) {
                ui.label(
                    RichText::new(format!(
                        "Not shown for the {}: the firmware is for the HX Stomp, HX Stomp XL and HX Effects.",
                        crate::units::unit_name(self.unit)
                    ))
                    .small()
                    .color(orange()),
                );
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if theme::primary_button(ui, "Convert .nam to IR...").clicked() {
                    convert = true;
                }
                theme::help(
                    ui,
                    "Turns NAM captures (3-channel \"A2 Lite\" size, 48 kHz) into .wav files. Import a .wav into a User IR slot with HX Edit, \
                     then set the NAM block's Model knob to that slot's number. The .wav isn't a sound: it carries the capture.",
                );
                changed |= crate::theme::checkbox(ui, &mut self.settings.nam_use_level, "Match input level").on_hover_text("Use the capture's recorded input level, so Input 5.0 drives it as the capture did").changed();
                changed |= crate::theme::checkbox(ui, &mut self.settings.nam_use_loudness, "Even out loudness").on_hover_text("Use the capture's loudness so captures play at about the same volume").changed();
            });
        });
        if convert {
            self.convert_nam_files();
        }
        ui.add_space(10.0);

        // ---- HXtra (optional community firmware, HX Stomp).
        theme::card(ui, |ui| {
            theme::section_help(
                ui,
                "HXtra (optional firmware)",
                "For HX Stomps running the community \"HXtra\" firmware, which adds snapshots 4-6. \
                 It is unofficial: install it only if you accept the risk. This app doesn't install firmware.",
            );
            ui.horizontal(|ui| {
                changed |= crate::theme::checkbox(ui, &mut self.settings.hxtra, "HXtra firmware (HX Stomp)").changed();
                theme::help(
                    ui,
                    "Shows the snapshots 4-6 that HXtra keeps in a preset, next to snapshots 1-3, and marks presets that have them \
                     in the library. Read-only for now: switch to them and edit them on the pedal. \
                     Pedal backups (.hxpreset) keep them; .hlx files don't.",
                );
            });
        });
        if changed {
            self.settings.save();
        }
    }

    fn about_settings(&mut self, ui: &mut egui::Ui) {
        theme::card(ui, |ui| {
            ui.vertical_centered(|ui| {
                if let Some(t) = theme::logo(ui.ctx(), theme::Logo::WithName) {
                    ui.add(egui::Image::new(&t).fit_to_exact_size(Vec2::new(300.0, 121.0)));
                }
                ui.label(RichText::new(format!("ToneStrand {}", env!("CARGO_PKG_VERSION"))).color(muted()));
                ui.label(RichText::new("Preset editor for Helix-family pedals, over USB or a ToneStrand Box").small().color(muted()));
            });
        });
        ui.add_space(10.0);
        // Nothing on Android, which has its updates elsewhere.
        if self.update_settings(ui) {
            self.settings.save();
        }
    }
}
