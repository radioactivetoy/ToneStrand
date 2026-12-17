//! TONE3000: signing in, and the page for finding NAM captures and saving them into the IR and NAM library.
//! The network work is in `core/src/tone3000`; here is only what runs it in the background and what is drawn.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use super::t3k_images::Thumbs;
use super::*;
use crate::tone3000::api::{Client, Model, Page, Search, Sort, Tone, GEARS};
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
    /// The saved file, and why the pedal could not use it (None: it can).
    Saved(Result<(PathBuf, Option<String>), String>),
}

/// A sign-in in progress.
struct Signing {
    cancel: Arc<AtomicBool>,
    code: Option<DeviceCode>,
}

#[derive(Default)]
pub(super) struct T3k {
    /// The TONE3000 page is the one shown in the IRs area.
    pub(super) page_open: bool,
    loaded: bool,
    tokens: Option<Tokens>,
    chan: Option<(Sender<Msg>, Receiver<Msg>)>,
    signing: Option<Signing>,
    query: String,
    sort: Sort,
    gears: Vec<String>,
    /// Also show captures that have no Lite model (the pedal only runs Lite).
    all_sizes: bool,
    results: Option<Page<Tone>>,
    searching: bool,
    selected: Option<usize>,
    models: Option<(String, Vec<Model>)>,
    loading_models: bool,
    saving: bool,
    /// The last thing to tell the person (true: good news).
    message: Option<(bool, String)>,
    thumbs: Thumbs,
}

enum Act {
    SignBrowser,
    SignDevice,
    Cancel,
    SignOut,
    Search(u32),
    Pick(usize),
    Download(usize),
    Back(usize),
}

impl T3k {
    pub(super) fn signed_in(&self) -> bool {
        self.tokens.is_some()
    }

    /// Made-up results and a made-up sign-in, to draw the page for a picture (`TONESTRAND_T3K=demo`). Never saved.
    pub(super) fn demo() -> T3k {
        let tone = |id: &str, title: &str, who: &str, gear: &str, lic: &str, dl: u32| Tone {
            id: id.into(),
            title: title.into(),
            gear: gear.into(),
            format: "nam".into(),
            license: lic.into(),
            description: "A capture of a real amp, with the gain low and the tone controls at noon. Close-miked.".into(),
            downloads_count: dl,
            favorites_count: dl / 40,
            a2_models_count: 2,
            sizes: vec!["lite".into(), "standard".into()],
            user: tone3000::api::Creator { display_name: who.into(), is_verified: true, ..Default::default() },
            ..Default::default()
        };
        let data = vec![
            tone("1", "Soldano SLO-100 Clean", "Splawn Sound", "amp-cab", "t3k", 20815),
            tone("2", "Tube Screamer TS808", "Jo Pedals", "pedal", "cc-by", 4320),
            tone("3", "Marshall Silver Jubilee - Drive", "AmalgamAudio", "amp-cab", "cc-by-nc", 987),
            tone("4", "Fender Deluxe Reverb", "Studio Seven", "amp", "cco", 312),
        ];
        let models = vec![
            Model { id: "m1".into(), name: "Clean".into(), size: "lite".into(), ..Default::default() },
            Model { id: "m2".into(), name: "Clean (full size)".into(), size: "standard".into(), ..Default::default() },
        ];
        T3k {
            page_open: true,
            loaded: true,
            tokens: Some(Tokens { access_token: "demo".into(), refresh_token: "demo".into(), expires_at: u64::MAX / 2 }),
            results: Some(Page { total: 4, total_pages: 1, page: 1, page_size: 25, data }),
            selected: Some(0),
            models: Some(("1".into(), models)),
            ..Default::default()
        }
    }
}

fn thousands(n: u32) -> String {
    let digits: Vec<char> = n.to_string().chars().collect();
    digits.rchunks(3).rev().map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join(",")
}

fn license_name(l: &str) -> &'static str {
    match l {
        "t3k" => "TONE3000 license: the creator's terms on tone3000.com apply",
        "cc-by" => "Creative Commons: give credit",
        "cc-by-sa" => "Creative Commons: give credit, share alike",
        "cc-by-nc" => "Creative Commons: give credit, no commercial use",
        "cc-by-nc-sa" => "Creative Commons: give credit, no commercial use, share alike",
        "cc-by-nd" => "Creative Commons: give credit, no changes",
        "cc-by-nc-nd" => "Creative Commons: give credit, no commercial use, no changes",
        "cco" => "Public domain (CC0)",
        _ => "See the capture's page on tone3000.com",
    }
}

