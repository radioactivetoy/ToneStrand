//! The IR and NAM library on this computer: impulse responses (.wav) and NAM
//! captures (.nam) in real folders, each capture shown with its converted
//! .wav (the file the NAM A2 Lite block loads) or as not converted yet.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use eframe::egui::{self, RichText, Vec2};

use crate::folders::{self, FolderEvent, FolderPane};
use crate::theme::{self, *};

#[derive(Clone, PartialEq)]
pub enum Kind {
    /// A plain impulse response.
    Ir,
    /// A NAM capture (.nam), with its converted .wav when there is one.
    Nam,
    /// A converted NAM capture whose .nam isn't here.
    NamWav,
}

#[derive(Clone)]
pub struct Entry {
    pub kind: Kind,
    pub path: PathBuf,
    pub name: String,
    pub folder: String,
    /// For a capture: its converted .wav, when it exists.
    pub converted: Option<PathBuf>,
    /// For a capture: why it can't be converted (not an A2 Lite capture, another rate...).
    pub problem: Option<String>,
    /// For a capture downloaded from TONE3000: where it came from (read from the note beside it).
    pub source: Option<crate::tone3000::save::Source>,
}

pub enum Action {
    /// Send these files to the pedal's IR slots.
    SendToPedal(Vec<PathBuf>),
    /// Pick .wav IRs and .nam captures to copy into the library.
    Import,
    /// Something was written: tell the person.
    Note(bool, String),
}

#[derive(Default)]
pub struct ToneLib {
    pub root: PathBuf,
    pub entries: Vec<Entry>,
    pub folders: Vec<String>,
    pub current: Option<String>,
    pub search: String,
    /// The names the search box suggests (collected when the box is clicked into).
    vocab: crate::suggest::Vocab,
    pub selected: BTreeSet<PathBuf>,
    /// Which kind of file is shown: 0 both, 1 IRs, 2 NAM captures.
    pub view: usize,
    pane: FolderPane,
    confirm_delete: Option<Vec<PathBuf>>,
    /// A look at the folder is running in the background (the list shown is the one from before).
    pub scanning: bool,
    scans: Scans,
}

/// What a look at the library folder found.
struct ScanDone {
    gen: u64,
    root: PathBuf,
    folders: Vec<String>,
    entries: Vec<Entry>,
}

/// The background looks at the folder: each one asked for gets a number; only the newest one's result is taken.
struct Scans {
    gen: u64,
    tx: std::sync::mpsc::Sender<ScanDone>,
    rx: std::sync::mpsc::Receiver<ScanDone>,
}

impl Default for Scans {
    fn default() -> Scans {
        let (tx, rx) = std::sync::mpsc::channel();
        Scans { gen: 0, tx, rx }
    }
}

impl Scans {
    fn begin(&mut self) -> u64 {
        self.gen += 1;
        self.gen
    }

    /// The finished look that is still the newest one asked for (older results are dropped).
    fn take_current(&mut self) -> Option<ScanDone> {
        let mut found = None;
        while let Ok(done) = self.rx.try_recv() {
            if done.gen == self.gen {
                found = Some(done);
            }
        }
        found
    }
}

