//! The "Connect" card: picking a pedal or ToneStrand Box, the box's details, pairing, and a box seen at a new address.

use super::*;

impl App {
    pub(in crate::window) fn check_box(&mut self, host: String) {
        let (tx, rx) = channel();
        let h = host.clone();
        std::thread::spawn(move || {
            let _ = tx.send(boxes::relay_status(&h));
        });
        self.status_rx = Some((host, rx));
    }

    pub(in crate::window) fn start_pairing(&mut self, b: &BoxInfo) {
        let (tx, rx) = channel();
        let host = b.host.clone();
        std::thread::spawn(move || {
            let r = (|| {
                let nonce = boxes::pair_start(&host)?;
                let until = Instant::now() + Duration::from_secs(boxes::PAIR_WINDOW_SECS + 2);
                while Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(800));
                    match boxes::pair_poll(&host, &nonce)? {
                        PairPoll::Token(t) => return Ok(t),
                        PairPoll::Waiting(_) => {}
                        PairPoll::Closed => return Err("the pairing window closed before the button was pressed".to_string()),
                    }
                }
                Err("the button on the box was not pressed in time".to_string())
            })();
            let _ = tx.send(r);
        });
        self.pair_note = None;
        self.pairing = Some(Pairing { host: b.host.clone(), key: boxes::box_key(b), rx, started: Instant::now() });
    }

    pub(in crate::window) fn devices_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        side_section(ui, "Connect", |ui| {
            ui.add_space(2.0);
            let locked = self.link.is_some();
            // Connected: one line, the rest is in the DEVICE box above.
            if locked {
                // Where the link goes: the cable, or the box and which network it is on (its own, in direct mode, has this fixed address).
                match &self.last_target {
                    Some(crate::device::Target::Box { host, label, .. }) => {
                        ui.label(RichText::new(format!("{label}  ·  {host}")).small().color(muted()));
                        let own = host == "192.168.4.1";
                        ui.label(
                            RichText::new(if own { "Direct: the box's own network, no router" } else { "Through your Wi-Fi" })
                                .small()
                                .color(if own { good() } else { muted() }),
                        );
                    }
                    Some(crate::device::Target::Usb { .. }) => {
                        ui.label(RichText::new("USB cable").small().color(muted()));
                    }
                    None => {}
                }
                if let Some(crate::device::Target::Box { host, token, label }) = self.last_target.clone() {
                    if ui.button("Gig check").on_hover_text("Is the Box ready to play through: pedal, Wi-Fi, memory, restarts").clicked() {
                        self.open_gig_check(label.clone(), host.clone(), token.clone());
                        ui.close();
                    }
                    if ui
                        .button("Level meter")
                        .on_hover_text("Watch the pedal's level while you play (the Box measures it over USB; nothing is recorded)")
                        .clicked()
                    {
                        self.open_meter(label.clone(), host.clone(), token.clone());
                        ui.close();
                    }
                    if ui.button("Update the Box").on_hover_text("Look for newer Box software and install it over Wi-Fi").clicked() {
                        self.open_box_update(label, host, token);
                        ui.close();
                    }
                }
                ui.horizontal(|ui| {
                    if ui.button("Disconnect").clicked() {
                        self.disconnect();
                        ui.close();
                    }
                    if self.connected.is_some() && ui.button("Refresh").on_hover_text("Read the preset list again").clicked() {
                        self.send(Cmd::Refresh);
                        ui.close();
                    }
                });
                return;
            }
            if !self.usb.is_empty() {
                ui.label(RichText::new("USB").small().color(muted()));
            }
            for (i, p) in self.usb.clone().iter().enumerate() {
                let sel = self.pick == Some(Pick::Usb(i));
                if ui.add_enabled(!locked, egui::Button::selectable(sel, format!("🎸  {}", p.product))).clicked() {
                    self.pick = Some(Pick::Usb(i));
                    self.pick_manual = true;
                }
            }
            ui.add_space(4.0);
            ui.label(RichText::new("ToneStrand Box (Wi-Fi)").small().color(muted()));
            if self.boxes.is_empty() {
                ui.label(RichText::new("Looking for boxes on your network...").color(muted()).italics());
            }
            self.moved_notice(ui);
            for (i, b) in self.boxes.clone().iter().enumerate() {
                let sel = self.pick == Some(Pick::Box(i));
                let paired = self.settings.token_for(b).is_some();
                ui.horizontal(|ui| {
                    let text = format!("📡  {}", if b.name.is_empty() { &b.host } else { &b.name });
                    if ui.add_enabled(!locked, egui::Button::selectable(sel, text)).clicked() {
                        self.pick = Some(Pick::Box(i));
                        self.pick_manual = true;
                        self.check_box(b.host.clone());
                    }
                    if paired {
                        theme::pill(ui, "paired", good());
                    }
                });
            }
            // Adding a box by its address: tucked behind a small link.
            let addr_id = egui::Id::unique("show-box-address");
            let show_addr = ui.data(|d| d.get_temp::<bool>(addr_id)).unwrap_or(false) || self.boxes.is_empty();
            if !show_addr && ui.small_button("+ Add a box by address").clicked() {
                ui.data_mut(|d| d.insert_temp(addr_id, true));
            }
            if show_addr {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.add_box_text).hint_text("box address, e.g. 192.168.1.40").desired_width(170.0),
                    );
                    if ui.button("Add").clicked() && !self.add_box_text.trim().is_empty() {
                        let host = self.add_box_text.trim().to_owned();
                        if !self.boxes.iter().any(|b| b.host == host) {
                            self.boxes.push(BoxInfo { name: format!("Box at {host}"), host: host.clone(), id: String::new() });
                        }
                        if let Some(i) = self.boxes.iter().position(|b| b.host == host) {
                            self.pick = Some(Pick::Box(i));
                        }
                        self.check_box(host);
                        self.add_box_text.clear();
                    }
                });
            }

            if let Some(Pick::Box(i)) = self.pick.clone() {
                if let Some(b) = self.boxes.get(i).cloned() {
                    ui.add_space(4.0);
                    // The box's details (pedal attached, relay mode, pairing) folded away.
                    let paired = self.settings.token_for(&b).is_some();
                    egui::CollapsingHeader::new(RichText::new("Box details").small())
                        .id_salt(("box-details", b.host.clone()))
                        .default_open(!paired)
                        .show(ui, |ui| self.box_details(ui, &b, locked));
                }
            }

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if self.link.is_some() {
                    if ui.button("Disconnect").clicked() {
                        self.disconnect();
                    }
                    if self.connected.is_some() && ui.button("Refresh").clicked() {
                        self.send(Cmd::Refresh);
                    }
                } else {
                    let can = match &self.pick {
                        Some(Pick::Usb(_)) => true,
                        Some(Pick::Box(i)) => self.boxes.get(*i).is_some_and(|b| self.settings.token_for(b).is_some()),
                        None => false,
                    };
                    let btn = egui::Button::new(RichText::new("Connect").strong().color(on_accent())).fill(accent_fill());
                    if ui.add_enabled(can, btn).on_disabled_hover_text("Pick a pedal, or a paired box, first").clicked() {
                        ui.close();
                        self.connect(ctx);
                    }
                }
            });
            if let Some(Pick::Box(i)) = &self.pick {
                if self.link.is_none() && self.boxes.get(*i).is_some_and(|b| self.settings.token_for(b).is_none()) {
                    ui.label(
                        RichText::new("This computer is not paired with the box yet: press Pair above, then the BOOT button on the box.")
                            .small()
                            .color(orange()),
                    );
                }
            }
            if let Some(e) = &self.last_error {
                ui.label(RichText::new(format!("Last try: {e}")).small().color(bad()));
            }
        });
    }

    pub(in crate::window) fn box_details(&mut self, ui: &mut egui::Ui, b: &BoxInfo, locked: bool) {
        egui::Frame::new().fill(card_hi()).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(format!("{}  ·  {}", b.name, b.host)).strong());
            let status = self.status.clone();
            match &status {
                Some((h, Ok(st))) if *h == b.host => {
                    ui.label(match &st.pedal {
                        Some(p) => RichText::new(format!("Pedal attached: {p}")).color(good()),
                        None => RichText::new("No pedal attached to the box").color(orange()),
                    });
                    if st.direct {
                        ui.label(RichText::new("Direct mode: the box is on its own Wi-Fi network (until it restarts)").color(good()));
                    }
                    ui.label(RichText::new(if st.relay_only { "Relay mode: on" } else { "Relay mode: off" }).color(if st.relay_only {
                        good()
                    } else {
                        orange()
                    }));
                    if st.client && !locked {
                        ui.label(RichText::new("Another computer is using it right now").color(orange()));
                    }
                    if !st.relay_only {
                        if let Some(tok) = self.settings.token_for(b) {
                            if ui.add_enabled(self.relay_job.is_none(), egui::Button::new("Turn relay mode on")).clicked() {
                                // On another thread: the box can be slow to answer. The result is taken in `poll`.
                                let (tx, rx) = channel();
                                let host = b.host.clone();
                                std::thread::spawn(move || {
                                    let _ = tx.send(boxes::set_relay(&host, &tok, true));
                                });
                                self.relay_job = Some((b.host.clone(), rx));
                            }
                        }
                    }
                }
                Some((h, Err(e))) if *h == b.host => {
                    ui.label(RichText::new(e).color(bad()));
                }
                _ => {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(12.0));
                        ui.label(RichText::new("Asking the box...").color(muted()));
                    });
                }
            }
            let mut cancel = false;
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("Check again").clicked() {
                    self.check_box(b.host.clone());
                    // Also look for it by name: it may have moved to another network (direct mode, or back to Wi-Fi).
                    self.box_lookup_at = Some(Instant::now());
                    boxes::lookup_local_names_once(self.box_tx.clone());
                }
                if let Some(p) = &self.pairing {
                    let left = boxes::PAIR_WINDOW_SECS.saturating_sub(p.started.elapsed().as_secs());
                    ui.add(egui::Spinner::new().size(12.0).color(orange()));
                    ui.label(RichText::new(format!("Press BOOT on the box now ({left}s)")).color(orange()).strong());
                    if p.host == b.host && ui.small_button("Cancel").on_hover_text("Stop waiting for the button").clicked() {
                        cancel = true;
                    }
                } else if ui
                    .small_button(if self.settings.token_for(b).is_some() { "Pair again" } else { "Pair" })
                    .on_hover_text("Then press the BOOT button on the box once")
                    .clicked()
                {
                    self.start_pairing(b);
                }
                if let Some(tok) = self.settings.token_for(b) {
                    if ui
                        .small_button("Gig check")
                        .on_hover_text("Is the Box ready to play through: pedal, Wi-Fi, memory, restarts")
                        .clicked()
                    {
                        self.open_gig_check(b.name.clone(), b.host.clone(), tok.clone());
                        ui.close();
                    }
                    if ui
                        .small_button("Level meter")
                        .on_hover_text("Watch the pedal's level while you play (the Box measures it over USB; nothing is recorded)")
                        .clicked()
                    {
                        self.open_meter(b.name.clone(), b.host.clone(), tok.clone());
                        ui.close();
                    }
                    if ui.small_button("Update").on_hover_text("Look for newer Box software and install it over Wi-Fi").clicked() {
                        self.open_box_update(b.name.clone(), b.host.clone(), tok);
                        ui.close();
                    }
                }
                if self.settings.saved.iter().any(|s| s.host == b.host) && ui.small_button("Forget").clicked() {
                    self.settings.saved.retain(|s| s.host != b.host);
                    self.settings.tokens.remove(&boxes::box_key(b));
                    self.settings.save();
                    self.pair_note = None;
                }
            });
            if cancel {
                self.pairing = None;
                self.pair_note = Some((b.host.clone(), LogLevel::Info, "Pairing cancelled.".into()));
            }
            // How the last pairing ended, in the same place as the question: done, not in time, closed, or cancelled.
            if let Some((host, level, text)) = &self.pair_note {
                if *host == b.host && self.pairing.is_none() {
                    let colour = match level {
                        LogLevel::Good => good(),
                        LogLevel::Bad => bad(),
                        _ => muted(),
                    };
                    ui.label(RichText::new(text).small().color(colour));
                }
            }
        });
    }
}

