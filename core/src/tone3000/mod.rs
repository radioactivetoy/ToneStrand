//! TONE3000 (tone3000.com) API client: sign in, search NAM captures, download a model.
//!
//! Everything here is plain code with no UI. The network goes through the small [`http::Http`] trait so the tests
//! use a fake. The shapes of the API's answers were read from the public docs and are NOT yet checked against the
//! live service (see `docs/TONE3000.md`): every field is optional, so a changed answer shows up as a missing value,
//! not as a parse failure.
//!
//! Rules from the API terms that this module keeps: only the publishable `client_id` is ever used (never the secret
//! key); a model is downloaded only when the caller asks for it; nothing is cached or prefetched.

pub mod api;
pub mod auth;
pub mod flow;
pub mod http;
pub mod loopback;
pub mod pkce;
pub mod save;
pub mod store;
pub mod updates;

/// The publishable client ID the app ships with (safe to publish: it names the app, it is not a secret). A person can
/// put their own in Settings.
pub const DEFAULT_CLIENT_ID: &str = "t3k_pub_-LTlPeOd9a3axvTCj8VIMzaaHaLaLorp";
/// The API's address.
pub const API_BASE: &str = "https://www.tone3000.com/api/v1";
/// Where a person approves a device code.
pub const ACTIVATE_PAGE: &str = "https://www.tone3000.com/activate";

/// Why a call failed, in words fit to show.
#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// No answer at all (offline, blocked, timed out).
    Offline(String),
    /// Not signed in, or the sign-in ran out and could not be renewed.
    SignedOut,
    /// Not allowed (for example the zip download, which is for approved partners only).
    Forbidden,
    NotFound,
    /// Too many requests; wait this many seconds when the server said.
    RateLimited(Option<u64>),
    /// The server failed (5xx).
    Server(u16),
    /// An answer that could not be used.
    Bad(String),
    /// Something on this computer failed (already worded for the person).
    Local(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Offline(e) => write!(f, "Could not reach TONE3000: {e}"),
            Error::SignedOut => write!(f, "Not signed in to TONE3000."),
            Error::Forbidden => write!(f, "TONE3000 does not allow this."),
            Error::NotFound => write!(f, "TONE3000 does not have this."),
            Error::RateLimited(Some(s)) => write!(f, "TONE3000 asks to wait {s} seconds."),
            Error::RateLimited(None) => write!(f, "TONE3000 asks to wait a little."),
            Error::Server(c) => write!(f, "TONE3000 had a problem (error {c})."),
            Error::Bad(e) => write!(f, "TONE3000 sent something unexpected: {e}"),
            Error::Local(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

/// A sign-in: what the API hands out at the token address.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: String,
    /// Seconds since 1970 when the access token stops working (0: unknown, treated as expired).
    pub expires_at: u64,
}

impl Tokens {
    /// Whether the access token is still good for at least `margin` seconds.
    pub fn fresh(&self, now: u64, margin: u64) -> bool {
        !self.access_token.is_empty() && self.expires_at > now.saturating_add(margin)
    }
}

/// The failure a non-success answer stands for.
pub(crate) fn status_error(r: &http::Response) -> Error {
    match r.status {
        401 => Error::SignedOut,
        403 => Error::Forbidden,
        404 => Error::NotFound,
        429 => Error::RateLimited(r.retry_after),
        s if s >= 500 => Error::Server(s),
        s => Error::Bad(format!("status {s}")),
    }
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Percent-encode for a query string or a form body (RFC 3986 unreserved characters stay).
pub fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The reverse of [`urlencode`] (also `+` as a space, as forms write it). Bad escapes stay as they are.
pub fn urldecode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len()
                && b.get(i + 1).zip(b.get(i + 2)).is_some_and(|(h, l)| h.is_ascii_hexdigit() && l.is_ascii_hexdigit()) =>
            {
                out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap_or(b'?'));
                i += 2;
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urlencode_round_trips() {
        let s = "a b&c=d/é~-_.";
        assert_eq!(urlencode(s), "a%20b%26c%3Dd%2F%C3%A9~-_.");
        assert_eq!(urldecode(&urlencode(s)), s);
        assert_eq!(urldecode("a+b%zz%4"), "a b%zz%4");
    }

    #[test]
    fn tokens_freshness() {
        let t = Tokens { access_token: "a".into(), refresh_token: "r".into(), expires_at: 1000 };
        assert!(t.fresh(900, 60));
        assert!(!t.fresh(950, 60));
        assert!(!Tokens::default().fresh(0, 0));
    }
}
