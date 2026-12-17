//! TONE3000: signing in, and the window for finding NAM captures and saving them into the IR and NAM library.
//! The network work is in `core/src/tone3000`; here is only what runs it in the background and what is drawn.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use super::*;
use crate::tone3000::api::{Client, Model, Page, Search, Tone};
use crate::tone3000::auth::DeviceCode;
use crate::tone3000::http::UreqHttp;
use crate::tone3000::{self, Error, Tokens};

const SITE: &str = "https://www.tone3000.com";

enum Msg {
    OpenUrl(String),
    Code(DeviceCode),
    SignedIn(Result<Tokens, String>),
    /// The tokens after a call (they may have been renewed).
    Renewed(Tokens),
    /// The sign-in could not be renewed.
    SignedOut,
    Results(Result<Page<Tone>, String>),
    Models(Result<Vec<Model>, String>),
    Saved(Result<PathBuf, String>),
}

/// A sign-in in progress.
struct Signing {
    cancel: Arc<AtomicBool>,
    code: Option<DeviceCode>,
}

#[derive(Default)]
pub(super) struct T3k {
    pub(super) open: bool,
    loaded: bool,
    tokens: Option<Tokens>,
    chan: Option<(Sender<Msg>, Receiver<Msg>)>,
    signing: Option<Signing>,
    query: String,
    results: Option<Page<Tone>>,
    searching: bool,
    selected: Option<usize>,
    models: Option<(String, Vec<Model>)>,
    loading_models: bool,
    saving: bool,
    /// The last thing to tell the person (true: good news).
    message: Option<(bool, String)>,
}

enum Act {
    SignBrowser,
    SignDevice,
    Cancel,
    SignOut,
    Search(u32),
    Pick(usize),
    Download(usize),
}

impl T3k {
    pub(super) fn signed_in(&self) -> bool {
        self.tokens.is_some()
    }
}

impl App {
    /// The client ID in use: the person's own from Settings, else the one ToneStrand ships with.
    pub(super) fn t3k_client_id(&self) -> String {
        let own = self.settings.tone3000_client_id.trim();
        if own.is_empty() {
            tone3000::DEFAULT_CLIENT_ID.to_owned()
        } else {
            own.to_owned()
        }
    }

    /// Read the saved sign-in, once.
    pub(super) fn t3k_load(&mut self) {
        if !self.t3k.loaded {
            self.t3k.loaded = true;
            self.t3k.tokens = tone3000::store::load();
        }
    }

    fn t3k_sender(&mut self) -> Sender<Msg> {
        self.t3k.chan.get_or_insert_with(std::sync::mpsc::channel).0.clone()
    }

    pub(super) fn t3k_sign_out(&mut self) {
        if let Some(s) = self.t3k.signing.take() {
            s.cancel.store(true, Ordering::SeqCst);
        }
        tone3000::store::clear();
        self.t3k.tokens = None;
        self.t3k.results = None;
        self.t3k.selected = None;
        self.t3k.models = None;
        self.t3k.message = None;
    }

    fn t3k_cancel(&mut self) {
        if let Some(s) = self.t3k.signing.take() {
            s.cancel.store(true, Ordering::SeqCst);
        }
    }

    fn t3k_sign_in(&mut self, ctx: &egui::Context, browser: bool) {
        if self.t3k.signing.is_some() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.t3k.signing = Some(Signing { cancel: cancel.clone(), code: None });
        self.t3k.message = None;
        let (tx, ctx, id) = (self.t3k_sender(), ctx.clone(), self.t3k_client_id());
        std::thread::spawn(move || {
            let http = UreqHttp::default();
            let stop = || cancel.load(Ordering::SeqCst);
            let result = if browser {
                let open = |u: &str| {
                    let _ = tx.send(Msg::OpenUrl(u.to_owned()));
                    ctx.request_repaint();
                };
                tone3000::flow::sign_in_browser(&http, tone3000::API_BASE, &id, &open, &stop, tone3000::flow::BROWSER_WAIT)
            } else {
                let show = |d: &DeviceCode| {
                    let _ = tx.send(Msg::Code(d.clone()));
                    ctx.request_repaint();
                };
                let sleep = |d: Duration| {
                    let end = Instant::now() + d;
                    while Instant::now() < end && !stop() {
                        std::thread::sleep(Duration::from_millis(200));
                    }
                };
                tone3000::flow::sign_in_device(&http, tone3000::API_BASE, &id, &show, &stop, &sleep)
            };
            if !stop() {
                let _ = tx.send(Msg::SignedIn(result));
            }
            ctx.request_repaint();
        });
    }

