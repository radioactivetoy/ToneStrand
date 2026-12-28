//! The preset library: every preset kept on this computer, grouped into
//! folders (real folders inside the library folder, nested allowed; a setlist is a folder), searchable by name and by the
//! effects inside. Nothing leaves the computer.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke, Vec2};

use crate::catalog::Catalog;
use crate::devpreset::{DevicePreset, Kind};
use crate::hlx;
use crate::tags;
use crate::theme::{self, *};

#[derive(Clone)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    /// "" for presets at the top of the library, else the setlist's name.
    pub setlist: String,
    pub pedal_file: bool,
    pub blocks: Vec<(String, Color32)>,
    pub modified: Option<SystemTime>,
    /// The preset's snapshot names, searched too.
    pub snapshots: Vec<String>,
    /// Tags the person gave it (kept in a small file in the library folder, by file name).
    pub tags: Vec<String>,
    /// A pedal file with HXtra's snapshots 4-6 (marked only when that setting is on).
    pub hxtra: bool,
}

#[derive(Default)]
pub struct Library {
    pub root: PathBuf,
    pub entries: Vec<Entry>,
    pub setlists: Vec<String>,
    /// None shows every preset.
    pub current: Option<String>,
    pub search: String,
    pub grid: bool,
    /// How presets are ordered: 0 by name, 1 by date modified (newest first).
    pub sort: usize,
    pub folders_pane: crate::folders::FolderPane,
    /// Folders inside the library that hold other things (the IR / NAM library, pedal backups, self-test backups): left out.
    pub skip: Vec<PathBuf>,
    /// Mark presets with HXtra's snapshots 4-6 (the setting; the window sets it each frame).
    pub show_hxtra: bool,
    /// Something the person should hear about, kept until the window takes it (a tags file set aside).
    pub notice: Option<String>,
    /// A scan is running in the background (the entries shown are from the one before). Set by the window.
    pub scanning: bool,
    /// What earlier scans read from preset files that have not changed since.
    pub cache: PresetCache,
    /// An import is copying files in the background. Set by the window.
    pub importing: bool,
    /// The names the search box suggests (collected when the box is clicked into).
    pub vocab: crate::suggest::Vocab,
}

/// What a scan reads from a preset file, kept by path with the size and date it had, so a file that has not changed
/// is not parsed again (opening the Library, a tag change or an import rescans everything; a big library or a
/// OneDrive folder made that slow). Shared between scans on any thread. Clear it when what the cards show changes
/// apart from the files (a different effects list).
#[derive(Clone, Default)]
pub struct PresetCache(std::sync::Arc<std::sync::Mutex<std::collections::HashMap<PathBuf, Cached>>>);

/// A file's size and date when it was read, and what was read.
type Cached = (u64, Option<SystemTime>, Scanned);

impl PresetCache {
    pub fn clear(&self) {
        if let Ok(mut m) = self.0.lock() {
            m.clear();
        }
    }

    fn get(&self, path: &Path, size: u64, modified: Option<SystemTime>) -> Option<Scanned> {
        // A file with no date can't be told from a changed one: always read it.
        modified?;
        let m = self.0.lock().ok()?;
        m.get(path).filter(|(s, t, _)| *s == size && *t == modified).map(|(_, _, v)| v.clone())
    }

    /// Keep what was read, and forget files that are gone (`seen`: every preset path this scan visited).
    fn put_all(&self, found: Vec<(PathBuf, u64, Option<SystemTime>, Scanned)>, seen: &std::collections::HashSet<PathBuf>) {
        if let Ok(mut m) = self.0.lock() {
            m.retain(|p, _| seen.contains(p));
            for (p, s, t, v) in found {
                m.insert(p, (s, t, v));
            }
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.0.lock().map(|m| m.len()).unwrap_or(0)
    }
}

pub enum Action {
    Open(PathBuf),
    SendToPedal(PathBuf),
    Delete(PathBuf),
    MoveTo(PathBuf, String),
    Import,
    /// Folders changed on disk: look again.
    Rescan,
    /// A folder was renamed (names relative to the library): its presets' tags follow.
    FolderRenamed(String, String),
    /// Give a preset these tags.
    SetTags(PathBuf, Vec<String>),
    /// Open the list of the pedal's slot backups (kept apart from the library's presets).
    OpenBackups,
}

/// What a scan found, made apart from the window (on another thread) and handed over with `Library::apply`.
pub struct ScanResult {
    pub entries: Vec<Entry>,
    pub setlists: Vec<String>,
    pub notice: Option<String>,
}

/// Read every preset under `root` (not the folders in `skip`). Touches no window state, so it can run on any thread.
pub fn scan_folder(root: &Path, skip: &[PathBuf], cat: Option<&Catalog>, cache: &PresetCache) -> ScanResult {
    let mut lib = Library { root: root.to_owned(), skip: skip.to_vec(), cache: cache.clone(), ..Default::default() };
    lib.scan_entries(cat);
    ScanResult { entries: lib.entries, setlists: lib.setlists, notice: lib.notice }
}

/// "Changed 12 Dec 2026" for a file's date (UTC), None when it has none.
fn changed_text(t: Option<SystemTime>) -> Option<String> {
    let secs = t?.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs();
    let (year, month, day, _, _) = crate::files::civil(secs);
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    Some(format!("Changed {day} {} {year}", MONTHS[(month - 1) as usize]))
}

/// A short number that changes when a preset file or a folder is added, removed, renamed or changed under `root`
/// (the folders in `skip` left out): names, sizes and dates only, nothing is parsed, so it is cheap to ask often.
pub fn fingerprint(root: &Path, skip: &[PathBuf]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let folders = crate::folders::scan(root, skip, 4);
    folders.hash(&mut h);
    let dirs = std::iter::once(root.to_owned()).chain(folders.iter().map(|f| root.join(f)));
    for dir in dirs {
        let mut files: Vec<(String, u64, Option<std::time::Duration>)> = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if !is_preset(&p) {
                    continue;
                }
                let Ok(m) = e.metadata() else { continue };
                if m.is_file() {
                    let t = m.modified().ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok());
                    files.push((e.file_name().to_string_lossy().into_owned(), m.len(), t));
                }
            }
        }
        files.sort();
        files.hash(&mut h);
    }
    h.finish()
}

fn is_preset(p: &Path) -> bool {
    matches!(p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(), Some("hlx") | Some("hxpreset"))
}

