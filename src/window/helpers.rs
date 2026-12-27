//! Small free functions the window files share.

use super::*;

/// The preset ready to send to the pedal, checked (nothing unknown left over, the offset table rebuilt). When it can't
/// be, nothing is sent and the reason shows under the buttons.
pub(super) fn checked_bytes(ui: &mut egui::Ui, preset: &DevicePreset) -> Option<Vec<u8>> {
    let id = egui::Id::unique("tonestrand-send-error");
    match preset.encode_checked() {
        Ok(b) => {
            ui.data_mut(|d| d.remove::<String>(id));
            Some(b)
        }
        Err(e) => {
            ui.data_mut(|d| d.insert_temp(id, e));
            None
        }
    }
}

/// Make sure a folder exists and can be written: a small file is written and removed.
pub(super) fn check_writable(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let t = dir.join(".tonestrand-write-test");
    std::fs::write(&t, b"x")?;
    std::fs::remove_file(&t)
}

/// Which library folder to use for the storage state, and whether to warn that backups are only
/// kept inside the app.
pub(super) fn library_for(storage: &crate::platform::Storage, private: &Path) -> (PathBuf, bool) {
    match storage {
        crate::platform::Storage::Shared(d) => (d.clone(), false),
        crate::platform::Storage::Unknown => (private.to_path_buf(), false),
        _ => (private.to_path_buf(), true),
    }
}

/// A small header button for the editor layouts (at least 32 pt tall, for a finger).
pub(super) fn layout_button(ui: &mut egui::Ui, text: &str, hover: &str) -> bool {
    ui.add(egui::Button::new(text).min_size(egui::vec2(0.0, 32.0))).on_hover_text(hover).clicked()
}

pub(super) fn level_colour(l: LogLevel, info: Color32) -> Color32 {
    match l {
        LogLevel::Info => info,
        LogLevel::Good => good(),
        LogLevel::Bad => bad(),
    }
}

/// A warning when a .hlx preset's estimated DSP is over what the pedal has. It's only an
/// estimate, so the person can still send it.
pub(super) fn dsp_warning(cat: &Catalog, json: &serde_json::Value) -> Option<String> {
    editors::hlx_dsp_use(cat, json).into_iter().find(|(_, used)| *used > 100.5).map(|(dsp, used)| {
        let n = dsp.trim_start_matches("dsp").parse::<usize>().unwrap_or(0) + 1;
        format!(
            "⚠ Path {n} is estimated at about {used:.0}% of the DSP. The estimate can be off; if the pedal can't run it, it will refuse the preset or leave blocks out. You can still try."
        )
    })
}

/// After F2: give the preset's name box the focus with the whole name selected.
pub(super) fn focus_if_asked(ui: &egui::Ui, r: &egui::Response, len: usize) {
    let flag = egui::Id::unique("focus-doc-name");
    if !ui.data_mut(|d| d.remove_temp::<bool>(flag)).unwrap_or(false) {
        return;
    }
    r.request_focus();
    if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), r.id) {
        let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(len));
        state.cursor.set_char_range(Some(all));
        state.store(ui.ctx(), r.id);
    }
}

/// A sidebar section: a card under a small capital heading.
pub(super) fn side_section<R>(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.add_space(2.0);
    ui.label(RichText::new(title).strong());
    ui.add_space(6.0);
    let r = add(ui);
    ui.add_space(6.0);
    r
}

/// Why the built-in effects list is in use instead of HX Edit's.
#[derive(Clone, Copy)]
pub(crate) enum BuiltinWhy {
    FolderHasNoFiles,
    FolderOlder,
    NotInstalled,
    InstalledOlder,
}

/// `Some(why)` when `cat` is the built-in list; `None` when it is HX Edit's or there is none.
pub(super) fn catalog_why(cat: Option<&Catalog>, custom: Option<&str>) -> Option<BuiltinWhy> {
    matches!(cat.map(|c| c.source()), Some(crate::catalog::CatalogSource::Builtin { .. })).then(|| builtin_reason(custom))
}

fn builtin_reason(custom: Option<&str>) -> BuiltinWhy {
    match custom {
        Some(f) => {
            let dir = std::path::Path::new(f);
            if dir.join("Helix.sym").is_file() || dir.join("res").join("Helix.sym").is_file() {
                BuiltinWhy::FolderOlder
            } else {
                BuiltinWhy::FolderHasNoFiles
            }
        }
        None if crate::catalog::find_dir(None).is_some() => BuiltinWhy::InstalledOlder,
        None => BuiltinWhy::NotInstalled,
    }
}