/// Read the library folder: its sub-folders and every IR and capture in them, sorted.
fn read_library(root: &Path, opts: crate::nam::Options) -> (Vec<String>, Vec<Entry>) {
    let _ = std::fs::create_dir_all(root);
    let found_folders = folders::scan(root, &[], 4);
    let mut dirs = vec![root.to_path_buf()];
    dirs.extend(found_folders.iter().map(|f| root.join(f)));
    let mut entries = Vec::new();
    for dir in dirs {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
        let ext = |p: &Path| p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let nams: Vec<&PathBuf> = files.iter().filter(|p| ext(p) == "nam").collect();
        let paired: Vec<PathBuf> = nams.iter().map(|n| converted_path(n)).collect();
        for p in &files {
            let name = p.file_stem().and_then(|s| s.to_str()).unwrap_or("?").to_owned();
            let folder = folders::folder_of(root, p);
            match ext(p).as_str() {
                "nam" => {
                    let c = converted_path(p);
                    let problem = nam_problem(p, opts);
                    let source = crate::tone3000::save::read_source(p);
                    entries.push(Entry {
                        kind: Kind::Nam,
                        path: p.clone(),
                        name,
                        folder,
                        converted: c.is_file().then_some(c),
                        problem,
                        source,
                    });
                }
                "wav" if !paired.contains(p) => {
                    let nam_wav = crate::irs::is_nam_wav_file(p);
                    entries.push(Entry {
                        kind: if nam_wav { Kind::NamWav } else { Kind::Ir },
                        path: p.clone(),
                        name,
                        folder,
                        converted: None,
                        problem: None,
                        source: None,
                    });
                }
                _ => {}
            }
        }
    }
    entries.sort_by_key(|e| (e.folder.to_lowercase(), e.name.to_lowercase()));
    (found_folders, entries)
}

/// The converted file a capture gets: "<name> NAM.wav" beside it (as the converter writes).
pub fn converted_path(nam: &Path) -> PathBuf {
    let stem = nam.file_stem().and_then(|s| s.to_str()).unwrap_or("capture");
    nam.with_file_name(format!("{stem} NAM.wav"))
}

/// Why a capture can't be converted (None when it can). Converting reads and computes the whole file, so the answer is
/// kept for as long as the file (its size and date) and the options stay the same: a scan that finds nothing new
/// converts nothing.
fn nam_problem(p: &Path, opts: crate::nam::Options) -> Option<String> {
    type Stamp = (u64, Option<std::time::SystemTime>, String);
    type Cache = std::collections::HashMap<PathBuf, (Stamp, Option<String>)>;
    static CACHE: std::sync::Mutex<Option<Cache>> = std::sync::Mutex::new(None);
    let stamp: Option<Stamp> = std::fs::metadata(p).ok().map(|m| (m.len(), m.modified().ok(), format!("{opts:?}")));
    if let Some(s) = &stamp {
        let cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((was, problem)) = cache.as_ref().and_then(|c| c.get(p)) {
            if was == s {
                return problem.clone();
            }
        }
    }
    let problem = crate::nam::read_file(p).and_then(|t| crate::nam::convert(&t, opts).map(|_| ())).err();
    if let Some(s) = stamp {
        let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        let cache = cache.get_or_insert_with(Default::default);
        // Captures deleted since the last scan are never asked about again: a big library must not keep them for ever.
        if cache.len() >= 4096 {
            cache.clear();
        }
        cache.insert(p.to_owned(), (s, problem.clone()));
    }
    problem
}

/// Move a dropped file into a folder. A capture moves with its converted file, but only once the capture itself
/// has moved: if that fails, both stay where they were.
fn move_dropped(f: &Path, dir: &Path) -> Result<(), String> {
    let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let to = folders::move_into(f, dir).map_err(|e| format!("Could not move \"{name}\": {e}"))?;
    // The note of where a TONE3000 capture came from goes with it (a failure here loses only the note).
    let side = crate::tone3000::save::sidecar_path(f);
    if f.extension().is_some_and(|e| e.eq_ignore_ascii_case("nam")) && side.is_file() {
        let _ = std::fs::rename(&side, crate::tone3000::save::sidecar_path(&to));
    }
    let conv = converted_path(f);
    if f.extension().is_some_and(|e| e.eq_ignore_ascii_case("nam")) && conv.is_file() {
        folders::move_into(&conv, dir).map_err(|e| format!("Moved \"{name}\" but not its converted file: {e}"))?;
    }
    Ok(())
}

impl ToneLib {
    pub fn new(root: PathBuf) -> ToneLib {
        ToneLib { root, ..Default::default() }
    }