/// The effects in a preset file, with their colours, for the cards and the search.
/// What a preset file shows in the library: its name (for a .hlx), its effects, its snapshot names and whether it
/// has HXtra's snapshots 4-6.
type Scanned = (Option<String>, Vec<(String, Color32)>, Vec<String>, bool);

fn blocks_of(path: &Path, pedal_file: bool, cat: Option<&Catalog>) -> Scanned {
    if pedal_file {
        let Ok(doc) =
            crate::files::read_capped(path, crate::files::MAX_PRESET_FILE).map_err(|e| e.to_string()).and_then(|b| DevicePreset::parse(&b))
        else {
            return (None, Vec::new(), Vec::new(), false);
        };
        let blocks = doc
            .slots()
            .into_iter()
            .filter(|s| s.kind == Kind::Block)
            .filter_map(|s| s.model)
            .map(|m| match cat {
                Some(c) => (c.model_name(m), c.category(m).map(|x| theme::rgb(x.1)).unwrap_or(muted())),
                None => (format!("Model {m}"), theme::number_colour(m)),
            })
            .collect();
        (None, blocks, doc.snapshot_names(), crate::hxtra::has_bank_b(&doc))
    } else {
        let Some(json) =
            crate::files::read_to_string_capped(path, crate::files::MAX_PRESET_FILE).ok().and_then(|t| crate::hlx::parse_text(&t).ok())
        else {
            return (None, Vec::new(), Vec::new(), false);
        };
        let blocks = hlx::blocks(&json)
            .into_iter()
            .map(|b| match cat {
                Some(c) => (
                    c.info_for_symbol(&b.model).map(|i| crate::realnames::show(&i.name)).unwrap_or_else(|| hlx::pretty_model(&b.model)),
                    c.category_of_symbol(&b.model).map(|x| theme::rgb(x.1)).unwrap_or(muted()),
                ),
                None => (hlx::pretty_model(&b.model), family_colour(hlx::family(&b.model))),
            })
            .collect();
        let snaps = crate::snapshots::list(&json).into_iter().map(|(_, n)| n).collect();
        (Some(hlx::name(&json)), blocks, snaps, false)
    }
}

/// An id the tests use to read a rectangle back out of the window.
#[cfg(test)]
#[allow(deprecated)]
fn test_id(name: &str) -> egui::Id {
    egui::Id::new(name)
}

/// A tag as typed, tidied: no leading `#`, no surrounding spaces, at most 24 characters.
fn clean_tag(t: &str) -> String {
    t.trim().trim_start_matches('#').trim().chars().take(24).collect()
}

impl Library {
    pub fn new(root: PathBuf) -> Library {
        Library { root, grid: true, ..Default::default() }
    }

    /// Read one of the tag files in the library folder. A missing file is the empty one; one that can't be read or
    /// understood is moved aside (`.bad`, never overwritten) before anything can write over it, and the
    /// person is told through `notice`. Err when it could not be moved aside: then nothing may be written.
    fn load_tag_file<T: serde::de::DeserializeOwned + Default>(&mut self, name: &str) -> Result<T, String> {
        let path = self.root.join(name);
        let why = match std::fs::read_to_string(&path) {
            Ok(t) => match serde_json::from_str(&t) {
                Ok(v) => return Ok(v),
                Err(e) => format!("couldn't be understood ({e})"),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Default::default()),
            Err(e) => format!("couldn't be read ({e})"),
        };
        let kept = crate::files::unique_path(&self.root, &format!("{name}.bad"));
        match std::fs::rename(&path, &kept) {
            Ok(()) => {
                self.notice = Some(format!("The tags file {why}; its tags are not shown. The old file was kept as {}", kept.display()));
                Ok(Default::default())
            }
            Err(e) => Err(format!("the tags file {why} and couldn't be moved aside ({e}); the tags were left alone")),
        }
    }

    /// The tags of this library: by path (`tags.rs`), and the older by-name file until it has been taken over.
    fn load_tags(&mut self) -> Result<(tags::Store, tags::Map), String> {
        let store: tags::Store = self.load_tag_file(tags::FILE)?;
        let legacy = if store.legacy_done { Default::default() } else { self.load_tag_file(tags::LEGACY_FILE)? };
        Ok((store, legacy))
    }

    fn save_tags(&self, store: &tags::Store) -> Result<(), String> {
        let text = serde_json::to_string_pretty(store).map_err(|e| e.to_string())?;
        crate::files::write_atomic(&self.root.join(tags::FILE), text.as_bytes()).map_err(|e| e.to_string())
    }

    fn present_keys(&self) -> Vec<String> {
        self.entries.iter().map(|e| tags::key(&self.root, &e.path)).collect()
    }

    /// A preset was moved or renamed by the app: its tags go with it. Tags are kept per file, so without this
    /// they would stay behind under the old place.
    pub fn tags_moved(&mut self, from: &Path, to: &Path) -> Result<(), String> {
        let (store, legacy) = self.load_tags()?;
        let mut store = tags::settle(&store, &legacy, &self.present_keys());
        tags::rekey(&mut store, &tags::key(&self.root, from), &tags::key(&self.root, to));
        self.save_tags(&store)
    }

    /// A folder of the library was renamed by the app (names relative to the library): what is tagged inside follows.
    pub fn tags_folder_renamed(&mut self, from: &str, to: &str) -> Result<(), String> {
        let (store, legacy) = self.load_tags()?;
        let mut store = tags::settle(&store, &legacy, &self.present_keys());
        tags::rekey_folder(&mut store, &tags::folder_key(from), &tags::folder_key(to));
        self.save_tags(&store)
    }

    /// A preset was deleted by the app: its tags go too (a file that is only missing keeps them).
    pub fn tags_forget(&mut self, path: &Path) -> Result<(), String> {
        let (store, legacy) = self.load_tags()?;
        let mut store = tags::settle(&store, &legacy, &self.present_keys());
        store.files.remove(&tags::key(&self.root, path));
        self.save_tags(&store)
    }

    /// Every tag in use, sorted.
    pub fn all_tags(&self) -> Vec<String> {
        let mut v: Vec<String> = self.entries.iter().flat_map(|e| e.tags.iter().cloned()).collect();
        v.sort_by_key(|t| t.to_lowercase());
        v.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        v
    }

