//! The catalog calls: search, a tone's models, one model's file. Needs a sign-in.
//!
//! The field names come from the public docs and are unchecked against the live API; every field is optional and a
//! few have aliases, so a different name gives an empty value instead of an error. Pin them in `docs/TONE3000.md`
//! after trying the real service.

use std::time::{Duration, Instant};

use serde::{Deserialize, Deserializer};

use super::auth;
use super::http::{Http, Method, Request, Response};
use super::{status_error, urlencode, Error, Tokens, API_BASE};

/// The largest model file read. A NAM capture is well under 1 MB.
pub const MAX_MODEL_BYTES: usize = 32 << 20;
const MAX_JSON_BYTES: usize = 8 << 20;
/// The API allows 100 requests a minute; stay under it.
const MIN_GAP: Duration = Duration::from_millis(700);
/// The most a search page may hold (the API's cap).
pub const SEARCH_PAGE_MAX: u32 = 25;
/// Pages read for "most liked".
const LIKED_PAGES: u32 = 12;

/// A value the API may write as a number or as text: kept as text.
fn text<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(s) => s,
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        _ => String::new(),
    })
}

/// A value the API may send as `null`: the same as missing (the default).
fn nn<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Creator {
    #[serde(deserialize_with = "text")]
    pub id: String,
    #[serde(alias = "name", deserialize_with = "text")]
    pub username: String,
    #[serde(deserialize_with = "text")]
    pub display_name: String,
    #[serde(deserialize_with = "text")]
    pub url: String,
    #[serde(deserialize_with = "nn")]
    pub is_verified: bool,
    #[serde(deserialize_with = "text")]
    pub avatar_url: String,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Tone {
    #[serde(deserialize_with = "text")]
    pub id: String,
    #[serde(alias = "name", deserialize_with = "text")]
    pub title: String,
    #[serde(deserialize_with = "text")]
    pub description: String,
    #[serde(deserialize_with = "text")]
    pub gear: String,
    #[serde(deserialize_with = "text")]
    pub format: String,
    #[serde(deserialize_with = "text")]
    pub license: String,
    /// The tone's page on tone3000.com.
    #[serde(deserialize_with = "text")]
    pub url: String,
    #[serde(deserialize_with = "nn")]
    pub user: Creator,
    #[serde(deserialize_with = "nn")]
    pub makes: Vec<Named>,
    #[serde(deserialize_with = "nn")]
    pub tags: Vec<Named>,
    /// Picture addresses.
    #[serde(deserialize_with = "nn")]
    pub images: Vec<String>,
    /// How many A2 models the tone has (the ones ToneStrand can use).
    #[serde(deserialize_with = "nn")]
    pub a2_models_count: u32,
    #[serde(deserialize_with = "nn")]
    pub downloads_count: u32,
    #[serde(deserialize_with = "nn")]
    pub favorites_count: u32,
    /// This person has favourited it.
    #[serde(deserialize_with = "nn")]
    pub is_favorite: bool,
    /// Model sizes the tone has (`standard`, `lite`, `feather`, `nano`, `custom`).
    #[serde(deserialize_with = "nn")]
    pub sizes: Vec<String>,
    /// Links the creator added (a video, a shop).
    #[serde(deserialize_with = "nn")]
    pub links: Vec<String>,
    /// When it went public (an ISO date and time).
    #[serde(deserialize_with = "text")]
    pub published_at: String,
}

/// A make or a tag.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Named {
    #[serde(deserialize_with = "text")]
    pub id: String,
    #[serde(deserialize_with = "text")]
    pub name: String,
    /// How many tones have it (in the `/makes` and `/tags` lists).
    #[serde(deserialize_with = "nn")]
    pub tones_count: u32,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Model {
    #[serde(deserialize_with = "text")]
    pub id: String,
    #[serde(deserialize_with = "text")]
    pub name: String,
    /// Where the file is (needs the sign-in token).
    #[serde(deserialize_with = "text")]
    pub model_url: String,
    /// `1`, `2` or `custom`.
    #[serde(deserialize_with = "text")]
    pub architecture_version: String,
    #[serde(deserialize_with = "text")]
    pub content_hash: String,
    /// `standard`, `lite`, `feather`, `nano` or `custom`.
    #[serde(deserialize_with = "text")]
    pub size: String,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, bound(deserialize = "T: Deserialize<'de> + Default"))]
pub struct Page<T> {
    #[serde(deserialize_with = "nn")]
    pub data: Vec<T>,
    #[serde(deserialize_with = "nn")]
    pub page: u32,
    #[serde(deserialize_with = "nn")]
    pub page_size: u32,
    #[serde(deserialize_with = "nn")]
    pub total: u32,
    #[serde(deserialize_with = "nn")]
    pub total_pages: u32,
}

