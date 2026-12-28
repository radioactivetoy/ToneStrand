//! Tags of library presets, kept per file (by its path inside the library), not per file name.
//!
//! They live in `.tonestrand-tags-v2.json` in the library folder. Older versions kept them by file name
//! in `.tonestrand-tags.json` (two presets called `Lead.hlx` in different folders shared their tags); that
//! file is read once, never changed, and an older ToneStrand goes on using it.
//!
//! This module holds only the logic on the data; reading and writing the files is `Library`'s.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

/// The file with the tags, by path.
pub const FILE: &str = ".tonestrand-tags-v2.json";
/// The older file, by file name only.
pub const LEGACY_FILE: &str = ".tonestrand-tags.json";

/// Key to tags.
pub type Map = BTreeMap<String, Vec<String>>;

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    pub version: u32,
    /// The older by-name file has been taken over (and is not looked at any more).
    pub legacy_done: bool,
    /// Tags by key (see `key`). A key whose file is not there stays: the file may be on a drive that is unplugged.
    pub files: Map,
}

/// The key of a preset: its path inside the library, lower case, with `/` between folders.
pub fn key(root: &Path, file: &Path) -> String {
    let rel = file.strip_prefix(root).unwrap_or_else(|_| Path::new(file.file_name().unwrap_or_default()));
    let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect();
    parts.join("/")
}

/// The key of a folder (the same way).
pub fn folder_key(folder: &str) -> String {
    folder.split(['/', '\\']).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("/").to_lowercase()
}

fn name_of(key: &str) -> &str {
    key.rsplit('/').next().unwrap_or(key)
}

/// What each present file shows.
pub struct Resolved {
    pub tags: HashMap<String, Vec<String>>,
    /// Keys of files that are gone, whose tags went to a file with the same name that appeared elsewhere.
    pub adopted: Vec<(String, String)>,
}

/// The tags each of the files `present` (their keys) shows.
///
/// - A file with its own entry shows it.
/// - Before the by-name file is taken over, a file with no entry shows the tags of its name, as it always did.
/// - A file moved by hand (outside the app) keeps its tags when it is clear: exactly one entry has a file that is
///   gone, exactly one present file has no entry, and both have the same file name. Anything less clear shows nothing
///   and changes nothing (the tags stay in the file).
pub fn resolve(store: &Store, legacy: &Map, present: &[String]) -> Resolved {
    let mut tags: HashMap<String, Vec<String>> = HashMap::new();
    let mut unkeyed: Vec<&String> = Vec::new();
    for k in present {
        match store.files.get(k) {
            Some(t) if !t.is_empty() => {
                tags.insert(k.clone(), t.clone());
            }
            Some(_) => {}
            None if !store.legacy_done => {
                if let Some(t) = legacy.get(name_of(k)).filter(|t| !t.is_empty()) {
                    tags.insert(k.clone(), t.clone());
                }
            }
            None => unkeyed.push(k),
        }
    }
    let here: HashSet<&String> = present.iter().collect();
    let mut adopted = Vec::new();
    for orphan in store.files.keys().filter(|k| !here.contains(k) && store.files.get(*k).is_some_and(|t| !t.is_empty())) {
        let same_name_orphans = store.files.keys().filter(|k| !here.contains(k) && name_of(k) == name_of(orphan)).count();
        let candidates: Vec<&&String> = unkeyed.iter().filter(|k| name_of(k) == name_of(orphan)).collect();
        if same_name_orphans == 1 && candidates.len() == 1 {
            let to = (*candidates[0]).clone();
            tags.insert(to.clone(), store.files[orphan].clone());
            adopted.push((orphan.clone(), to));
        }
    }
    Resolved { tags, adopted }
}

/// The store as it should be written when something changes: what every present file shows is kept under its own key,
/// the by-name file is taken over (names with no file now are kept as entries without a file), and
/// entries of files that are gone are left alone.
pub fn settle(store: &Store, legacy: &Map, present: &[String]) -> Store {
    let r = resolve(store, legacy, present);
    let mut out = store.clone();
    out.version = 2;
    for (from, _) in &r.adopted {
        out.files.remove(from);
    }
    for (k, t) in r.tags {
        out.files.insert(k, t);
    }
    if !store.legacy_done {
        let names: HashSet<&str> = present.iter().map(|k| name_of(k)).collect();
        for (name, t) in legacy {
            if !t.is_empty() && !names.contains(name.as_str()) {
                out.files.entry(name.clone()).or_insert_with(|| t.clone());
            }
        }
        out.legacy_done = true;
    }
    out
}

/// A file was moved or renamed (keys): its tags go with it. An entry already at the new key is replaced.
pub fn rekey(store: &mut Store, from: &str, to: &str) {
    if from == to {
        return;
    }
    if let Some(t) = store.files.remove(from) {
        store.files.insert(to.to_owned(), t);
    }
}

