//! A logging pass-through between another editor and a ToneStrand Box, to see what that editor sends the
//! pedal (for example a Command Center change). Run on this computer as
//! `tonestrand --box-proxy <listen address:port> <box address> [folder for documents]`, then point the
//! other editor at this computer's address instead of the box's. Everything is forwarded byte for
//! byte, so the other editor keeps its own sign-in with the box; only what travels is read.
//!
//! What is printed: the HTTP request line of each connection (no headers, no query), and for the
//! relay's WebSocket the pedal's own messages: requests (opcode and arguments) and replies. Documents
//! (preset documents over about 1 KB) are saved to the folder, when given, so they can be read with
//! `--commands` or `--dump-doc`. Tokens and headers are never printed or stored.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::msgpack::Value;
use crate::proto::{key, ChannelHeader, Frame, StreamReader};

/// A short text for a message value: big blobs and long lists are summarised.
pub fn brief(v: &Value, depth: usize) -> String {
    match v {
        Value::Nil => "nil".into(),
        Value::Bool(b) => b.to_string(),
        Value::Int(n, _) => n.to_string(),
        Value::F32(f) => format!("{f}f"),
        Value::F64(f) => format!("{f}d"),
        Value::Str(s, _) => format!("{:?}", s.trim_end_matches('\0')),
        Value::Bin(b, _) => format!("bin({} bytes)", b.len()),
        Value::Array(a, _) if depth == 0 => format!("[{} items]", a.len()),
        Value::Array(a, _) => {
            let shown: Vec<String> = a.iter().take(16).map(|x| brief(x, depth - 1)).collect();
            let more = if a.len() > 16 { format!(", ...+{}", a.len() - 16) } else { String::new() };
            format!("[{}{more}]", shown.join(", "))
        }
        Value::Map(m, _) if depth == 0 => format!("{{{} keys}}", m.len()),
        Value::Map(m, _) => {
            format!("{{{}}}", m.iter().map(|(k, v)| format!("{}: {}", brief(k, 0), brief(v, depth - 1))).collect::<Vec<_>>().join(", "))
        }
        #[allow(unreachable_patterns)]
        _ => "?".into(),
    }
}

/// The largest WebSocket frame believed: a whole preset backup stream is well under this (the backup reader caps a stream
/// at 64 MB too).
const MAX_FRAME: usize = 64 * 1024 * 1024;

/// The longest HTTP start (request or response head) believed.
const MAX_HEAD: usize = 16 * 1024;
/// How many pedal channels one connection may follow (the pedal has a handful).
const MAX_CHANNELS: usize = 8;
/// How many documents one run saves, and how many connections it carries at once.
const MAX_SAVED: usize = 500;
const MAX_CONNECTIONS: usize = 16;

/// One direction of one connection: the HTTP start, then WebSocket frames, then pedal frames and messages.
struct Tap {
    /// "computer -> box" or "box -> computer".
    name: &'static str,
    from_computer: bool,
    started: Instant,
    out: Arc<Mutex<Out>>,
    buf: Vec<u8>,
    state: State,
    frag: Vec<u8>,
    frag_text: bool,
    leftover: Vec<u8>,
    readers: HashMap<u16, StreamReader>,
}

#[derive(PartialEq)]
enum State {
    Http,
    WebSocket,
    Plain,
}

/// Where lines and documents go.
struct Out {
    log: Option<std::fs::File>,
    docs: Option<PathBuf>,
    saved: usize,
}

impl Out {
    fn line(&mut self, text: &str) {
        println!("{text}");
        if let Some(f) = &mut self.log {
            let _ = writeln!(f, "{text}");
        }
    }
}

impl Tap {
    fn new(name: &'static str, from_computer: bool, started: Instant, out: Arc<Mutex<Out>>) -> Tap {
        Tap {
            name,
            from_computer,
            started,
            out,
            buf: Vec::new(),
            state: State::Http,
            frag: Vec::new(),
            frag_text: false,
            leftover: Vec::new(),
            readers: HashMap::new(),
        }
    }

