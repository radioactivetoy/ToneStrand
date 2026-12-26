//! "Which presets use this IR slot?": read one setlist and list, for every User IR slot, the presets and blocks that
//! point at it. A slot that was moved on the pedal can be pointed at again, preset by preset, once you have looked.

use super::*;
use crate::device::IrUse;
use std::collections::BTreeSet;

pub(super) struct IrUsageState {
    pub(super) setlist: i64,
    /// What the last scan of `setlist` found; `None` until it arrives (or after a relink, which makes it stale).
    pub(super) uses: Option<Vec<IrUse>>,
    /// The slot (1 to 128) being looked at, the slot to point its presets at, and the presets ticked.
    from: Option<i64>,
    to: i64,
    picked: BTreeSet<i64>,
}

impl IrUsageState {
    pub(super) fn new(setlist: i64) -> Self {
        Self { setlist, uses: None, from: None, to: 1, picked: BTreeSet::new() }
    }
}

/// The slots in use, each with the presets that use it (preset index, name), in slot order.
fn by_slot(uses: &[IrUse]) -> std::collections::BTreeMap<i64, Vec<(i64, String)>> {
    let mut m: std::collections::BTreeMap<i64, Vec<(i64, String)>> = Default::default();
    for u in uses {
        for slot in u.refs.iter().map(|r| r.slot).collect::<BTreeSet<_>>() {
            m.entry(slot).or_default().push((u.index, u.name.clone()));
        }
    }
    m
}

impl App {
    pub(super) fn open_ir_usage(&mut self) {
        self.ir_usage = Some(IrUsageState::new(self.setlist));
    }

    pub(super) fn on_ir_usage(&mut self, setlist: i64, uses: Vec<IrUse>) {
        if let Some(st) = self.ir_usage.as_mut().filter(|s| s.setlist == setlist) {
            st.uses = Some(uses);
            st.picked.clear();
        }
    }

    pub(super) fn ir_usage_window(&mut self, ctx: &egui::Context) {
        let Some(mut st) = self.ir_usage.take() else { return };
        let mut open = true;
        let connected = self.connected.is_some() && self.link.is_some();
        let busy = self.busy.is_some() || self.long_op;
        let setlist_name = self.setlists.get(st.setlist.max(0) as usize).cloned().unwrap_or_default();
        let mut scan = false;
        let mut ask: Option<(String, Cmd)> = None;
        egui::Window::new("IR slots in use")
            .open(&mut open)
            .collapsible(false)
            .default_width(520.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("Setlist {}", if setlist_name.is_empty() { (st.setlist + 1).to_string() } else { setlist_name.clone() })).strong());
                    theme::help(
                        ui,
                        "Reads every preset of this setlist from the pedal (nothing is written) and lists which User IR slots they use, \
                         including NAM captures. If a slot was moved or replaced, pick it, choose the slot to point its presets at and \
                         tick the presets: each is backed up first, written, and read back.",
                    );
                });
                if self.catalog.is_none() {
                    ui.label(RichText::new("The block catalog isn't loaded, so presets can't be read for IR slots.").color(muted()));
                    return;
                }
                ui.add_space(4.0);
                if ui.add_enabled(connected && !busy, egui::Button::new(if st.uses.is_some() { "⟳ Scan again" } else { "Scan this setlist" })).clicked() {
                    scan = true;
                }
                let Some(uses) = st.uses.clone() else {
                    ui.add_space(4.0);
                    ui.label(RichText::new(if busy { "Reading..." } else { "Press \"Scan\" to read the presets." }).color(muted()));
                    return;
                };
                ui.add_space(6.0);
                let slots = by_slot(&uses);
                if slots.is_empty() {
                    ui.label(RichText::new("No preset in this setlist points at a User IR slot.").color(muted()));
                    return;
                }
                let names: std::collections::HashMap<i64, String> = self.irs.clone().unwrap_or_default().into_iter().map(|(s, n)| (s + 1, n)).collect();
                egui::ScrollArea::vertical().max_height(280.0).id_salt("irusage-slots").show(ui, |ui| {
                    for (slot, users) in &slots {
                        let on = st.from == Some(*slot);
                        let label = match names.get(slot) {
                            Some(n) => format!("Slot {slot} \"{n}\" · {} preset{}", users.len(), if users.len() == 1 { "" } else { "s" }),
                            None if self.irs.is_some() => format!("Slot {slot} (empty on the pedal) · {} preset{}", users.len(), if users.len() == 1 { "" } else { "s" }),
                            None => format!("Slot {slot} · {} preset{}", users.len(), if users.len() == 1 { "" } else { "s" }),
                        };
                        if ui.selectable_label(on, label).clicked() {
                            st.from = if on { None } else { Some(*slot) };
                            st.picked = users.iter().map(|u| u.0).collect();
                            st.to = *slot;
                        }
                    }
                });
                let Some(from) = st.from.filter(|f| slots.contains_key(f)) else { return };
                ui.separator();
                ui.label(RichText::new(format!("Presets using slot {from}")).strong());
                for u in uses.iter().filter(|u| u.refs.iter().any(|r| r.slot == from)) {
                    let mut on = st.picked.contains(&u.index);
                    let what: Vec<String> = u.refs.iter().filter(|r| r.slot == from).map(|r| r.block.clone()).collect();
                    if crate::theme::checkbox(ui, &mut on, format!("{:03} {} ({})", u.index + 1, u.name, what.join(", "))).changed() {
                        if on {
                            st.picked.insert(u.index);
                        } else {
                            st.picked.remove(&u.index);
                        }
                    }
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("Point them at slot");
                    ui.add(egui::DragValue::new(&mut st.to).range(1..=128));
                    if let Some(n) = names.get(&st.to) {
                        ui.label(RichText::new(format!("\"{n}\"")).color(muted()));
                    } else if self.irs.is_some() {
                        ui.label(RichText::new("(empty)").color(orange()));
                    }
                });
                let can = connected && !busy && st.to != from && !st.picked.is_empty();
                if ui.add_enabled(can, egui::Button::new(format!("Relink {} preset{}...", st.picked.len(), if st.picked.len() == 1 { "" } else { "s" }))).clicked() {
                    if let Some(cat) = self.catalog.clone() {
                        let text = format!(
                            "Point {} preset{} at IR slot {} instead of slot {from}?\nEach is backed up first, written to the pedal, and read back. \
                             Nothing else in them changes.",
                            st.picked.len(),
                            if st.picked.len() == 1 { "" } else { "s" },
                            st.to
                        );
                        ask = Some((
                            text,
                            Cmd::RelinkIr { setlist: st.setlist, from, to: st.to, indices: st.picked.iter().copied().collect(), cat, backup: self.backup_dir() },
                        ));
                    }
                }
            });
        if scan {
            if let Some(cat) = self.catalog.clone() {
                st.uses = None;
                st.from = None;
                self.send(Cmd::ScanIrUsage { setlist: st.setlist, cat });
            }
        }
        if let Some(a) = ask {
            // The list no longer matches the pedal once this has run: it has to be read again.
            st.uses = None;
            st.from = None;
            self.confirm = Some(a);
        }
        if open {
            self.ir_usage = Some(st);
        }
    }
}
