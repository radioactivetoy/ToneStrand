//! ToneStrand Boxes: finding them on the network, pairing, and remembering tokens.

use std::collections::BTreeMap;
use std::sync::mpsc::Sender;
use std::time::Duration;

use serde::{Deserialize, Serialize};

mod settings;
#[cfg(any(test, feature = "test-support"))]
pub use settings::no_saving_for_tests;
pub use settings::{saved_window, take_save_error, Settings};

/// mDNS service types a box announces.
/// (`_helrigbox` and `_tonerelay` are the Helrig Box and plain ToneRelay builds of the same firmware.)
pub const SERVICES: [&str; 3] = ["_tonestrandbox._tcp.local.", "_helrigbox._tcp.local.", "_tonerelay._tcp.local."];
/// How long the box keeps a pairing window open.
pub const PAIR_WINDOW_SECS: u64 = 30;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct BoxInfo {
    pub name: String,
    pub host: String,
    pub id: String,
}

#[derive(Clone, Debug, Default)]
pub struct RelayStatus {
    pub relay_only: bool,
    pub client: bool,
    pub pedal: Option<String>,
    pub id: String,
    /// The box is in direct mode (BOOT held 2 to 4 s): its own network is up and it is not on a router.
    pub direct: bool,
}

pub fn box_key(b: &BoxInfo) -> String {
    if b.id.is_empty() {
        b.host.clone()
    } else {
        b.id.clone()
    }
}

/// Browse the network for boxes; each one found is sent once per address.
pub fn start_discovery(tx: Sender<BoxInfo>) -> Option<mdns_sd::ServiceDaemon> {
    let daemon = mdns_sd::ServiceDaemon::new().ok()?;
    for service in SERVICES {
        let Ok(rx) = daemon.browse(service) else { continue };
        let tx = tx.clone();
        std::thread::spawn(move || {
            while let Ok(event) = rx.recv() {
                if let mdns_sd::ServiceEvent::ServiceResolved(info) = event {
                    let id = info.get_property_val_str("id").unwrap_or("").to_owned();
                    let instance = info.get_fullname().split("._").next().unwrap_or("ToneStrand Box").to_owned();
                    let addr = info
                        .get_addresses()
                        .iter()
                        .find(|a| a.is_ipv4())
                        .or_else(|| info.get_addresses().iter().next())
                        .map(|a| a.to_string());
                    if let Some(host) = addr {
                        if tx.send(BoxInfo { name: instance, host, id }).is_err() {
                            return;
                        }
                    }
                }
            }
        });
    }
    Some(daemon)
}

/// A box address as it goes in a URL or `host:port`: IPv6 addresses need brackets.
pub fn url_host(host: &str) -> String {
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V6(v6)) => format!("[{v6}]"),
        _ => host.to_owned(),
    }
}

fn agent() -> ureq::Agent {
    // A box never redirects; one that does is not the box (and would be sent the saved token along).
    ureq::AgentBuilder::new()
        .resolver(crate::offline::BoxResolver)
        .redirects(0)
        .timeout_connect(Duration::from_secs(3))
        .timeout(Duration::from_secs(5))
        .build()
}

fn read_json(r: Result<ureq::Response, ureq::Error>) -> Result<(u16, serde_json::Value), String> {
    match r {
        Ok(resp) => {
            let code = resp.status();
            let v = resp.into_json().map_err(|e| e.to_string())?;
            Ok((code, v))
        }
        Err(ureq::Error::Status(code, resp)) => {
            let v = resp.into_json().unwrap_or(serde_json::Value::Null);
            Ok((code, v))
        }
        Err(e) => Err(format!("the box did not answer: {e}")),
    }
}

/// `GET /api/relay`: is relay mode on, is a pedal attached, is someone using it.
pub fn relay_status(host: &str) -> Result<RelayStatus, String> {
    let (_, v) = read_json(agent().get(&format!("http://{}/api/relay", url_host(host))).call())?;
    let pedal = v.get("pedal").and_then(|p| {
        if p.get("present").and_then(|x| x.as_bool()) == Some(true) {
            Some(p.get("product").and_then(|x| x.as_str()).unwrap_or("pedal").trim().to_owned())
        } else {
            None
        }
    });
    Ok(RelayStatus {
        relay_only: v.get("relay_only").and_then(|x| x.as_bool()).unwrap_or(false),
        client: v.get("client").and_then(|x| x.as_bool()).unwrap_or(false),
        pedal,
        id: v.get("id").and_then(|x| x.as_str()).unwrap_or("").to_owned(),
        direct: v.get("direct").and_then(|x| x.as_bool()).unwrap_or(false),
    })
}