fn gear_name(g: &str) -> &str {
    GEARS.iter().find(|(k, _)| *k == g).map(|(_, n)| *n).unwrap_or(g)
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
        let s = Search {
            query: self.t3k.query.clone(),
            gears: self.t3k.gears.clone(),
            sort: self.t3k.sort,
            lite_only: !self.t3k.all_sizes,
            page,
        };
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
        let opts = self.nam_opts();
        self.t3k.saving = true;
        self.t3k.message = None;
        self.t3k_call(
            ctx,
            move |c| {
                let bytes = c.download(&m)?;
                let path = tone3000::save::save_model(&dir, &tone, &m, several, &bytes).map_err(Error::Local)?;
                Ok((path, tone3000::save::pedal_check(&bytes, opts).err()))
            },
            Msg::Saved,
        );
    }

    /// Once per frame: take the answers of the background work.
    pub(super) fn poll_t3k(&mut self, ctx: &egui::Context) {
        self.t3k.thumbs.poll(ctx);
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
                        Ok((p, problem)) => {
                            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            self.t3k.message = Some(match problem {
                                None => (true, format!("Saved \"{name}\" in the library. The pedal can use it.")),
                                Some(why) => (false, format!("Saved \"{name}\" in the library, but the pedal can't use it: {why}")),
                            });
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
                if theme::primary_button(ui, "Browse captures...").clicked() {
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
            self.open_t3k_page();
        }
    }

    /// Show the TONE3000 page (in the IRs area).
    pub(super) fn open_t3k_page(&mut self) {
        self.view = View::Irs;
        self.irs_local = true;
        self.t3k.page_open = true;
        self.scan_tones();
    }

    /// The page for finding and downloading captures.
    pub(super) fn t3k_page(&mut self, ctx: &egui::Context) {
        self.t3k_load();
        if self.t3k.signed_in() && self.t3k.results.is_none() && !self.t3k.searching && self.t3k.message.is_none() {
            self.t3k_search(ctx, 1);
        }
        // What is already in the library, from the notes beside the captures.
        let mut have_models: HashSet<String> = HashSet::new();
        let mut have_tones: HashSet<String> = HashSet::new();
        for src in self.tones.entries.iter().filter_map(|e| e.source.as_ref()) {
            have_models.insert(src.model_id.clone());
            have_tones.insert(src.tone_id.clone());
        }
        let mut act: Option<Act> = None;
        let mut sort_changed = false;
        let t = &mut self.t3k;
        // Left of the detail: the search and the list.
        if t.signed_in() {
            egui::SidePanel::right("t3k_detail")
                .exact_width(360.0)
                .resizable(false)
                .frame(egui::Frame::new().fill(bg()).inner_margin(egui::Margin { left: 6, right: 18, top: 18, bottom: 12 }))
                .show(ctx, |ui| detail(ui, t, &have_models, &mut act));
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(bg()).inner_margin(egui::Margin::same(18))).show(ctx, |ui| {
            ui.horizontal(|ui| {
                if let Some(i) = theme::segmented(ui, &["On the pedal", "On this computer", "TONE3000"], 2) {
                    act = Some(Act::Back(i));
                }
                ui.add_space(8.0);
                ui.label(RichText::new("TONE3000").size(24.0).strong());
                theme::help(
                    ui,
                    "Find NAM captures on tone3000.com and save them into your IR and NAM library. They are kept on this computer, so they work without \
                     internet. Only captures the NAM A2 Lite block can run are shown unless you turn that filter off.",
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if t.signed_in() && ui.small_button("Sign out").clicked() {
                        act = Some(Act::SignOut);
                    }
                    ui.hyperlink_to(RichText::new("tone3000.com").small(), SITE);
                    ui.label(RichText::new("Powered by").small().color(muted()));
                });
            });
            ui.add_space(6.0);
            if let Some((good_news, text)) = &t.message {
                let colour = if *good_news { accent() } else { bad() };
                ui.label(RichText::new(text).color(colour));
                ui.add_space(4.0);
            }
            if !t.signed_in() {
                sign_in_card(ui, t, &mut act);
                return;
            }
            ui.horizontal_wrapped(|ui| {
                let r = theme::search_box(ui, &mut t.query, "Search captures: an amp, a pedal, a name", 300.0);
                let go = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (theme::primary_button(ui, "Search").clicked() || go) && !t.searching {
                    act = Some(Act::Search(1));
                }
                egui::ComboBox::from_id_salt("t3k_sort").selected_text(t.sort.label()).width(140.0).show_ui(ui, |ui| {
                    for s in Sort::ALL {
                        if ui.selectable_value(&mut t.sort, s, s.label()).changed() {
                            sort_changed = true;
                        }
                    }
                });
                if ui
                    .checkbox(&mut t.all_sizes, "Include captures the pedal can't run")
                    .on_hover_text("The pedal runs Lite captures only. Other sizes can still be downloaded and kept.")
                    .changed()
                {
                    sort_changed = true;
                }
                if t.searching {
                    ui.label(RichText::new("Searching...").small().color(accent()));
                }
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Gear").small().color(muted()));
                let all = t.gears.is_empty();
                if ui.selectable_label(all, "All").clicked() && !all {
                    t.gears.clear();
                    sort_changed = true;
                }
                for (key, name) in GEARS {
                    let on = t.gears.iter().any(|g| g == key);
                    if ui.selectable_label(on, name).clicked() {
                        if on {
                            t.gears.retain(|g| g != key);
                        } else {
                            t.gears.push(key.to_owned());
                        }
                        sort_changed = true;
                    }
                }
            });
            ui.add_space(6.0);
            let (page, pages, total) = t.results.as_ref().map(|r| (r.page.max(1), r.total_pages, r.total)).unwrap_or((1, 0, 0));
            if t.results.is_some() {
                ui.label(RichText::new(format!("{} capture{}", thousands(total), if total == 1 { "" } else { "s" })).small().color(muted()));
            }
            let room = (ui.available_height() - 34.0).max(120.0);
            egui::ScrollArea::vertical().id_salt("t3k_results").max_height(room).auto_shrink([false, false]).show(ui, |ui| {
                let Some(res) = t.results.as_ref() else { return };
                if res.data.is_empty() && !t.searching {
                    ui.add_space(12.0);
                    ui.label(RichText::new("Nothing found. Try another word, or turn a filter off.").color(muted()));
                }
                for (i, tone) in res.data.iter().enumerate() {
                    let on = t.selected == Some(i);
                    let r = egui::Frame::new()
                        .fill(if on { accent().linear_multiply(0.18) } else { card_bg() })
                        .corner_radius(egui::CornerRadius::same(6))
                        .inner_margin(egui::Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                picture(ui, &mut t.thumbs, tone.images.first().map(String::as_str).unwrap_or(""), 64.0);
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(if tone.title.is_empty() { "(no title)" } else { &tone.title }).strong());
                                        if have_tones.contains(&tone.id) {
                                            theme::pill(ui, "in your library", good());
                                        }
                                    });
                                    ui.horizontal_wrapped(|ui| {
                                        let who = tone.user.shown();
                                        ui.label(RichText::new(if tone.user.is_verified { format!("{who} (verified)") } else { who.to_owned() }).small().color(muted()));
                                        theme::pill(ui, gear_name(&tone.gear), blue());
                                        if tone.sizes.iter().any(|s| s == "lite") {
                                            theme::pill(ui, "Lite", good());
                                        }
                                        theme::pill(ui, &tone.license, muted());
                                    });
                                    ui.label(
                                        RichText::new(format!("{} downloads · {} favourites", thousands(tone.downloads_count), thousands(tone.favorites_count)))
                                            .small()
                                            .color(muted()),
                                    );
                                });
                            });
                        })
                        .response
                        .interact(egui::Sense::click());
                    if r.clicked() {
                        act = Some(Act::Pick(i));
                    }
                    ui.add_space(3.0);
                }
            });
            if pages > 1 {
                ui.horizontal(|ui| {
                    if ui.add_enabled(page > 1 && !t.searching, egui::Button::new("Previous")).clicked() {
                        act = Some(Act::Search(page - 1));
                    }
                    ui.label(format!("Page {page} of {pages}"));
                    if ui.add_enabled(page < pages && !t.searching, egui::Button::new("Next")).clicked() {
                        act = Some(Act::Search(page + 1));
                    }
                });
            }
        });
        if sort_changed {
            act = Some(Act::Search(1));
        }
        match act {
            Some(Act::SignBrowser) => self.t3k_sign_in(ctx, true),
            Some(Act::SignDevice) => self.t3k_sign_in(ctx, false),
            Some(Act::Cancel) => self.t3k_cancel(),
            Some(Act::SignOut) => self.t3k_sign_out(),
            Some(Act::Search(p)) => self.t3k_search(ctx, p),
            Some(Act::Pick(i)) => self.t3k_pick(ctx, i),
            Some(Act::Download(i)) => self.t3k_download(ctx, i),
            Some(Act::Back(i)) => {
                self.t3k.page_open = false;
                self.irs_local = i == 1;
                if i == 0 && self.irs.is_none() && self.connected.is_some() && self.link.is_some() {
                    self.send(Cmd::ListIrs);
                }
            }
            None => {}
        }
    }
}