/// What to do when a box we know is seen at an address.
#[derive(Debug, PartialEq, Clone, Copy)]
pub(super) enum Follow {
    /// Take the new address and ask the box again.
    Automatic,
    /// A paired box at an address nobody agreed to: keep the old one and ask the person.
    Ask,
    /// Nothing to do (it is where we knew it).
    Ignore,
}

/// Whether to follow `seen` (a box found on the network) to its new address. A paired box is sent its saved token, so it
/// only moves by itself to an address the person agreed to; a box without a token, or one added by typing its address
/// (no id), has nothing to leak. An answer without an id never moves a paired box by itself.
pub(super) fn follow_decision(known: &BoxInfo, seen: &BoxInfo, paired: bool, trusted: &[String]) -> Follow {
    if known.host == seen.host {
        Follow::Ignore
    } else if known.id.is_empty() || !paired || trusted.contains(&seen.host) {
        Follow::Automatic
    } else {
        Follow::Ask
    }
}

impl App {
    /// "Box X is now at Y. Use this address?" for every paired box seen at a new address.
    pub(in crate::window) fn moved_notice(&mut self, ui: &mut egui::Ui) {
        enum Answer {
            Use(MovedBox),
            NotNow(MovedBox),
        }
        let mut answer = None;
        for m in &self.moved_boxes {
            let name = if m.name.is_empty() { "The box" } else { m.name.as_str() };
            egui::Frame::new().fill(card_hi()).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(format!("Box {name} is now at {}. Use this address?", m.host)).small().color(orange()));
                ui.horizontal(|ui| {
                    let btn = egui::Button::new(RichText::new("Use it").strong().color(on_accent())).fill(accent_fill());
                    if ui.add(btn).on_hover_text("Trust this address for the box and ask it again").clicked() {
                        answer = Some(Answer::Use(m.clone()));
                    }
                    if ui.button("Not now").clicked() {
                        answer = Some(Answer::NotNow(m.clone()));
                    }
                });
            });
            ui.add_space(4.0);
        }
        match answer {
            Some(Answer::Use(m)) => {
                self.moved_boxes.retain(|x| *x != m);
                self.settings.trust_host(&m.id, &m.host);
                for s in self.settings.saved.iter_mut().filter(|s| s.id == m.id) {
                    s.host = m.host.clone();
                }
                self.settings.save();
                if let Some(b) = self.boxes.iter_mut().find(|b| b.id == m.id) {
                    b.host = m.host.clone();
                }
                self.note(LogLevel::Info, format!("The box is now at {}", m.host));
                self.check_box(m.host);
            }
            Some(Answer::NotNow(m)) => {
                self.moved_boxes.retain(|x| *x != m);
                self.moved_declined.push((m.id, m.host));
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bx(id: &str, host: &str) -> BoxInfo {
        BoxInfo { name: "Studio".into(), host: host.into(), id: id.into() }
    }

    #[test]
    fn follow_decision_cases() {
        let known = bx("abc", "192.168.1.5");
        // Not paired: nothing to leak, follow as before.
        assert_eq!(follow_decision(&known, &bx("abc", "192.168.1.9"), false, &[]), Follow::Automatic);
        // Paired, same address: nothing to do.
        assert_eq!(follow_decision(&known, &bx("abc", "192.168.1.5"), true, &[]), Follow::Ignore);
        // Paired, new address: ask.
        assert_eq!(follow_decision(&known, &bx("abc", "192.168.1.9"), true, &[]), Follow::Ask);
        assert_eq!(follow_decision(&known, &bx("abc", "192.168.1.9"), true, &["192.168.1.7".to_string()]), Follow::Ask);
        // Paired, but the person agreed to this address before.
        assert_eq!(follow_decision(&known, &bx("abc", "192.168.1.9"), true, &["192.168.1.9".to_string()]), Follow::Automatic);
        // A box added by typing its address has no id: never asks.
        assert_eq!(follow_decision(&bx("", "192.168.1.5"), &bx("abc", "192.168.1.9"), true, &[]), Follow::Automatic);
        // A paired box is not followed to an answer that gives no id.
        assert_eq!(follow_decision(&known, &bx("", "192.168.1.9"), true, &[]), Follow::Ask);
    }
}