/// `POST /api/relay {"on": ...}` with the token.
pub fn set_relay(host: &str, token: &str, on: bool) -> Result<(), String> {
    let r = agent()
        .post(&format!("http://{}/api/relay", url_host(host)))
        .set("Authorization", &format!("Bearer {token}"))
        .set("Content-Type", "application/json")
        .send_string(&format!("{{\"on\":{on}}}"));
    let (code, v) = read_json(r)?;
    match code {
        200 => Ok(()),
        401 => Err("the box did not accept this computer's pairing; pair again".into()),
        409 => Err("the box is using the pedal itself; unplug the pedal, turn relay on, then plug it back".into()),
        _ => Err(format!("the box said {code}: {}", v.get("error").and_then(|e| e.as_str()).unwrap_or("?"))),
    }
}

/// What `GET /api/ble` says (firmware newer than 1.4.2): is Bluetooth MIDI switched on, and is it running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BleMidi {
    /// The firmware has no Bluetooth MIDI switch (an older one, or a build without Bluetooth MIDI).
    Unsupported,
    Known {
        enabled: bool,
        running: bool,
    },
}

/// Reads a `GET /api/ble` or `POST /api/ble` answer. Anything that is not the box's JSON with `supported:true` counts as unsupported:
/// an older firmware answers that address with its web page or an error.
pub fn parse_ble_midi(code: u16, v: &serde_json::Value) -> BleMidi {
    if code != 200 || v.get("ok").and_then(|x| x.as_bool()) != Some(true) || v.get("supported").and_then(|x| x.as_bool()) != Some(true) {
        return BleMidi::Unsupported;
    }
    BleMidi::Known {
        enabled: v.get("enabled").and_then(|x| x.as_bool()).unwrap_or(false),
        running: v.get("running").and_then(|x| x.as_bool()).unwrap_or(false),
    }
}

/// `GET /api/ble`: the Bluetooth MIDI switch of the box.
pub fn ble_midi_status(host: &str) -> Result<BleMidi, String> {
    match agent().get(&format!("http://{}/api/ble", url_host(host))).call() {
        Ok(resp) => {
            let code = resp.status();
            // An older firmware serves its web page here: not JSON, so unsupported rather than an error.
            Ok(parse_ble_midi(code, &resp.into_json().unwrap_or(serde_json::Value::Null)))
        }
        Err(ureq::Error::Status(code, resp)) => Ok(parse_ble_midi(code, &resp.into_json().unwrap_or(serde_json::Value::Null))),
        Err(e) => Err(format!("the box did not answer: {e}")),
    }
}

/// `POST /api/ble {"on": ...}` with the token. The box restarts a moment after it answers.
pub fn set_ble_midi(host: &str, token: &str, on: bool) -> Result<(), String> {
    let r = agent()
        .post(&format!("http://{}/api/ble", url_host(host)))
        .set("Authorization", &format!("Bearer {token}"))
        .set("Content-Type", "application/json")
        .send_string(&format!("{{\"on\":{on}}}"));
    let (code, v) = read_json(r)?;
    match code {
        200 => Ok(()),
        401 => Err("the box did not accept this computer's pairing; pair again".into()),
        409 => Err("something is using the pedal through the box; disconnect first".into()),
        404 | 501 => Err("this box's firmware has no Bluetooth MIDI switch".into()),
        _ => Err(format!("the box said {code}: {}", v.get("error").and_then(|e| e.as_str()).unwrap_or("?"))),
    }
}

/// `POST /api/pair`: open the 30 s window. Returns the nonce.
pub fn pair_start(host: &str) -> Result<String, String> {
    let r = agent().post(&format!("http://{}/api/pair", url_host(host))).send_string("");
    let (code, v) = read_json(r)?;
    if code == 409 {
        return Err("someone else is pairing with this box right now; try again in 30 seconds".into());
    }
    v.get("nonce")
        .and_then(|n| n.as_str())
        .map(|s| s.to_owned())
        .ok_or_else(|| "the box did not open a pairing window (its firmware may be too old)".into())
}

