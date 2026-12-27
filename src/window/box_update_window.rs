//! "Update the Box": checks the newest Box release against the Box, and sends it over Wi-Fi (`core/src/boxupdate.rs`).

use super::*;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use tonestrand_core::boxupdate::{self, BoxSoftware, Offer, Outcome, Verdict};
use tonestrand_core::ears::boxaudio::{BoxHttp, UreqBox};

enum Msg {
    Checked(Result<Checked, String>),
    Working(String, f32),
    Finished(Result<Outcome, String>),
}

/// What the check found. A release without `update.json` is not a failure: it only cannot be installed over Wi-Fi.
enum Checked {
    Offer(BoxSoftware, Offer),
    NoWifiUpdate(BoxSoftware, String),
}

enum Stage {
    NoWifiUpdate { software: BoxSoftware, newest: String },
    Checking,
    Ready { software: BoxSoftware, offer: Offer, verdict: Verdict },
    Working { text: String, fraction: f32 },
    Done(Result<Outcome, String>),
    Failed(String),
}

pub(super) struct BoxUpdateState {
    name: String,
    host: String,
    token: String,
    /// ToneStrand has the pedal through this Box: the Box refuses an update then.
    connected_here: bool,
    stage: Stage,
    rx: Option<Receiver<Msg>>,
}

fn software_of(http: &mut UreqBox) -> Option<BoxSoftware> {
    let r = http.call("GET", "/api/relay").ok()?;
    boxupdate::read_software(&String::from_utf8_lossy(&r.body))
}

fn check(host: String, token: String) -> Result<Checked, String> {
    let mut http = UreqBox::new(host, token);
    let software = software_of(&mut http).ok_or("the Box did not answer")?;
    let release = crate::updates::fetch_text(boxupdate::LATEST, 2 << 20)?;
    let Some(url) = boxupdate::find_update_json(&release) else {
        let newest = boxupdate::release_version(&release).ok_or("GitHub's answer has no version")?;
        return Ok(Checked::NoWifiUpdate(software, newest));
    };
    let update = crate::updates::fetch_text(&url, 64 << 10)?;
    Ok(Checked::Offer(software, boxupdate::read_offer(&release, &update)?))
}

fn install(host: String, token: String, offer: Offer, tx: &std::sync::mpsc::Sender<Msg>, ctx: &egui::Context) -> Result<Outcome, String> {
    let say = |t: &str, f: f32| {
        let _ = tx.send(Msg::Working(t.to_owned(), f));
        ctx.request_repaint();
    };
    say("Downloading the new software...", 0.0);
    let image = crate::updates::fetch_bytes(&offer.image_url, boxupdate::MAX_IMAGE)?;
    if image.len() as u64 != offer.size || tonestrand_core::sha256::hex(&image) != offer.sha256 {
        return Err("the downloaded file does not match the release's checksum, so it was not sent".into());
    }
    let total = image.len() as f32;
    let mut last = 0u64;
    boxupdate::send(&host, &token, &image, &offer, |n| {
        if n - last > 64 * 1024 || n as f32 >= total {
            last = n;
            say("Sending it to the Box...", n as f32 / total);
        }
    })?;
    say("The Box has it and is restarting...", 1.0);
    let mut http = UreqBox::new(host.clone(), token);
    let outcome = boxupdate::watch(
        &offer.version,
        || software_of(&mut http),
        |t| say(t, 1.0),
        boxupdate::POLL,
        boxupdate::STAY_UP,
        boxupdate::PATIENCE,
    );
    Ok(outcome)
}

