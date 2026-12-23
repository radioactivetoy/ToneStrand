//! Putting a downloaded model in the library: a `.nam` file, and beside it a small record of where it came from
//! (the creator, the license and the TONE3000 page), which the API terms ask to keep with the capture.

use std::path::{Path, PathBuf};

use super::api::{Model, Tone};

/// The sidecar's name for a capture: `<capture>.nam` → `<capture>.nam.t3k.json`.
pub fn sidecar_path(nam: &Path) -> PathBuf {
    let mut s = nam.as_os_str().to_owned();
    s.push(".t3k.json");
    PathBuf::from(s)
}

/// Where a saved capture came from (the sidecar's content).
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Source {
    pub source: String,
    pub tone_id: String,
    pub tone_title: String,
    pub tone_url: String,
    pub creator: String,
    pub creator_url: String,
    pub license: String,
    pub model_id: String,
    pub model_name: String,
    pub model_size: String,
    pub content_hash: String,
    pub downloaded_at: u64,
}

/// The source note beside a capture, when there is a readable one.
pub fn read_source(nam: &Path) -> Option<Source> {
    let text = std::fs::read_to_string(sidecar_path(nam)).ok()?;
    let s: Source = serde_json::from_str(&text).ok()?;
    (s.source == "TONE3000").then_some(s)
}

/// Whether a downloaded model can run on the pedal (an A2 Lite capture); the reason when it cannot.
pub fn pedal_check(bytes: &[u8], opts: crate::nam::Options) -> Result<(), String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "it is not text".to_owned())?;
    crate::nam::convert(text, opts).map(|_| ())
}

/// The file name for a model: the tone's title, and the model's name when the tone has several models.
pub fn file_name(tone: &Tone, model: &Model, several: bool) -> String {
    let mut n = if tone.title.trim().is_empty() { format!("TONE3000 {}", tone.id) } else { tone.title.trim().to_owned() };
    if several && !model.name.trim().is_empty() {
        n = format!("{n} - {}", model.name.trim());
    }
    format!("{}.nam", crate::device::sanitize(&n))
}

/// Write the model into `dir` without replacing anything. `bytes` must be a JSON object (a `.nam` file is one).
pub fn save_model(dir: &Path, tone: &Tone, model: &Model, several: bool, bytes: &[u8]) -> Result<PathBuf, String> {
    match serde_json::from_slice::<serde_json::Value>(bytes) {
        Ok(v) if v.is_object() => {
            // The file carries the same fingerprint of its weights that the API lists for the model
            // (`nam-content-v1:` and 64 hex digits). Older files have none; then there is nothing to compare.
            let inside = v.pointer("/metadata/weights_hash").and_then(|h| h.as_str()).unwrap_or("");
            if !inside.is_empty() && !model.content_hash.is_empty() && inside != model.content_hash {
                return Err("the file is not the model TONE3000 listed (its fingerprint differs), so nothing was saved".into());
            }
        }
        _ => return Err("what TONE3000 sent is not a NAM capture, so nothing was saved".into()),
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("can't make {} ({e})", dir.display()))?;
    let path = crate::files::unique_path(dir, &file_name(tone, model, several));
    crate::files::write_atomic(&path, bytes).map_err(|e| format!("can't write {} ({e})", path.display()))?;
    let record = Source {
        source: "TONE3000".into(),
        tone_id: tone.id.clone(),
        tone_title: tone.title.clone(),
        tone_url: tone.url.clone(),
        creator: tone.user.shown().to_owned(),
        creator_url: tone.user.url.clone(),
        license: tone.license.clone(),
        model_id: model.id.clone(),
        model_name: model.name.clone(),
        model_size: model.size.clone(),
        content_hash: model.content_hash.clone(),
        downloaded_at: super::now_secs(),
    };
    let side = sidecar_path(&path);
    // The capture is saved; a failed record is reported but does not undo it.
    if let Err(e) = crate::files::write_atomic(&side, serde_json::to_string_pretty(&record).unwrap_or_default().as_bytes()) {
        return Err(format!("saved {} but could not write its source note ({e})", path.display()));
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::super::api::Creator;
    use super::*;

    fn tone() -> Tone {
        Tone {
            id: "12".into(),
            title: "Tweed: Deluxe/57".into(),
            license: "cc-by".into(),
            url: "https://www.tone3000.com/tones/x-12".into(),
            user: Creator { username: "jo".into(), display_name: "Jo".into(), ..Default::default() },
            ..Default::default()
        }
    }

    #[test]
    fn names_are_safe_and_distinguish_models() {
        let m = Model { name: "Drive".into(), ..Default::default() };
        assert_eq!(file_name(&tone(), &m, false), "Tweed_ Deluxe_57.nam");
        assert_eq!(file_name(&tone(), &m, true), "Tweed_ Deluxe_57 - Drive.nam");
        assert_eq!(file_name(&Tone { id: "9".into(), ..Default::default() }, &m, false), "TONE3000 9.nam");
        assert_eq!(sidecar_path(Path::new("/a/b.nam")), PathBuf::from("/a/b.nam.t3k.json"));
    }

    #[test]
    fn saves_the_file_and_its_source_and_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("t3k-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let m = Model { id: "5".into(), content_hash: "h".into(), ..Default::default() };
        let a = save_model(&dir, &tone(), &m, false, br#"{"version":"0.5"}"#).unwrap();
        let b = save_model(&dir, &tone(), &m, false, br#"{"version":"0.6"}"#).unwrap();
        assert_ne!(a, b);
        assert_eq!(std::fs::read_to_string(&a).unwrap(), r#"{"version":"0.5"}"#);
        let note: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(sidecar_path(&a)).unwrap()).unwrap();
        assert_eq!(
            (note["creator"].as_str(), note["license"].as_str(), note["content_hash"].as_str()),
            (Some("Jo"), Some("cc-by"), Some("h"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refuses_a_file_whose_fingerprint_is_not_the_listed_one() {
        let dir = std::env::temp_dir().join(format!("t3k-save-hash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let listed = format!("nam-content-v1:{}", "a".repeat(64));
        let m = Model { content_hash: listed.clone(), ..Default::default() };
        let other = format!(r#"{{"metadata":{{"weights_hash":"nam-content-v1:{}"}}}}"#, "b".repeat(64));
        assert!(save_model(&dir, &tone(), &m, false, other.as_bytes()).unwrap_err().contains("fingerprint"));
        assert!(!dir.exists(), "nothing is written");
        let same = format!(r#"{{"metadata":{{"weights_hash":"{listed}"}}}}"#);
        assert!(save_model(&dir, &tone(), &m, false, same.as_bytes()).is_ok());
        // An older file with no fingerprint, or a model with no listed one, is not refused.
        assert!(save_model(&dir, &tone(), &m, false, br#"{"version":"0.5"}"#).is_ok());
        assert!(save_model(&dir, &tone(), &Model::default(), false, other.as_bytes()).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refuses_what_is_not_json() {
        let dir = std::env::temp_dir().join(format!("t3k-save-bad-{}", std::process::id()));
        for bad in [&b"<html>"[..], b"[1]", b""] {
            assert!(save_model(&dir, &tone(), &Model::default(), false, bad).is_err());
        }
        assert!(!dir.exists());
    }
}