pub enum PairPoll {
    /// Seconds left in the pairing window (not shown yet).
    Waiting(#[allow(dead_code)] u64),
    Token(String),
    Closed,
}

/// Escapes everything but unreserved characters (RFC 3986) so a value is safe in a query string.
fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `GET /api/pair?nonce=...`: has the BOOT button been pressed yet?
pub fn pair_poll(host: &str, nonce: &str) -> Result<PairPoll, String> {
    let r = agent().get(&format!("http://{}/api/pair?nonce={}", url_host(host), percent_encode(nonce))).call();
    let (code, v) = read_json(r)?;
    if code == 403 {
        return Err("the box rejected the pairing request".into());
    }
    if let Some(t) = v.get("token").and_then(|t| t.as_str()) {
        return Ok(PairPoll::Token(t.to_owned()));
    }
    if v.get("pairing").and_then(|p| p.as_bool()) == Some(true) {
        return Ok(PairPoll::Waiting(v.get("seconds_left").and_then(|s| s.as_u64()).unwrap_or(0)));
    }
    Ok(PairPoll::Closed)
}

/// Ask the computer's own name lookup for the box's `.local` names, in case
/// the network search misses it (some VPN adapters swallow those questions).
pub fn lookup_local_names(tx: Sender<BoxInfo>) {
    std::thread::spawn(move || {
        // A box that has just joined the network, or a name lookup that is slow the first time, can miss the
        // first try, so ask again every few seconds for about a minute, until one answers.
        for attempt in 0..15 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_secs(4));
            }
            if lookup_pass(&tx) {
                return;
            }
        }
    });
}

/// One look for the box by its `.local` names, in the background. Used again and again while a box that was found
/// before does not answer (it moved to another network, or into direct mode), so it is picked up at its new address
/// without waiting for the network search to notice.
pub fn lookup_local_names_once(tx: Sender<BoxInfo>) {
    std::thread::spawn(move || {
        lookup_pass(&tx);
    });
}

/// Returns true when a box answered (or the receiver is gone).
fn lookup_pass(tx: &Sender<BoxInfo>) -> bool {
    if crate::offline::is_offline() {
        return true;
    }
    let mut found = false;
    for (name, product) in
        [("tonestrandbox.local", "ToneStrand Box"), ("helrigbox.local", "Helrig Box"), ("tonerelay.local", "ToneRelay box")]
    {
        use std::net::ToSocketAddrs;
        let Ok(addrs) = (name, 80).to_socket_addrs() else { continue };
        for a in addrs.filter(|a| a.is_ipv4()) {
            let host = a.ip().to_string();
            if let Ok(st) = relay_status(&host) {
                let label = if st.id.is_empty() { product.to_owned() } else { format!("{product} {}", st.id) };
                found = true;
                if tx.send(BoxInfo { name: label, host, id: st.id }).is_err() {
                    return true;
                }
            }
        }
    }
    found
}

#[cfg(test)]
mod ble_tests {
    use super::{parse_ble_midi, BleMidi};
    use serde_json::json;

    #[test]
    fn reads_the_switch() {
        let on = json!({"ok":true,"supported":true,"enabled":true,"running":true,"restarting":false});
        assert_eq!(parse_ble_midi(200, &on), BleMidi::Known { enabled: true, running: true });
        let off = json!({"ok":true,"supported":true,"enabled":false,"running":false});
        assert_eq!(parse_ble_midi(200, &off), BleMidi::Known { enabled: false, running: false });
    }

    #[test]
    fn old_firmware_and_builds_without_it_are_unsupported() {
        assert_eq!(parse_ble_midi(200, &serde_json::Value::Null), BleMidi::Unsupported);
        assert_eq!(parse_ble_midi(404, &json!({})), BleMidi::Unsupported);
        assert_eq!(parse_ble_midi(200, &json!({"ok":true,"supported":false,"enabled":false})), BleMidi::Unsupported);
    }
}

#[cfg(test)]
mod url_tests {
    #[test]
    fn query_values_are_escaped() {
        use super::percent_encode;
        assert_eq!(percent_encode("aZ09-_.~"), "aZ09-_.~");
        assert_eq!(percent_encode("a b&c=d#e/é"), "a%20b%26c%3Dd%23e%2F%C3%A9");
    }

    #[test]
    fn ipv6_hosts_get_brackets() {
        use super::url_host;
        assert_eq!(url_host("192.168.1.20"), "192.168.1.20");
        assert_eq!(url_host("helrigbox.local"), "helrigbox.local");
        assert_eq!(url_host("fe80::1"), "[fe80::1]");
        let a: std::net::SocketAddr = format!("{}:80", url_host("fe80::1")).parse().unwrap();
        assert_eq!(a.port(), 80);
    }
}