    fn say(&self, text: &str) {
        let ms = self.started.elapsed().as_millis();
        if let Ok(mut o) = self.out.lock() {
            o.line(&format!("{:>7.3}s {} {text}", ms as f64 / 1000.0, if self.from_computer { "->" } else { "<-" }));
        }
    }

    /// Read what passes. False when the peer broke the protocol (a frame too large to be real): the connection is closed.
    fn feed(&mut self, data: &[u8]) -> bool {
        match self.state {
            State::Plain => {}
            State::Http => {
                self.buf.extend_from_slice(data);
                let Some(end) = self.buf.windows(4).position(|w| w == b"\r\n\r\n") else {
                    if self.buf.len() > MAX_HEAD {
                        self.say("an HTTP head without an end, larger than any real one: closing this connection");
                        self.buf.clear();
                        return false;
                    }
                    return true;
                };
                let head = String::from_utf8_lossy(&self.buf[..end]).into_owned();
                let rest = self.buf[end + 4..].to_vec();
                self.buf.clear();
                let first = head.lines().next().unwrap_or("");
                // The request line without any query; the response's status line as it is.
                let first = if self.from_computer { first.split('?').next().unwrap_or("").to_owned() } else { first.to_owned() };
                let upgrade = head.to_ascii_lowercase().contains("upgrade: websocket") || head.contains(" 101 ");
                self.say(&format!("http: {first}"));
                if upgrade {
                    self.state = State::WebSocket;
                    return self.ws(&rest);
                } else {
                    self.state = State::Plain;
                }
            }
            State::WebSocket => return self.ws(data),
        }
        true
    }

    /// Read WebSocket frames (client frames are masked) and hand each completed message on. False on a frame whose length
    /// is not believable.
    fn ws(&mut self, data: &[u8]) -> bool {
        self.buf.extend_from_slice(data);
        loop {
            let b = &self.buf;
            if b.len() < 2 {
                return true;
            }
            let (fin, rsv1, opcode) = (b[0] & 0x80 != 0, b[0] & 0x40 != 0, b[0] & 0x0f);
            let masked = b[1] & 0x80 != 0;
            let mut len = (b[1] & 0x7f) as usize;
            let mut at = 2;
            if len == 126 {
                if b.len() < 4 {
                    return true;
                }
                len = u16::from_be_bytes([b[2], b[3]]) as usize;
                at = 4;
            } else if len == 127 {
                if b.len() < 10 {
                    return true;
                }
                let n = u64::from_be_bytes(b[2..10].try_into().unwrap_or([0; 8]));
                match usize::try_from(n) {
                    Ok(n) if n <= MAX_FRAME => len = n,
                    _ => return self.too_large(n),
                }
                at = 10;
            }
            if len > MAX_FRAME {
                return self.too_large(len as u64);
            }
            let mask: Option<[u8; 4]> = masked.then(|| b.get(at..at + 4).and_then(|m| m.try_into().ok())).flatten();
            if masked {
                at += 4;
            }
            let Some(end) = at.checked_add(len) else { return self.too_large(len as u64) };
            if b.len() < end {
                return true;
            }
            let mut payload = b[at..end].to_vec();
            if let Some(m) = mask {
                for (i, x) in payload.iter_mut().enumerate() {
                    *x ^= m[i % 4];
                }
            }
            self.buf.drain(..end);
            if rsv1 {
                self.say("a compressed WebSocket frame: not readable here");
                continue;
            }
            match opcode {
                0x1 | 0x2 => {
                    self.frag = payload;
                    self.frag_text = opcode == 0x1;
                }
                0x0 => {
                    if self.frag.len().saturating_add(payload.len()) > MAX_FRAME {
                        let n = (self.frag.len() + payload.len()) as u64;
                        self.frag.clear();
                        return self.too_large(n);
                    }
                    self.frag.extend_from_slice(&payload);
                }
                0x8 => {
                    self.say("close");
                    continue;
                }
                _ => continue, // ping, pong
            }
            if fin {
                let msg = std::mem::take(&mut self.frag);
                if self.frag_text {
                    let t = String::from_utf8_lossy(&msg);
                    // The box's own chatter: pings, pongs, hello, errors.
                    if !t.contains("\"ping\"") && !t.contains("\"pong\"") {
                        self.say(&format!("text: {}", t.chars().take(200).collect::<String>()));
                    }
                } else {
                    self.transfer(&msg);
                }
            }
        }
    }