/// How long ago, in the short form the TONE3000 site uses: `now`, `5m`, `3h`, `1d`, `2w`, `3mo`, `2y`. An empty text
/// when the date can't be read (`iso` starts with `YYYY-MM-DDTHH:MM:SS`, taken as UTC).
pub fn age_label(iso: &str, now: u64) -> String {
    let n = |a: usize, b: usize| iso.get(a..b).and_then(|t| t.parse::<i64>().ok());
    let (Some(y), Some(mo), Some(d)) = (n(0, 4), n(5, 7), n(8, 10)) else { return String::new() };
    let (h, mi, sec) = (n(11, 13).unwrap_or(0), n(14, 16).unwrap_or(0), n(17, 19).unwrap_or(0));
    // Days since 1970-01-01 (Howard Hinnant's civil-date algorithm).
    let yy = if mo <= 2 { y - 1 } else { y };
    let era = yy.div_euclid(400);
    let yoe = yy - era * 400;
    let doy = (153 * (if mo > 2 { mo - 3 } else { mo + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let then = days * 86400 + h * 3600 + mi * 60 + sec;
    let ago = (now as i64 - then).max(0);
    match ago {
        0..=59 => "now".into(),
        60..=3599 => format!("{}m", ago / 60),
        3600..=86399 => format!("{}h", ago / 3600),
        86400..=604799 => format!("{}d", ago / 86400),
        604800..=2591999 => format!("{}w", ago / 604800),
        2592000..=31535999 => format!("{}mo", ago / 2592000),
        _ => format!("{}y", ago / 31536000),
    }
}

impl Creator {
    /// The name to show: the display name, else the user name.
    pub fn shown(&self) -> &str {
        if self.display_name.is_empty() {
            &self.username
        } else {
            &self.display_name
        }
    }
}

impl Tone {
    /// Whether this is a NAM capture (the only format ToneStrand shows).
    pub fn is_nam(&self) -> bool {
        self.format.eq_ignore_ascii_case("nam")
    }
}

impl Model {
    /// The size the NAM A2 Lite block on the pedal runs.
    pub fn is_lite(&self) -> bool {
        self.size.eq_ignore_ascii_case("lite")
    }

    /// A2 captures have architecture 2 (the API's default when the field is missing).
    pub fn is_a2(&self) -> bool {
        self.architecture_version.is_empty() || self.architecture_version == "2"
    }
}

/// How results are ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    /// The API's own choice: best match for a search, trending without one.
    #[default]
    Auto,
    Trending,
    Newest,
    Oldest,
    MostDownloaded,
    /// Not something the API sorts by: the most downloaded (or best matching, 300) are fetched and ordered by likes here.
    MostLiked,
}

impl Sort {
    pub const ALL: [Sort; 6] = [Sort::Auto, Sort::Trending, Sort::MostDownloaded, Sort::Newest, Sort::Oldest, Sort::MostLiked];

    pub fn label(self) -> &'static str {
        match self {
            Sort::Auto => "Best match",
            Sort::Trending => "Trending",
            Sort::Newest => "Newest",
            Sort::Oldest => "Oldest",
            Sort::MostDownloaded => "Popular",
            Sort::MostLiked => "Most liked (of top 300)",
        }
    }

    fn api(self) -> Option<&'static str> {
        match self {
            Sort::Auto | Sort::MostLiked => None,
            Sort::Trending => Some("trending"),
            Sort::Newest => Some("newest"),
            Sort::Oldest => Some("oldest"),
            Sort::MostDownloaded => Some("downloads-all-time"),
        }
    }
}

/// The gear types a capture can be (the API's `gears` values).
pub const GEARS: [(&str, &str); 7] = [
    ("amp-cab", "Amp + cab"),
    ("amp", "Amp head"),
    ("cab", "Cabinet"),
    ("pedal", "Pedal"),
    ("outboard", "Outboard"),
    ("space", "Spaces"),
    ("experimental", "Experimental"),
];

/// What to look for. Only NAM is ever asked for.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Search {
    pub query: String,
    /// Gear types (`amp`, `pedal`, ...); empty for all.
    pub gears: Vec<String>,
    pub sort: Sort,
    /// Make or model names (matched exactly, any of them); empty for all.
    pub makes: Vec<String>,
    /// Tag names (matched exactly, any of them); empty for all.
    pub tags: Vec<String>,
    /// Creator user names (matched exactly, any of them); empty for all.
    pub creators: Vec<String>,
    /// Only captures with at least one calibrated model.
    pub calibrated: bool,
    /// Only captures by verified creators.
    pub verified: bool,
    /// From 1.
    pub page: u32,
}

