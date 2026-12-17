//! The two ways to sign in (loopback PKCE, device code) and renewing a sign-in.

use super::http::{Http, Method, Request, Response};
use super::{now_secs, status_error, urlencode, Error, Tokens};

/// Renew this long before the access token runs out.
const RENEW_MARGIN: u64 = 60;

#[derive(Debug, Clone, PartialEq, serde::Deserialize, Default)]
#[serde(default)]
struct TokenAnswer {
    access_token: String,
    refresh_token: String,
    expires_in: u64,
    error: Option<String>,
    error_description: Option<String>,
}

fn post_form(http: &dyn Http, url: String, fields: Vec<(String, String)>) -> Result<Response, Error> {
    http.send(&Request { method: Method::PostForm(fields), url, bearer: None }, 1 << 20).map_err(Error::Offline)
}

fn form(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
}

fn tokens_from(r: &Response, now: u64, old_refresh: &str) -> Result<Tokens, Error> {
    if r.status >= 400 {
        return Err(match r.status {
            400 | 401 => Error::SignedOut,
            _ => status_error(r),
        });
    }
    let a: TokenAnswer = serde_json::from_slice(&r.body).map_err(|e| Error::Bad(e.to_string()))?;
    if a.access_token.is_empty() {
        return Err(Error::Bad(a.error_description.or(a.error).unwrap_or_else(|| "no access token".into())));
    }
    Ok(Tokens {
        access_token: a.access_token,
        // A renewal may leave the refresh token out: keep the one we had.
        refresh_token: if a.refresh_token.is_empty() { old_refresh.to_owned() } else { a.refresh_token },
        expires_at: now + a.expires_in.max(1),
    })
}

/// Trade the code that came back to the loopback address for tokens.
pub fn exchange_code(
    http: &dyn Http,
    base: &str,
    client_id: &str,
    code: &str,
    verifier: &str,
    redirect_uri: &str,
) -> Result<Tokens, Error> {
    let r = post_form(
        http,
        format!("{base}/oauth/token"),
        form(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("code_verifier", verifier),
            ("client_id", client_id),
            ("redirect_uri", redirect_uri),
        ]),
    )?;
    tokens_from(&r, now_secs(), "")
}

/// Get a new access token. `SignedOut` means the refresh token is no good any more: sign in again.
pub fn refresh(http: &dyn Http, base: &str, client_id: &str, t: &Tokens) -> Result<Tokens, Error> {
    if t.refresh_token.is_empty() {
        return Err(Error::SignedOut);
    }
    let r = post_form(
        http,
        format!("{base}/oauth/token"),
        form(&[("grant_type", "refresh_token"), ("refresh_token", &t.refresh_token), ("client_id", client_id)]),
    )?;
    tokens_from(&r, now_secs(), &t.refresh_token)
}

/// Whether these tokens need renewing before the next call.
pub fn needs_renewal(t: &Tokens) -> bool {
    !t.fresh(now_secs(), RENEW_MARGIN)
}

/// What the device flow gives to show the person.
#[derive(Debug, Clone, PartialEq, serde::Deserialize, Default)]
#[serde(default)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: Option<String>,
    pub expires_in: u64,
    /// Seconds between polls (RFC 8628: 5 when the server says nothing).
    pub interval: u64,
}

