//! The one place that touches the network, behind a trait so tests can use a fake.

use std::io::Read;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub enum Method {
    Get,
    Put,
    Delete,
    /// A form body (`application/x-www-form-urlencoded`).
    PostForm(Vec<(String, String)>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub method: Method,
    pub url: String,
    /// Sent as `Authorization: Bearer ...`.
    pub bearer: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
    /// The `Location` of a redirect.
    pub location: Option<String>,
    /// The `Retry-After` seconds, when given.
    pub retry_after: Option<u64>,
}

pub trait Http {
    /// Send one request. Redirects are NOT followed (the caller decides where a token may go). A status of 400 or
    /// more is still an `Ok` response; `Err` is for no answer at all.
    fn send(&self, req: &Request, max_body: usize) -> Result<Response, String>;
}

/// The real thing, over `ureq`.
pub struct UreqHttp {
    agent: ureq::Agent,
}

impl Default for UreqHttp {
    fn default() -> Self {
        let b = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .redirects(0)
            .user_agent(concat!("ToneStrand/", env!("CARGO_PKG_VERSION")));
        // Windows: its own TLS (Schannel), see core/Cargo.toml.
        #[cfg(windows)]
        let b = match native_tls::TlsConnector::new() {
            Ok(c) => b.tls_connector(std::sync::Arc::new(c)),
            Err(_) => b,
        };
        UreqHttp { agent: b.build() }
    }
}

impl Http for UreqHttp {
    fn send(&self, req: &Request, max_body: usize) -> Result<Response, String> {
        let mut r = match &req.method {
            Method::Get => self.agent.get(&req.url),
            Method::Put => self.agent.put(&req.url),
            Method::Delete => self.agent.delete(&req.url),
            Method::PostForm(_) => self.agent.post(&req.url),
        };
        if let Some(b) = &req.bearer {
            r = r.set("Authorization", &format!("Bearer {b}"));
        }
        r = r.set("Accept", "application/json");
        let result = match &req.method {
            Method::PostForm(fields) => {
                let f: Vec<(&str, &str)> = fields.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
                r.send_form(&f)
            }
            Method::Put => r.send_bytes(&[]),
            _ => r.call(),
        };
        let resp = match result {
            Ok(r) => r,
            Err(ureq::Error::Status(_, r)) => r,
            Err(e) => return Err(e.to_string()),
        };
        let status = resp.status();
        let location = resp.header("Location").map(str::to_owned);
        let retry_after = resp.header("Retry-After").and_then(|v| v.trim().parse().ok());
        let mut body = Vec::new();
        resp.into_reader().take(max_body as u64 + 1).read_to_end(&mut body).map_err(|e| e.to_string())?;
        if body.len() > max_body {
            return Err("the answer was too big".into());
        }
        Ok(Response { status, body, location, retry_after })
    }
}

#[cfg(test)]
pub mod fake {
    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;

    /// Answers from a queue and remembers what was asked.
    #[derive(Default)]
    pub struct Fake {
        pub answers: RefCell<VecDeque<Result<Response, String>>>,
        pub seen: RefCell<Vec<Request>>,
    }

    impl Fake {
        pub fn push(&self, status: u16, body: &str) {
            self.answers.borrow_mut().push_back(Ok(Response { status, body: body.as_bytes().to_vec(), ..Default::default() }));
        }
        pub fn push_resp(&self, r: Response) {
            self.answers.borrow_mut().push_back(Ok(r));
        }
    }

    impl Http for Fake {
        fn send(&self, req: &Request, _max: usize) -> Result<Response, String> {
            self.seen.borrow_mut().push(req.clone());
            self.answers.borrow_mut().pop_front().unwrap_or_else(|| Err("no answer queued".into()))
        }
    }
}