impl Search {
    pub fn query_string(&self) -> String {
        let mut q = format!("format=nam&page_size={SEARCH_PAGE_MAX}&page={}", self.page.max(1));
        if !self.query.trim().is_empty() {
            q.push_str(&format!("&query={}", urlencode(self.query.trim())));
        }
        if !self.gears.is_empty() {
            q.push_str(&format!("&gears={}", urlencode(&self.gears.join("_"))));
        }
        if !self.makes.is_empty() {
            q.push_str(&format!("&makes={}", urlencode(&self.makes.join("_"))));
        }
        if !self.tags.is_empty() {
            q.push_str(&format!("&tags={}", urlencode(&self.tags.join("_"))));
        }
        if !self.creators.is_empty() {
            // Comma-separated (not underscores): user names can contain `_` and `-`.
            q.push_str(&format!("&creators={}", urlencode(&self.creators.join(","))));
        }
        if self.calibrated {
            q.push_str("&calibrated=true");
        }
        if self.verified {
            q.push_str("&verified=true");
        }
        if let Some(s) = self.sort.api() {
            q.push_str(&format!("&sort={s}"));
        }
        q
    }
}

/// A picture from TONE3000's own file host (no sign-in needed). Only https addresses of tone3000.com are read.
pub fn fetch_picture(http: &dyn Http, url: &str, max: usize) -> Result<Vec<u8>, Error> {
    let host = host_of(url);
    let ok = plain_address(url) && url.starts_with("https://") && (host == "tone3000.com" || host.ends_with(".tone3000.com"));
    if !ok {
        return Err(Error::Bad("the picture is not on tone3000.com".into()));
    }
    let r = http.send(&Request { method: Method::Get, url: url.to_owned(), bearer: None }, max).map_err(Error::Offline)?;
    if r.status >= 400 {
        return Err(status_error(&r));
    }
    Ok(r.body)
}

/// A signed-in conversation with the API.
pub struct Client<'h> {
    http: &'h dyn Http,
    base: String,
    pub client_id: String,
    pub tokens: Tokens,
    last: Option<Instant>,
    min_gap: Duration,
}

