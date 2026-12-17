//! Finding out whether captures downloaded earlier have changed on TONE3000: the creator may have replaced a model
//! (same model, new content) or taken it away. Nothing is replaced here; a newer version is offered as a new download.

use super::api::{Client, Model};
use super::save::Source;
use super::Error;

/// Most tones looked at in one check (each is one request).
pub const MAX_TONES: usize = 40;

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    /// The same content as the downloaded file.
    Same,
    /// The creator replaced the model's content: the new model.
    Newer(Model),
    /// The model is no longer on TONE3000 (or no longer an A2 model).
    Gone,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub source: Source,
    pub status: Status,
}

/// Look at each tone once and compare its models with the notes of the saved captures. A tone that fails to load for
/// a reason other than a lost sign-in is skipped (it is checked again next time).
pub fn check(c: &mut Client, sources: &[Source]) -> Result<Vec<Checked>, Error> {
    let mut tones: Vec<&str> = Vec::new();
    for s in sources {
        if !s.tone_id.is_empty() && !tones.contains(&s.tone_id.as_str()) {
            tones.push(&s.tone_id);
        }
    }
    tones.truncate(MAX_TONES);
    let mut out = Vec::new();
    for id in tones {
        let models = match c.models(id) {
            Ok(m) => m,
            Err(Error::SignedOut) => return Err(Error::SignedOut),
            Err(Error::NotFound) => Vec::new(),
            Err(_) => continue,
        };
        for s in sources.iter().filter(|s| s.tone_id == id) {
            let status = match models.iter().find(|m| m.id == s.model_id) {
                None => Status::Gone,
                Some(m) if !m.content_hash.is_empty() && !s.content_hash.is_empty() && m.content_hash != s.content_hash => {
                    Status::Newer(m.clone())
                }
                Some(_) => Status::Same,
            };
            out.push(Checked { source: s.clone(), status });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::http::fake::Fake;
    use super::super::Tokens;
    use super::*;

    fn src(tone: &str, model: &str, hash: &str) -> Source {
        Source { source: "TONE3000".into(), tone_id: tone.into(), model_id: model.into(), content_hash: hash.into(), ..Default::default() }
    }

    #[test]
    fn compares_models_by_id_and_hash_one_request_per_tone() {
        let f = Fake::default();
        f.push(200, r#"{"data":[{"id":1,"content_hash":"a"},{"id":2,"content_hash":"NEW"}]}"#);
        f.push(404, "{}");
        f.push(500, "{}");
        let tokens = Tokens { access_token: "A".into(), refresh_token: "R".into(), expires_at: super::super::now_secs() + 3600 };
        let mut c = Client::new(&f, "cid", tokens);
        let sources =
            [src("10", "1", "a"), src("10", "2", "old"), src("10", "3", "x"), src("20", "9", "h"), src("30", "4", "h"), src("", "5", "h")];
        let r = check(&mut c, &sources).unwrap();
        let st: Vec<(&str, &Status)> = r.iter().map(|x| (x.source.model_id.as_str(), &x.status)).collect();
        assert_eq!(st.len(), 4, "the tone that failed is skipped, and a note without a tone id");
        assert_eq!(st[0], ("1", &Status::Same));
        assert!(matches!(st[1], ("2", Status::Newer(m)) if m.content_hash == "NEW"));
        assert_eq!(st[2], ("3", &Status::Gone));
        assert_eq!(st[3], ("9", &Status::Gone));
        assert_eq!(f.seen.borrow().len(), 3);
    }
}
