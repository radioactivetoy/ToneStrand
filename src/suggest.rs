//! Suggestions for search fields: a list of the names a search can find (preset names, folders, effects, snapshots,
//! tags), kept lower-cased once so each keystroke only compares strings. Built when the person clicks into the box,
//! not on every frame, so a library of thousands of presets stays quick.

/// How many suggestions the popup shows.
pub const LIMIT: usize = 8;

/// One name a search can find.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// What goes into the search box when it is picked.
    pub text: String,
    /// `text` lower-cased, for comparing.
    lower: String,
    /// What it is ("Preset", "Folder", "Effect", "Snapshot", "Tag"), shown beside it.
    pub kind: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct Vocab {
    items: Vec<Item>,
}

impl Vocab {
    pub fn add(&mut self, kind: &'static str, text: &str) {
        let text = text.trim();
        if !text.is_empty() {
            self.items.push(Item { text: text.to_string(), lower: text.to_lowercase(), kind });
        }
    }

    /// Sort and drop repeats (the same effect appears in many presets). Call once after adding.
    pub fn finish(&mut self) {
        self.items.sort_by(|a, b| a.lower.cmp(&b.lower).then(a.kind.cmp(b.kind)));
        self.items.dedup_by(|a, b| a.lower == b.lower && a.kind == b.kind);
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Up to `LIMIT` names for what is typed so far: those that start with it first, then those with a word that starts with it, then those that contain it.
    /// Nothing for an empty box or a name that is already typed in full.
    pub fn find(&self, typed: &str) -> Vec<&Item> {
        let q = typed.trim().to_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        let mut starts: Vec<&Item> = Vec::new();
        let mut word_starts: Vec<&Item> = Vec::new();
        let mut contains: Vec<&Item> = Vec::new();
        for it in &self.items {
            if it.lower == q {
                continue;
            }
            if it.lower.starts_with(&q) {
                starts.push(it);
                if starts.len() >= LIMIT {
                    break;
                }
            } else if word_starts.len() < LIMIT && it.lower.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(&q)) {
                word_starts.push(it);
            } else if contains.len() < LIMIT && it.lower.contains(&q) {
                contains.push(it);
            }
        }
        starts.extend(word_starts);
        starts.extend(contains);
        starts.truncate(LIMIT);
        starts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vocab() -> Vocab {
        let mut v = Vocab::default();
        for (k, t) in [
            ("Preset", "Plexi Crunch"),
            ("Preset", "Clean Jazz"),
            ("Effect", "Brit Plexi Brt"),
            ("Effect", "Brit Plexi Brt"),
            ("Tag", "#jazz"),
            ("Folder", "Jazz night"),
        ] {
            v.add(k, t);
        }
        v.finish();
        v
    }

    #[test]
    fn repeats_are_dropped_and_prefix_matches_come_first() {
        let v = vocab();
        assert_eq!(v.len(), 5);
        let found: Vec<&str> = v.find("pl").iter().map(|i| i.text.as_str()).collect();
        assert_eq!(found, ["Plexi Crunch", "Brit Plexi Brt"]);
    }

    #[test]
    fn a_word_start_beats_the_middle_of_a_word() {
        let mut v = Vocab::default();
        v.add("Effect", "Simple EQ");
        v.add("Effect", "Brit Plexi Jump");
        v.finish();
        let found: Vec<&str> = v.find("pl").iter().map(|i| i.text.as_str()).collect();
        assert_eq!(found, ["Brit Plexi Jump", "Simple EQ"]);
    }

    #[test]
    fn matching_ignores_case_and_surrounding_spaces() {
        let v = vocab();
        let found: Vec<&str> = v.find("  JAZZ ").iter().map(|i| i.text.as_str()).collect();
        assert_eq!(found, ["Jazz night", "#jazz", "Clean Jazz"]);
    }

    #[test]
    fn nothing_for_an_empty_box_or_a_finished_name() {
        let v = vocab();
        assert!(v.find("").is_empty());
        assert!(v.find("   ").is_empty());
        assert!(v.find("clean jazz").is_empty());
    }

    #[test]
    fn a_big_vocabulary_is_capped() {
        let mut v = Vocab::default();
        for i in 0..5000 {
            v.add("Preset", &format!("Preset {i}"));
        }
        v.finish();
        assert_eq!(v.find("pre").len(), LIMIT);
        assert_eq!(v.find("99").len(), LIMIT);
    }
}