    fn too_large(&mut self, n: u64) -> bool {
        self.say(&format!("a WebSocket frame of {n} bytes is not believable: closing this connection"));
        self.buf.clear();
        false
    }

    /// One USB transfer: frames of the pedal's channels, reassembled into request/reply messages.
    fn transfer(&mut self, data: &[u8]) {
        self.leftover.extend_from_slice(data);
        let buf = std::mem::take(&mut self.leftover);
        let (frames, rest) = Frame::decode_stream(&buf);
        self.leftover = rest;
        for f in frames {
            let Some((hdr, body)) = ChannelHeader::decode(&f.payload) else { continue };
            if !hdr.has_data() || body.is_empty() {
                continue;
            }
            let channel = if self.from_computer { f.dst } else { f.src };
            if !self.readers.contains_key(&channel) && self.readers.len() >= MAX_CHANNELS {
                continue; // not a pedal channel
            }
            let reader = self.readers.entry(channel).or_default();
            reader.push(body);
            for msg in reader.take_messages() {
                self.message(&msg);
            }
        }
    }

    fn message(&mut self, msg: &Value) {
        let txn = msg.get(key::TXN).and_then(Value::as_i64);
        if let (Some(op), true) = (msg.get(key::OPCODE).and_then(Value::as_i64), self.from_computer) {
            let args = msg.get(key::ARGS).cloned().unwrap_or(Value::Nil);
            self.say(&format!("request txn {} op {op}: {}", txn.unwrap_or(-1), brief(&args, 4)));
            self.save_documents(&args, &format!("op{op} txn{}", txn.unwrap_or(-1)));
        } else if let Some(status) = msg.get(key::STATUS).and_then(Value::as_i64) {
            let result = msg.get(key::RESULT).cloned().unwrap_or(Value::Nil);
            self.say(&format!("reply txn {} status {status}: {}", txn.unwrap_or(-1), brief(&result, 3)));
            self.save_documents(&result, &format!("reply txn{}", txn.unwrap_or(-1)));
        } else if let Some(ev) = msg.get(key::EVENT).and_then(Value::as_i64) {
            self.say(&format!("event {ev}: {}", brief(msg.get(key::EVENT_ARGS).unwrap_or(&Value::Nil), 2)));
        } else {
            self.say(&format!("message: {}", brief(msg, 3)));
        }
    }

    /// Save any preset document (a large blob) found in a message's arguments or result.
    fn save_documents(&self, v: &Value, what: &str) {
        let blobs: Vec<&Vec<u8>> = match v {
            Value::Map(m, _) => m.iter().filter_map(|(_, x)| if let Value::Bin(b, _) = x { Some(b) } else { None }).collect(),
            Value::Bin(b, _) => vec![b],
            _ => Vec::new(),
        };
        for b in blobs.into_iter().filter(|b| b.len() > 1000) {
            let Ok(mut o) = self.out.lock() else { return };
            let Some(dir) = o.docs.clone() else { continue };
            if o.saved >= MAX_SAVED {
                continue;
            }
            o.saved += 1;
            let path = dir.join(format!("{:03} {what}.hxpreset", o.saved));
            match std::fs::write(&path, b) {
                Ok(_) => {
                    let n = path.display().to_string();
                    o.line(&format!("        saved a {} byte document: {n}", b.len()));
                }
                Err(e) => o.line(&format!("        could not save a document: {e}")),
            }
        }
    }
}

/// Carry bytes one way, reading them as they pass.
fn pump(mut from: TcpStream, mut to: TcpStream, mut tap: Tap) {
    let mut buf = [0u8; 16 * 1024];
    loop {
        match from.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if !tap.feed(&buf[..n]) || to.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
        }
    }
    tap.say(&format!("{} ended", tap.name));
    let _ = to.shutdown(std::net::Shutdown::Both);
}