impl App {
    pub(super) fn open_box_update(&mut self, name: String, host: String, token: String) {
        let connected_here = self.link.is_some()
            && self.connected.is_some()
            && matches!(&self.last_target, Some(crate::device::Target::Box { host: h, .. }) if *h == host);
        let (tx, rx) = channel();
        let (h, t) = (host.clone(), token.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Checked(check(h, t)));
        });
        self.box_update = Some(BoxUpdateState { name, host, token, connected_here, stage: Stage::Checking, rx: Some(rx) });
    }

    pub(super) fn box_update_window(&mut self, ctx: &egui::Context) {
        let Some(s) = self.box_update.as_mut() else { return };
        if let Some(rx) = &s.rx {
            loop {
                match rx.try_recv() {
                    Ok(Msg::Checked(Ok(Checked::Offer(software, offer)))) => {
                        let verdict = boxupdate::verdict(&software, &offer);
                        s.stage = Stage::Ready { software, offer, verdict };
                    }
                    Ok(Msg::Checked(Ok(Checked::NoWifiUpdate(software, newest)))) => s.stage = Stage::NoWifiUpdate { software, newest },
                    Ok(Msg::Checked(Err(e))) => s.stage = Stage::Failed(e),
                    Ok(Msg::Working(text, fraction)) => s.stage = Stage::Working { text, fraction },
                    Ok(Msg::Finished(r)) => {
                        s.stage = Stage::Done(r);
                        s.rx = None;
                        break;
                    }
                    Err(TryRecvError::Empty) => {
                        ctx.request_repaint_after(Duration::from_millis(200));
                        break;
                    }
                    Err(TryRecvError::Disconnected) => {
                        s.rx = None;
                        break;
                    }
                }
            }
        }
        let busy = matches!(s.stage, Stage::Working { .. });
        let mut open = true;
        let mut start: Option<Offer> = None;
        egui::Window::new("Update the Box")
            .open(&mut open)
            .collapsible(false)
            .default_width(480.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&s.name).strong());
                    ui.label(RichText::new(&s.host).small().color(muted()));
                    theme::help(
                        ui,
                        "Sends the newest Box software to the Box over Wi-Fi. The Box checks that it is genuine and keeps its old version, \
                         so if the new one does not start it goes back by itself. Your Wi-Fi, pairing and presets are not touched. \
                         Do not switch the Box off while it updates.",
                    );
                });
                ui.add_space(6.0);
                match &s.stage {
                    Stage::Checking => {
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().size(14.0));
                            ui.label(RichText::new("Looking for a newer version...").color(muted()));
                        });
                    }
                    Stage::NoWifiUpdate { software, newest } => {
                        let running = software.fw.clone().unwrap_or_else(|| "an older version without a number".into());
                        ui.label(format!("The Box runs {running}."));
                        ui.label(format!("Nothing to install over Wi-Fi yet. The newest Box version is {newest}, and it can only be installed with the USB cable."));
                        if !software.can_update {
                            ui.label(
                                RichText::new(
                                    "This Box has to be updated once with the cable first (the Box's web installer). After that, newer versions can come over Wi-Fi.",
                                )
                                .color(muted()),
                            );
                        }
                    }
                    Stage::Failed(e) => {
                        ui.label(RichText::new(format!("Could not check: {e}")).color(bad()));
                    }
                    Stage::Ready { software, offer, verdict } => {
                        let running = software.fw.clone().unwrap_or_else(|| "an older version without a number".into());
                        ui.label(format!("The Box runs {running}."));
                        match verdict {
                            Verdict::Current => {
                                ui.label(RichText::new("It is up to date.").color(good()));
                            }
                            Verdict::Older => {
                                ui.label(RichText::new(format!("The newest release ({}) is older than what the Box runs.", offer.version)).color(muted()));
                            }
                            Verdict::NeedsCable => {
                                ui.label(RichText::new(format!("{} is available, but this Box cannot take it over Wi-Fi yet.", offer.version)).color(orange()));
                                ui.label(
                                    RichText::new("Install it once with the USB cable (the Box's web installer). After that, updates come over Wi-Fi.")
                                        .color(muted()),
                                );
                            }
                            Verdict::Available => {
                                ui.label(RichText::new(format!("Version {} is available.", offer.version)).strong().color(good()));
                                if s.connected_here || software.client {
                                    ui.label(RichText::new("Disconnect from the pedal first (Device menu > Disconnect), then open this window again.").color(orange()));
                                } else if ui.button("Update now").on_hover_text("Takes about two minutes: sending takes up to a minute, then the Box restarts once and ToneStrand watches it for another minute.").clicked() {
                                    start = Some(offer.clone());
                                }
                            }
                        }
                    }
                    Stage::Working { text, fraction } => {
                        ui.label(text);
                        ui.add(egui::ProgressBar::new(*fraction).desired_width(380.0));
                        ui.label(RichText::new("Do not switch the Box off, and keep your Wi-Fi router on until it says Done.").small().color(muted()));
                    }
                    Stage::Done(Ok(Outcome::Updated(v))) => {
                        ui.label(RichText::new(format!("Done. The Box runs {v}.")).strong().color(good()));
                        ui.label(
                            RichText::new("If ToneStrand then says the pedal did not answer, switch the Box off and on once.").small().color(muted()),
                        );
                    }
                    Stage::Done(Ok(Outcome::WentBack(v))) => {
                        ui.label(
                            RichText::new(format!("The new version did not stay up, so the Box went back to {v}. Nothing is lost; you can try again. (This also happens when the Wi-Fi router is switched off right after the update: the Box then cannot tell the new version works. Try again with the router on.)")).color(orange()),
                        );
                    }
                    Stage::Done(Ok(Outcome::Silent)) => {
                        ui.label(
                            RichText::new("The Box did not answer again in time. Wait a minute, then look for it in the Device menu. If it stays away, switch it off and on.")
                                .color(orange()),
                        );
                    }
                    Stage::Done(Err(e)) => {
                        ui.label(RichText::new(e).color(bad()));
                    }
                }
            });
        if let Some(offer) = start {
            let (tx, rx) = channel();
            let (host, token, ctx2) = (s.host.clone(), s.token.clone(), ctx.clone());
            std::thread::spawn(move || {
                let r = install(host, token, offer, &tx, &ctx2);
                let _ = tx.send(Msg::Finished(r));
                ctx2.request_repaint();
            });
            s.rx = Some(rx);
            s.stage = Stage::Working { text: "Starting...".into(), fraction: 0.0 };
        }
        if !open && !busy {
            self.box_update = None;
        }
    }
}
