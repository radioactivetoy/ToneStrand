//! App::new: loading settings, the library, the catalog and starting the connection. `App::bare` is the state before
//! any of that, with no side effects (the tests build an `App` with it).

use super::*;

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, screenshot: Option<PathBuf>) -> App {
        let (mut settings, settings_note) = Settings::load_reporting();
        // An inspected test run without a pedal (see inspect.rs): no Box search, no saved Box, no assistant.
        if crate::offline::is_offline() {
            settings.discover_boxes = false;
            settings.saved.clear();
            settings.llm.enabled = false;
        }
        theme::set_accent(settings.accent);
        // TONESTRAND_THEME=light|dark|system overrides the setting for one run (for pictures).
        let theme_choice = std::env::var("TONESTRAND_THEME").unwrap_or_else(|_| settings.theme.clone());
        theme::set_light(theme::wants_light(&theme_choice, &cc.egui_ctx));
        theme::apply(&cc.egui_ctx);
        crate::device::set_record_messages(settings.record_pedal_messages);
        crate::device::set_backup_retention(settings.backup_retention());
        let (tx, box_rx) = channel();
        let tx_local = tx.clone();
        let mdns = if settings.discover_boxes { boxes::start_discovery(tx) } else { None };
        cc.egui_ctx.set_zoom_factor(settings.ui_scale.clamp(0.75, 1.5));
        crate::realnames::set(settings.real_names || std::env::var("TONESTRAND_REAL_NAMES").is_ok_and(|v| v == "1"));
        let library_dir = std::env::var_os("TONESTRAND_LIBRARY")
            .map(PathBuf::from)
            .or_else(|| settings.library.clone().map(PathBuf::from))
            .unwrap_or_else(Self::default_library_dir);
        let layout_override = match std::env::var("TONESTRAND_LAYOUT").as_deref() {
            Ok("chain") => Some(1),
            Ok("block") => Some(2),
            _ => None,
        };
        let mut app = App::bare(settings, cc.egui_ctx.clone(), tx_local.clone(), box_rx, library_dir);
        app.layout_override = layout_override;
        // TONESTRAND_CHAIN_H=300: the chain area's height in points, as if the divider had been dragged (for pictures).
        if let Some(h) = std::env::var("TONESTRAND_CHAIN_H").ok().and_then(|v| v.parse::<f32>().ok()) {
            app.settings.chain_height = h;
        }
        // TONESTRAND_LIST=closed starts with the preset list dragged shut (for pictures).
        if std::env::var("TONESTRAND_LIST").is_ok_and(|v| v == "closed") {
            app.settings.list_open = false;
        }
        app.pin_override = std::env::var("TONESTRAND_PIN").is_ok_and(|v| v == "1");
        if let Some(v) = std::env::var("TONESTRAND_T3K").ok().filter(|v| v == "demo" || v == "demo-detail") {
            app.t3k = t3k::T3k::demo(v == "demo-detail");
            app.irs_local = true;
        }
        app.settings_tab = std::env::var("TONESTRAND_SETTINGS").ok().and_then(|v| settings::SettingsTab::named(&v)).unwrap_or_default();
        app._mdns = mdns;
        app.screenshot = screenshot.map(|p| (p, 0, false));
        // TONESTRAND_LISTEN_DEMO=countdown|starting|recording|sweep|fetching|measuring|done|error|cancelled shows the listening panel.
        app.llm.listening = std::env::var("TONESTRAND_LISTEN_DEMO").ok().and_then(|v| llm_listen::Listening::demo(&v));
        app.picture_pick = std::env::var("TONESTRAND_PICK").ok();
        // TONESTRAND_GIG_DEMO=1 shows the Gig check window with made-up findings, for a picture.
        if std::env::var_os("TONESTRAND_GIG_DEMO").is_some() {
            app.gig = Some(gig_window::GigState::demo());
        }
        // TONESTRAND_METER_DEMO=1 shows the Level meter window with made-up levels, for a picture.
        if std::env::var_os("TONESTRAND_METER_DEMO").is_some() {
            app.meter = Some(meter_window::MeterState::demo());
        }
        // TONESTRAND_REFUSAL=1 shows a made-up refusal, for a picture.
        app.refusal = std::env::var_os("TONESTRAND_REFUSAL").map(|_| {
            let action = device::RefusedAction::Change { block: 3, model: 0 };
            (device::refusal_message(-306, &action, |_| "Poly Sustain".into()), Instant::now())
        });
        app.private_library = std::env::var_os("TONESTRAND_LIBRARY_PRIVATE").map(PathBuf::from);
        app.catalog = crate::catalog::load_best(app.settings.hx_edit.as_deref()).map(Arc::new);
        app.catalog_why = catalog_why(app.catalog.as_deref(), app.settings.hx_edit.as_deref());
        app.lib = Library::new(app.library_dir.clone());
        app.last_shared = app.private_library.as_ref().filter(|p| **p != app.library_dir).map(|_| app.library_dir.clone());
        app.unit = app.settings.unit.unwrap_or(2162694);
        // Start for a given unit (used to check pictures for each pedal).
        if let Some(u) = std::env::var("TONESTRAND_UNIT").ok().and_then(|v| v.parse::<i64>().ok()) {
            app.unit = u;
        }
        crate::nam::set_enabled(app.settings.nam_lite || std::env::var("TONESTRAND_NAM").is_ok_and(|v| v == "1"));
        crate::nam::set_unit(app.unit);
        crate::proto::set_unit(app.unit);
        // The box by its .local name, in case the network search misses it.
        boxes::lookup_local_names(tx_local);

        // Focus on/off per effect: the saved choices (a picture run never uses the owner's settings).
        if app.screenshot.is_none() {
            crate::editors::focus_load_choices(app.settings.focus_models.clone(), app.settings.focus_default);
        }
        // The sample preset is for the first start; after that only if it is asked for again
        // in Settings. (Pictures of the pages (--screenshot) always have it, and change nothing.)
        let open_sample = app.settings.show_sample || app.screenshot.is_some();
        if !app.settings.sample_seen && app.screenshot.is_none() {
            app.settings.sample_seen = true;
            app.settings.show_sample = false;
            app.settings.save();
        }
        if open_sample {
            app.docs.push(Doc {
                id: next_doc_id(),
                title: "Sample Tone".into(),
                name: String::new(),
                path: None,
                kind: DocKind::Hlx { json: hlx::sample() },
                dirty: false,
                selected: Some(2),
                example: true,
                undo: Vec::new(),
                redo: Vec::new(),
                last_edit: None,
                snap: None,
            });
            // The sample follows the unit picked last time.
            let _ = app.convert_doc(0);
            app.docs[0].dirty = false;
        }
        if app.settings.start_in_library {
            app.view = View::Library;
        }
        // Start on a given page (used to check each page's picture).
        match std::env::var("TONESTRAND_PAGE").as_deref() {
            Ok("settings") => app.view = View::Settings,
            Ok("irs") => app.view = View::Irs,
            Ok("tones") => {
                app.view = View::Irs;
                app.irs_local = true;
                app.scan_tones();
            }
            Ok("tests") if !cfg!(target_os = "android") => app.view = View::Tests,
            Ok("open") => {
                // For checks: open a preset file at start (TONESTRAND_OPEN).
                if let Some(p) = std::env::var_os("TONESTRAND_OPEN") {
                    app.open_file(&PathBuf::from(p));
                    // TONESTRAND_SELECT=n picks the n-th place of the chain (0 is the input) for a picture.
                    if let Some(n) = std::env::var("TONESTRAND_SELECT").ok().and_then(|v| v.parse::<usize>().ok()) {
                        if let Some(d) = app.docs.last_mut() {
                            d.selected = Some(n);
                        }
                    }
                }
            }
            Ok("library") => app.view = View::Library,
            _ => {}
        }
        app.scan_library();
        if app.settings.reopen_tabs && app.screenshot.is_none() {
            for p in app.settings.last_tabs.clone() {
                let p = PathBuf::from(p);
                if p.is_file() {
                    app.open_file(&p);
                }
            }
        }
        app.note(LogLevel::Info, "Ready. Plug in a pedal or pick a ToneStrand Box to start.");
        if let Some(n) = settings_note {
            app.note(LogLevel::Bad, n);
        }
        app
    }

    /// The window's state with nothing loaded or started: no files, environment, network or global state. `new`
    /// fills it in; the tests use it as it is (and in a test build it also switches settings saving off).
    pub(super) fn bare(
        settings: Settings,
        ctx: egui::Context,
        box_tx: std::sync::mpsc::Sender<BoxInfo>,
        box_rx: Receiver<BoxInfo>,
        library_dir: PathBuf,
    ) -> App {
        // A test must never write the person's settings file, whatever it does with the App.
        #[cfg(test)]
        crate::boxes::no_saving_for_tests();
        let boxes = settings.saved.clone();
        App {
            settings,
            layout_override: None,
            pin_override: false,
            settings_tab: Default::default(),
            usb: Vec::new(),
            usb_scanned: None,
            usb_job: None,
            relay_job: None,
            boxes,
            box_rx,
            box_tx,
            box_lookup_at: None,
            moved_boxes: Vec::new(),
            moved_declined: Vec::new(),
            _mdns: None,
            pick: None,
            pick_manual: false,
            status_rx: None,
            status: None,
            pairing: None,
            add_box_text: String::new(),
            link: None,
            connected: None,
            connecting: false,
            busy: None,
            setlists: Vec::new(),
            setlist: 0,
            presets: Vec::new(),
            current: None,
            chosen: None,
            filter: String::new(),
            rename: None,
            confirm: None,
            library_dir,
            library: Vec::new(),
            docs: Vec::new(),
            active: 0,
            log: VecDeque::new(),
            screenshot: None,
            catalog: None,
            catalog_why: None,
            picker: None,
            pinned: Default::default(),
            picture_pick: None,
            refusal: None,
            view: View::Editor,
            lib: Library::new(PathBuf::new()),
            scan: storage::ScanState::new(ctx),
            pending_delete: None,
            left_rect: egui::Rect::NOTHING,
            window_seen: None,
            errors_unseen: 0,
            show_shortcuts: false,
            unit_notice: None,
            product_id: None,
            ask_helix: false,
            slot_drop: None,
            setlist_asked: None,
            long_op: false,
            last_live_send: None,
            sent_knobs: Default::default(),
            link_dead: false,
            refresh: refresh::RefreshGuard::default(),
            close_ask: None,
            quit_ok: false,
            last_error: None,
            unit: 2162694,
            unit_report: None,
            unit_undo: None,
            irs: None,
            ir_sel: Default::default(),
            ir_kinds: Default::default(),
            ir_view: 0,
            ir_rename: None,
            ir_plan: None,
            tests: TestsState::default(),
            tones: crate::tonelib::ToneLib::default(),
            irs_local: false,
            tones_list_asked: false,
            restore: None,
            restore_all: None,
            compare: None,
            gig: None,
            meter: None,
            box_update: None,
            ble_midi: Default::default(),
            ir_usage: None,
            last_target: None,
            reconnect: None,
            live_focused: false,
            show_loaded: None,
            user_disconnected: false,
            catalog_card_hidden: false,
            pending: std::collections::HashMap::new(),
            saved_to: std::collections::HashMap::new(),
            after_save: None,
            close_requested: false,
            update: update::UpdateState::default(),
            t3k: t3k::T3k::new_for_app(),
            llm: llm::Llm::default(),
            restore_all_folders: None,
            private_library: None,
            copy_job: None,
            copied_for: None,
            shared_failed: None,
            storage_epoch: 0,
            last_shared: None,
        }
    }
}