    /// Run one catalog call in the background. The tokens go along and come back (they may be renewed).
    fn t3k_call<T: Send + 'static>(
        &mut self,
        ctx: &egui::Context,
        job: impl FnOnce(&mut Client) -> Result<T, Error> + Send + 'static,
        wrap: fn(Result<T, String>) -> Msg,
    ) {
        let Some(tokens) = self.t3k.tokens.clone() else { return };
        let (tx, ctx, id) = (self.t3k_sender(), ctx.clone(), self.t3k_client_id());
        std::thread::spawn(move || {
            let http = UreqHttp::default();
            let mut client = Client::new(&http, &id, tokens);
            let r = job(&mut client);
            let _ = tx.send(Msg::Renewed(client.tokens.clone()));
            if matches!(r, Err(Error::SignedOut)) {
                let _ = tx.send(Msg::SignedOut);
            }
            let _ = tx.send(wrap(r.map_err(|e| e.to_string())));
            ctx.request_repaint();
        });
    }

    fn t3k_search(&mut self, ctx: &egui::Context, page: u32) {
        self.t3k.searching = true;
        self.t3k.message = None;
        let s = Search { query: self.t3k.query.clone(), gears: Vec::new(), page };
        self.t3k_call(ctx, move |c| c.search(&s), Msg::Results);
    }

    fn t3k_pick(&mut self, ctx: &egui::Context, i: usize) {
        let Some(t) = self.t3k.results.as_ref().and_then(|r| r.data.get(i)) else { return };
        let id = t.id.clone();
        self.t3k.selected = Some(i);
        self.t3k.models = None;
        self.t3k.loading_models = true;
        self.t3k.message = None;
        self.t3k_call(ctx, move |c| c.models(&id), Msg::Models);
    }

    fn t3k_download(&mut self, ctx: &egui::Context, model: usize) {
        let Some(tone) = self.t3k.selected.and_then(|i| self.t3k.results.as_ref()?.data.get(i)).cloned() else { return };
        let Some((_, models)) = &self.t3k.models else { return };
        let Some(m) = models.get(model).cloned() else { return };
        let several = models.len() > 1;
        let dir = self.tones.folder();
        self.t3k.saving = true;
        self.t3k.message = None;
        self.t3k_call(
            ctx,
            move |c| {
                let bytes = c.download(&m)?;
                tone3000::save::save_model(&dir, &tone, &m, several, &bytes).map_err(Error::Local)
            },
            Msg::Saved,
        );
    }

    /// Once per frame: take the answers of the background work.
    pub(super) fn poll_t3k(&mut self, ctx: &egui::Context) {
        let mut msgs = Vec::new();
        if let Some((_, rx)) = &self.t3k.chan {
            while let Ok(m) = rx.try_recv() {
                msgs.push(m);
            }
        }
        for m in msgs {
            match m {
                Msg::OpenUrl(u) => ctx.open_url(egui::OpenUrl::new_tab(u)),
                Msg::Code(d) => {
                    ctx.open_url(egui::OpenUrl::new_tab(d.verification_uri_complete.clone().unwrap_or_else(|| d.verification_uri.clone())));
                    if let Some(s) = &mut self.t3k.signing {
                        s.code = Some(d);
                    }
                }
                Msg::SignedIn(r) => {
                    self.t3k.signing = None;
                    match r {
                        Ok(t) => {
                            if let Err(e) = tone3000::store::save(&t) {
                                self.note(
                                    LogLevel::Bad,
                                    format!("Could not keep the TONE3000 sign-in ({e}); you will need to sign in again next time."),
                                );
                            }
                            self.t3k.tokens = Some(t);
                            self.t3k.message = Some((true, "Signed in to TONE3000.".into()));
                            self.t3k.results = None;
                        }
                        Err(e) => self.t3k.message = Some((false, e)),
                    }
                }
                Msg::Renewed(t) => {
                    if self.t3k.tokens.as_ref().is_some_and(|old| *old != t) {
                        let _ = tone3000::store::save(&t);
                        self.t3k.tokens = Some(t);
                    }
                }
                Msg::SignedOut => {
                    self.t3k_sign_out();
                    self.t3k.message = Some((false, "Your TONE3000 sign-in ran out. Please sign in again.".into()));
                }
                Msg::Results(r) => {
                    self.t3k.searching = false;
                    self.t3k.selected = None;
                    self.t3k.models = None;
                    match r {
                        Ok(p) => self.t3k.results = Some(p),
                        Err(e) => {
                            self.t3k.results.get_or_insert_with(Default::default);
                            self.t3k.message = Some((false, e));
                        }
                    }
                }
                Msg::Models(r) => {
                    self.t3k.loading_models = false;
                    match r {
                        Ok(m) => {
                            let id = self.t3k.selected.and_then(|i| self.t3k.results.as_ref()?.data.get(i)).map(|t| t.id.clone());
                            self.t3k.models = id.map(|id| (id, m));
                        }
                        Err(e) => self.t3k.message = Some((false, e)),
                    }
                }
                Msg::Saved(r) => {
                    self.t3k.saving = false;
                    match r {
                        Ok(p) => {
                            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            self.t3k.message = Some((true, format!("Saved \"{name}\" in the IR and NAM library.")));
                            self.note(LogLevel::Good, format!("Downloaded {} from TONE3000.", p.display()));
                            let opts = self.nam_opts();
                            self.start_tones_scan(opts);
                        }
                        Err(e) => self.t3k.message = Some((false, e)),
                    }
                }
            }
        }
    }

    /// The Settings card: which client ID, and whether signed in.
    pub(super) fn t3k_settings_card(&mut self, ui: &mut egui::Ui) {
        self.t3k_load();
        let mut sign_out = false;
        let mut open = false;
        let mut changed = false;
        theme::card(ui, |ui| {
            theme::section_help(
                ui,
                "TONE3000",
                "Find and download NAM captures from tone3000.com into the IR and NAM library. ToneStrand comes with a client ID; to use your own, \
                 make a key at tone3000.com/settings and paste the publishable client ID here (it starts with t3k_pub_). Never the secret key.",
            );
            ui.add_space(4.0);
            ui.label(RichText::new("Client ID").small().color(muted()));
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.settings.tone3000_client_id)
                    .hint_text("Leave empty to use ToneStrand's own")
                    .desired_width(f32::INFINITY),
            );
            if r.lost_focus() && r.changed() || r.lost_focus() && !self.settings.tone3000_client_id.is_empty() {
                changed = true;
            }
            if self.settings.tone3000_client_id.trim().starts_with("t3k_cs_") {
                ui.label(
                    RichText::new(
                        "That is the secret key. Use the publishable client ID (t3k_pub_...), and keep the secret one to yourself.",
                    )
                    .small()
                    .color(Color32::from_rgb(220, 90, 80)),
                );
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if self.t3k.signed_in() {
                    ui.label("Signed in to TONE3000.");
                    if ui.button("Sign out").clicked() {
                        sign_out = true;
                    }
                } else {
                    ui.label(RichText::new("Not signed in.").color(muted()));
                }
                if theme::primary_button(ui, "Get captures...").clicked() {
                    open = true;
                }
            });
        });
        if changed {
            let key = self.settings.tone3000_client_id.trim().to_owned();
            if key.starts_with("t3k_cs_") {
                self.settings.tone3000_client_id.clear();
            } else {
                self.settings.tone3000_client_id = key;
                // A sign-in belongs to one client ID.
                self.t3k_sign_out();
            }
            self.settings.save();
        }
        if sign_out {
            self.t3k_sign_out();
        }
        if open {
            self.t3k.open = true;
        }
    }

    /// The window for finding and downloading captures.
    pub(super) fn t3k_window(&mut self, ctx: &egui::Context) {
        if !self.t3k.open {
            return;
        }
        self.t3k_load();
        if self.t3k.signed_in() && self.t3k.results.is_none() && !self.t3k.searching && self.t3k.message.is_none() {
            self.t3k_search(ctx, 1);
        }
        let mut open = true;
        let mut act: Option<Act> = None;
        let t = &mut self.t3k;
        egui::Window::new("Get captures from TONE3000")
            .open(&mut open)
            .collapsible(false)
            .default_size([600.0, 560.0])
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Powered by").small().color(muted()));
                    ui.hyperlink_to(RichText::new("TONE3000").small().strong(), SITE);
                    ui.hyperlink_to(RichText::new("Browse everything on tone3000.com").small(), format!("{SITE}/search"));
                    if t.signed_in() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Sign out").clicked() {
                                act = Some(Act::SignOut);
                            }
                        });
                    }
                });
                ui.add_space(6.0);
                if let Some((good, text)) = &t.message {
                    let colour = if *good { accent() } else { Color32::from_rgb(220, 90, 80) };
                    ui.label(RichText::new(text).color(colour));
                    ui.add_space(4.0);
                }
                if !t.signed_in() {
                    sign_in_card(ui, t, &mut act);
                    return;
                }
                ui.horizontal(|ui| {
                    let r = theme::search_box(ui, &mut t.query, "Search captures (an amp, a pedal, a name)", 340.0);
                    let go = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (theme::primary_button(ui, "Search").clicked() || go) && !t.searching {
                        act = Some(Act::Search(1));
                    }
                    if t.searching {
                        ui.label(RichText::new("Searching...").small().color(accent()));
                    }
                });
                ui.add_space(6.0);
                let (page, total_pages) = t.results.as_ref().map(|r| (r.page.max(1), r.total_pages)).unwrap_or((1, 0));
                egui::ScrollArea::vertical().id_salt("t3k_results").max_height(230.0).auto_shrink([false, true]).show(ui, |ui| {
                    let Some(res) = &t.results else { return };
                    if res.data.is_empty() && !t.searching {
                        ui.label(RichText::new("Nothing found.").color(muted()));
                    }
                    for (i, tone) in res.data.iter().enumerate() {
                        let title = if tone.title.is_empty() { "(no title)" } else { tone.title.as_str() };
                        let sub = format!(
                            "{} · {} · {} · {} model{}",
                            tone.user.shown(),
                            tone.gear,
                            tone.license,
                            tone.a2_models_count,
                            if tone.a2_models_count == 1 { "" } else { "s" }
                        );
                        let r = ui.selectable_label(t.selected == Some(i), RichText::new(title).strong());
                        ui.label(RichText::new(sub).small().color(muted()));
                        if r.clicked() {
                            act = Some(Act::Pick(i));
                        }
                        ui.add_space(2.0);
                    }
                });
                if total_pages > 1 {
                    ui.horizontal(|ui| {
                        if ui.add_enabled(page > 1 && !t.searching, egui::Button::new("Previous")).clicked() {
                            act = Some(Act::Search(page - 1));
                        }
                        ui.label(format!("Page {page} of {total_pages}"));
                        if ui.add_enabled(page < total_pages && !t.searching, egui::Button::new("Next")).clicked() {
                            act = Some(Act::Search(page + 1));
                        }
                    });
                }
                ui.add_space(6.0);
                let Some(tone) = t.selected.and_then(|i| t.results.as_ref()?.data.get(i)) else { return };
                theme::card(ui, |ui| {
                    ui.label(RichText::new(&tone.title).strong().size(16.0));
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("by").color(muted()));
                        if tone.user.url.is_empty() {
                            ui.label(tone.user.shown());
                        } else {
                            ui.hyperlink_to(tone.user.shown(), &tone.user.url);
                        }
                        ui.label(RichText::new(format!("· licence {}", tone.license)).color(muted()));
                        if !tone.url.is_empty() {
                            ui.hyperlink_to("Open on TONE3000", &tone.url);
                        }
                    });
                    if !tone.description.is_empty() {
                        let d: String = tone.description.chars().take(300).collect();
                        ui.label(RichText::new(d).small().color(muted()));
                    }
                    ui.add_space(4.0);
                    if t.loading_models {
                        ui.label(RichText::new("Loading...").small().color(accent()));
                    }
                    if let Some((_, models)) = &t.models {
                        if models.is_empty() {
                            ui.label(RichText::new("No A2 model here.").color(muted()));
                        }
                        for (i, m) in models.iter().enumerate() {
                            ui.horizontal(|ui| {
                                let name = if m.name.is_empty() { "Model" } else { m.name.as_str() };
                                ui.label(name);
                                if ui.add_enabled(!t.saving, egui::Button::new("Download")).clicked() {
                                    act = Some(Act::Download(i));
                                }
                            });
                        }
                        if t.saving {
                            ui.label(RichText::new("Saving...").small().color(accent()));
                        }
                    }
                });
            });
        self.t3k.open = open;
        match act {
            Some(Act::SignBrowser) => self.t3k_sign_in(ctx, true),
            Some(Act::SignDevice) => self.t3k_sign_in(ctx, false),
            Some(Act::Cancel) => self.t3k_cancel(),
            Some(Act::SignOut) => self.t3k_sign_out(),
            Some(Act::Search(p)) => self.t3k_search(ctx, p),
            Some(Act::Pick(i)) => self.t3k_pick(ctx, i),
            Some(Act::Download(i)) => self.t3k_download(ctx, i),
            None => {}
        }
    }
}