/// A picture in a square of this size (a grey square while it comes, or when there is none).
fn picture(ui: &mut egui::Ui, thumbs: &mut Thumbs, url: &str, side: f32) {
    let size = Vec2::splat(side);
    match thumbs.get(ui.ctx(), url) {
        Some(tex) => {
            ui.add(egui::Image::new(tex).fit_to_exact_size(size).corner_radius(egui::CornerRadius::same(6)));
        }
        None => {
            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            ui.painter().rect_filled(rect, egui::CornerRadius::same(6), wash(30));
        }
    }
}

/// The right-hand side: the picked capture, its details and its models.
fn detail(ui: &mut egui::Ui, t: &mut T3k, have_models: &HashSet<String>, act: &mut Option<Act>) {
    let Some(tone) = t.selected.and_then(|i| t.results.as_ref()?.data.get(i)).cloned() else {
        ui.add_space(40.0);
        ui.label(RichText::new("Pick a capture to see its details.").color(muted()));
        return;
    };
    egui::ScrollArea::vertical().id_salt("t3k_detail_scroll").auto_shrink([false, false]).show(ui, |ui| {
        let url = tone.images.first().map(String::as_str).unwrap_or("");
        if !url.is_empty() {
            picture(ui, &mut t.thumbs, url, ui.available_width().min(330.0));
            ui.add_space(6.0);
        }
        ui.label(RichText::new(&tone.title).strong().size(18.0));
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("by").color(muted()));
            if tone.user.url.is_empty() {
                ui.label(tone.user.shown());
            } else {
                ui.hyperlink_to(tone.user.shown(), &tone.user.url);
            }
        });
        ui.horizontal_wrapped(|ui| {
            theme::pill(ui, gear_name(&tone.gear), blue());
            theme::pill(ui, &tone.license, muted());
        });
        ui.label(RichText::new(license_name(&tone.license)).small().color(muted()));
        ui.label(
            RichText::new(format!("{} downloads · {} favourites", thousands(tone.downloads_count), thousands(tone.favorites_count)))
                .small()
                .color(muted()),
        );
        if !tone.url.is_empty() {
            ui.hyperlink_to("Open on tone3000.com", &tone.url);
        }
        if !tone.description.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new(tone.description.chars().take(700).collect::<String>()).small());
        }
        ui.add_space(8.0);
        theme::section(ui, "Models");
        if t.loading_models {
            ui.label(RichText::new("Loading...").small().color(accent()));
        }
        if let Some((id, models)) = &t.models {
            if *id != tone.id {
                return;
            }
            if models.is_empty() {
                ui.label(RichText::new("No NAM A2 model here.").color(muted()));
            }
            for (i, m) in models.iter().enumerate() {
                theme::card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(if m.name.is_empty() { "Model" } else { &m.name }).strong());
                        if m.is_lite() {
                            theme::pill(ui, "Lite", good());
                        } else if !m.size.is_empty() {
                            theme::pill(ui, &m.size, orange());
                        }
                    });
                    if !m.is_lite() {
                        ui.label(RichText::new("The pedal runs Lite captures only. You can still keep this one.").small().color(muted()));
                    }
                    ui.horizontal(|ui| {
                        let have = have_models.contains(&m.id) && !m.id.is_empty();
                        if have {
                            theme::pill(ui, "in your library", good());
                        }
                        let label = if have { "Download again" } else { "Download" };
                        if ui.add_enabled(!t.saving, egui::Button::new(label)).clicked() {
                            *act = Some(Act::Download(i));
                        }
                    });
                });
            }
            if t.saving {
                ui.label(RichText::new("Saving...").small().color(accent()));
            }
        }
    });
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

#[cfg(test)]
mod tests {
    use super::thousands;

    #[test]
    fn thousands_get_commas() {
        assert_eq!([0, 999, 1000, 20815, 1234567].map(thousands), ["0", "999", "1,000", "20,815", "1,234,567"]);
    }
}
