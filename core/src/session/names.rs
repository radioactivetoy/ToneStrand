//! Names as the pedal takes them: length limits, plain ASCII, the zero byte on the wire.

use super::*;

/// Longest preset and snapshot names the pedal keeps (IRs: [`IR_NAME_MAX`]).
pub const PRESET_NAME_MAX: usize = 16;
pub const SNAPSHOT_NAME_MAX: usize = 10;

/// What a name becomes on the pedal: printable ASCII only (common accented letters lose
/// their accent rather than disappearing), at most `max_len` characters.
pub fn pedal_name(name: &str, max_len: usize) -> String {
    let mut s = String::new();
    for c in clean(name).chars() {
        let plain = match c {
            ' '..='~' => None,
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => Some("a"),
            'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' => Some("A"),
            'ç' => Some("c"),
            'Ç' => Some("C"),
            'è' | 'é' | 'ê' | 'ë' => Some("e"),
            'È' | 'É' | 'Ê' | 'Ë' => Some("E"),
            'ì' | 'í' | 'î' | 'ï' => Some("i"),
            'Ì' | 'Í' | 'Î' | 'Ï' => Some("I"),
            'ñ' => Some("n"),
            'Ñ' => Some("N"),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => Some("o"),
            'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' => Some("O"),
            'ù' | 'ú' | 'û' | 'ü' => Some("u"),
            'Ù' | 'Ú' | 'Û' | 'Ü' => Some("U"),
            'ý' | 'ÿ' => Some("y"),
            'Ý' => Some("Y"),
            'ß' => Some("ss"),
            'æ' => Some("ae"),
            'Æ' => Some("AE"),
            'œ' => Some("oe"),
            'Œ' => Some("OE"),
            '‘' | '’' => Some("'"),
            '“' | '”' => Some("\""),
            '–' | '—' => Some("-"),
            _ => Some(""),
        };
        match plain {
            None => s.push(c),
            Some(p) => s.push_str(p),
        }
    }
    let mut s: String = s.chars().take(max_len).collect::<String>().trim_end().to_owned();
    if s.trim().is_empty() {
        s = "New Preset".chars().take(max_len).collect();
    }
    s
}

/// A note for the person when a name will read differently on the pedal.
pub fn name_note(name: &str, max_len: usize) -> Option<String> {
    let on_pedal = pedal_name(name, max_len);
    (on_pedal != clean(name))
        .then(|| format!("On the pedal the name reads \"{on_pedal}\" (it keeps up to {max_len} plain letters, digits and symbols)"))
}

/// A name as the pedal takes it, with the trailing zero byte it expects.
pub(super) fn wire_name(name: &str, max_len: usize) -> Value {
    let mut s = pedal_name(name, max_len);
    s.push('\0');
    Value::str(&s)
}
/// Names arrive padded with a zero byte and sometimes trailing spaces.
pub fn clean(s: &str) -> String {
    s.trim_end_matches('\0').trim_end().to_owned()
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_keep_letters_without_accents() {
        assert_eq!(pedal_name("Café Lead", PRESET_NAME_MAX), "Cafe Lead");
        assert_eq!(pedal_name("Señor Crunch Über Long", PRESET_NAME_MAX), "Senor Crunch Ube");
        assert_eq!(pedal_name("Ritmo ★", PRESET_NAME_MAX), "Ritmo");
        assert_eq!(pedal_name("   ", PRESET_NAME_MAX), "New Preset");
        assert_eq!(pedal_name("Clean\0", PRESET_NAME_MAX), "Clean");
        assert!(name_note("Clean", PRESET_NAME_MAX).is_none());
        assert!(name_note("Café", PRESET_NAME_MAX).unwrap().contains("\"Cafe\""));
        assert!(name_note("A very long preset name", PRESET_NAME_MAX).is_some());
    }
}
