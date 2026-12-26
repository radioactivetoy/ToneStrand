//! The Studio layout and the editor area, and the refusal banner over the block panel.

use super::*;

/// The least height the chain area keeps when the divider is dragged, and the least the block panel keeps.
const CHAIN_MIN_H: f32 = 120.0;
const DOCK_MIN_H: f32 = 170.0;
/// Windows narrower than this (in points) are phones: the app says it is made for tablets.
const PHONE_WIDTH: f32 = 600.0;
/// The divider's height: a bar the whole width of the window.
const DIVIDER_H: f32 = 12.0;

impl App {
    /// The editor: the open presets' tabs, the chain on a large canvas with
    /// the controllers under it, and the selected block's panel docked at the bottom.
    pub(super) fn studio_central(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default().frame(egui::Frame::new().fill(bg()).inner_margin(egui::Margin::ZERO)).show(ctx, |ui| {
            egui::TopBottomPanel::top("studio-tabs")
                .show_separator_line(false)
                .frame(egui::Frame::new().fill(bg()).inner_margin(egui::Margin { left: 14, right: 14, top: 6, bottom: 4 }))
                .show_inside(ui, |ui| self.tabs(ui));
            if self.docs.is_empty() {
                ui.ctx().request_repaint();
                return;
            }
            let i = self.active.min(self.docs.len() - 1);
            // The open preset's own bar, right under its tab.
            egui::TopBottomPanel::top("studio-preset-bar")
                .show_separator_line(true)
                .frame(egui::Frame::new().fill(card_bg()).inner_margin(egui::Margin::symmetric(14, 7)))
                .show_inside(ui, |ui| self.studio_preset_bar(ui, i));
            // The pinned effects list takes the right side, when the window has the room.
            if (self.settings.pin_effects || self.pin_override) && editors::can_pin(ui.ctx()) {
                egui::SidePanel::right("pinned-effects")
                    .resizable(false)
                    .exact_width(300.0)
                    .frame(egui::Frame::new().fill(card_bg()).inner_margin(egui::Margin::same(10)))
                    .show_inside(ui, |ui| self.pinned_panel(ui, i));
            }
            // The layout is global: 0 normal, 1 chain maximized, 2 block panel maximized.
            let layout = self.layout_override.unwrap_or(self.settings.editor_layout);
            let layout = if layout > 2 { 0 } else { layout };
            let mut new_layout: Option<u8> = None;
            // The chain takes the height it needs (scrolling past about 60% of the window)...
            let avail = ui.available_height();
            let canvas_max = (avail * 0.6).max(220.0);
            // Heights measured last frame: the chain's own (per preset; not in the block layout, where
            // the strip's height is not the chain's), the chain header row, the dock header, the strip.
            let h_id = egui::Id::new(("studio-canvas-h", i));
            let chain_h: f32 = ui.data(|d| d.get_temp(h_id)).unwrap_or(260.0);
            let hdr_id = egui::Id::new("studio-canvas-hdr");
            let hdr_h: f32 = ui.data(|d| d.get_temp(hdr_id)).unwrap_or(ui.spacing().interact_size.y);
            // A line of note above the chain, when there is one; the Maximize button floats over the chain's
            // top right, in line with the first path's title, and takes no row of its own.
            let hdr_extra = if editors::current_note(ui.ctx()).is_some() { hdr_h } else { 0.0 };
            let dock_id = egui::Id::new("studio-dock-h");
            let dock_h: f32 = ui.data(|d| d.get_temp(dock_id)).unwrap_or(56.0);
            let strip_id = egui::Id::new("studio-strip-h");
            let strip_h: f32 = ui.data(|d| d.get_temp(strip_id)).unwrap_or(34.0);
            let canvas_h = match layout {
                1 => (avail - dock_h).max(220.0),
                2 => strip_h + 16.0,
                // Where the person dragged the divider, if they did; else what the chain needs.
                _ if self.settings.chain_height > 0.0 => self.settings.chain_height.clamp(CHAIN_MIN_H, (avail - DOCK_MIN_H).max(CHAIN_MIN_H)),
                _ => chain_h.min(canvas_max) + 18.0 + hdr_extra,
            };
            egui::TopBottomPanel::top("studio-canvas")
                .resizable(false)
                .exact_height(canvas_h)
                .show_separator_line(true)
                .frame(egui::Frame::new().fill(bg()).inner_margin(egui::Margin { left: 18, right: 18, top: 6, bottom: 10 }))
                .show_inside(ui, |ui| {
                    if layout == 2 {
                        // A strip of the chain's blocks (one row per path and lane, to pick the one whose knobs
                        // are below), with the help and restore button at the right of the first row.
                        let row = ui.horizontal_top(|ui| {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                theme::help(ui, "The blocks of the chain, a line per path and lane: tap one to edit its knobs below. Restore brings the chain back.");
                                if layout_button(ui, "Restore", "Back to the normal layout") {
                                    new_layout = Some(0);
                                }
                                ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
                                    self.editor(ui, i, 4);
                                });
                            });
                        });
                        let h = row.response.rect.height();
                        if (h - strip_h).abs() > 1.0 {
                            ui.data_mut(|d| d.insert_temp(strip_id, h));
                            ui.ctx().request_repaint();
                        }
                        return;
                    }
                    if let Some(n) = editors::current_note(ui.ctx()) {
                        let header = ui.horizontal(|ui| {
                            ui.label(RichText::new(n).color(orange()));
                        });
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
                        let h = header.response.rect.height();
                        if (h - hdr_h).abs() > 1.0 {
                            ui.data_mut(|d| d.insert_temp(hdr_id, h));
                            ui.ctx().request_repaint();
                        }
                    }
                    let top = ui.cursor().min.y;
                    let right = ui.max_rect().right();
                    let out = egui::ScrollArea::vertical().id_salt("studio-canvas").auto_shrink([false, false]).show(ui, |ui| {
                        self.editor(ui, i, 1);
                    });
                    // Over the chain's top right, where only the first path's title is on the other side.
                    let corner = egui::Rect::from_min_max(egui::pos2(right - 220.0, top), egui::pos2(right - 12.0, top + 30.0));
                    ui.scope_builder(egui::UiBuilder::new().max_rect(corner).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
                        theme::help(
                            ui,
                            "Click the line between two effects to split there or add an effect, FX loop, send or return.
Click an effect to edit it; click its light or press Space to switch it on or off.
Enter changes the selected effect, Delete removes it, the arrow keys pick the next one.
Drag an effect to move it; right-click for more.",
                        );
                        if layout == 0 {
                            if layout_button(ui, "Maximize", "Give the chain the whole page") {
                                new_layout = Some(1);
                            }
                        } else if layout_button(ui, "Restore", "Back to the normal layout") {
                            new_layout = Some(0);
                        }
                    });
                    let h = out.content_size.y;
                    if (h - chain_h).abs() > 1.0 {
                        ui.data_mut(|d| d.insert_temp(h_id, h));
                        ui.ctx().request_repaint();
                    }
                });
            // The divider between the two: drag it to give the chain or the knobs more room (kept for next time);
            // a double click goes back to fitting the chain.
            if layout == 0 {
                egui::TopBottomPanel::top("studio-divider")
                    .resizable(false)
                    .exact_height(DIVIDER_H)
                    .show_separator_line(false)
                    .frame(egui::Frame::new().fill(bg()))
                    .show_inside(ui, |ui| {
                        let r = ui.max_rect();
                        let resp = ui.interact(r, egui::Id::new("studio-divider-drag"), egui::Sense::click_and_drag());
                        let active = resp.hovered() || resp.dragged();
                        if active {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
                        }
                        let col = if active { theme::accent() } else { muted() };
                        let c = r.center();
                        for dx in [-14.0, 0.0, 14.0] {
                            ui.painter().circle_filled(egui::pos2(c.x + dx, c.y), 1.6, col);
                        }
                        if resp.double_clicked() {
                            self.settings.chain_height = 0.0;
                            self.settings.save();
                        } else if resp.dragged() {
                            let h = (canvas_h + resp.drag_delta().y).clamp(CHAIN_MIN_H, (avail - DOCK_MIN_H).max(CHAIN_MIN_H));
                            self.settings.chain_height = h;
                        }
                        if resp.drag_stopped() {
                            self.settings.save();
                        }
                        resp.on_hover_text("Drag to give the chain or the knobs more room; double-click to fit the chain");
                    });
            }
            // ...and the block (or controllers) panel gets all the rest.
            egui::CentralPanel::default().frame(egui::Frame::new().fill(panel()).inner_margin(egui::Margin::symmetric(14, 8))).show_inside(
                ui,
                |ui| {
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(BLOCK_PANEL_RECT), ui.max_rect()));
                    let tab_id = egui::Id::new("studio-dock-tab");
                    // TONESTRAND_DOCK_TAB=1 starts on Controllers (for pictures).
                    let mut tab: usize = ui
                        .data(|d| d.get_temp(tab_id))
                        .unwrap_or_else(|| std::env::var("TONESTRAND_DOCK_TAB").ok().and_then(|v| v.parse().ok()).unwrap_or(0));
                    let dock_row = ui.horizontal(|ui| {
                        if let Some(t) = theme::segmented(ui, &["Block", "Controllers"], tab) {
                            tab = t;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            theme::help(
                                ui,
                                if tab == 0 {
                                    "Block: the knobs of the effect picked in the chain."
                                } else {
                                    "Controllers: what footswitches, expression pedals, snapshots and MIDI change in this preset."
                                },
                            );
                            if layout == 0 {
                                if layout_button(ui, "Maximize", "Give the knobs the whole page") {
                                    new_layout = Some(2);
                                }
                            } else if layout_button(ui, "Restore", "Back to the normal layout") {
                                new_layout = Some(0);
                            }
                        });
                    });
                    ui.data_mut(|d| d.insert_temp(tab_id, tab));
                    // The dock header's height with its margins, for the chain-maximized layout.
                    let dh = dock_row.response.rect.height() + 16.0;
                    if (dh - dock_h).abs() > 1.0 {
                        ui.data_mut(|d| d.insert_temp(dock_id, dh));
                        ui.ctx().request_repaint();
                    }
                    if layout == 1 {
                        return;
                    }
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical().id_salt(("studio-dock-scroll", tab)).auto_shrink([false, false]).show(ui, |ui| {
                        self.editor(ui, i, if tab == 0 { 2 } else { 3 });
                    });
                },
            );
            if let Some(l) = new_layout {
                self.layout_override = None;
                self.settings.editor_layout = l;
                self.settings.save();
                ui.ctx().request_repaint();
            }
        });
    }

    /// The preset's chain and knobs. part 1: the chain and the controllers; 2: only the
    /// selected block's panel (docked at the bottom).
    fn editor(&mut self, ui: &mut egui::Ui, i: usize, part: u8) {
        if i >= self.docs.len() {
            return;
        }
        let connected = self.connected.is_some();
        let mut cmds: Vec<Cmd> = Vec::new();
        let cat = self.catalog.clone();
        let picker = &mut self.picker;
        let doc = &mut self.docs[i];
        // What showing a .hlx does to it by itself (the file's shape, the selected block's values brought into range) is
        // done first and is not an edit: no undo step, and the tab is not marked changed.
        if let DocKind::Hlx { json } = &mut doc.kind {
            editors::hlx_prepare(json, &mut doc.selected, cat.as_deref());
        }
        // What the preset was before this frame's edits, for undo.
        let before = doc.before_edit();
        editors::set_part(part);
        match &mut doc.kind {
            DocKind::Hlx { json } => {
                if part != 3 {
                    editors::hlx_editor(ui, json, &mut doc.selected, &mut doc.dirty, cat.as_deref(), picker, doc.id);
                }
                if part == 3 {
                    crate::controllers::panel(ui, json, cat.as_deref(), &mut doc.dirty);
                }
            }
            DocKind::Device { preset, origin } => {
                let live = matches!(origin, Origin::Live { .. }) && connected;
                if part != 3 {
                    editors::device_editor(
                        ui,
                        editors::DeviceEdit { preset, live, cmds: &mut cmds, cat: cat.as_deref(), dirty: &mut doc.dirty, doc_id: doc.id },
                        &mut doc.selected,
                        picker,
                    );
                }
                if part == 3 {
                    editors::device_controllers(ui, preset, live, &mut cmds, cat.as_deref(), &mut doc.dirty);
                }
            }
        }
        editors::set_part(0);
        // A picker the editors just opened belongs to this document.
        if let Some(p) = picker.as_mut().filter(|p| p.doc_id.is_none()) {
            p.doc_id = Some(doc.id);
        }
        for c in cmds {
            self.send(c);
        }
        self.track_history(i, before, None);
    }

    /// On a window narrower than a tablet (a phone), one plain line at the very top: the app is made for tablets and
    /// computers, and some pages are cut off here. Closed with a tap until the app is started again.
    pub(super) fn phone_notice(&mut self, ctx: &egui::Context) {
        let id = egui::Id::new("phone-notice-closed");
        if ctx.screen_rect().width() >= PHONE_WIDTH || ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
            return;
        }
        egui::TopBottomPanel::top("phone-notice")
            .frame(egui::Frame::new().fill(card_hi()).inner_margin(egui::Margin::symmetric(10, 6)))
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("ToneStrand is made for tablets and computers. On a phone some pages are cut off.").color(orange()),
                    );
                    if ui.button("Got it").clicked() {
                        ctx.data_mut(|d| d.insert_temp(id, true));
                    }
                });
            });
    }

    /// The pedal's refusal, over the top of the block panel: accent-red, until `REFUSAL_SHOWN` has passed or it is clicked
    /// (or tapped). The Activity log and the status line keep it too.
    pub(super) fn refusal_banner(&mut self, ctx: &egui::Context) {
        let Some((text, since)) = self.refusal.clone() else { return };
        let left = REFUSAL_SHOWN.saturating_sub(since.elapsed());
        if left.is_zero() {
            self.refusal = None;
            return;
        }
        ctx.request_repaint_after(left);
        // Over the block panel when it was drawn this frame, else near the top of the window.
        let panel = ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new(BLOCK_PANEL_RECT))).unwrap_or_else(|| ctx.screen_rect());
        let width = (panel.width() - 32.0).clamp(240.0, 720.0);
        let at = egui::pos2(panel.center().x - width / 2.0, panel.top() + 12.0);
        let shown = egui::Area::new(egui::Id::new("refusal-banner"))
            .order(egui::Order::Foreground)
            .fixed_pos(at)
            .sense(egui::Sense::click())
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(bad())
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(16, 12))
                    .shadow(egui::epaint::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(90) })
                    .show(ui, |ui| {
                        ui.set_width(width - 32.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(text.as_str()).size(15.0).strong().color(Color32::WHITE));
                        });
                        ui.label(RichText::new("Click or tap to close").small().color(Color32::from_white_alpha(200)));
                    });
            });
        if shown.response.clicked() {
            self.refusal = None;
        }
    }
}
