//! The sign-in kept between runs, in a file of its own beside the settings file (not inside it, because the
//! settings may be copied around). Deleting the file signs out.

use std::path::{Path, PathBuf};

use super::Tokens;

pub fn path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("ToneStrand").join("tone3000.json"))
}

pub fn load_from(p: &Path) -> Option<Tokens> {
    let t: Tokens = serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()?;
    (!t.refresh_token.is_empty() || !t.access_token.is_empty()).then_some(t)
}

pub fn save_to(p: &Path, t: &Tokens) -> Result<(), String> {
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let s = serde_json::to_string(t).map_err(|e| e.to_string())?;
    crate::files::write_atomic(p, s.as_bytes()).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn load() -> Option<Tokens> {
    load_from(&path()?)
}

pub fn save(t: &Tokens) -> Result<(), String> {
    save_to(&path().ok_or("no settings folder")?, t)
}

/// Forget the sign-in.
pub fn clear() {
    if let Some(p) = path() {
        let _ = std::fs::remove_file(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_loads_and_ignores_junk() {
        let dir = std::env::temp_dir().join(format!("t3k-store-{}", std::process::id()));
        let p = dir.join("tone3000.json");
        assert_eq!(load_from(&p), None);
        let t = Tokens { access_token: "A".into(), refresh_token: "R".into(), expires_at: 7 };
        save_to(&p, &t).unwrap();
        assert_eq!(load_from(&p), Some(t));
        std::fs::write(&p, "{}").unwrap();
        assert_eq!(load_from(&p), None);
        std::fs::write(&p, "nonsense").unwrap();
        assert_eq!(load_from(&p), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
