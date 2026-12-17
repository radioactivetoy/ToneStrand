//! PKCE (RFC 7636) for the sign-in with a loopback redirect, and the address of the sign-in page.

use super::urlencode;
use crate::sha256;

const URL_SAFE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64 with the URL-safe alphabet and no padding.
pub fn base64url(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(URL_SAFE[(n >> 18) as usize & 63] as char);
        out.push(URL_SAFE[(n >> 12) as usize & 63] as char);
        if c.len() > 1 {
            out.push(URL_SAFE[(n >> 6) as usize & 63] as char);
        }
        if c.len() > 2 {
            out.push(URL_SAFE[n as usize & 63] as char);
        }
    }
    out
}

fn sha256_bytes(data: &[u8]) -> Vec<u8> {
    let h = sha256::hex(data);
    (0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0)).collect()
}

/// `n` random bytes from the system, as base64url text.
pub fn random_token(n: usize) -> Result<String, String> {
    let mut b = vec![0u8; n];
    getrandom::getrandom(&mut b).map_err(|e| format!("no random numbers: {e}"))?;
    Ok(base64url(&b))
}

/// The challenge sent with the sign-in address: base64url of the SHA-256 of the verifier (method `S256`).
pub fn challenge(verifier: &str) -> String {
    base64url(&sha256_bytes(verifier.as_bytes()))
}

/// One sign-in attempt: a secret verifier, its challenge, and the `state` to check on return.
#[derive(Debug, Clone)]
pub struct Attempt {
    pub verifier: String,
    pub challenge: String,
    pub state: String,
}

impl Attempt {
    pub fn new() -> Result<Attempt, String> {
        let verifier = random_token(48)?; // 64 characters, within RFC 7636's 43..128
        Ok(Attempt { challenge: challenge(&verifier), verifier, state: random_token(16)? })
    }
}

/// The sign-in page address (`GET /oauth/authorize`). `prompt` is `None` for the ordinary sign-in.
pub fn authorize_url(api_base: &str, client_id: &str, redirect_uri: &str, a: &Attempt, prompt: Option<&str>) -> String {
    let mut u = format!(
        "{api_base}/oauth/authorize?response_type=code&client_id={}&redirect_uri={}&code_challenge={}&code_challenge_method=S256&state={}",
        urlencode(client_id),
        urlencode(redirect_uri),
        a.challenge,
        a.state
    );
    if let Some(p) = prompt {
        u.push_str("&prompt=");
        u.push_str(&urlencode(p));
    }
    u
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64url_matches_rfc4648() {
        assert_eq!(base64url(b""), "");
        assert_eq!(base64url(b"f"), "Zg");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(b"foo"), "Zm9v");
        assert_eq!(base64url(&[0xfb, 0xff, 0xfe]), "-__-");
    }

    #[test]
    fn challenge_matches_rfc7636_example() {
        // RFC 7636 appendix B.
        assert_eq!(challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn attempt_is_random_and_valid() {
        let a = Attempt::new().unwrap();
        let b = Attempt::new().unwrap();
        assert_ne!(a.verifier, b.verifier);
        assert!((43..=128).contains(&a.verifier.len()));
        assert_eq!(a.challenge, challenge(&a.verifier));
        assert!(a.verifier.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
    }

    #[test]
    fn authorize_url_has_the_parts() {
        let a = Attempt { verifier: "v".into(), challenge: "c".into(), state: "s".into() };
        let u = authorize_url("https://x/api/v1", "t3k_pub_a", "http://127.0.0.1:5000/callback", &a, Some("select_tone"));
        assert_eq!(
            u,
            "https://x/api/v1/oauth/authorize?response_type=code&client_id=t3k_pub_a&redirect_uri=http%3A%2F%2F127.0.0.1%3A5000%2Fcallback&code_challenge=c&code_challenge_method=S256&state=s&prompt=select_tone"
        );
        assert!(!authorize_url("https://x", "i", "r", &a, None).contains("prompt"));
    }
}
