//! The loopback redirect for the browser sign-in: listen on 127.0.0.1 for the one request the sign-in page sends
//! back, read the code, and answer with a small page. Only the loopback address is ever bound.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::time::{Duration, Instant};

use super::urldecode;

pub struct Loopback {
    listener: TcpListener,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Callback {
    /// The sign-in page sent back a code.
    Code { code: String, state: String },
    /// The person said no, or the page sent an error.
    Failed(String),
}

const PAGE_OK: &str = "<!doctype html><meta charset=utf-8><title>ToneStrand</title><body style=\"font-family:sans-serif;text-align:center;margin-top:20vh\"><h2>Signed in</h2><p>You can close this tab and go back to ToneStrand.</p></body>";
const PAGE_BAD: &str = "<!doctype html><meta charset=utf-8><title>ToneStrand</title><body style=\"font-family:sans-serif;text-align:center;margin-top:20vh\"><h2>Not signed in</h2><p>Go back to ToneStrand and try again.</p></body>";

impl Loopback {
    /// Listen on a free port of 127.0.0.1.
    pub fn bind() -> Result<Loopback, String> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|e| format!("could not listen for the sign-in: {e}"))?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        Ok(Loopback { listener })
    }

    pub fn port(&self) -> u16 {
        self.listener.local_addr().map(|a| a.port()).unwrap_or(0)
    }

    /// The address to give the sign-in page as `redirect_uri`.
    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}/callback", self.port())
    }

    /// Wait for the redirect, up to `limit`. `stop` is asked about every 100 ms; true gives up (the person closed the
    /// window). Requests for other paths (a browser asking for the icon) are answered and ignored.
    pub fn wait(&self, limit: Duration, stop: &dyn Fn() -> bool) -> Result<Callback, String> {
        let start = Instant::now();
        loop {
            if stop() {
                return Err("cancelled".into());
            }
            if start.elapsed() > limit {
                return Err("the sign-in took too long".into());
            }
            match self.listener.accept() {
                Ok((s, _)) => {
                    if let Some(cb) = handle(s) {
                        return Ok(cb);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(100)),
                Err(e) => return Err(e.to_string()),
            }
        }
    }
}

fn handle(mut s: TcpStream) -> Option<Callback> {
    s.set_nonblocking(false).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut buf = [0u8; 8192];
    let mut n = 0;
    while n < buf.len() {
        match s.read(&mut buf[n..]) {
            Ok(0) | Err(_) => break,
            Ok(k) => {
                n += k;
                if buf[..n].windows(2).any(|w| w == b"\r\n") {
                    break;
                }
            }
        }
    }
    let head = String::from_utf8_lossy(&buf[..n]).into_owned();
    let line = head.lines().next().unwrap_or("");
    let cb = parse_request_line(line);
    let (status, body) = match &cb {
        Some(Callback::Code { .. }) => ("200 OK", PAGE_OK),
        Some(Callback::Failed(_)) => ("200 OK", PAGE_BAD),
        None => ("404 Not Found", ""),
    };
    let _ = write!(
        s,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    cb
}

/// `GET /callback?code=..&state=.. HTTP/1.1` → what it says. Anything not for `/callback` is `None`.
pub fn parse_request_line(line: &str) -> Option<Callback> {
    let mut parts = line.split(' ');
    if parts.next()? != "GET" {
        return None;
    }
    let target = parts.next()?;
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != "/callback" {
        return None;
    }
    let get = |k: &str| query.split('&').filter_map(|p| p.split_once('=')).find(|(a, _)| *a == k).map(|(_, v)| urldecode(v));
    if let Some(e) = get("error") {
        return Some(Callback::Failed(get("error_description").unwrap_or(e)));
    }
    match (get("code"), get("state")) {
        (Some(code), Some(state)) if !code.is_empty() => Some(Callback::Code { code, state }),
        _ => Some(Callback::Failed("the sign-in page sent no code".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_callback() {
        assert_eq!(
            parse_request_line("GET /callback?code=a%2Bb&state=xyz HTTP/1.1"),
            Some(Callback::Code { code: "a+b".into(), state: "xyz".into() })
        );
        assert!(
            matches!(parse_request_line("GET /callback?error=access_denied&state=x HTTP/1.1"), Some(Callback::Failed(e)) if e == "access_denied")
        );
        assert!(matches!(parse_request_line("GET /callback HTTP/1.1"), Some(Callback::Failed(_))));
        assert_eq!(parse_request_line("GET /favicon.ico HTTP/1.1"), None);
        assert_eq!(parse_request_line("POST /callback?code=a&state=b HTTP/1.1"), None);
    }

    #[test]
    fn waits_for_a_real_request_and_ignores_others() {
        let lb = Loopback::bind().unwrap();
        assert!(lb.redirect_uri().starts_with("http://127.0.0.1:"));
        let port = lb.port();
        let t = std::thread::spawn(move || {
            for path in ["/favicon.ico", "/callback?code=C&state=S"] {
                let mut c = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
                write!(c, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
                let mut out = String::new();
                c.read_to_string(&mut out).unwrap();
                assert!(out.starts_with("HTTP/1.1"));
            }
        });
        let got = lb.wait(Duration::from_secs(10), &|| false).unwrap();
        assert_eq!(got, Callback::Code { code: "C".into(), state: "S".into() });
        t.join().unwrap();
    }

    #[test]
    fn can_be_cancelled_and_times_out() {
        let lb = Loopback::bind().unwrap();
        assert_eq!(lb.wait(Duration::from_secs(5), &|| true), Err("cancelled".into()));
        assert!(lb.wait(Duration::from_millis(150), &|| false).unwrap_err().contains("too long"));
    }
}
