//! Settings > Assistant: switching the AI assistant (MCP) on, how it may work, and what it knows about your rig.

use super::*;
use tonestrand_core::llmbridge::connect;
use tonestrand_core::llmbridge::settings::{Access, Guitar, MAX_GUITARS};

const PLAYS_THROUGH: [&str; 6] = [
    "Headphones",
    "Studio monitors",
    "FRFR or PA speaker",
    "Guitar amp, power amp in",
    "Guitar amp, front input",
    "Audio interface to a computer",
];

impl App {
    pub(super) fn assistant_settings(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        theme::card(ui, |ui| {
            theme::section(ui, "AI assistant");
            ui.horizontal(|ui| {
                changed |= crate::theme::checkbox(ui, &mut self.settings.llm.enabled, "Let an AI assistant work with ToneStrand").changed();
                theme::help(
                    ui,
                    "Turns on a local connection (this computer only) that an AI app such as Claude can use through MCP to look up effects, build presets and change the preset you are editing. It is off until you switch it on, and you can stop it any time.",
                );
            });
            if let Some(e) = &self.llm.error {
                ui.label(RichText::new(format!("Could not start: {e}")).color(bad()));
            } else if self.llm.server.is_some() {
                ui.label(RichText::new("On. Waiting for your AI app to connect.").color(good()));
            }
            changed |= ui.ctx().input(|i| i.pointer.any_released()) && self.settings.llm.enabled;
        });
        ui.add_space(10.0);
        theme::card(ui, |ui| {
            theme::section(ui, "What the assistant may do");
            ui.label(
                RichText::new(
                    "Each ability has its own level. Changes you make apply at once. The assistant cannot see or change these choices.",
                )
                .small()
                .color(muted()),
            );
            ui.add_space(4.0);
            let l = &mut self.settings.llm;
            let mut live = l.live_access();
            if access_row(
                ui,
                "Edit the preset loaded on the pedal",
                &[Access::Off, Access::Ask, Access::Allowed],
                &mut live,
                "Off: the assistant only makes drafts, copies in a new tab that never reach the pedal. Ask each time: every change shows what it will do and waits for your click. Allowed: small changes apply at once and you can still undo or flip between before and after. Changes are never saved to a slot by this ability, and raising a level, gain, mix or feedback past a safe limit always asks.",
            ) {
                l.set_live_access(live);
                changed = true;
            }
            changed |= access_bool_row(ui, "Read my saved presets", &mut l.read_saved, "So you can ask for \"a lead like my Pneuma one\". It sees the effects, settings and snapshots of presets saved in your library and backups. It cannot change or delete them, and file locations are not shared.");
            changed |= access_bool_row(ui, "Remember my taste", &mut l.remember_taste, "When you tell it something clear (\"too dark\", \"I love this reverb\") it can keep a short note here, and the next sound starts closer. You can edit or remove every note.");
            changed |= access_bool_row(ui, "Look for NAM captures on TONE3000 (my pedal runs them)", &mut l.captures, "Needs the NAM capture firmware on your pedal and your TONE3000 sign-in (Settings > Libraries). The assistant can only search; it never sees your sign-in and cannot download. It can open the search for you, and you choose and download. Placing a capture in a preset stays with you.");
            let mut aud = l.audition;
            if access_row(
                ui,
                "Try its drafts on my pedal",
                &[Access::Off, Access::Ask, Access::Allowed],
                &mut aud,
                "Lets the assistant load one of its drafts on the pedal, in place of the loaded preset, so it can measure it with Listen. Nothing is saved to a slot, and your own preset comes back when it finishes. It is refused while the loaded preset has unsaved changes that ToneStrand can see. Ask each time shows the card before each load.",
            ) {
                l.audition = aud;
                changed = true;
            }
            let mut snap = l.snapshot_edits;
            if access_row(
                ui,
                "Change one snapshot's own settings on the pedal",
                &[Access::Off, Access::Ask, Access::Allowed],
                &mut snap,
                "On the pedal's loaded preset, lets the assistant turn a block on or off, or set a knob that already has its own value per snapshot, in the snapshot that is switched on (it asks you before switching snapshots). Off leaves this to drafts, which can change any snapshot without touching the pedal. Ask each time shows each change and waits for your click.",
            ) {
                l.snapshot_edits = snap;
                changed = true;
            }
            let mut ctl = l.controllers;
            if access_row(
                ui,
                "Set up expression pedals",
                &[Access::Off, Access::Ask, Access::Allowed],
                &mut ctl,
                "Lets the assistant put a knob on an expression pedal (with the ends you would hear at heel and toe) and take it off again, on the loaded preset or in a draft. It never touches snapshot, footswitch or MIDI assignments. Ask each time shows the change and waits for your click. A pedal that could sweep a level, gain, mix or feedback past its safe limit always asks.",
            ) {
                l.controllers = ctl;
                changed = true;
            }
            let mut midi = l.midi_cc;
            if access_row(
                ui,
                "Switch blocks on and off from MIDI",
                &[Access::Off, Access::Ask, Access::Allowed],
                &mut midi,
                "Lets the assistant make a MIDI CC number turn a block on and off (for a MIDI foot controller or a DAW), and take it off again, on the loaded preset or in a draft. On the pedal it rewrites the preset in the edit buffer (the pedal has no request of its own for this), checks it by reading it back, and never saves to a slot. Ask each time shows the change and waits for your click. Not tried on a pedal yet.",
            ) {
                l.midi_cc = midi;
                changed = true;
            }
            let mut hlx = l.hlx_files;
            if access_row(
                ui,
                "Use my .hlx files (library)",
                &[Access::Off, Access::Ask, Access::Allowed],
                &mut hlx,
                "Lets the assistant list the .hlx files in your library, open one as a draft (the file is never changed) and save a draft as a new .hlx in the folder \"Assistant presets\". It sees file names only, never where they are, and never overwrites a file. Ask each time confirms every file it writes; reading needs only that this is not Off.",
            ) {
                l.hlx_files = hlx;
                changed = true;
            }
            let mut slot = l.slot_write;
            if access_row(
                ui,
                "Write presets into pedal slots",
                &[Access::Off, Access::Ask, Access::Allowed],
                &mut slot,
                "Off: the assistant can only suggest where a preset should go. Ask each time: it shows which slot, what it holds now and what replaces it, and waits for your click. Allowed: it writes without asking each time. Either way the slot is backed up first (Pedal backups in your library) and the preset is checked against your unit.",
            ) {
                if slot == Access::Allowed {
                    // The change is made only when the player confirms.
                    self.llm.slot.confirm_allowed = true;
                } else {
                    l.slot_write = slot;
                    changed = true;
                }
            }
            let mut moves = l.slot_changes;
            if access_row(
                ui,
                "Rename, copy, move and swap slots",
                &[Access::Off, Access::Ask],
                &mut moves,
                "Off: the assistant can only suggest it. Ask each time: it shows every slot involved, what each holds now and what it will hold, and waits for your click, so there is no \"Allowed\" level. A slot that is replaced or emptied is backed up first (Pedal backups in your library). The preset loaded on the pedal is never replaced or emptied.",
            ) {
                l.slot_changes = moves;
                changed = true;
            }
            let mut listen = if l.listen { Access::Ask } else { Access::Off };
            if access_row(
                ui,
                "Listen to my pedal (measurements only)",
                &[Access::Off, Access::Ask],
                &mut listen,
                "Over USB or the Box. The assistant can ask ToneStrand to record you playing, or to play a quiet test sweep through the pedal, and gets back numbers: loudness and frequency curve. It never gets the recording, and every listening waits for your click, so there is no \"Allowed\" level. The test sweep comes out of whatever the pedal is connected to.",
            ) {
                l.listen = listen != Access::Off;
                changed = true;
            }
            ui.add_space(4.0);
            ui.label(
                RichText::new("Every write to a slot backs the slot up first. Raising a level past its cap always asks you.")
                    .small()
                    .color(muted()),
            );
        });
        ui.add_space(10.0);
        theme::card(ui, |ui| {
            theme::section(ui, "Your taste and loudness");
            ui.add_space(6.0);
            ui.label(RichText::new("Loudness reference").strong());
            let mut typed = false;
            ui.horizontal(|ui| {
                let lv = &mut self.settings.llm.levels;
                typed |= ui.add(egui::DragValue::new(&mut lv.target_lufs).range(-50.0..=-6.0).speed(0.1).suffix(" LUFS")).changed();
                ui.label("for my main rhythm sound; solos");
                changed |= ui.add(egui::DragValue::new(&mut lv.solo_db).range(0.0..=8.0).speed(0.1).suffix(" dB")).changed();
                ui.label("louder");
                theme::help(ui, "The loudness the assistant levels your snapshots and presets to. Type a number, or measure the preset on your pedal now. There is no Line 6 standard (players use about -23 to -17 LUFS); -20 is only a starting value. Always measured from you playing, never from the test sweep. Only you change it; the assistant can suggest a change.");
            });
            if typed {
                self.settings.llm.levels.from = "typed by the player".into();
                changed = true;
            }
            ui.horizontal(|ui| {
                let busy = self.llm.level_measure.is_some();
                if ui.add_enabled(!busy && self.settings.llm.listen, egui::Button::new("Measure the preset on the pedal (10 s of playing)")).on_hover_text("Needs \"Let the assistant listen\" switched on and the pedal connected. Play your main rhythm part while it listens; the result becomes the reference.").clicked() {
                    self.llm_measure_reference();
                }
                if !self.llm.level_note.is_empty() {
                    ui.label(RichText::new(self.llm.level_note.clone()).small().color(muted()));
                }
            });
            ui.label(RichText::new(format!("From: {}", self.settings.llm.levels.from)).small().color(muted()));
            if self.settings.llm.remember_taste || !self.settings.llm.taste_notes.is_empty() {
                let mut remove = None;
                for (i, n) in self.settings.llm.taste_notes.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        changed |= ui.add(egui::TextEdit::singleline(n).desired_width(480.0)).changed();
                        if ui.button("Remove").clicked() {
                            remove = Some(i);
                        }
                    });
                }
                if let Some(i) = remove {
                    self.settings.llm.taste_notes.remove(i);
                    changed = true;
                }
                if self.settings.llm.taste_notes.is_empty() {
                    ui.label(RichText::new("No notes yet.").small().color(muted()));
                }
            }
        });
        ui.add_space(10.0);
        theme::card(ui, |ui| {
            theme::section(ui, "Connect your AI app");
            ui.label("Add ToneStrand to an AI app that is installed on this computer. Only the app's list of MCP servers changes: your other entries stay, and the old file is copied beside it first. Restart the app afterwards.");
            let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "tonestrand".into());
            let env = connect::Env::current();
            for app in connect::App::ALL {
                let files = env.as_ref().map(|e| connect::files(app, e)).unwrap_or_default();
                ui.horizontal(|ui| {
                    if ui.add_enabled(!files.is_empty(), egui::Button::new(format!("Add to {}", app.label()))).clicked() {
                        let msg: Vec<String> = files
                            .iter()
                            .map(|f| match connect::setup(app, f, &exe, std::time::SystemTime::now()) {
                                Ok(connect::Outcome::Added) => "added".to_owned(),
                                Ok(connect::Outcome::Updated) => "updated to this program".to_owned(),
                                Ok(connect::Outcome::AlreadySet) => "already set up".to_owned(),
                                Ok(connect::Outcome::Refused(why)) => format!("left untouched: {why}"),
                                Err(e) => format!("failed: {e}"),
                            })
                            .collect();
                        self.llm.connect_notes.retain(|(a, _)| a != app.label());
                        self.llm.connect_notes.push((app.label().to_owned(), msg.join("; ")));
                    }
                    let note = self.llm.connect_notes.iter().find(|(a, _)| a == app.label()).map(|(_, m)| m.clone());
                    let text = note.unwrap_or_else(|| {
                        if files.is_empty() {
                            "not found on this computer".to_owned()
                        } else {
                            files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>().join(", ")
                        }
                    });
                    ui.label(RichText::new(text).small().color(muted()));
                });
            }
            ui.add_space(4.0);
            ui.label(
                RichText::new("Any other AI app that can run a local MCP server: add one that runs this program with --mcp:")
                    .small()
                    .color(muted()),
            );
            let snippet =
                serde_json::to_string_pretty(&serde_json::json!({"mcpServers": {"tonestrand": {"command": exe, "args": ["--mcp"]}}}))
                    .unwrap_or_default();
            ui.add(
                egui::TextEdit::multiline(&mut snippet.as_str())
                    .desired_rows(7)
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Monospace),
            );
            if ui.button("Copy").clicked() {
                ui.ctx().copy_text(snippet);
            }
            ui.label(
                RichText::new("The AI looks up gear, songs and articles with its own web search; ToneStrand never goes online for it.")
                    .small()
                    .color(muted()),
            );
        });
        ui.add_space(10.0);
        theme::card(ui, |ui| {
            theme::section(ui, "Your rig");
            ui.horizontal(|ui| {
                changed |= crate::theme::checkbox(ui, &mut self.settings.llm.share_rig, "Tell the assistant about my rig").changed();
                theme::help(ui, "The same preset sounds very different through headphones and through a guitar amp. Nothing here is shared unless this is on, and it goes only to the AI app you connected.");
            });
            self.settings.llm.rig.tidy();
            let share = self.settings.llm.share_rig;
            let rig = &mut self.settings.llm.rig;
            ui.add_enabled_ui(share, |ui| {
                ui.label(RichText::new("Your guitars").color(muted()));
                let mut remove = None;
                for (i, g) in rig.guitars.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        changed |= crate::theme::radio_value(ui, &mut rig.current, i, "").on_hover_text("The guitar you are playing now").changed();
                        changed |= ui.add(egui::TextEdit::singleline(&mut g.name).hint_text("Guitar, e.g. Stratocaster").desired_width(170.0)).changed();
                        changed |= ui.add(egui::TextEdit::singleline(&mut g.pickups).hint_text("Pickups, e.g. single coils").desired_width(170.0)).changed();
                        changed |= ui.add(egui::TextEdit::singleline(&mut g.tuning).hint_text("Tuning").desired_width(90.0)).changed();
                        if ui.button("Remove").clicked() {
                            remove = Some(i);
                        }
                    });
                }
                if let Some(i) = remove {
                    rig.guitars.remove(i);
                    changed = true;
                }
                ui.horizontal(|ui| {
                    if rig.guitars.len() < MAX_GUITARS && ui.button("Add a guitar").clicked() {
                        rig.guitars.push(Guitar::default());
                        changed = true;
                    }
                    theme::help(ui, "The selected guitar is the one you are playing now. The assistant builds sounds for it, and can say when another of your guitars would suit a song better. You can change it from the assistant strip while it works.");
                });
                ui.add_space(4.0);
                egui::Grid::new("rig-grid").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                    ui.label("Plays through");
                    egui::ComboBox::from_id_salt("rig-through").selected_text(if rig.plays_through.is_empty() { "Choose" } else { rig.plays_through.as_str() }).show_ui(ui, |ui| {
                        for p in PLAYS_THROUGH {
                            changed |= ui.selectable_value(&mut rig.plays_through, p.to_owned(), p).changed();
                        }
                    });
                    ui.end_row();
                    ui.label("Style and taste");
                    changed |= ui.add(egui::TextEdit::singleline(&mut rig.style_and_taste).hint_text("e.g. clean and bright, not too much gain").desired_width(420.0)).changed();
                    ui.end_row();
                });
            });
        });
        ui.add_space(10.0);
        theme::card(ui, |ui| {
            theme::section(ui, "Assistant log");
            ui.horizontal(|ui| {
                ui.label(RichText::new("What the assistant asked for, and what you answered. Kept between sessions.").small().color(muted()));
                theme::help(ui, "One line per request, newest first, with the time. Lines starting with \"you:\" are your own clicks: approving, declining, undoing. Only short descriptions are kept, never file locations, sign-ins or recordings.");
            });
            self.llm_audit_open();
            let lines: Vec<String> = self.llm_audit_lines();
            if lines.is_empty() {
                ui.label(RichText::new("Nothing yet.").color(muted()));
            } else {
                egui::ScrollArea::vertical().id_salt("assistant-log").max_height(220.0).auto_shrink([false, true]).show(ui, |ui| {
                    for l in lines.iter().rev() {
                        let mine = l.contains("  you: ");
                        let text = RichText::new(l).small().monospace();
                        ui.label(if mine { text.color(ink()) } else { text.color(muted()) });
                    }
                });
            }
            ui.horizontal(|ui| {
                if !cfg!(target_os = "android") && ui.button("Show log file").clicked() {
                    if let Some(f) = self.llm_audit_file() {
                        if let Some(dir) = f.parent() {
                            crate::folders::open_in_explorer(dir);
                        }
                    }
                }
                if ui.add_enabled(!lines.is_empty(), egui::Button::new("Clear the log")).clicked() {
                    self.llm_audit_clear();
                }
                if let Some(f) = self.llm_audit_file() {
                    theme::help(ui, &format!("The file: {}", f.display()));
                }
            });
        });
        if self.llm.slot.confirm_allowed {
            let mut choice = None;
            egui::Window::new("Let the assistant write to slots without asking?")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ui.ctx(), |ui| {
                    ui.set_max_width(480.0);
                    ui.label("With Allowed, the assistant can replace presets in your pedal's slots without showing you first. Each slot is backed up before it is replaced, and you can restore it from Pedal backups, but you will only see what happened afterwards in the assistant log.");
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if theme::primary_button(ui, "Allow without asking").clicked() {
                            choice = Some(Access::Allowed);
                        }
                        if ui.button("Ask each time instead").clicked() {
                            choice = Some(Access::Ask);
                        }
                        if ui.button("Cancel").clicked() {
                            choice = Some(self.settings.llm.slot_write);
                        }
                    });
                });
            if let Some(c) = choice {
                self.llm.slot.confirm_allowed = false;
                changed |= c != self.settings.llm.slot_write;
                self.settings.llm.slot_write = c;
            }
        }
        if changed {
            self.settings.save();
        }
    }
}

/// One ability row: its name, the levels it offers as radio buttons, and a help bubble. True when the level changed.
fn access_row(ui: &mut egui::Ui, name: &str, levels: &[Access], current: &mut Access, help: &str) -> bool {
    let before = *current;
    // The name takes the whole width and wraps (never cut off, at any window size or text size); the levels sit below it.
    ui.add_space(2.0);
    ui.add(egui::Label::new(name).wrap());
    ui.horizontal_wrapped(|ui| {
        for &lv in levels {
            crate::theme::radio_value(ui, current, lv, lv.label());
        }
        theme::help(ui, help);
    });
    ui.add_space(2.0);
    *current != before
}

/// An ability that can only be off or allowed (reading, taste, captures change nothing on the pedal).
fn access_bool_row(ui: &mut egui::Ui, name: &str, on: &mut bool, help: &str) -> bool {
    let mut a = if *on { Access::Allowed } else { Access::Off };
    let changed = access_row(ui, name, &[Access::Off, Access::Allowed], &mut a, help);
    *on = a != Access::Off;
    changed
}