impl<'h> Client<'h> {
    pub fn new(http: &'h dyn Http, client_id: &str, tokens: Tokens) -> Client<'h> {
        Client { http, base: API_BASE.to_owned(), client_id: client_id.to_owned(), tokens, last: None, min_gap: MIN_GAP }
    }

    #[cfg(test)]
    fn for_test(http: &'h dyn Http, tokens: Tokens) -> Client<'h> {
        Client { http, base: "https://x/api/v1".into(), client_id: "cid".into(), tokens, last: None, min_gap: Duration::ZERO }
    }

    fn pace(&mut self) {
        if let Some(t) = self.last {
            let wait = self.min_gap.saturating_sub(t.elapsed());
            if !wait.is_zero() {
                std::thread::sleep(wait);
            }
        }
        self.last = Some(Instant::now());
    }

    fn renew(&mut self) -> Result<(), Error> {
        self.pace();
        self.tokens = auth::refresh(self.http, &self.base, &self.client_id, &self.tokens)?;
        Ok(())
    }

    /// One authorised GET (see `call_with`).
    fn call(&mut self, url: &str, max: usize) -> Result<Response, Error> {
        self.call_with(Method::Get, url, max)
    }

    /// One authorised call. Renews an old token first; on a 401 renews once and tries again.
    fn call_with(&mut self, method: Method, url: &str, max: usize) -> Result<Response, Error> {
        if auth::needs_renewal(&self.tokens) {
            self.renew()?;
        }
        for attempt in 0..2 {
            self.pace();
            let r = self
                .http
                .send(&Request { method: method.clone(), url: url.to_owned(), bearer: Some(self.tokens.access_token.clone()) }, max)
                .map_err(Error::Offline)?;
            if r.status == 401 && attempt == 0 {
                self.renew()?;
                continue;
            }
            if r.status >= 400 {
                return Err(status_error(&r));
            }
            return Ok(r);
        }
        Err(Error::SignedOut)
    }

    fn json<T: for<'de> Deserialize<'de>>(&mut self, path_and_query: &str) -> Result<T, Error> {
        let r = self.call(&format!("{}{}", self.base, path_and_query), MAX_JSON_BYTES)?;
        serde_json::from_slice(&r.body).map_err(|e| Error::Bad(e.to_string()))
    }

    /// Search NAM tones. Tones in another format are dropped even if one slips through.
    pub fn search(&mut self, s: &Search) -> Result<Page<Tone>, Error> {
        let mut p: Page<Tone> = self.json(&format!("/tones/search?{}", s.query_string()))?;
        p.data.retain(Tone::is_nam);
        Ok(p)
    }

    /// The most liked captures among the top 300 the API gives (the API has no sort by likes): pages of the most
    /// downloaded (or of the best matches when there is a search) are read and ordered here. One page of up to 300 (12 requests).
    pub fn search_liked(&mut self, s: &Search) -> Result<Page<Tone>, Error> {
        let mut all: Vec<Tone> = Vec::new();
        for page in 1..=LIKED_PAGES {
            let q = Search { page, sort: if s.query.trim().is_empty() { Sort::MostDownloaded } else { Sort::Auto }, ..s.clone() };
            let p = self.search(&q)?;
            let last = page >= p.total_pages;
            for t in p.data {
                if !all.iter().any(|x| x.id == t.id) {
                    all.push(t);
                }
            }
            if last {
                break;
            }
        }
        all.sort_by(|a, b| b.favorites_count.cmp(&a.favorites_count).then(b.downloads_count.cmp(&a.downloads_count)));
        let n = all.len() as u32;
        Ok(Page { data: all, page: 1, page_size: n, total: n, total_pages: 1 })
    }

    /// The tones this person has favourited (NAM only), newest first as the API gives them.
    pub fn favorited(&mut self, s: &Search) -> Result<Page<Tone>, Error> {
        let mut q = format!("page_size={SEARCH_PAGE_MAX}&page={}", s.page.max(1));
        if !s.query.trim().is_empty() {
            q.push_str(&format!("&query={}", urlencode(s.query.trim())));
        }
        let mut p: Page<Tone> = self.json(&format!("/tones/favorited?{q}"))?;
        p.data.retain(Tone::is_nam);
        for t in &mut p.data {
            t.is_favorite = true;
        }
        Ok(p)
    }

    /// Favourite or unfavourite a tone (both are safe to repeat).
    pub fn set_favorite(&mut self, tone_id: &str, on: bool) -> Result<(), Error> {
        let url = format!("{}/tones/{}/favorite", self.base, urlencode(tone_id));
        self.call_with(if on { Method::Put } else { Method::Delete }, &url, MAX_JSON_BYTES).map(|_| ())
    }

    /// Makes (and models) whose name contains `query`, the most used first.
    pub fn makes(&mut self, query: &str) -> Result<Vec<Named>, Error> {
        let p: Page<Named> = self.json(&format!("/makes?query={}&sort=tones&page_size={SEARCH_PAGE_MAX}", urlencode(query.trim())))?;
        Ok(p.data)
    }

    /// Tags whose name contains `query`, the most used first.
    pub fn tags(&mut self, query: &str) -> Result<Vec<Named>, Error> {
        let p: Page<Named> = self.json(&format!("/tags?query={}&sort=tones&page_size={SEARCH_PAGE_MAX}", urlencode(query.trim())))?;
        Ok(p.data)
    }

    /// The models of one tone (A2 only).
    pub fn models(&mut self, tone_id: &str) -> Result<Vec<Model>, Error> {
        let p: Page<Model> = self.json(&format!("/models?tone_id={}&page_size=300", urlencode(tone_id)))?;
        Ok(p.data.into_iter().filter(Model::is_a2).collect())
    }

    /// One model's file. Call this only when the person asked for the download. A redirect (to file storage) is
    /// followed up to 3 times, and the token goes only to the API's own host.
    pub fn download(&mut self, m: &Model) -> Result<Vec<u8>, Error> {
        if m.model_url.is_empty() {
            return Err(Error::Bad("the model has no address".into()));
        }
        if auth::needs_renewal(&self.tokens) {
            self.renew()?;
        }
        let api_host = host_of(&self.base);
        let mut url = m.model_url.clone();
        let mut renewed = false;
        for _ in 0..4 {
            if !plain_address(&url) {
                return Err(Error::Bad("the file address is not a plain address".into()));
            }
            if !url.starts_with("https://") && !is_loopback_http(&url) {
                return Err(Error::Bad("the file address is not https".into()));
            }
            self.pace();
            let bearer = (host_of(&url) == api_host).then(|| self.tokens.access_token.clone());
            let r = self.http.send(&Request { method: Method::Get, url: url.clone(), bearer }, MAX_MODEL_BYTES).map_err(Error::Offline)?;
            match r.status {
                301 | 302 | 303 | 307 | 308 => match r.location {
                    Some(l) => url = resolve(&url, &l),
                    None => return Err(Error::Bad("a redirect with no place to go".into())),
                },
                401 if !renewed => {
                    renewed = true;
                    self.renew()?;
                }
                s if s >= 400 => return Err(status_error(&r)),
                _ => return Ok(r.body),
            }
        }
        Err(Error::Bad("too many redirects".into()))
    }
}

/// An address with no backslash, space or control character. The HTTP library reads a backslash as a slash, so
/// `https://evil.example\@tone3000.com/` goes to evil.example although a plain reading says tone3000.com.
fn plain_address(url: &str) -> bool {
    !url.chars().any(|c| c == '\\' || c == ' ' || c.is_control())
}

/// The host (and port, when given) of an address, lower case. Anything before an `@` is a login, not the host, so
/// `https://api.example@evil.example/` is `evil.example`.
fn host_of(url: &str) -> String {
    let authority = url.split("://").nth(1).unwrap_or("").split(['/', '\\', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("").to_ascii_lowercase();
    // The port a scheme implies is the same address as no port.
    let scheme = url.split("://").next().unwrap_or("").to_ascii_lowercase();
    match (scheme.as_str(), host.strip_suffix(":443"), host.strip_suffix(":80")) {
        ("https", Some(h), _) | ("http", _, Some(h)) => h.to_owned(),
        _ => host,
    }
}

/// A plain-http address whose host is exactly the loopback address (the tests' local server). A host that only
/// begins with those digits, like `127.0.0.1.evil.example`, is not.
fn is_loopback_http(url: &str) -> bool {
    if !url.to_ascii_lowercase().starts_with("http://") {
        return false;
    }
    let host = host_of(url);
    let name = host.split(':').next().unwrap_or("");
    name == "127.0.0.1" && host.split(':').nth(1).is_none_or(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// A redirect target that may be relative: a full address, `//host/path`, `/path` or `path` (beside the page it
/// came from).
fn resolve(from: &str, loc: &str) -> String {
    let scheme = from.split("://").next().unwrap_or("https");
    let rest = from.split("://").nth(1).unwrap_or("");
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if loc.contains("://") {
        loc.to_owned()
    } else if let Some(r) = loc.strip_prefix("//") {
        format!("{scheme}://{r}")
    } else if loc.starts_with('/') {
        format!("{scheme}://{authority}{loc}")
    } else {
        let path = rest[authority.len()..].split(['?', '#']).next().unwrap_or("");
        let dir = &path[..path.rfind('/').map_or(0, |i| i + 1)];
        let dir = if dir.is_empty() { "/" } else { dir };
        format!("{scheme}://{authority}{dir}{loc}")
    }
}

#[cfg(test)]
mod tests {
    use super::super::http::fake::Fake;
    use super::*;

    fn good() -> Tokens {
        Tokens { access_token: "A".into(), refresh_token: "R".into(), expires_at: super::super::now_secs() + 3600 }
    }

    #[test]
    fn search_query_is_nam_only_and_encoded() {
        let q = Search { query: " tweed & co ".into(), gears: vec!["amp".into(), "pedal".into()], page: 0, ..Default::default() }
            .query_string();
        assert_eq!(q, "format=nam&page_size=25&page=1&query=tweed%20%26%20co&gears=amp_pedal");
        let q = Search { sort: Sort::MostDownloaded, page: 2, ..Default::default() }.query_string();
        assert_eq!(q, "format=nam&page_size=25&page=2&sort=downloads-all-time");
    }

    #[test]
    fn search_parses_loosely_and_drops_other_formats() {
        let f = Fake::default();
        f.push(
            200,
            r#"{"data":[
              {"id":12,"title":"Tweed","gear":"amp","format":"nam","license":"cc-by","url":"https://www.tone3000.com/tones/tweed-12",
               "user":{"id":3,"username":"jo"},"unknown":[1]},
              {"id":"13","name":"An IR","format":"ir"},
              {"id":14,"format":"nam"}],
             "page":1,"page_size":25,"total":3,"total_pages":1}"#,
        );
        let mut c = Client::for_test(&f, good());
        let p = c.search(&Search { page: 1, ..Default::default() }).unwrap();
        assert_eq!(p.data.len(), 2);
        assert_eq!((p.data[0].id.as_str(), p.data[0].title.as_str(), p.data[0].user.username.as_str()), ("12", "Tweed", "jo"));
        assert_eq!(p.data[0].license, "cc-by");
        assert_eq!(p.data[1].title, "");
        assert_eq!(p.total_pages, 1);
        let seen = f.seen.borrow();
        assert_eq!(seen[0].bearer.as_deref(), Some("A"));
        assert!(seen[0].url.starts_with("https://x/api/v1/tones/search?format=nam"));
    }

    /// One tone as `GET /tones/trending` really answered on 2026-12-17 (description and tags cut down).
    #[test]
    fn parses_a_real_tone() {
        let j = r#"{"id":121614,"user_id":"c5b7","title":"Marshall Silver Jubilee 2555 1987 - Drive","description":"d",
          "images":["https://assets.tone3000.com/a.jpg"],"is_public":true,"links":["https://x"],"license":"t3k",
          "models_count":1,"sizes":null,"a1_models_count":0,"a2_models_count":1,"custom_models_count":0,"irs_count":0,
          "makes":[{"id":119647,"name":"Marshall"}],"tags":[{"id":103,"name":"nam"}],
          "user":{"id":"c5b7","username":"amalgamaudio","avatar_url":"https://a","display_name":"AmalgamAudio","is_verified":true,"url":"https://www.tone3000.com/amalgamaudio"},
          "is_favorite":false,"url":"https://www.tone3000.com/tones/marshall-121614","format":"nam","gear":"amp-cab"}"#;
        let t: Tone = serde_json::from_str(j).unwrap();
        assert_eq!((t.id.as_str(), t.gear.as_str(), t.license.as_str(), t.a2_models_count), ("121614", "amp-cab", "t3k", 1));
        assert!(t.is_nam());
        assert_eq!(t.images, ["https://assets.tone3000.com/a.jpg"]);
        assert_eq!((t.makes[0].name.as_str(), t.tags[0].name.as_str()), ("Marshall", "nam"));
        assert_eq!(t.user.shown(), "AmalgamAudio");
        assert_eq!(t.user.url, "https://www.tone3000.com/amalgamaudio");
    }

    /// Real search answers carry `null` for lists and numbers (Nestor's "soldano" search failed on one).
    #[test]
    fn null_means_empty() {
        let f = Fake::default();
        f.push(
            200,
            r#"{"data":[{"id":1,"title":"A","format":"nam","images":null,"makes":null,"tags":null,"user":null,"a2_models_count":null,
                          "description":null,"license":null,"gear":null,"url":null}],
                 "page":null,"page_size":25,"total":null,"total_pages":null}"#,
        );
        let p = Client::for_test(&f, good()).search(&Search::default()).unwrap();
        assert_eq!(p.data.len(), 1);
        assert!(p.data[0].images.is_empty() && p.data[0].makes.is_empty() && p.data[0].tags.is_empty());
        assert_eq!(p.data[0].user.shown(), "");
        let f = Fake::default();
        f.push(200, r#"{"data":null}"#);
        assert!(Client::for_test(&f, good()).search(&Search::default()).unwrap().data.is_empty());
    }

    #[test]
    fn models_keep_architecture_2_only() {
        let f = Fake::default();
        f.push(
            200,
            r#"{"data":[{"id":1,"model_url":"https://x/m/1","architecture_version":2,"content_hash":"h","size":"lite"},
                         {"id":2,"model_url":"https://x/m/2","architecture_version":"1"},
                         {"id":3,"model_url":"https://x/m/3"}]}"#,
        );
        let ids: Vec<String> = Client::for_test(&f, good()).models("t 1").unwrap().into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["1", "3"]);
        assert!(f.seen.borrow()[0].url.ends_with("/models?tone_id=t%201&page_size=300"));
    }

    #[test]
    fn an_old_token_is_renewed_first_and_a_401_once() {
        let f = Fake::default();
        f.push(200, r#"{"access_token":"A2","expires_in":3600}"#); // renew before the call
        f.push(401, "{}"); // the call is refused anyway
        f.push(200, r#"{"access_token":"A3","expires_in":3600}"#); // renew again
        f.push(200, r#"{"data":[]}"#);
        let old = Tokens { access_token: "A".into(), refresh_token: "R".into(), expires_at: 5 };
        let mut c = Client::for_test(&f, old);
        assert!(c.search(&Search::default()).unwrap().data.is_empty());
        assert_eq!(c.tokens.access_token, "A3");
        let seen = f.seen.borrow();
        assert_eq!(seen.len(), 4);
        assert_eq!(seen[3].bearer.as_deref(), Some("A3"));
    }

    #[test]
    fn a_second_401_is_signed_out() {
        let f = Fake::default();
        f.push(401, "{}");
        f.push(200, r#"{"access_token":"A2","expires_in":3600}"#);
        f.push(401, "{}");
        assert_eq!(Client::for_test(&f, good()).search(&Search::default()), Err(Error::SignedOut));
    }

    #[test]
    fn errors_map_to_words() {
        for (code, want) in [(403, Error::Forbidden), (404, Error::NotFound), (503, Error::Server(503))] {
            let f = Fake::default();
            f.push(code, "{}");
            assert_eq!(Client::for_test(&f, good()).models("1").unwrap_err(), want);
        }
        let f = Fake::default();
        f.push_resp(Response { status: 429, retry_after: Some(7), ..Default::default() });
        assert_eq!(Client::for_test(&f, good()).models("1").unwrap_err(), Error::RateLimited(Some(7)));
        let f = Fake::default();
        f.push(200, "not json");
        assert!(matches!(Client::for_test(&f, good()).models("1"), Err(Error::Bad(_))));
        let f = Fake::default();
        assert!(matches!(Client::for_test(&f, good()).models("1"), Err(Error::Offline(_))));
    }

    #[test]
    fn download_sends_the_token_only_to_the_api_host() {
        let f = Fake::default();
        f.push_resp(Response { status: 302, location: Some("https://files.example/abc".into()), ..Default::default() });
        f.push(200, "{\"version\":\"0.5\"}");
        let m = Model { model_url: "https://x/api/v1/models/1/file".into(), ..Default::default() };
        let body = Client::for_test(&f, good()).download(&m).unwrap();
        assert_eq!(body, b"{\"version\":\"0.5\"}");
        let seen = f.seen.borrow();
        assert_eq!(seen[0].bearer.as_deref(), Some("A"));
        assert_eq!(seen[1].url, "https://files.example/abc");
        assert_eq!(seen[1].bearer, None);
    }

    #[test]
    fn download_refuses_plain_http_empty_and_loops() {
        let f = Fake::default();
        let mut c = Client::for_test(&f, good());
        assert!(matches!(c.download(&Model::default()), Err(Error::Bad(_))));
        assert!(matches!(c.download(&Model { model_url: "http://evil.example/x".into(), ..Default::default() }), Err(Error::Bad(_))));
        assert!(f.seen.borrow().is_empty());
        // A backslash would send the sign-in token to another host than the one that was checked.
        let tricky = Model { model_url: "https://evil.example\\@x/a".into(), ..Default::default() };
        assert!(matches!(c.download(&tricky), Err(Error::Bad(_))));
        f.push_resp(Response { status: 302, location: Some("https://evil.example\\@x/b".into()), ..Default::default() });
        assert!(matches!(c.download(&Model { model_url: "https://x/a".into(), ..Default::default() }), Err(Error::Bad(_))));
        assert_eq!(f.seen.borrow().len(), 1, "only the first, plain address was asked for");
        f.seen.borrow_mut().clear();
        for _ in 0..5 {
            f.push_resp(Response { status: 302, location: Some("https://x/again".into()), ..Default::default() });
        }
        assert!(
            matches!(c.download(&Model { model_url: "https://x/a".into(), ..Default::default() }), Err(Error::Bad(e)) if e.contains("redirects"))
        );
    }

    #[test]
    fn ages_are_short() {
        // 2026-12-17T12:00:00Z
        let now = 1_797_508_800;
        assert_eq!(super::age_label("2026-12-17T11:59:30+00:00", now), "now");
        assert_eq!(super::age_label("2026-12-17T11:15:00.5+00:00", now), "45m");
        assert_eq!(super::age_label("2026-12-17T07:00:00Z", now), "5h");
        assert_eq!(super::age_label("2026-12-16T12:00:00Z", now), "1d");
        assert_eq!(super::age_label("2026-12-03T12:00:00Z", now), "2w");
        assert_eq!(super::age_label("2026-09-17T12:00:00Z", now), "3mo");
        assert_eq!(super::age_label("2024-12-17T12:00:00Z", now), "2y");
        assert_eq!(super::age_label("", now), "");
        assert_eq!(super::age_label("2027-01-01T00:00:00Z", now), "now");
    }

    #[test]
    fn most_liked_orders_the_top_pages_by_likes() {
        let f = Fake::default();
        f.push(200, r#"{"data":[{"id":1,"format":"nam","favorites_count":5},{"id":2,"format":"nam","favorites_count":50}],"page":1,"total_pages":2}"#);
        f.push(200, r#"{"data":[{"id":2,"format":"nam","favorites_count":50},{"id":3,"format":"nam","favorites_count":9}],"page":2,"total_pages":2}"#);
        let p = Client::for_test(&f, good()).search_liked(&Search::default()).unwrap();
        let ids: Vec<&str> = p.data.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["2", "3", "1"], "ordered by likes, a repeat dropped");
        assert_eq!((p.total, p.total_pages, f.seen.borrow().len()), (3, 1, 2), "stops after the last page");
        let seen = f.seen.borrow();
        assert!(seen[0].url.contains("sort=downloads-all-time") && seen[1].url.contains("page=2"));
    }

    #[test]
    fn creator_calibrated_and_verified_filters() {
        let q =
            Search { creators: vec!["amalgam_audio".into(), "tone-3000".into()], calibrated: true, verified: true, ..Default::default() }
                .query_string();
        assert!(q.contains("&creators=amalgam_audio%2Ctone-3000") || q.contains("&creators=amalgam_audio,tone-3000"), "{q}");
        assert!(q.contains("&calibrated=true") && q.contains("&verified=true"), "{q}");
        assert!(!Search::default().query_string().contains("creators"), "off by default");
    }

    #[test]
    fn filters_and_favourites() {
        let q = Search { makes: vec!["Fender Twin Reverb".into(), "Vox AC30".into()], tags: vec!["clean".into()], ..Default::default() }
            .query_string();
        assert!(q.ends_with("&makes=Fender%20Twin%20Reverb_Vox%20AC30&tags=clean"), "{q}");
        let f = Fake::default();
        f.push(200, r#"{"data":[{"id":1,"format":"nam","is_favorite":null},{"id":2,"format":"ir"}],"page":1,"total_pages":1}"#);
        f.push(200, "{}");
        f.push_resp(Response { status: 204, ..Default::default() });
        f.push(200, r#"{"data":[{"id":5,"name":"Fender Twin Reverb","tones_count":12,"url":"u"}]}"#);
        f.push(200, r#"{"data":[{"id":6,"name":"clean","tones_count":null}]}"#);
        let mut c = Client::for_test(&f, good());
        let p = c.favorited(&Search { query: "tw".into(), page: 2, ..Default::default() }).unwrap();
        assert_eq!(p.data.len(), 1);
        assert!(p.data[0].is_favorite, "everything in the favourites list is one");
        c.set_favorite("7", true).unwrap();
        c.set_favorite("7", false).unwrap();
        assert_eq!(c.makes("twin").unwrap()[0].tones_count, 12);
        assert_eq!(c.tags("cle").unwrap()[0].name, "clean");
        let seen = f.seen.borrow();
        assert!(seen[0].url.ends_with("/tones/favorited?page_size=25&page=2&query=tw"));
        assert_eq!((seen[1].method.clone(), seen[1].url.as_str()), (Method::Put, "https://x/api/v1/tones/7/favorite"));
        assert_eq!(seen[2].method, Method::Delete);
        assert!(seen[3].url.ends_with("/makes?query=twin&sort=tones&page_size=25"));
        assert!(seen[4].url.ends_with("/tags?query=cle&sort=tones&page_size=25"));
    }

    #[test]
    fn pictures_only_from_tone3000() {
        let f = Fake::default();
        f.push(200, "IMG");
        assert_eq!(fetch_picture(&f, "https://assets.tone3000.com/a.jpg", 100).unwrap(), b"IMG");
        assert_eq!(f.seen.borrow()[0].bearer, None);
        for bad in ["http://assets.tone3000.com/a.jpg", "https://evil.example/a.jpg", "https://tone3000.com.evil.example/a.jpg"] {
            assert!(matches!(fetch_picture(&f, bad, 100), Err(Error::Bad(_))), "{bad}");
        }
        assert_eq!(f.seen.borrow().len(), 1);
    }

    #[test]
    fn relative_redirects_resolve() {
        assert_eq!(resolve("https://a.b/x/y", "/z"), "https://a.b/z");
        assert_eq!(resolve("https://a.b/x", "https://c.d/e"), "https://c.d/e");
        assert_eq!(resolve("https://a.b/x/y", "//c.d/e"), "https://c.d/e");
        assert_eq!(resolve("https://u@a.b:8/x/y?q=1", "z"), "https://u@a.b:8/x/z");
        assert_eq!(resolve("https://a.b", "z"), "https://a.b/z");
        assert_eq!(resolve("https://a.b/x/y/", "z?k=2"), "https://a.b/x/y/z?k=2");
        assert_eq!(host_of("https://A.b:8/x?q"), "a.b:8");
        assert_eq!(host_of("https://x@evil.example/p"), "evil.example");
        assert_eq!(host_of("https://a.b#frag@c.d"), "a.b");
        assert_eq!(host_of("https://a.b:443/x"), "a.b");
        assert_eq!(host_of("http://a.b:80/x"), "a.b");
        assert_eq!(host_of("https://a.b:80/x"), "a.b:80");
        // A backslash ends the host for the HTTP library (it reads it as a slash), so what follows is no login.
        assert_eq!(host_of("https://evil.example\\@api.tone3000.com/x"), "evil.example");
        assert_eq!(host_of("https://tone3000.com\\.evil.example/x"), "tone3000.com");
    }

    #[test]
    fn a_picture_address_with_a_backslash_is_refused() {
        let f = Fake::default();
        for url in ["https://evil.example\\@tone3000.com/p.png", "https://tone3000.com\\@evil.example/p.png", "https://tone3000.com/p .png"]
        {
            assert!(matches!(fetch_picture(&f, url, 10), Err(Error::Bad(_))), "{url}");
        }
        assert!(f.seen.borrow().is_empty(), "nothing was fetched");
    }

    #[test]
    fn only_the_real_loopback_address_may_use_http() {
        assert!(is_loopback_http("http://127.0.0.1/x"));
        assert!(is_loopback_http("http://127.0.0.1:5000/x?q"));
        assert!(!is_loopback_http("http://127.0.0.1.evil.example/x"));
        assert!(!is_loopback_http("http://127.0.0.1@evil.example/x"));
        assert!(!is_loopback_http("http://127.0.0.1:x/x"));
        assert!(!is_loopback_http("https://127.0.0.1/x"));
        assert!(!is_loopback_http("http://evil.example/x"));
    }
}