    /// Give a preset these tags (an empty list takes them all away), keeping them in the library folder.
    pub fn set_tags(&mut self, path: &Path, tags: Vec<String>) -> Result<(), String> {
        let mut clean: Vec<String> = Vec::new();
        for t in tags.iter().map(|t| clean_tag(t)).filter(|t| !t.is_empty()) {
            if !clean.iter().any(|c| c.eq_ignore_ascii_case(&t)) {
                clean.push(t);
            }
        }
        let key = tags::key(&self.root, path);
        let (store, legacy) = self.load_tags()?;
        let mut store = tags::settle(&store, &legacy, &self.present_keys());
        if clean.is_empty() {
            store.files.remove(&key);
        } else {
            store.files.insert(key, clean);
        }
        self.save_tags(&store)?;
        self.apply_tags(&store);
        Ok(())
    }

    fn apply_tags(&mut self, store: &tags::Store) {
        let keys = self.present_keys();
        let mut shown = tags::resolve(store, &Default::default(), &keys).tags;
        for (e, k) in self.entries.iter_mut().zip(&keys) {
            e.tags = shown.remove(k).unwrap_or_default();
        }
    }

    pub fn folder(&self) -> PathBuf {
        match &self.current {
            Some(s) => self.root.join(s),
            None => self.root.clone(),
        }
    }

    /// Look at the folder again, here and now (the window scans on another thread: `scan_folder` and `apply`).
    pub fn scan(&mut self, cat: Option<&Catalog>) {
        self.scan_entries(cat);
        self.fix_current();
    }

    /// Take what a scan found (made with `scan_folder`).
    pub fn apply(&mut self, found: ScanResult) {
        self.entries = found.entries;
        self.setlists = found.setlists;
        if found.notice.is_some() {
            self.notice = found.notice;
        }
        self.fix_current();
    }

    /// The folder picked on the left is gone: show every preset.
    fn fix_current(&mut self) {
        if self.current.as_ref().is_some_and(|c| !c.is_empty() && !self.setlists.contains(c)) {
            self.current = None;
        }
    }

