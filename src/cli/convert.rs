//! Conversion and export: write files on this computer only.

use super::{fail, need, read_preset, tool_catalog};
use crate::{boxes, catalog, nam};

/// `--to-hlx <file.hxpreset> <out.hlx> [device number of the unit to make it for]`: a pedal preset as a `.hlx`,
/// optionally made for another unit, with the list of what was left out or changed. Writes only the `.hlx`.
pub(super) fn to_hlx_tool(rest: &[String]) {
    let (Some(src), Some(out)) = (rest.first(), rest.get(1)) else {
        bad!("usage: --to-hlx <file.hxpreset> <out.hlx> [device number, e.g. 2162689 for a Helix Floor]");
        return;
    };
    let Some(cat) = tool_catalog() else { return };
    let Some(preset) = read_preset(src) else { return };
    let from = preset.guess_device();
    let name = std::path::Path::new(src).file_stem().and_then(|s| s.to_str()).unwrap_or("Preset").to_owned();
    let Some((mut json, mut lines)) = need(preset.to_hlx(&cat, from, &name), "converting") else { return };
    if let Some(unit) = rest.get(2).and_then(|u| u.parse::<i64>().ok()).filter(|u| *u != from) {
        match crate::units::convert(&mut json, unit, Some(&cat)) {
            Ok(changes) => lines.extend(changes),
            Err(why) => {
                bad!("doesn't fit that unit:");
                for w in why {
                    bad!("  - {w}");
                }
                return;
            }
        }
    }
    let Some(text) = need(serde_json::to_string_pretty(&json), "writing") else { return };
    if need(std::fs::write(out, text), out).is_none() {
        return;
    }
    println!("wrote {out} (made from a {} preset)", crate::units::unit_name(from));
    for l in lines {
        println!("  - {l}");
    }
}

/// Convert an HX Edit resource folder into `<out>/<version>/catalog.json.gz` and `meta.json`.
/// Refuses if that version's folder already exists.
pub fn export_catalog(res: &std::path::Path, out: &std::path::Path, version: &str) -> Result<std::path::PathBuf, String> {
    if !catalog::version::is_version(version) {
        return Err(format!("\"{version}\" is not a version name (numbers and dots, like 3.82)"));
    }
    let dir = out.join(version);
    if dir.exists() {
        return Err(format!("{} already exists; nothing was changed", dir.display()));
    }
    let cat = catalog::Catalog::load(res)?;
    let pack = cat.to_pack()?;
    let mut sources = Vec::new();
    for e in std::fs::read_dir(res).map_err(|e| format!("{}: {e}", res.display()))?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let wanted = matches!(name.as_str(), "Helix.sym" | "HelixControls.json" | "HX_ModelCatalog.json") || name.ends_with(".models");
        if wanted {
            if let Ok(m) = e.metadata() {
                sources.push((name, m.len()));
            }
        }
    }
    sources.sort();
    let created = crate::support::stamp(std::time::SystemTime::now()).chars().take(10).collect();
    let meta = catalog::PackMeta { format: catalog::PACK_FORMAT, hx_edit_version: version.to_owned(), created, sources };
    let mut meta_json = serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?;
    meta_json.push('\n');
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    // `create_dir` (not `_all`) fails if the folder appeared meanwhile: an existing version is never written into.
    std::fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let written = crate::files::write_atomic(&dir.join("catalog.json.gz"), &pack)
        .map_err(|e| format!("catalog.json.gz: {e}"))
        .and_then(|_| crate::files::write_atomic(&dir.join("meta.json"), meta_json.as_bytes()).map_err(|e| format!("meta.json: {e}")));
    if let Err(e) = written {
        // Leave no half-made version behind (it would block the next try).
        let _ = std::fs::remove_dir_all(&dir);
        return Err(e);
    }
    Ok(dir)
}