    pub fn folder(&self) -> PathBuf {
        match self.current.as_deref() {
            Some(f) if !f.is_empty() => self.root.join(f),
            _ => self.root.clone(),
        }
    }

    /// Read the folder again here and now (pictures, and where nothing else is going on). The window uses `start_scan`.
    pub fn scan(&mut self, opts: crate::nam::Options) {
        let (folders, entries) = read_library(&self.root, opts);
        self.apply(folders, entries);
        self.scans.begin();
        self.scanning = false;
    }

    /// Read the folder again on another thread; the list shown stays until `poll_scan` takes the result. A result
    /// for an older call is dropped.
    pub fn start_scan(&mut self, opts: crate::nam::Options, ctx: &egui::Context) {
        let (gen, root, tx, ctx) = (self.scans.begin(), self.root.clone(), self.scans.tx.clone(), ctx.clone());
        self.scanning = true;
        std::thread::spawn(move || {
            let (folders, entries) = read_library(&root, opts);
            let _ = tx.send(ScanDone { gen, root, folders, entries });
            ctx.request_repaint();
        });
    }

    /// Start of each frame: take the look that finished, if it is the newest one asked for.
    pub fn poll_scan(&mut self) {
        if let Some(done) = self.scans.take_current() {
            // A look at a folder that is no longer the library shows nothing.
            if done.root == self.root {
                self.apply(done.folders, done.entries);
                self.scanning = false;
            }
        }
    }

    fn apply(&mut self, folders: Vec<String>, entries: Vec<Entry>) {
        self.folders = folders;
        self.selected.retain(|p| entries.iter().any(|e| &e.path == p));
        self.entries = entries;
        if self.current.as_ref().is_some_and(|c| !c.is_empty() && !self.folders.contains(c)) {
            self.current = None;
        }
    }