    fn scan_entries(&mut self, cat: Option<&Catalog>) {
        let mut entries = Vec::new();
        let (tag_store, tag_legacy) = self.load_tags().unwrap_or_else(|e| {
            self.notice = Some(e);
            Default::default()
        });
        let setlists = crate::folders::scan(&self.root, &self.skip, 4);
        let mut fresh: Vec<(PathBuf, u64, Option<SystemTime>, Scanned)> = Vec::new();
        let mut seen: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
        let cache = self.cache.clone();
        let mut visit = |dir: &Path, setlist: &str, entries: &mut Vec<Entry>| {
            let Ok(rd) = std::fs::read_dir(dir) else { return };
            for e in rd.flatten() {
                let p = e.path();
                if !p.is_file() || !is_preset(&p) {
                    continue;
                }
                let pedal_file = p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("hxpreset"));
                let meta = e.metadata().ok();
                let (size, modified) = (meta.as_ref().map_or(0, |m| m.len()), meta.as_ref().and_then(|m| m.modified().ok()));
                seen.insert(p.clone());
                let read = match cache.get(&p, size, modified) {
                    Some(hit) => hit,
                    None => {
                        let r = blocks_of(&p, pedal_file, cat);
                        fresh.push((p.clone(), size, modified, r.clone()));
                        r
                    }
                };
                let (name, blocks, snapshots, hxtra) = read;
                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("Preset").to_owned();
                // A pedal preset has no name inside: the one kept next to it is exact, the file name is not.
                let name = name.or_else(|| pedal_file.then(|| crate::files::read_name_sidecar(&p)).flatten());
                entries.push(Entry {
                    name: name.unwrap_or(stem),
                    setlist: setlist.to_owned(),
                    pedal_file,
                    blocks,
                    snapshots,
                    tags: Vec::new(),
                    hxtra,
                    modified,
                    path: p,
                });
            }
        };
        visit(&self.root, "", &mut entries);
        for f in &setlists {
            visit(&self.root.join(f), f, &mut entries);
        }
        cache.put_all(fresh, &seen);
        entries.sort_by_key(|e| e.name.to_lowercase());
        let keys: Vec<String> = entries.iter().map(|e| tags::key(&self.root, &e.path)).collect();
        let mut shown = tags::resolve(&tag_store, &tag_legacy, &keys).tags;
        for (e, k) in entries.iter_mut().zip(&keys) {
            e.tags = shown.remove(k).unwrap_or_default();
        }
        self.entries = entries;
        self.setlists = setlists;
    }

    /// The names a search can find, for the suggestions under the search box: preset names, folders, effects,
    /// snapshots and tags (as "#tag", which shows the presets with exactly that tag).
    pub fn suggestions(&self) -> crate::suggest::Vocab {
        let mut v = crate::suggest::Vocab::default();
        for e in &self.entries {
            v.add("Preset", &e.name);
            v.add("Folder", &e.setlist);
            for (b, _) in &e.blocks {
                v.add("Effect", b);
            }
            for s in &e.snapshots {
                v.add("Snapshot", s);
            }
            for t in &e.tags {
                v.add("Tag", &format!("#{t}"));
            }
        }
        v.finish();
        v
    }

    /// Searching looks in every folder, whichever one is picked.
    fn searching(&self) -> bool {
        !self.search.trim().is_empty()
    }

    fn matches(&self, e: &Entry) -> bool {
        if let Some(c) = &self.current {
            if &e.setlist != c && !self.searching() {
                return false;
            }
        }
        let q = self.search.trim().to_lowercase();
        // "#tag" shows the presets with exactly that tag.
        if let Some(tag) = q.strip_prefix('#') {
            return e.tags.iter().any(|t| t.to_lowercase() == tag);
        }
        q.is_empty()
            || e.name.to_lowercase().contains(&q)
            || e.setlist.to_lowercase().contains(&q)
            || e.blocks.iter().any(|(b, _)| b.to_lowercase().contains(&q))
            || e.tags.iter().any(|t| t.to_lowercase().contains(&q))
            || e.snapshots.iter().any(|s| s.to_lowercase().contains(&q))
    }

    /// The whole library page.
    pub fn ui(&mut self, ui: &mut egui::Ui, can_send: bool) -> Vec<Action> {
        let mut actions = Vec::new();
        ui.horizontal(|ui| {
            theme::page_title(ui, "Your library");
            theme::help(
                ui,
                if can_send {
                    "Presets kept on this computer, in real folders."
                } else {
                    "Presets kept on this computer, in real folders. To send presets to the pedal, connect and pick a slot in the pedal list."
                },
            );
            ui.label(RichText::new("Presets kept on this computer").color(muted()));
            if self.scanning {
                ui.label(RichText::new("Scanning...").small().color(accent()));
            }
            if self.importing {
                ui.label(RichText::new("Importing...").small().color(accent()));
            }
        });
        ui.add_space(8.0);
        // Wraps onto a second line in a narrow window instead of pushing controls out of sight.
        ui.horizontal_wrapped(|ui| {
            let w = ui.available_width() - 580.0;
            let (resp, clicked_in) = theme::search_box_suggest(
                ui,
                "library_search",
                &mut self.search,
                "Search names, folders, effects, snapshots or #tags...",
                w.max(200.0),
                &self.vocab,
            );
            if clicked_in {
                self.vocab = self.suggestions();
            }
            // For a picture (TONESTRAND_SEARCH): type this into the box and click into it, once.
            if let Ok(typed) = std::env::var("TONESTRAND_SEARCH") {
                let done = ui.make_persistent_id("picture-search-typed");
                if !ui.data(|d| d.get_temp::<bool>(done).unwrap_or(false)) && !self.entries.is_empty() {
                    ui.data_mut(|d| d.insert_temp(done, true));
                    self.search = typed;
                    resp.request_focus();
                }
            }
            ui.label(RichText::new("Sort").small().color(muted()));
            if let Some(s) = theme::segmented(ui, &["Name", "Newest"], self.sort) {
                self.sort = s;
            }
            theme::help(ui, "Sort by name, or by when the file was last changed (newest first). Searching looks in every folder.");
            if ui.button("Import files...").clicked() {
                actions.push(Action::Import);
            }
            // The same control as Sort (the grid and list symbols are not in egui's fonts).
            if let Some(v) = theme::segmented(ui, &["Grid", "List"], usize::from(!self.grid)) {
                self.grid = v == 0;
            }
        });
        // The tags in use: one click shows the presets with that tag.
        let tags = self.all_tags();
        if !tags.is_empty() {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Tags").small().color(muted()));
                for t in &tags {
                    let query = format!("#{t}");
                    let on = self.search.trim().eq_ignore_ascii_case(&query);
                    if theme::choice(ui, on, t.as_str()).clicked() {
                        self.search = if on { String::new() } else { query };
                    }
                }
            });
        }
        ui.add_space(10.0);
        ui.horizontal_top(|ui| {
            // Folders (a setlist is a folder: the HX Stomp has no setlists of its own).
            ui.vertical(|ui| {
                ui.set_width(230.0);
                theme::section_help(
                    ui,
                    "Folders",
                    "Every folder here is a real folder on your disk, inside your library folder. Use them as setlists, gigs, bands or tunings. \
                     Drag presets onto a folder to move them; right-click a folder to add one inside it, rename it or show it in Explorer.",
                );
                ui.add_space(4.0);
                let entries = &self.entries;
                let count = |f: Option<&str>| match f {
                    None => entries.len(),
                    Some(f) => entries.iter().filter(|e| e.setlist == f).count(),
                };
                let folders = self.setlists.clone();
                let events = crate::folders::pane(ui, &mut self.folders_pane, &self.root, &folders, &mut self.current, &count, "All presets");
                for ev in events {
                    match ev {
                        crate::folders::FolderEvent::Dropped(files, to) => {
                            for f in files {
                                actions.push(Action::MoveTo(f, to.clone()));
                            }
                        }
                        crate::folders::FolderEvent::Renamed(from, to) => actions.push(Action::FolderRenamed(from, to)),
                        crate::folders::FolderEvent::Changed => actions.push(Action::Rescan),
                    }
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if !cfg!(target_os = "android") && ui.button("Show library folder").clicked() {
                        crate::folders::open_in_explorer(&self.root);
                    }
                    theme::help(ui, &format!("{}\n\nChange it in Settings.", self.root.to_string_lossy()));
                });
                ui.horizontal(|ui| {
                    if ui.button("Pedal backups...").clicked() {
                        actions.push(Action::OpenBackups);
                    }
                    theme::help(ui, "The copies ToneStrand makes of your pedal's presets before it writes to them. They are not listed here with your presets; this opens the list, where you can write one back.");
                });
            });            ui.separator();
            // Presets.
            ui.vertical(|ui| {
                let mut shown: Vec<&Entry> = self.entries.iter().filter(|e| self.matches(e)).collect();
                if self.sort == 1 {
                    // Newest first; files with no date last; the name breaks ties.
                    shown.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
                }
                let title = if self.searching() {
                    "Search results (all folders)".to_owned()
                } else {
                    match self.current.as_deref() { None => "All presets".to_owned(), Some("") => "Top folder".to_owned(), Some(f) => f.to_owned() }
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(title).strong());
                    ui.label(RichText::new(format!("{} presets", shown.len())).color(muted()));
                });
                ui.add_space(6.0);
                if shown.is_empty() && self.scanning && self.entries.is_empty() {
                    // Nothing read yet: don't say the library is empty.
                    return;
                }
                if shown.is_empty() {
                    theme::card(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(20.0);
                            ui.label(RichText::new("Nothing here yet").size(17.0).strong());
                            ui.label(RichText::new("Open a preset in the editor and choose \"Save to library\", or import files.").color(muted()));
                            ui.add_space(20.0);
                        });
                    });
                    return;
                }
                egui::ScrollArea::vertical().id_salt("library").auto_shrink([false, false]).scroll_source(theme::drag_scroll_source(ui.ctx())).show(ui, |ui| {
                    if self.grid {
                        // Rows of cards that fit the width (at least 250 + 24 margin wide), grown to fill the row.
                        let per_row = ((ui.available_width() + 10.0) / (274.0 + 10.0)).floor().max(1.0) as usize;
                        let card_w = ((ui.available_width() - 10.0 * (per_row as f32 - 1.0)) / per_row as f32 - 24.0 - 2.0).clamp(250.0, 420.0);
                        for row in shown.chunks(per_row) {
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::splat(10.0);
                                for e in row {
                                    self.card(ui, e, card_w, can_send, &mut actions);
                                }
                            });
                            ui.add_space(10.0);
                        }
                    } else {
                        for e in &shown {
                            self.row(ui, e, can_send, &mut actions);
                        }
                    }
                });
            });
        });
        actions
    }

    /// The "Tags" submenu of a preset's menu: tags in use to tick, and a box for a new one.
    /// A click inside must not close it (the default for a menu is to close on any click, which shut it as soon
    /// as the box was clicked, so no new tag could be typed); it closes on a click outside, or when a tag is chosen.
    fn tags_menu(&self, ui: &mut egui::Ui, e: &Entry, actions: &mut Vec<Action>) {
        let config = egui::containers::menu::MenuConfig::default().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        let (button, _) = egui::containers::menu::SubMenuButton::new("Tags").config(config).ui(ui, |ui| {
            // Tags in use (tick one to give it to this preset or take it away), and a box for a new one.
            for t in self.all_tags() {
                let mut on = e.tags.iter().any(|x| x.eq_ignore_ascii_case(&t));
                if crate::theme::checkbox(ui, &mut on, &t).changed() {
                    let mut next: Vec<String> = e.tags.iter().filter(|x| !x.eq_ignore_ascii_case(&t)).cloned().collect();
                    if on {
                        next.push(t.clone());
                    }
                    actions.push(Action::SetTags(e.path.clone(), next));
                    ui.close();
                }
            }
            let id = ui.scope_id().with(("new-tag", &e.path));
            let mut text: String = ui.data_mut(|d| d.get_temp(id).unwrap_or_default());
            let resp = ui.add(egui::TextEdit::singleline(&mut text).hint_text("New tag, then Enter").desired_width(150.0));
            #[cfg(test)]
            ui.data_mut(|d| d.insert_temp(test_id("test-tags-field"), resp.rect));
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !clean_tag(&text).is_empty() {
                let mut next = e.tags.clone();
                next.push(text.clone());
                actions.push(Action::SetTags(e.path.clone(), next));
                text.clear();
                ui.close();
            }
            ui.data_mut(|d| d.insert_temp(id, text));
        });
        #[cfg(test)]
        ui.data_mut(|d| d.insert_temp(test_id("test-tags-button"), button.rect));
        #[cfg(not(test))]
        let _ = button;
    }

    fn menu(&self, ui: &mut egui::Ui, e: &Entry, can_send: bool, actions: &mut Vec<Action>) {
        if ui.button("Open in editor").clicked() {
            actions.push(Action::Open(e.path.clone()));
            ui.close();
        }
        let send = ui.add_enabled(can_send, egui::Button::new("Send to the picked pedal slot"));
        let send = send
            .on_hover_text(if e.pedal_file {
                "Write this preset into the slot picked in the pedal list"
            } else {
                "Converted to the pedal's format, then written into the slot picked in the pedal list"
            })
            .on_disabled_hover_text("Connect and pick a slot in the pedal list first");
        if send.clicked() {
            actions.push(Action::SendToPedal(e.path.clone()));
            ui.close();
        }
        ui.menu_button("Move to folder", |ui| {
            if ui.button("Top folder").clicked() {
                actions.push(Action::MoveTo(e.path.clone(), String::new()));
                ui.close();
            }
            for s in &self.setlists {
                if ui.button(s).clicked() {
                    actions.push(Action::MoveTo(e.path.clone(), s.clone()));
                    ui.close();
                }
            }
        });
        self.tags_menu(ui, e, actions);
        ui.separator();
        if ui.button(RichText::new("Delete...").color(bad())).clicked() {
            actions.push(Action::Delete(e.path.clone()));
            ui.close();
        }
    }

    fn card(&self, ui: &mut egui::Ui, e: &Entry, width: f32, can_send: bool, actions: &mut Vec<Action>) {
        let r = egui::Frame::new()
            .fill(card_bg())
            .stroke(Stroke::new(1.0_f32, line()))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(width);
                ui.set_height(150.0);
                // Stack the card's contents, whatever layout the grid around it uses.
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if e.pedal_file {
                                theme::pill(ui, "PEDAL", orange());
                            } else {
                                theme::pill(ui, "HLX", blue());
                            }
                            self.hxtra_mark(ui, e);
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.add(egui::Label::new(RichText::new(&e.name).size(15.0).strong()).truncate());
                            });
                        });
                    });
                    // The folder line is always there (empty for a preset at the top), so cards are one height.
                    ui.horizontal(|ui| {
                        ui.set_min_height(16.0);
                        if !e.setlist.is_empty() {
                            let leaf = e.setlist.rsplit('/').next().unwrap_or(&e.setlist);
                            theme::folder_icon(ui, accent());
                            ui.add(egui::Label::new(RichText::new(leaf).small().color(accent())).truncate()).on_hover_text(&e.setlist);
                        }
                    });
                    ui.add_space(4.0);
                    // A strip of the effects, in their colours.
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
                        for (_, col) in e.blocks.iter().take(12) {
                            let (r, _) = ui.allocate_exact_size(Vec2::new(16.0, 8.0), egui::Sense::hover());
                            ui.painter().rect_filled(r, CornerRadius::same(2), *col);
                        }
                    });
                    let names: Vec<&str> = e.blocks.iter().take(4).map(|b| b.0.as_str()).collect();
                    ui.add(egui::Label::new(RichText::new(names.join(" · ")).small().color(muted())).truncate());
                    if !e.tags.is_empty() {
                        let tags: Vec<String> = e.tags.iter().take(5).map(|t| format!("#{t}")).collect();
                        ui.add(egui::Label::new(RichText::new(tags.join("  ")).small().color(accent())).truncate());
                    }
                    // When the file was last changed.
                    if let Some(t) = changed_text(e.modified) {
                        ui.add(egui::Label::new(RichText::new(t).small().color(muted())).truncate());
                    }
                });
            });
        let resp = r.response.interact(theme::list_row_sense());
        crate::theme::focus_ring(ui, &resp, 10);
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                true,
                format!("{}, {}", e.name, if e.pedal_file { "pedal preset" } else { "hlx preset" }),
            )
        });
        theme::row_payload(&resp, vec![e.path.clone()]);
        if resp.double_clicked() {
            actions.push(Action::Open(e.path.clone()));
        }
        let resp = resp.on_hover_text(if theme::touch() {
            "Double-tap to open, press and hold for more, press, hold and move onto a folder to move"
        } else {
            "Double-click to open, drag onto a folder to move, right-click for more"
        });
        theme::row_menu(&resp, |ui| self.menu(ui, e, can_send, actions));
    }

    /// A small "4-6" mark on a preset that has HXtra's snapshots 4-6, when that setting is on.
    fn hxtra_mark(&self, ui: &mut egui::Ui, e: &Entry) {
        if self.show_hxtra && e.hxtra {
            ui.scope(|ui| theme::pill(ui, "4-6", accent()))
                .response
                .on_hover_text("Has HXtra snapshots 4-6 (kept in pedal backups, not in .hlx files)");
        }
    }

    fn row(&self, ui: &mut egui::Ui, e: &Entry, can_send: bool, actions: &mut Vec<Action>) {
        let r = ui.horizontal(|ui| {
            if e.pedal_file {
                theme::pill(ui, "PEDAL", orange());
            } else {
                theme::pill(ui, "HLX", blue());
            }
            self.hxtra_mark(ui, e);
            ui.label(RichText::new(&e.name).strong());
            if !e.setlist.is_empty() {
                ui.label(RichText::new(&e.setlist).small().color(accent()));
            }
            let names: Vec<&str> = e.blocks.iter().take(6).map(|b| b.0.as_str()).collect();
            ui.label(RichText::new(names.join(" · ")).small().color(muted()));
            if !e.tags.is_empty() {
                let tags: Vec<String> = e.tags.iter().take(5).map(|t| format!("#{t}")).collect();
                ui.label(RichText::new(tags.join("  ")).small().color(accent()));
            }
        });
        let resp = r.response.interact(theme::list_row_sense());
        crate::theme::focus_ring(ui, &resp, 10);
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                true,
                format!("{}, {}", e.name, if e.pedal_file { "pedal preset" } else { "hlx preset" }),
            )
        });
        theme::row_payload(&resp, vec![e.path.clone()]);
        if resp.double_clicked() {
            actions.push(Action::Open(e.path.clone()));
        }
        theme::row_menu(&resp, |ui| self.menu(ui, e, can_send, actions));
        ui.separator();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &Path, name: &str, snapshots: &[&str]) -> Entry {
        Entry {
            path: path.to_path_buf(),
            name: name.into(),
            setlist: String::new(),
            pedal_file: false,
            blocks: vec![("Scream 808".into(), Color32::WHITE)],
            modified: None,
            snapshots: snapshots.iter().map(|s| s.to_string()).collect(),
            tags: Vec::new(),
            hxtra: false,
        }
    }

    #[test]
    fn tags_are_kept_in_the_library_folder_and_found_by_search() {
        let dir = std::env::temp_dir().join(format!("tonestrand-tags-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("Blues.hlx"), dir.join("Lead.hlx"));
        let mut lib = Library::new(dir.clone());
        lib.entries = vec![entry(&a, "Blues", &["Clean", "Crunch"]), entry(&b, "Lead", &["Solo"])];
        lib.set_tags(&a, vec!["#Gig".into(), " gig ".into(), "".into(), "Church".into()]).unwrap();
        assert_eq!(lib.entries[0].tags, vec!["Gig", "Church"], "tidied and without repeats");
        assert_eq!(lib.all_tags(), vec!["Church", "Gig"]);
        // Found by tag, by #tag and by snapshot name; "#" is exact.
        lib.search = "#gig".into();
        assert!(lib.matches(&lib.entries[0]) && !lib.matches(&lib.entries[1]));
        lib.search = "#gi".into();
        assert!(!lib.matches(&lib.entries[0]));
        lib.search = "church".into();
        assert!(lib.matches(&lib.entries[0]));
        lib.search = "solo".into();
        assert!(!lib.matches(&lib.entries[0]) && lib.matches(&lib.entries[1]));
        // They survive a new scan of the folder, and follow the file when it moves.
        assert_eq!(lib.load_tags().unwrap().0.files.get("blues.hlx").map(Vec::len), Some(2));
        lib.set_tags(&a, Vec::new()).unwrap();
        assert!(!lib.load_tags().unwrap().0.files.contains_key("blues.hlx") && lib.entries[0].tags.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_corrupt_tags_file_is_kept_aside_not_overwritten() {
        let dir = std::env::temp_dir().join(format!("tonestrand-tags-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut lib = Library::new(dir.clone());
        // No file at all is just no tags, quietly.
        assert!(lib.load_tags().unwrap().1.is_empty() && lib.notice.is_none());
        std::fs::write(dir.join(tags::LEGACY_FILE), b"{ not json").unwrap();
        let a = dir.join("Blues.hlx");
        lib.entries = vec![entry(&a, "Blues", &[])];
        lib.set_tags(&a, vec!["Gig".into()]).unwrap();
        // The damaged copy is still on disk, untouched, and the person is told.
        let kept = dir.join(".tonestrand-tags.json.bad");
        assert_eq!(std::fs::read(&kept).unwrap(), b"{ not json");
        assert!(lib.notice.take().is_some_and(|n| n.contains(".tonestrand-tags.json.bad")));
        assert_eq!(lib.load_tags().unwrap().0.files.get("blues.hlx").map(Vec::len), Some(1));
        // A damaged file of the new kind is kept aside the same way, and a second one does not replace the first.
        std::fs::write(dir.join(tags::FILE), b"[1,2").unwrap();
        lib.set_tags(&a, vec!["Gig".into()]).unwrap();
        assert_eq!(std::fs::read(&kept).unwrap(), b"{ not json");
        assert_eq!(std::fs::read(dir.join(".tonestrand-tags-v2.json.bad")).unwrap(), b"[1,2");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A library with `Gig/Lead.hlx` and `Lead.hlx` (two different presets that share a file name), scanned.
    fn two_leads(tag: &str) -> (PathBuf, Library) {
        let dir = std::env::temp_dir().join(format!("tonestrand-own-tags-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Gig")).unwrap();
        let named = |n: &str| format!(r#"{{"version":6,"data":{{"meta":{{"name":"{n}"}},"device":0,"tone":{{}}}}}}"#);
        std::fs::write(dir.join("Lead.hlx"), named("Top")).unwrap();
        std::fs::write(dir.join("Gig").join("Lead.hlx"), named("InGig")).unwrap();
        let mut lib = Library::new(dir.clone());
        lib.scan(None);
        (dir, lib)
    }

    fn tags_of(lib: &Library, name: &str) -> Vec<String> {
        lib.entries.iter().find(|e| e.name == name).map(|e| e.tags.clone()).unwrap()
    }

    #[test]
    fn presets_with_the_same_file_name_have_their_own_tags() {
        let (dir, mut lib) = two_leads("own");
        let top = dir.join("Lead.hlx");
        lib.set_tags(&top, vec!["Clean".into()]).unwrap();
        lib.scan(None);
        assert_eq!(tags_of(&lib, "Top"), vec!["Clean"]);
        assert!(tags_of(&lib, "InGig").is_empty(), "the other Lead.hlx is not tagged");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_older_tags_file_is_taken_over_without_losing_anything_and_left_as_it_was() {
        let (dir, mut lib) = two_leads("legacy");
        let old = r#"{"lead.hlx":["Gig"],"away.hlx":["Church"]}"#;
        std::fs::write(dir.join(tags::LEGACY_FILE), old).unwrap();
        lib.scan(None);
        // Both files that shared the name keep what they had.
        assert_eq!(tags_of(&lib, "Top"), vec!["Gig"]);
        assert_eq!(tags_of(&lib, "InGig"), vec!["Gig"]);
        // From the first change on they are separate; a file that is not there now keeps its tags.
        lib.set_tags(&dir.join("Gig").join("Lead.hlx"), vec!["Solo".into()]).unwrap();
        lib.scan(None);
        assert_eq!(tags_of(&lib, "Top"), vec!["Gig"]);
        assert_eq!(tags_of(&lib, "InGig"), vec!["Solo"]);
        let (store, _) = lib.load_tags().unwrap();
        assert_eq!(store.files.get("away.hlx"), Some(&vec!["Church".to_owned()]));
        // An older ToneStrand finds its file as it was.
        assert_eq!(std::fs::read_to_string(dir.join(tags::LEGACY_FILE)).unwrap(), old);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tags_follow_a_file_the_app_moves_and_a_folder_it_renames_and_go_when_it_is_deleted() {
        let (dir, mut lib) = two_leads("moves");
        let (top, ingig) = (dir.join("Lead.hlx"), dir.join("Gig").join("Lead.hlx"));
        lib.set_tags(&top, vec!["A".into()]).unwrap();
        lib.set_tags(&ingig, vec!["B".into()]).unwrap();
        std::fs::create_dir_all(dir.join("Band")).unwrap();
        let to = crate::folders::move_into(&top, &dir.join("Band")).unwrap();
        lib.tags_moved(&top, &to).unwrap();
        lib.scan(None);
        assert_eq!(tags_of(&lib, "Top"), vec!["A"]);
        assert_eq!(tags_of(&lib, "InGig"), vec!["B"]);
        std::fs::rename(dir.join("Band"), dir.join("Live")).unwrap();
        lib.tags_folder_renamed("Band", "Live").unwrap();
        lib.scan(None);
        assert_eq!(tags_of(&lib, "Top"), vec!["A"]);
        let (store, _) = lib.load_tags().unwrap();
        assert!(store.files.contains_key("live/lead.hlx") && !store.files.contains_key("band/lead.hlx"));
        lib.tags_forget(&dir.join("Live").join("Lead.hlx")).unwrap();
        assert!(!lib.load_tags().unwrap().0.files.contains_key("live/lead.hlx"));
        assert!(lib.load_tags().unwrap().0.files.contains_key("gig/lead.hlx"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_moved_by_hand_keeps_its_tags_and_one_that_is_only_missing_keeps_them_too() {
        let (dir, mut lib) = two_leads("hand");
        let ingig = dir.join("Gig").join("Lead.hlx");
        lib.set_tags(&ingig, vec!["B".into()]).unwrap();
        lib.set_tags(&dir.join("Lead.hlx"), vec!["A".into()]).unwrap();
        // Moved in the file manager: the new place is not known, but the file name and the gap are clear...
        std::fs::create_dir_all(dir.join("Other")).unwrap();
        std::fs::rename(&ingig, dir.join("Other").join("Lead.hlx")).unwrap();
        lib.scan(None);
        assert_eq!(tags_of(&lib, "InGig"), vec!["B"]);
        assert_eq!(tags_of(&lib, "Top"), vec!["A"]);
        // ... and gone altogether (an unplugged drive): nothing is thrown away.
        std::fs::remove_file(dir.join("Other").join("Lead.hlx")).unwrap();
        lib.scan(None);
        lib.set_tags(&dir.join("Lead.hlx"), vec!["A2".into()]).unwrap();
        let (store, _) = lib.load_tags().unwrap();
        assert!(store.files.values().any(|t| t == &vec!["B".to_owned()]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Clicking the box for a new tag must not close the menu it is in (the menu's default closes on any click inside).
    #[test]
    fn the_new_tag_box_can_be_clicked_and_typed_in() {
        use egui::{Event, PointerButton, Pos2, RawInput, Rect};
        let dir = std::env::temp_dir().join("tonestrand-tags-menu");
        let lib = Library::new(dir.clone());
        let e = entry(&dir.join("A.hlx"), "A", &[]);
        let ctx = egui::Context::default();
        let mut actions: Vec<Action> = Vec::new();
        let mut card = Rect::NOTHING;
        let mut time = 0.0;
        let mut frame = |events: Vec<Event>, actions: &mut Vec<Action>, card: &mut Rect| {
            time += 0.1;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0))),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let r = ui.button("card");
                    *card = r.rect;
                    r.context_menu(|ui| lib.menu(ui, &e, false, actions));
                });
            });
            out.textures_delta.clear();
        };
        let click = |pos: Pos2, button: PointerButton| {
            let m = egui::Modifiers::NONE;
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton { pos, button, pressed: true, modifiers: m },
                Event::PointerButton { pos, button, pressed: false, modifiers: m },
            ]
        };
        let rect_of = |name: &str| ctx.data(|d| d.get_temp::<Rect>(test_id(name)));
        let settle = |frame: &mut dyn FnMut(Vec<Event>)| {
            for _ in 0..4 {
                frame(Vec::new());
            }
        };
        frame(Vec::new(), &mut actions, &mut card);
        let c = card.center();
        for ev in [click(c, PointerButton::Secondary), vec![], vec![], vec![]] {
            frame(ev, &mut actions, &mut card);
        }
        let button = rect_of("test-tags-button").expect("the menu is open");
        for ev in [vec![Event::PointerMoved(button.center())], vec![], vec![], vec![]] {
            frame(ev, &mut actions, &mut card);
        }
        let field = rect_of("test-tags-field").expect("the Tags submenu is open");
        for ev in [click(field.center(), PointerButton::Primary), vec![], vec![]] {
            frame(ev, &mut actions, &mut card);
        }
        ctx.data_mut(|d| d.remove::<Rect>(test_id("test-tags-field")));
        frame(Vec::new(), &mut actions, &mut card);
        assert!(rect_of("test-tags-field").is_some(), "the submenu closed when its box was clicked");
        assert!(ctx.memory(|m| m.focused().is_some()), "the box has the keyboard");
        let m = egui::Modifiers::NONE;
        frame(vec![Event::Text("Solo".into())], &mut actions, &mut card);
        let key = |pressed| Event::Key { key: egui::Key::Enter, physical_key: None, pressed, repeat: false, modifiers: m };
        frame(vec![key(true)], &mut actions, &mut card);
        frame(vec![key(false)], &mut actions, &mut card);
        let _ = settle;
        assert!(
            actions.iter().any(|a| matches!(a, Action::SetTags(_, t) if t == &vec!["Solo".to_owned()])),
            "typing a tag and pressing Enter gives the preset that tag"
        );
    }

    #[test]
    fn a_rescan_reads_only_the_files_that_changed() {
        let dir = std::env::temp_dir().join(format!("tonestrand-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let named = |n: &str| format!(r#"{{"version":6,"data":{{"meta":{{"name":"{n}"}},"device":0,"tone":{{}}}}}}"#);
        std::fs::write(dir.join("a.hlx"), named("Alpha")).unwrap();
        std::fs::write(dir.join("b.hlx"), named("Beta")).unwrap();
        let cache = PresetCache::default();
        let first = scan_folder(&dir, &[], None, &cache);
        assert_eq!(first.entries.len(), 2);
        assert_eq!(cache.len(), 2);
        // Same files: the answer is the same, from the cache.
        let again = scan_folder(&dir, &[], None, &cache);
        assert_eq!(again.entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>(), ["Alpha", "Beta"]);
        // A changed file (new size) is read again; a deleted one is forgotten.
        std::fs::write(dir.join("a.hlx"), named("Alpha Two")).unwrap();
        std::fs::remove_file(dir.join("b.hlx")).unwrap();
        let after = scan_folder(&dir, &[], None, &cache);
        assert_eq!(after.entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>(), ["Alpha Two"]);
        assert_eq!(cache.len(), 1);
        cache.clear();
        assert_eq!(cache.len(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    const HLX: &str = r#"{"version":6,"data":{"meta":{"name":"Beta"},"device":0,"tone":{}}}"#;

    #[test]
    fn the_fingerprint_follows_files_deleted_added_or_renamed_by_hand() {
        let dir = std::env::temp_dir().join(format!("tonestrand-fp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Gig")).unwrap();
        std::fs::write(dir.join("a.hlx"), HLX).unwrap();
        std::fs::write(dir.join("Gig").join("b.hlx"), HLX).unwrap();
        let first = fingerprint(&dir, &[]);
        assert_eq!(first, fingerprint(&dir, &[]), "nothing changed");
        std::fs::remove_file(dir.join("Gig").join("b.hlx")).unwrap();
        let deleted = fingerprint(&dir, &[]);
        assert_ne!(first, deleted);
        std::fs::write(dir.join("c.hlx"), HLX).unwrap();
        let added = fingerprint(&dir, &[]);
        assert_ne!(deleted, added);
        std::fs::rename(dir.join("c.hlx"), dir.join("d.hlx")).unwrap();
        assert_ne!(added, fingerprint(&dir, &[]));
        std::fs::create_dir(dir.join("New")).unwrap();
        let with_folder = fingerprint(&dir, &[]);
        std::fs::remove_dir(dir.join("New")).unwrap();
        assert_ne!(with_folder, fingerprint(&dir, &[]));
        // A skipped folder (pedal backups) is not watched.
        let skip = vec![dir.join("Pedal backups")];
        std::fs::create_dir(dir.join("Pedal backups")).unwrap();
        let before = fingerprint(&dir, &skip);
        std::fs::write(dir.join("Pedal backups").join("01A X.hxpreset"), b"x").unwrap();
        assert_eq!(before, fingerprint(&dir, &skip));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pedal_backups_are_left_out_of_the_library() {
        let dir = std::env::temp_dir().join(format!("tonestrand-skipbk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let backups = dir.join("Pedal backups");
        std::fs::create_dir_all(backups.join("Full backup 2026-12-26 1000")).unwrap();
        std::fs::write(dir.join("a.hlx"), HLX).unwrap();
        std::fs::write(backups.join("Full backup 2026-12-26 1000").join("b.hlx"), HLX).unwrap();
        std::fs::write(backups.join("c.hlx"), HLX).unwrap();
        let all = scan_folder(&dir, &[], None, &PresetCache::default());
        assert_eq!(all.entries.len(), 3);
        let found = scan_folder(&dir, std::slice::from_ref(&backups), None, &PresetCache::default());
        assert_eq!(found.entries.len(), 1);
        assert!(found.setlists.is_empty(), "the backup folders are not folders of the library either");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_changed_date_reads_plainly() {
        let t = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_766_750_000);
        assert_eq!(changed_text(Some(t)).as_deref(), Some("Changed 26 Dec 2025"));
        assert_eq!(changed_text(None), None);
    }
}

#[cfg(test)]
mod suggestion_tests {
    use super::*;

    #[test]
    fn suggestions_for_thousands_of_presets_are_quick_and_capped() {
        let mut lib = Library::default();
        for i in 0..8000 {
            lib.entries.push(Entry {
                path: PathBuf::from(format!("p{i}.hlx")),
                name: format!("Preset {i} {}", ["Plexi", "Clean", "Fuzz", "Brit"][i % 4]),
                setlist: format!("Folder {}", i % 40),
                pedal_file: false,
                blocks: (0..8).map(|b| (format!("Effect {}", (i + b) % 300), Color32::WHITE)).collect(),
                modified: None,
                snapshots: vec![format!("Snap {}", i % 6)],
                tags: vec![format!("tag{}", i % 20)],
                hxtra: false,
            });
        }
        let t = std::time::Instant::now();
        let v = lib.suggestions();
        let built = t.elapsed();
        let t = std::time::Instant::now();
        let found = v.find("pl");
        let looked = t.elapsed();
        eprintln!("build {built:?} ({} names), lookup {looked:?}", v.len());
        assert_eq!(found.len(), crate::suggest::LIMIT);
        assert!(v.find("#tag1").iter().any(|i| i.kind == "Tag"));
        assert!(built.as_millis() < 2000, "{built:?}");
    }
}