pub fn device_start(http: &dyn Http, base: &str, client_id: &str) -> Result<DeviceCode, Error> {
    let r = post_form(http, format!("{base}/oauth/device_authorization"), form(&[("client_id", client_id)]))?;
    if r.status >= 400 {
        return Err(status_error(&r));
    }
    let mut d: DeviceCode = serde_json::from_slice(&r.body).map_err(|e| Error::Bad(e.to_string()))?;
    if d.device_code.is_empty() || d.user_code.is_empty() {
        return Err(Error::Bad("no device code".into()));
    }
    if d.verification_uri.is_empty() {
        d.verification_uri = super::ACTIVATE_PAGE.to_owned();
    }
    if d.interval == 0 {
        d.interval = 5;
    }
    Ok(d)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Poll {
    /// Not approved yet: ask again after the interval.
    Pending,
    /// Ask less often: add 5 seconds to the interval (RFC 8628).
    SlowDown,
    Done(Tokens),
    /// The person said no.
    Denied,
    /// The code ran out: start again.
    Expired,
}

pub fn device_poll(http: &dyn Http, base: &str, client_id: &str, device_code: &str) -> Result<Poll, Error> {
    let r = post_form(
        http,
        format!("{base}/oauth/token"),
        form(&[("grant_type", "urn:ietf:params:oauth:grant-type:device_code"), ("device_code", device_code), ("client_id", client_id)]),
    )?;
    if r.status == 429 {
        return Ok(Poll::SlowDown);
    }
    if r.status >= 400 {
        let a: TokenAnswer = serde_json::from_slice(&r.body).unwrap_or_default();
        return match a.error.as_deref() {
            Some("authorization_pending") => Ok(Poll::Pending),
            Some("slow_down") => Ok(Poll::SlowDown),
            Some("access_denied") => Ok(Poll::Denied),
            Some("expired_token") => Ok(Poll::Expired),
            _ => Err(status_error(&r)),
        };
    }
    tokens_from(&r, now_secs(), "").map(Poll::Done)
}

/// A query string made of these pairs (for tests and the sign-in address).
#[allow(dead_code)]
pub(crate) fn query(pairs: &[(&str, &str)]) -> String {
    pairs.iter().map(|(k, v)| format!("{}={}", urlencode(k), urlencode(v))).collect::<Vec<_>>().join("&")
}

#[cfg(test)]
mod tests {
    use super::super::http::fake::Fake;
    use super::*;

    const B: &str = "https://x/api/v1";

    fn field<'a>(req: &'a Request, k: &str) -> Option<&'a str> {
        match &req.method {
            Method::PostForm(f) => f.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str()),
            _ => None,
        }
    }

    #[test]
    fn exchange_sends_the_verifier_and_reads_tokens() {
        let f = Fake::default();
        f.push(200, r#"{"access_token":"A","refresh_token":"R","expires_in":3600}"#);
        let t = exchange_code(&f, B, "cid", "CODE", "VER", "http://127.0.0.1:1/callback").unwrap();
        assert_eq!((t.access_token.as_str(), t.refresh_token.as_str()), ("A", "R"));
        assert!(t.expires_at > now_secs() + 3500);
        let seen = f.seen.borrow();
        assert_eq!(seen[0].url, "https://x/api/v1/oauth/token");
        assert_eq!(field(&seen[0], "code_verifier"), Some("VER"));
        assert_eq!(field(&seen[0], "grant_type"), Some("authorization_code"));
        assert!(seen[0].bearer.is_none());
    }

    #[test]
    fn refresh_keeps_the_old_refresh_token_when_none_comes_back() {
        let f = Fake::default();
        f.push(200, r#"{"access_token":"A2","expires_in":60}"#);
        let old = Tokens { access_token: "A".into(), refresh_token: "R".into(), expires_at: 1 };
        let t = refresh(&f, B, "cid", &old).unwrap();
        assert_eq!((t.access_token.as_str(), t.refresh_token.as_str()), ("A2", "R"));
        assert_eq!(field(&f.seen.borrow()[0], "refresh_token"), Some("R"));
    }

    #[test]
    fn refresh_rejected_means_signed_out_and_no_token_means_no_call() {
        let f = Fake::default();
        f.push(400, r#"{"error":"invalid_grant"}"#);
        let old = Tokens { access_token: "A".into(), refresh_token: "R".into(), expires_at: 1 };
        assert_eq!(refresh(&f, B, "c", &old), Err(Error::SignedOut));
        assert_eq!(refresh(&f, B, "c", &Tokens::default()), Err(Error::SignedOut));
        assert_eq!(f.seen.borrow().len(), 1);
    }

    #[test]
    fn offline_is_reported() {
        let f = Fake::default();
        assert!(matches!(refresh(&f, B, "c", &Tokens { refresh_token: "R".into(), ..Default::default() }), Err(Error::Offline(_))));
    }

    #[test]
    fn device_flow_steps() {
        let f = Fake::default();
        f.push(
            200,
            r#"{"device_code":"D","user_code":"ABCD-1234","verification_uri":"https://www.tone3000.com/activate","expires_in":600}"#,
        );
        let d = device_start(&f, B, "cid").unwrap();
        assert_eq!((d.user_code.as_str(), d.interval), ("ABCD-1234", 5));
        f.push(400, r#"{"error":"authorization_pending"}"#);
        f.push(400, r#"{"error":"slow_down"}"#);
        f.push(400, r#"{"error":"access_denied"}"#);
        f.push(400, r#"{"error":"expired_token"}"#);
        f.push(200, r#"{"access_token":"A","refresh_token":"R","expires_in":10}"#);
        assert_eq!(device_poll(&f, B, "cid", "D").unwrap(), Poll::Pending);
        assert_eq!(device_poll(&f, B, "cid", "D").unwrap(), Poll::SlowDown);
        assert_eq!(device_poll(&f, B, "cid", "D").unwrap(), Poll::Denied);
        assert_eq!(device_poll(&f, B, "cid", "D").unwrap(), Poll::Expired);
        assert!(matches!(device_poll(&f, B, "cid", "D").unwrap(), Poll::Done(t) if t.access_token == "A"));
        let seen = f.seen.borrow();
        assert_eq!(field(&seen[1], "grant_type"), Some("urn:ietf:params:oauth:grant-type:device_code"));
        assert_eq!(field(&seen[1], "device_code"), Some("D"));
    }

    #[test]
    fn device_start_needs_codes() {
        let f = Fake::default();
        f.push(200, "{}");
        assert!(matches!(device_start(&f, B, "c"), Err(Error::Bad(_))));
    }

    #[test]
    fn query_encodes() {
        assert_eq!(query(&[("a b", "c&d")]), "a%20b=c%26d");
    }
}