/// A folder was renamed or moved (keys of the folder): the keys of everything inside follow.
pub fn rekey_folder(store: &mut Store, from: &str, to: &str) {
    if from == to {
        return;
    }
    let prefix = format!("{from}/");
    let moved: Vec<String> = store.files.keys().filter(|k| k.starts_with(&prefix)).cloned().collect();
    for k in moved {
        if let Some(t) = store.files.remove(&k) {
            let new = if to.is_empty() { k[prefix.len()..].to_owned() } else { format!("{to}/{}", &k[prefix.len()..]) };
            store.files.insert(new, t);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &[&str]) -> Vec<String> {
        s.iter().map(|s| s.to_string()).collect()
    }
    fn keys(k: &[&str]) -> Vec<String> {
        t(k)
    }

    #[test]
    fn keys_are_the_path_in_the_library() {
        let root = Path::new("/lib");
        assert_eq!(key(root, Path::new("/lib/Gig/Lead.HLX")), "gig/lead.hlx");
        assert_eq!(key(root, Path::new("/lib/Lead.hlx")), "lead.hlx");
        assert_eq!(folder_key("Gig\\Rock/"), "gig/rock");
    }

    #[test]
    fn same_named_files_share_the_old_tags_until_taken_over_then_part() {
        let legacy: Map = [("lead.hlx".to_owned(), t(&["Gig"]))].into();
        let present = keys(&["a/lead.hlx", "b/lead.hlx", "other.hlx"]);
        let r = resolve(&Store::default(), &legacy, &present);
        assert_eq!(r.tags["a/lead.hlx"], t(&["Gig"]));
        assert_eq!(r.tags["b/lead.hlx"], t(&["Gig"]), "nobody loses tags they had");
        assert!(!r.tags.contains_key("other.hlx"));
        let mut s = settle(&Store::default(), &legacy, &present);
        assert!(s.legacy_done);
        s.files.insert("a/lead.hlx".into(), t(&["Church"]));
        let r = resolve(&s, &legacy, &present);
        assert_eq!(r.tags["a/lead.hlx"], t(&["Church"]));
        assert_eq!(r.tags["b/lead.hlx"], t(&["Gig"]), "the other one is not touched");
    }

    #[test]
    fn taking_over_keeps_the_tags_of_names_with_no_file_now() {
        let legacy: Map = [("away.hlx".to_owned(), t(&["Gig"]))].into();
        let s = settle(&Store::default(), &legacy, &keys(&["x.hlx"]));
        assert_eq!(s.files["away.hlx"], t(&["Gig"]));
        // The file comes back (say, the drive is plugged in): it shows them.
        let r = resolve(&s, &legacy, &keys(&["x.hlx", "gigs/away.hlx"]));
        assert_eq!(r.tags["gigs/away.hlx"], t(&["Gig"]));
    }

    #[test]
    fn a_missing_file_keeps_its_tags() {
        let mut s = Store { legacy_done: true, ..Default::default() };
        s.files.insert("usb/a.hlx".into(), t(&["Gig"]));
        let out = settle(&s, &Map::new(), &keys(&["b.hlx"]));
        assert_eq!(out.files["usb/a.hlx"], t(&["Gig"]));
    }

    #[test]
    fn a_file_moved_by_hand_keeps_its_tags_when_it_is_clear() {
        let mut s = Store { legacy_done: true, ..Default::default() };
        s.files.insert("old/lead.hlx".into(), t(&["Gig"]));
        let r = resolve(&s, &Map::new(), &keys(&["new/lead.hlx"]));
        assert_eq!(r.tags["new/lead.hlx"], t(&["Gig"]));
        let out = settle(&s, &Map::new(), &keys(&["new/lead.hlx"]));
        assert!(!out.files.contains_key("old/lead.hlx") && out.files["new/lead.hlx"] == t(&["Gig"]));
    }

    #[test]
    fn a_move_by_hand_that_is_not_clear_changes_nothing() {
        let mut s = Store { legacy_done: true, ..Default::default() };
        s.files.insert("old/lead.hlx".into(), t(&["Gig"]));
        s.files.insert("older/lead.hlx".into(), t(&["Church"]));
        let r = resolve(&s, &Map::new(), &keys(&["new/lead.hlx"]));
        assert!(r.tags.is_empty(), "two candidates for one file: no guess");
        let mut s2 = Store { legacy_done: true, ..Default::default() };
        s2.files.insert("old/lead.hlx".into(), t(&["Gig"]));
        let r = resolve(&s2, &Map::new(), &keys(&["x/lead.hlx", "y/lead.hlx"]));
        assert!(r.tags.is_empty(), "two files for one entry: no guess");
        // A copy made by hand while the original is still there takes nothing.
        let r = resolve(&s2, &Map::new(), &keys(&["old/lead.hlx", "copy/lead.hlx"]));
        assert_eq!(r.tags["old/lead.hlx"], t(&["Gig"]));
        assert!(!r.tags.contains_key("copy/lead.hlx"));
    }

    #[test]
    fn rekey_follows_a_file_and_a_folder() {
        let mut s = Store { legacy_done: true, ..Default::default() };
        s.files.insert("a/x.hlx".into(), t(&["1"]));
        s.files.insert("a/sub/y.hlx".into(), t(&["2"]));
        s.files.insert("ab/z.hlx".into(), t(&["3"]));
        rekey(&mut s, "a/x.hlx", "b/x.hlx");
        rekey_folder(&mut s, "a", "c");
        assert_eq!(s.files.keys().cloned().collect::<Vec<_>>(), ["ab/z.hlx", "b/x.hlx", "c/sub/y.hlx"]);
        rekey_folder(&mut s, "c", "");
        assert!(s.files.contains_key("sub/y.hlx"));
    }
}