/// Make `focus/<version>/` (the Focus mode tones, `focus.json.gz` and `meta.json`) from the folder Helix Stadium Native keeps them in.
/// Refuses to touch a version that exists. `cat` is the effects list the parameter positions come from.
pub fn export_focus(
    src: &std::path::Path,
    out: &std::path::Path,
    version: &str,
    cat: &catalog::Catalog,
) -> Result<std::path::PathBuf, String> {
    use tonestrand_core::focus::{FocusMeta, FocusSet, PACK_FORMAT};
    if !catalog::version::is_version(version) {
        return Err(format!("\"{version}\" is not a version name (numbers and dots, like 1.4.1)"));
    }
    let dir = out.join(version);
    if dir.exists() {
        return Err(format!("{} already exists; nothing was changed", dir.display()));
    }
    let (set, files_read) = FocusSet::resolve_folder(src, cat)?;
    if set.models.is_empty() {
        return Err(format!("{} holds no Focus mode tones the effects list knows", src.display()));
    }
    let pack = set.to_pack()?;
    let catalog_name = match cat.source() {
        catalog::CatalogSource::HxEdit(p) => format!("HX Edit files in {}", p.display()),
        catalog::CatalogSource::Builtin { hx_edit_version } => format!("built-in list from HX Edit {hx_edit_version}"),
    };
    let created = crate::support::stamp(std::time::SystemTime::now()).chars().take(10).collect();
    let r = &set.report;
    let meta = FocusMeta {
        format: PACK_FORMAT,
        stadium_version: version.to_owned(),
        created,
        catalog: catalog_name,
        files_read,
        mapped: r.mapped,
        stadium_only: r.stadium_only,
        not_in_catalog: r.unmapped.len(),
        params_left_out: r.skipped_params.len(),
        params_constant: r.constant_params,
    };
    let mut meta_json = serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?;
    meta_json.push('\n');
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    std::fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let written = crate::files::write_atomic(&dir.join("focus.json.gz"), &pack)
        .map_err(|e| format!("focus.json.gz: {e}"))
        .and_then(|_| crate::files::write_atomic(&dir.join("meta.json"), meta_json.as_bytes()).map_err(|e| format!("meta.json: {e}")));
    if let Err(e) = written {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(e);
    }
    Ok(dir)
}

/// `--export-catalog`: write the built-in effects lists from an HX Edit install.
pub(super) fn export_catalog_tool(args: &[String], i: usize) {
    let rest = &args[i + 1..];
    let (Some(res), Some(out), Some(version)) = (rest.first(), rest.get(1), rest.get(2)) else {
        bad!("usage: --export-catalog <hx edit res folder> <catalogs folder> <hx edit version, e.g. 3.82>");
        std::process::exit(1);
    };
    match export_catalog(std::path::Path::new(res), std::path::Path::new(out), version) {
        Ok(dir) => println!("wrote {}", dir.display()),
        Err(e) => {
            bad!("{e}");
            std::process::exit(1);
        }
    }
}

/// `--export-focus`: write the Focus pad defaults from Helix Stadium's files.
pub(super) fn export_focus_tool(args: &[String], i: usize) {
    let rest = &args[i + 1..];
    let (Some(src), Some(out), Some(version)) = (rest.first(), rest.get(1), rest.get(2)) else {
        bad!("usage: --export-focus <focus-view-xy-defaults folder> <focus folder> <Helix Stadium Native version, e.g. 1.4.1>");
        std::process::exit(1);
    };
    let Some(cat) = catalog::load_best(boxes::Settings::load().hx_edit.as_deref()) else {
        bad!("no effects list found (HX Edit's files or the built-in list)");
        std::process::exit(1);
    };
    match export_focus(std::path::Path::new(src), std::path::Path::new(out), version, &cat) {
        Ok(dir) => println!("wrote {}", dir.display()),
        Err(e) => {
            bad!("{e}");
            std::process::exit(1);
        }
    }
}

