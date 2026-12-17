//! The two complete sign-ins, each meant to run on a background thread. They ask for no screen: what the person must
//! see or do goes out through the callbacks, and `stop` says when the person gave up.

use std::time::Duration;

use super::auth::{self, DeviceCode, Poll};
use super::http::Http;
use super::loopback::{Callback, Loopback};
use super::pkce::{self, Attempt};
use super::Tokens;

/// How long the person has to finish in the browser.
pub const BROWSER_WAIT: Duration = Duration::from_secs(300);

/// Sign in through the browser: `open` is given the sign-in address to open, and the answer comes back to a
/// listener on 127.0.0.1.
pub fn sign_in_browser(
    http: &dyn Http,
    base: &str,
    client_id: &str,
    open: &dyn Fn(&str),
    stop: &dyn Fn() -> bool,
    wait: Duration,
) -> Result<Tokens, String> {
    let lb = Loopback::bind()?;
    let attempt = Attempt::new()?;
    let redirect = lb.redirect_uri();
    open(&pkce::authorize_url(base, client_id, &redirect, &attempt, None));
    match lb.wait(wait, stop)? {
        Callback::Failed(e) => Err(format!("TONE3000 did not sign you in ({e})")),
        Callback::Code { code, state } => {
            if state != attempt.state {
                return Err("the sign-in answer was not for this attempt, so it was ignored".into());
            }
            auth::exchange_code(http, base, client_id, &code, &attempt.verifier, &redirect).map_err(|e| e.to_string())
        }
    }
}

/// Sign in with a code the person types at tone3000.com/activate. `show` gets the code to display; `sleep` waits
/// between asks (and should return early when `stop` turns true).
pub fn sign_in_device(
    http: &dyn Http,
    base: &str,
    client_id: &str,
    show: &dyn Fn(&DeviceCode),
    stop: &dyn Fn() -> bool,
    sleep: &dyn Fn(Duration),
) -> Result<Tokens, String> {
    let d = auth::device_start(http, base, client_id).map_err(|e| e.to_string())?;
    show(&d);
    let mut every = d.interval.max(1);
    let mut waited = 0u64;
    loop {
        sleep(Duration::from_secs(every));
        if stop() {
            return Err("cancelled".into());
        }
        waited += every;
        match auth::device_poll(http, base, client_id, &d.device_code).map_err(|e| e.to_string())? {
            Poll::Pending => {}
            Poll::SlowDown => every += 5,
            Poll::Done(t) => return Ok(t),
            Poll::Denied => return Err("you said no at TONE3000".into()),
            Poll::Expired => return Err("the code ran out; try again".into()),
        }
        if d.expires_in > 0 && waited > d.expires_in {
            return Err("the code ran out; try again".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::http::fake::Fake;
    use super::*;
    use std::io::{Read, Write};

    const B: &str = "https://x/api/v1";

    fn param(url: &str, k: &str) -> String {
        let q = url.split_once('?').unwrap().1;
        q.split('&').filter_map(|p| p.split_once('=')).find(|(a, _)| *a == k).map(|(_, v)| super::super::urldecode(v)).unwrap()
    }

    /// Play the browser: follow the sign-in address and hit the redirect with `state` (or another).
    fn browser(url: &str, state: Option<&str>) {
        let redirect = param(url, "redirect_uri");
        let state = state.map(str::to_owned).unwrap_or_else(|| param(url, "state"));
        let port: u16 = redirect.split(':').nth(2).unwrap().split('/').next().unwrap().parse().unwrap();
        std::thread::spawn(move || {
            let mut c = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            write!(c, "GET /callback?code=THECODE&state={state} HTTP/1.1\r\n\r\n").unwrap();
            let mut s = String::new();
            let _ = c.read_to_string(&mut s);
        });
    }

    #[test]
    fn browser_sign_in_end_to_end() {
        let f = Fake::default();
        f.push(200, r#"{"access_token":"A","refresh_token":"R","expires_in":3600}"#);
        let t = sign_in_browser(&f, B, "cid", &|u| browser(u, None), &|| false, Duration::from_secs(10)).unwrap();
        assert_eq!(t.access_token, "A");
        let seen = f.seen.borrow();
        match &seen[0].method {
            super::super::http::Method::PostForm(p) => assert!(p.contains(&("code".into(), "THECODE".into()))),
            m => panic!("{m:?}"),
        }
    }

    #[test]
    fn browser_sign_in_ignores_a_wrong_state() {
        let f = Fake::default();
        let e = sign_in_browser(&f, B, "cid", &|u| browser(u, Some("other")), &|| false, Duration::from_secs(10)).unwrap_err();
        assert!(e.contains("not for this attempt"));
        assert!(f.seen.borrow().is_empty());
    }

    #[test]
    fn device_sign_in_waits_then_succeeds() {
        let f = Fake::default();
        f.push(200, r#"{"device_code":"D","user_code":"AAAA-BBBB","expires_in":600,"interval":5}"#);
        f.push(400, r#"{"error":"authorization_pending"}"#);
        f.push(400, r#"{"error":"slow_down"}"#);
        f.push(200, r#"{"access_token":"A","refresh_token":"R","expires_in":60}"#);
        let shown = std::cell::RefCell::new(String::new());
        let slept = std::cell::RefCell::new(Vec::new());
        let t = sign_in_device(&f, B, "cid", &|d| *shown.borrow_mut() = d.user_code.clone(), &|| false, &|d| {
            slept.borrow_mut().push(d.as_secs())
        })
        .unwrap();
        assert_eq!((t.access_token.as_str(), shown.borrow().as_str()), ("A", "AAAA-BBBB"));
        assert_eq!(*slept.borrow(), [5, 5, 10]);
    }

    #[test]
    fn device_sign_in_stops_denies_and_expires() {
        let f = Fake::default();
        f.push(200, r#"{"device_code":"D","user_code":"U","expires_in":600,"interval":1}"#);
        assert_eq!(sign_in_device(&f, B, "c", &|_| {}, &|| true, &|_| {}), Err("cancelled".into()));
        let f = Fake::default();
        f.push(200, r#"{"device_code":"D","user_code":"U","interval":1}"#);
        f.push(400, r#"{"error":"access_denied"}"#);
        assert!(sign_in_device(&f, B, "c", &|_| {}, &|| false, &|_| {}).unwrap_err().contains("said no"));
        let f = Fake::default();
        f.push(200, r#"{"device_code":"D","user_code":"U","expires_in":2,"interval":1}"#);
        for _ in 0..3 {
            f.push(400, r#"{"error":"authorization_pending"}"#);
        }
        assert!(sign_in_device(&f, B, "c", &|_| {}, &|| false, &|_| {}).unwrap_err().contains("ran out"));
    }
}