    /// The entries to show now, as places in `entries`.
    fn shown(&self) -> Vec<usize> {
        let q = self.search.trim().to_lowercase();
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| self.current.as_ref().is_none_or(|c| &e.folder == c))
            .filter(|(_, e)| q.is_empty() || e.name.to_lowercase().contains(&q) || e.folder.to_lowercase().contains(&q))
            .filter(|(_, e)| match self.view {
                1 => e.kind == Kind::Ir,
                2 => e.kind != Kind::Ir,
                _ => true,
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// The files to send for an entry: a converted capture goes as its .wav, exactly.
    fn send_path(e: &Entry) -> PathBuf {
        e.converted.clone().unwrap_or_else(|| e.path.clone())
    }

    fn convert(&mut self, which: &[Entry], opts: crate::nam::Options, ctx: &egui::Context) -> Vec<Action> {
        let mut ok = 0;
        let mut bad = Vec::new();
        for e in which.iter().filter(|e| e.kind == Kind::Nam) {
            let dir = e.path.parent().unwrap_or(&self.root).to_path_buf();
            match crate::nam::convert_file(&e.path, &dir, opts) {
                Ok(_) => ok += 1,
                Err(err) => bad.push(format!("{}: {err}", e.name)),
            }
        }
        self.start_scan(opts, ctx);
        let mut out = vec![Action::Note(bad.is_empty(), format!("Converted {ok} capture{}", if ok == 1 { "" } else { "s" }))];
        for b in bad {
            out.push(Action::Note(false, b));
        }
        out
    }

    /// The library view. `can_send`: a pedal is connected and its IR list read.
    pub fn ui(&mut self, ui: &mut egui::Ui, can_send: bool, opts: crate::nam::Options) -> Vec<Action> {
        let mut actions = Vec::new();
        let mut rescan = false;
        ui.horizontal_top(|ui| {
            // Folders.
            ui.vertical(|ui| {
                ui.set_width(230.0);
                theme::section_help(ui, "Folders", "Real folders on your disk, inside the IR and NAM library folder (set in Settings). Drag files onto a folder to move them.");
                ui.add_space(4.0);
                let entries = &self.entries;
                let count = |f: Option<&str>| match f {
                    None => entries.len(),
                    Some(f) => entries.iter().filter(|e| e.folder == f).count(),
                };
                let events = folders::pane(ui, &mut self.pane, &self.root, &self.folders, &mut self.current, &count, "Everything");
                for ev in events {
                    match ev {
                        FolderEvent::Dropped(files, to) => {
                            let dir = if to.is_empty() { self.root.clone() } else { self.root.join(&to) };
                            for f in files {
                                if let Err(e) = move_dropped(&f, &dir) {
                                    self.pane.error = Some(e);
                                }
                            }
                            rescan = true;
                        }
                        FolderEvent::Renamed(..) => {}
                        FolderEvent::Changed => rescan = true,
                    }
                }
                ui.add_space(10.0);
                if !cfg!(target_os = "android") && ui.button("Show library folder").clicked() {
                    folders::open_in_explorer(&self.root);
                }
            });
            ui.separator();
            // Files.
            ui.vertical(|ui| {
                let shown = self.shown();
                let picked: Vec<usize> = shown.iter().copied().filter(|&i| self.selected.contains(&self.entries[i].path)).collect();
                let unconverted: Vec<usize> = shown
                    .iter()
                    .copied()
                    .filter(|&i| {
                        let e = &self.entries[i];
                        e.kind == Kind::Nam && e.converted.is_none() && e.problem.is_none()
                    })
                    .collect();
                ui.horizontal(|ui| {
                    let in_folder = |k: &dyn Fn(&Kind) -> bool| {
                        self.entries.iter().filter(|e| self.current.as_ref().is_none_or(|c| &e.folder == c) && k(&e.kind)).count()
                    };
                    let labels = [
                        "Both".to_owned(),
                        format!("IRs ({})", in_folder(&|k| *k == Kind::Ir)),
                        format!("NAM captures ({})", in_folder(&|k| *k != Kind::Ir)),
                    ];
                    let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
                    if let Some(v) = theme::segmented(ui, &refs, self.view) {
                        self.view = v;
                        self.selected.clear();
                    }
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let (_, clicked_in) =
                        theme::search_box_suggest(ui, "tonelib_search", &mut self.search, "Search IRs and captures", 220.0, &self.vocab);
                    if clicked_in {
                        let mut v = crate::suggest::Vocab::default();
                        for e in &self.entries {
                            v.add(if e.kind == Kind::Ir { "IR" } else { "Capture" }, &e.name);
                            v.add("Folder", &e.folder);
                        }
                        v.finish();
                        self.vocab = v;
                    }
                    if ui.button("Import files...").on_hover_text("Copy .wav IRs and .nam captures into the selected folder").clicked() {
                        actions.push(Action::Import);
                    }
                    let picked_nam = picked.iter().any(|&i| self.entries[i].kind == Kind::Nam);
                    let to_convert: Vec<usize> =
                        if picked_nam { picked.iter().copied().filter(|&i| self.entries[i].kind == Kind::Nam).collect() } else { unconverted };
                    let label = if picked_nam { format!("Convert selected ({})", to_convert.len()) } else { format!("Convert all not converted ({})", to_convert.len()) };
                    if ui.add_enabled(!to_convert.is_empty(), egui::Button::new(label)).on_hover_text("Write the .wav each capture needs for the NAM A2 Lite block, beside it").clicked() {
                        let which: Vec<Entry> = to_convert.iter().map(|&i| self.entries[i].clone()).collect();
                        actions.extend(self.convert(&which, opts, ui.ctx()));
                    }
                    let send = ui.add_enabled(can_send && !picked.is_empty(), egui::Button::new(format!("⬆ Send selected to pedal ({})", picked.len())));
                    let send = send.on_disabled_hover_text(if can_send { "Select files first" } else { "Connect a pedal and read its IR list first (On the pedal)" });
                    if send.clicked() {
                        actions.push(Action::SendToPedal(picked.iter().map(|&i| Self::send_path(&self.entries[i])).collect()));
                    }
                    if ui.add_enabled(!picked.is_empty(), egui::Button::new(RichText::new("Delete...").color(bad()))).clicked() {
                        let mut files: Vec<PathBuf> = picked.iter().map(|&i| self.entries[i].path.clone()).collect();
                        files.extend(picked.iter().filter_map(|&i| self.entries[i].converted.clone()));
                        files.extend(picked.iter().filter(|&&i| self.entries[i].source.is_some()).map(|&i| crate::tone3000::save::sidecar_path(&self.entries[i].path)));
                        self.confirm_delete = Some(files);
                    }
                    if !picked.is_empty() && ui.button("Clear selection").clicked() {
                        self.selected.clear();
                    }
                });
                ui.add_space(6.0);
                if shown.is_empty() {
                    if self.scanning {
                        return;
                    }
                    theme::card(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(16.0);
                            ui.label(RichText::new("No IRs or captures here yet").size(16.0).strong());
                            ui.label(RichText::new("Import .wav IRs and .nam captures, or download IRs from the pedal into this library.").color(muted()));
                            ui.add_space(16.0);
                        });
                    });
                    return;
                }
                let multi = ui.input(|i| i.modifiers.ctrl || i.modifiers.command || i.modifiers.shift);
                egui::ScrollArea::vertical().id_salt("tonelib").auto_shrink([false, false]).scroll_source(theme::drag_scroll_source(ui.ctx())).show(ui, |ui| {
                    for &i in &shown {
                        let e = &self.entries[i];
                        let on = self.selected.contains(&e.path);
                        let r = egui::Frame::new()
                            .fill(if on { accent().linear_multiply(0.18) } else { card_bg() })
                            .corner_radius(egui::CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    match e.kind {
                                        Kind::Ir => theme::pill(ui, "IR", blue()),
                                        Kind::Nam => theme::pill(ui, "NAM", pink()),
                                        Kind::NamWav => theme::pill(ui, "NAM .wav", pink()),
                                    }
                                    ui.label(RichText::new(&e.name).strong());
                                    if self.current.is_none() && !e.folder.is_empty() {
                                        ui.label(RichText::new(&e.folder).small().color(accent()));
                                    }
                                    if let Some(src) = &e.source {
                                        let who = if src.creator.is_empty() { "TONE3000".to_owned() } else { format!("TONE3000 · {}", src.creator) };
                                        let text = if src.license.is_empty() { who } else { format!("{who} · {}", src.license) };
                                        ui.label(RichText::new(text).small().color(muted()));
                                    }
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match (&e.kind, &e.converted, &e.problem) {
                                        (Kind::Nam, _, Some(p)) => {
                                            theme::help(ui, p);
                                            theme::pill(ui, "can't convert", bad());
                                        }
                                        (Kind::Nam, Some(c), _) => {
                                            theme::pill(ui, "✔ converted", good());
                                            ui.label(RichText::new(c.file_name().and_then(|s| s.to_str()).unwrap_or("")).small().color(muted()));
                                        }
                                        (Kind::Nam, None, None) => theme::pill(ui, "not converted", orange()),
                                        (Kind::NamWav, ..) => {
                                            ui.label(RichText::new("converted capture (its .nam isn't here)").small().color(muted()));
                                        }
                                        _ => {}
                                    });
                                });
                            })
                            .response
                            .interact(theme::list_row_sense());
                        theme::row_payload(&r, vec![e.path.clone()]);
                        if r.clicked() {
                            if multi {
                                if !self.selected.remove(&e.path) {
                                    self.selected.insert(e.path.clone());
                                }
                            } else if on && self.selected.len() == 1 {
                                self.selected.clear();
                            } else {
                                self.selected.clear();
                                self.selected.insert(e.path.clone());
                            }
                        }
                        let mut convert_this = false;
                        theme::row_menu(&r, |ui| {
                            if !cfg!(target_os = "android") && ui.button("Show in Explorer").clicked() {
                                folders::open_in_explorer(e.path.parent().unwrap_or(&self.root));
                                ui.close();
                            }
                            if let Some(src) = e.source.as_ref().filter(|s| !s.tone_url.is_empty()) {
                                if ui.button("Open on TONE3000").clicked() {
                                    ui.ctx().open_url(egui::OpenUrl::new_tab(&src.tone_url));
                                    ui.close();
                                }
                            }
                            if e.kind == Kind::Nam && e.problem.is_none() && ui.button(if e.converted.is_some() { "Convert again" } else { "Convert" }).clicked() {
                                convert_this = true;
                                ui.close();
                            }
                        });
                        if convert_this {
                            let one = e.clone();
                            actions.extend(self.convert(&[one], opts, ui.ctx()));
                        }
                        ui.add_space(3.0);
                    }
                    ui.add_space(4.0);
                    theme::help(
                        ui,
                        if theme::touch() {
                            "Tap to select, press and hold for more, press, hold and move onto a folder to move."
                        } else {
                            "Click to select, Ctrl+click for several, drag onto a folder to move."
                        },
                    );
                });
            });
        });
        // Deleting files, after asking.
        if let Some(files) = self.confirm_delete.clone() {
            let mut result = None;
            egui::Window::new("Delete files").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO).show(
                ui.ctx(),
                |ui| {
                    let s = if files.len() == 1 { "" } else { "s" };
                    if crate::files::HAS_RECYCLE_BIN {
                        ui.label(format!("Move {} file{s} to the Recycle Bin?", files.len()));
                    } else {
                        ui.label(format!("Delete {} file{s} from your library? This can't be undone.", files.len()));
                    }
                    for f in files.iter().take(8) {
                        ui.label(RichText::new(f.file_name().and_then(|s| s.to_str()).unwrap_or("")).small().color(muted()));
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .button(
                                RichText::new(if crate::files::HAS_RECYCLE_BIN { "Move to Recycle Bin" } else { "Delete" }).color(bad()),
                            )
                            .clicked()
                        {
                            result = Some(true);
                        }
                        if ui.button("Cancel").clicked() {
                            result = Some(false);
                        }
                    });
                },
            );
            if let Some(yes) = result {
                if yes {
                    let n = files.iter().filter(|f| crate::files::delete_file(f).is_ok()).count();
                    let verb = if crate::files::HAS_RECYCLE_BIN { "Moved to the Recycle Bin:" } else { "Deleted" };
                    actions.push(Action::Note(
                        n == files.len(),
                        format!("{verb} {n} of {} file{}", files.len(), if files.len() == 1 { "" } else { "s" }),
                    ));
                    rescan = true;
                }
                self.confirm_delete = None;
            }
        }
        if rescan {
            self.start_scan(opts, ui.ctx());
        }
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tonestrand-tonelib-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn only_the_newest_look_is_taken() {
        let done = |gen, root: &str| ScanDone { gen, root: PathBuf::from(root), folders: Vec::new(), entries: Vec::new() };
        let mut s = Scans::default();
        let first = s.begin();
        let second = s.begin();
        s.tx.send(done(first, "old")).unwrap();
        assert!(s.take_current().is_none(), "a result for an older look is dropped");
        s.tx.send(done(second, "new")).unwrap();
        s.tx.send(done(first, "old")).unwrap();
        assert_eq!(s.take_current().expect("the newest result").root, PathBuf::from("new"));
        assert!(s.take_current().is_none(), "taken once");
    }

    #[test]
    fn a_background_look_finds_what_a_direct_one_finds() {
        let d = scratch("bg");
        std::fs::create_dir_all(d.join("Amps")).unwrap();
        std::fs::write(d.join("b.wav"), b"not audio").unwrap();
        std::fs::write(d.join("Amps").join("a.nam"), b"not a capture").unwrap();
        let opts = crate::nam::Options::default();
        let mut direct = ToneLib::new(d.clone());
        direct.scan(opts);
        let mut bg = ToneLib::new(d.clone());
        bg.start_scan(opts, &egui::Context::default());
        assert!(bg.scanning && bg.entries.is_empty(), "the old list stays until the result is taken");
        for _ in 0..200 {
            bg.poll_scan();
            if !bg.scanning {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!bg.scanning);
        let names = |l: &ToneLib| l.entries.iter().map(|e| (e.folder.clone(), e.name.clone())).collect::<Vec<_>>();
        assert_eq!(names(&bg), names(&direct));
        assert_eq!(bg.folders, direct.folders);
        assert_eq!(bg.entries.len(), 2);
        // The entries to show are places in the list, in order, and follow the search.
        bg.search = "b".into();
        assert_eq!(bg.shown().iter().map(|&i| bg.entries[i].name.as_str()).collect::<Vec<_>>(), ["b"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_capture_moves_with_its_converted_file() {
        let d = scratch("move");
        let (nam, to) = (d.join("Amp.nam"), d.join("Amps"));
        std::fs::write(&nam, b"n").unwrap();
        std::fs::write(converted_path(&nam), b"w").unwrap();
        move_dropped(&nam, &to).unwrap();
        assert!(to.join("Amp.nam").is_file() && to.join("Amp NAM.wav").is_file());
        assert!(!nam.exists() && !converted_path(&nam).exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_tone3000_note_is_read_and_moves_with_its_capture() {
        use crate::tone3000::save::{read_source, sidecar_path};
        let d = scratch("note");
        let (nam, to) = (d.join("Amp.nam"), d.join("Amps"));
        std::fs::write(&nam, b"n").unwrap();
        std::fs::write(sidecar_path(&nam), r#"{"source":"TONE3000","creator":"Jo","license":"cc-by","tone_url":"https://x/y"}"#).unwrap();
        let mut lib = ToneLib::new(d.clone());
        lib.scan(crate::nam::Options::default());
        assert_eq!(lib.entries[0].source.as_ref().map(|s| s.creator.as_str()), Some("Jo"));
        move_dropped(&nam, &to).unwrap();
        assert!(!sidecar_path(&nam).exists());
        assert_eq!(read_source(&to.join("Amp.nam")).map(|s| s.license), Some("cc-by".to_owned()));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_converted_file_stays_when_the_capture_cant_move() {
        let d = scratch("stuck");
        let (nam, to) = (d.join("Amp.nam"), d.join("Amps"));
        std::fs::write(&nam, b"n").unwrap();
        std::fs::write(converted_path(&nam), b"w").unwrap();
        // The target is a file, not a folder: nothing can move into it.
        std::fs::write(&to, b"x").unwrap();
        let e = move_dropped(&nam, &to).unwrap_err();
        assert!(e.contains("Amp.nam"), "{e}");
        assert!(nam.is_file() && converted_path(&nam).is_file(), "both stay where they were");
        let _ = std::fs::remove_dir_all(&d);
    }
}

#[cfg(test)]
mod nam_problem_tests {
    use super::*;

    #[test]
    fn a_problem_is_kept_while_the_file_stays_the_same() {
        let dir = std::env::temp_dir().join(format!("ts_nam_problem_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("x.nam");
        std::fs::write(&f, "not json").unwrap();
        let opts = crate::nam::Options::default();
        let first = nam_problem(&f, opts).expect("not a capture");
        assert!(first.contains("not a readable"));
        assert_eq!(nam_problem(&f, opts), Some(first.clone()), "the second look gives the same answer");
        // A different file under the same name is looked at again.
        std::fs::write(&f, r#"{"architecture":"LSTM"}"#).unwrap();
        let second = nam_problem(&f, opts).expect("still not an A2 Lite capture");
        assert_ne!(second, first);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