/// Counts a connection as closed when its thread ends, however it ends.
struct Release(Arc<std::sync::atomic::AtomicUsize>);
impl Drop for Release {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Whether a listen address is reachable from this computer only.
fn is_loopback(listen: &str) -> bool {
    let host = listen.rsplit_once(':').map_or(listen, |(h, _)| h).trim_matches(|c| c == '[' || c == ']');
    host == "localhost" || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Listen, and for each connection open one to the box and pass everything through, reading it.
pub fn run(listen: &str, target: &str, docs: Option<PathBuf>, log: Option<PathBuf>) -> Result<(), String> {
    if !is_loopback(listen) {
        eprintln!(
            "warning: {listen} is open to other computers on the network, and the proxy has no sign-in of its own: \
             anyone who can reach it can reach the box (including pairing). Use 127.0.0.1:<port> unless the other editor runs elsewhere."
        );
    }
    let listener = TcpListener::bind(listen).map_err(|e| format!("can't listen on {listen}: {e}"))?;
    if let Some(d) = &docs {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let log = log.map(|p| std::fs::File::create(p).map_err(|e| e.to_string())).transpose()?;
    let out = Arc::new(Mutex::new(Out { log, docs, saved: 0 }));
    println!("listening on {listen}, passing everything to {target}. Point the other editor at this address.");
    let started = Instant::now();
    let open = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    for incoming in listener.incoming() {
        let Ok(client) = incoming else { continue };
        if open.load(std::sync::atomic::Ordering::Relaxed) >= MAX_CONNECTIONS {
            eprintln!("too many connections at once; one was turned away");
            continue;
        }
        // A silent peer must not hold a connection (and its threads) for ever.
        let _ = client.set_read_timeout(Some(std::time::Duration::from_secs(300)));
        let _ = client.set_write_timeout(Some(std::time::Duration::from_secs(30)));
        open.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let open = open.clone();
        let target = target.to_owned();
        let out = out.clone();
        std::thread::spawn(move || {
            let _guard = Release(open);
            let peer = client.peer_addr().map(|a| a.to_string()).unwrap_or_default();
            let Ok(upstream) = TcpStream::connect(&target) else {
                eprintln!("connection from {peer}: the box at {target} did not answer");
                return;
            };
            let _ = upstream.set_read_timeout(Some(std::time::Duration::from_secs(300)));
            let _ = upstream.set_write_timeout(Some(std::time::Duration::from_secs(30)));
            let _ = client.set_nodelay(true);
            let _ = upstream.set_nodelay(true);
            if let Ok(mut o) = out.lock() {
                o.line(&format!("-- connection from {peer}"));
            }
            let (t_up, t_down) =
                (Tap::new("computer -> box", true, started, out.clone()), Tap::new("box -> computer", false, started, out.clone()));
            let (c2, u2) = (client.try_clone(), upstream.try_clone());
            let (Ok(c2), Ok(u2)) = (c2, u2) else { return };
            let up = std::thread::spawn(move || pump(client, upstream, t_up));
            pump(u2, c2, t_down);
            let _ = up.join();
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_head_that_never_ends_closes_the_connection() {
        let (mut t, _) = tap(true);
        assert!(t.feed(b"GET / HTTP/1.1\r\n"));
        assert!(!t.feed(&vec![b'a'; MAX_HEAD + 1]));
    }

    #[test]
    fn only_loopback_listen_addresses_are_quiet() {
        assert!(is_loopback("127.0.0.1:8080") && is_loopback("localhost:80") && is_loopback("[::1]:80"));
        assert!(!is_loopback("0.0.0.0:8080") && !is_loopback("192.168.1.4:8080"));
    }

    fn tap(from_computer: bool) -> (Tap, Arc<Mutex<Out>>) {
        let out = Arc::new(Mutex::new(Out { log: None, docs: None, saved: 0 }));
        (
            Tap {
                name: "t",
                from_computer,
                started: Instant::now(),
                out: out.clone(),
                buf: Vec::new(),
                state: State::Http,
                frag: Vec::new(),
                frag_text: false,
                leftover: Vec::new(),
                readers: HashMap::new(),
            },
            out,
        )
    }

    /// A masked client-to-server binary WebSocket frame.
    fn masked(payload: &[u8]) -> Vec<u8> {
        let key = [1u8, 2, 3, 4];
        let mut f = vec![0x82];
        if payload.len() < 126 {
            f.push(0x80 | payload.len() as u8);
        } else {
            f.push(0x80 | 126);
            f.extend_from_slice(&(payload.len() as u16).to_be_bytes());
        }
        f.extend_from_slice(&key);
        f.extend(payload.iter().enumerate().map(|(i, b)| b ^ key[i % 4]));
        f
    }

    #[test]
    fn a_request_sent_through_the_relay_is_read_as_opcode_and_arguments() {
        use crate::proto::{request, MSG_DATA};
        // One request, as the session sends it: stream prefix, a data frame on the data channel.
        let body = request(1001, 21, Value::map(vec![(key::DOCUMENT, Value::Bin(vec![0; 5], 0xc4))])).encode();
        let mut stream = Vec::new();
        stream.extend_from_slice(&1u16.to_le_bytes());
        stream.extend_from_slice(&6u16.to_le_bytes());
        stream.extend_from_slice(&(body.len() as u32).to_le_bytes());
        stream.extend_from_slice(&body);
        let mut payload = Vec::new();
        ChannelHeader { seq: 3, msg_type: MSG_DATA, ack: 0 }.encode(&mut payload);
        payload.extend_from_slice(&stream);
        let transfer = Frame::new(0x1080, 0x03ed, payload).encode();

        let (mut t, out) = tap(true);
        t.feed(b"GET /raw HTTP/1.1\r\nHost: box\r\nUpgrade: websocket\r\nAuthorization: Bearer SECRET\r\n\r\n");
        t.feed(&masked(&transfer));
        // The frame arrives in two pieces, too.
        let again = masked(&transfer);
        t.feed(&again[..7]);
        t.feed(&again[7..]);
        // Nothing to read back from the log lines here: they were printed; check the state instead.
        assert!(t.state == State::WebSocket);
        assert!(t.leftover.is_empty() && t.buf.is_empty(), "everything was consumed");
        drop(out);
    }

    #[test]
    fn a_frame_with_an_impossible_length_closes_the_connection() {
        let (mut t, _out) = tap(true);
        assert!(t.feed(b"GET /raw HTTP/1.1\r\nUpgrade: websocket\r\n\r\n"));
        // A binary frame announcing u64::MAX bytes: `at + len` would overflow.
        let mut f = vec![0x82, 0xff];
        f.extend_from_slice(&u64::MAX.to_be_bytes());
        f.extend_from_slice(&[1, 2, 3, 4]);
        assert!(!t.feed(&f));
        // Larger than the maximum but not overflowing.
        let (mut t, _out) = tap(true);
        t.feed(b"GET /raw HTTP/1.1\r\nUpgrade: websocket\r\n\r\n");
        let mut f = vec![0x82, 0x7f];
        f.extend_from_slice(&((MAX_FRAME as u64) + 1).to_be_bytes());
        assert!(!t.feed(&f));
        // A frame of a believable size just waits for the rest of it.
        let (mut t, _out) = tap(true);
        t.feed(b"GET /raw HTTP/1.1\r\nUpgrade: websocket\r\n\r\n");
        let mut f = vec![0x82, 0x7f];
        f.extend_from_slice(&1000u64.to_be_bytes());
        assert!(t.feed(&f));
    }

    #[test]
    fn values_are_summarised_not_dumped() {
        let v = Value::map(vec![(110, Value::Bin(vec![0; 4000], 0xda)), (1, Value::Array((0..40).map(Value::int).collect(), 0x90))]);
        let s = brief(&v, 4);
        assert!(s.contains("bin(4000 bytes)") && s.contains("...+24"), "{s}");
    }
}