fn sign_in_card(ui: &mut egui::Ui, t: &T3k, act: &mut Option<Act>) {
    theme::card(ui, |ui| {
        ui.label("Sign in with your TONE3000 account to find captures and save them into your IR and NAM library.");
        ui.add_space(6.0);
        match &t.signing {
            None => {
                ui.horizontal(|ui| {
                    if !cfg!(target_os = "android") && theme::primary_button(ui, "Sign in with TONE3000").clicked() {
                        *act = Some(Act::SignBrowser);
                    }
                    let label = if cfg!(target_os = "android") { "Sign in with a code" } else { "Use a code instead" };
                    let b = if cfg!(target_os = "android") { theme::primary_button(ui, label) } else { ui.button(label) };
                    if b.clicked() {
                        *act = Some(Act::SignDevice);
                    }
                });
            }
            Some(s) => {
                match &s.code {
                    Some(d) => {
                        ui.label(format!("Open {} and type this code:", d.verification_uri));
                        ui.label(RichText::new(&d.user_code).size(28.0).strong().monospace());
                    }
                    None => {
                        ui.label(RichText::new("Waiting for you to finish in the browser...").color(accent()));
                    }
                }
                if ui.button("Cancel").clicked() {
                    *act = Some(Act::Cancel);
                }
            }
        }
    });
}