/// `--nam2ir`: convert NAM captures to User IR .wav files.
pub(super) fn nam2ir_tool(args: &[String], i: usize) {
    // Convert NAM captures to User IR .wav files: --nam2ir <out folder> <file.nam>...
    let out = std::path::PathBuf::from(args.get(i + 1).cloned().unwrap_or_else(|| ".".into()));
    for f in &args[(i + 2).min(args.len())..] {
        match nam::convert_file(std::path::Path::new(f), &out, nam::Options::default()) {
            Ok(l) => println!("{l}"),
            Err(e) => bad_println!("{f}: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{read_pack_meta, Catalog, PACK_FORMAT};

    #[test]
    fn export_focus_writes_pack_and_meta_and_refuses_overwrite() {
        use tonestrand_core::focus::{FocusMeta, FocusSet};
        let res = tonestrand_core::catalog::test_support::mini_hx_edit_dir();
        let cat = Catalog::load(&res).unwrap();
        let src = res.join("focus-view-xy-defaults");
        std::fs::create_dir_all(src.join("amp")).unwrap();
        std::fs::write(
            src.join("amp").join("TS_TestAmp.json"),
            r#"{"modelName": "Test Amp", "params": {"TS_Drive": {"id": 1, "behavior": "interpolate"}}, "regions": {"origin": {"name": "Home", "TS_Drive": 0.5}, "x_min_y_min": {"name": "A", "TS_Drive": 0.1}, "x_min_y_max": {"name": "B", "TS_Drive": 0.2}, "x_max_y_min": {"name": "C", "TS_Drive": 0.3}, "x_max_y_max": {"name": "D", "TS_Drive": 0.4}}}"#,
        )
        .unwrap();
        let out = std::env::temp_dir().join(format!("tonestrand-export-focus-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&out);
        let dir = export_focus(&src, &out, "9.9.9", &cat).unwrap();
        let meta: FocusMeta = serde_json::from_str(&std::fs::read_to_string(dir.join("meta.json")).unwrap()).unwrap();
        assert_eq!((meta.stadium_version.as_str(), meta.files_read, meta.mapped), ("9.9.9", 1, 1));
        assert!(FocusSet::from_pack(&std::fs::read(dir.join("focus.json.gz")).unwrap()).unwrap().model_for("TS_TestAmp").is_some());
        assert!(export_focus(&src, &out, "9.9.9", &cat).is_err(), "an existing version is not touched");
        assert!(export_focus(&src, &out, "v9", &cat).is_err());
        assert!(export_focus(&out.join("missing"), &out, "9.9.8", &cat).is_err());
        assert!(!out.join("9.9.8").exists());
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn export_catalog_writes_pack_and_meta_and_refuses_overwrite() {
        let res = tonestrand_core::catalog::test_support::mini_hx_edit_dir();
        let out = std::env::temp_dir().join(format!("tonestrand-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&out);
        let dir = export_catalog(&res, &out, "9.99").unwrap();
        let meta = read_pack_meta(&std::fs::read_to_string(dir.join("meta.json")).unwrap()).unwrap();
        assert_eq!(meta.hx_edit_version, "9.99");
        assert_eq!(meta.format, PACK_FORMAT);
        assert!(meta.sources.iter().any(|(n, _)| n == "Helix.sym"));
        assert!(Catalog::from_pack(&std::fs::read(dir.join("catalog.json.gz")).unwrap()).is_ok());
        assert!(std::fs::read_to_string(dir.join("meta.json")).unwrap().ends_with('\n'));
        assert!(export_catalog(&res, &out, "9.99").is_err());
        for bad in ["../x", "3*8", "3.8 ", "v3"] {
            assert!(export_catalog(&res, &out, bad).is_err(), "{bad:?}");
        }
        // A failed export (no HX Edit files) leaves no folder behind.
        assert!(export_catalog(&out.join("missing"), &out, "9.98").is_err());
        assert!(!out.join("9.98").exists());
        let _ = std::fs::remove_dir_all(&out);
    }
}
