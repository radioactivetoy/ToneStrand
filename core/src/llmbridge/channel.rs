//! The local channel between `tonestrand --mcp` (the MCP bridge an LLM app starts) and the running app.
//!
//! The app listens on the loopback address only, with a random key written to a file in the person's own config
//! folder; a client must send that key with every call. Nothing is reachable from other computers. Each line in is
//! `{"key", "tool", "args"}`, each line out `{"text", "is_error"}`. The tool list is checked here (`parse_call`)
//! before the app sees anything: an unknown tool never reaches it.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::protocol::{self, parse_call, Call};

/// How long a call waits for the person (or the app) before the LLM is told it timed out.
pub const ANSWER_WAIT: Duration = Duration::from_secs(150);
/// On top of the click wait: how long a listening (countdown, recording, fetching over Wi-Fi, measuring) may take.
const LISTEN_EXTRA: Duration = Duration::from_secs(200);
const FILE: &str = "llm-bridge.json";
/// Open connections at once. A call is one short connection, so a handful is plenty.
const MAX_CONNECTIONS: usize = 16;
/// How long a half-sent line may sit before the connection is dropped.
const PARTIAL_LINE_WAIT: Duration = Duration::from_secs(30);
/// How long a connection may send nothing at all before it is closed. A call is one short connection, so an idle one is
/// a stray program; without this, 16 of them would keep every real call out (`MAX_CONNECTIONS`).
const IDLE_WAIT: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub text: String,
    pub is_error: bool,
}

impl Reply {
    pub fn ok(text: impl Into<String>) -> Reply {
        Reply { text: text.into(), is_error: false }
    }
    pub fn err(text: impl Into<String>) -> Reply {
        Reply { text: text.into(), is_error: true }
    }
}

/// A call that passed the allowlist, waiting for the app to answer.
pub struct Request {
    pub call: Call,
    pub reply: Sender<Reply>,
}

/// Where the key file lives: the ToneStrand folder in the person's config folder.
pub fn config_dir() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("ToneStrand"))
}

pub struct Server {
    pub rx: Receiver<Request>,
    pub port: u16,
    stop: Arc<AtomicBool>,
    file: PathBuf,
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn random_key() -> Result<String, String> {
    let mut b = [0u8; 24];
    getrandom::getrandom(&mut b).map_err(|e| format!("no random numbers: {e}"))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

impl Server {
    /// Listen on 127.0.0.1 (a free port) and write the key file in `dir`.
    pub fn start(dir: &Path) -> Result<Server, String> {
        Server::start_with_idle(dir, IDLE_WAIT)
    }

    /// `start`, with how long a connection may send nothing before it is closed.
    fn start_with_idle(dir: &Path, idle: Duration) -> Result<Server, String> {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).map_err(|e| format!("could not listen: {e}"))?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let key = random_key()?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let file = dir.join(FILE);
        write_private(&file, &json!({"port": port, "key": key}).to_string())?;
        let (tx, rx) = channel::<Request>();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let open = Arc::new(AtomicUsize::new(0));
        std::thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if open.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
                            continue; // dropped: closed at once
                        }
                        open.fetch_add(1, Ordering::Relaxed);
                        let (tx, key, flag, open) = (tx.clone(), key.clone(), flag.clone(), open.clone());
                        std::thread::spawn(move || {
                            serve(stream, &key, tx, &flag, idle);
                            open.fetch_sub(1, Ordering::Relaxed);
                        });
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(100)),
                }
            }
        });
        Ok(Server { rx, port, stop, file })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = std::fs::remove_file(&self.file);
    }
}

/// The key file is readable by the person only where the system allows it.
fn write_private(path: &Path, text: &str) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f =
            std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path).map_err(|e| e.to_string())?;
        f.write_all(text.as_bytes()).map_err(|e| e.to_string())
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, text).map_err(|e| e.to_string())
    }
}

fn serve(stream: TcpStream, key: &str, tx: Sender<Request>, stop: &AtomicBool, idle: Duration) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut out = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let mut started: Option<Instant> = None;
    let mut idle_since = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        // At most 1 MiB per line, so a stray program cannot make the app hold an endless line in memory. A read that
        // times out half way keeps what it got: `line` is cleared only after a whole line was answered.
        let room = (1u64 << 20) + 1 - line.len().min(1 << 20) as u64;
        match (&mut reader).take(room).read_line(&mut line) {
            Ok(0) => return,
            Ok(_) if line.len() > 1 << 20 => return,
            Ok(_) if !line.ends_with('\n') => return,
            Ok(_) => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                if line.is_empty() {
                    started = None;
                    if idle_since.elapsed() > idle {
                        return;
                    }
                } else if started.get_or_insert_with(Instant::now).elapsed() > PARTIAL_LINE_WAIT {
                    return;
                }
                continue;
            }
            Err(_) => return,
        }
        started = None;
        let reply = answer(&line, key, &tx);
        line.clear();
        idle_since = Instant::now();
        let msg = json!({"text": reply.text, "is_error": reply.is_error}).to_string();
        if writeln!(out, "{msg}").is_err() {
            return;
        }
    }
}

fn answer(line: &str, key: &str, tx: &Sender<Request>) -> Reply {
    let Ok(v) = serde_json::from_str::<Value>(line) else { return Reply::err("not a request") };
    // A client proves it has the right key file (and that this is not some other program on a stale port) before it
    // sends the key: the answer can only be made by whoever knows the key.
    if let Some(nonce) = v.get("hello").and_then(Value::as_str) {
        return Reply::ok(proof(key, nonce));
    }
    if !v.get("key").and_then(Value::as_str).is_some_and(|k| same(k, key)) {
        return Reply::err("not allowed: wrong key");
    }
    // A bridge from another build (the AI app was not restarted after an update) has another tool list: say so.
    // A bridge too old to send its build gets no check.
    if let Some(theirs) = v.get("build").and_then(Value::as_str) {
        if theirs != protocol::build_id() {
            return Reply::err(BUILD_MISMATCH);
        }
    }
    let tool = v.get("tool").and_then(Value::as_str).unwrap_or("");
    let call = match parse_call(tool, v.get("args").unwrap_or(&Value::Null)) {
        Ok(c) => c,
        Err(e) => return Reply::err(e.to_string()),
    };
    let (rtx, rrx) = channel();
    if tx.send(Request { call, reply: rtx }).is_err() {
        return Reply::err("ToneStrand is closing");
    }
    rrx.recv_timeout(ANSWER_WAIT + LISTEN_EXTRA).unwrap_or_else(|_| Reply::err("timed out: nobody answered"))
}

/// What the app answers to a client's `hello`: a hash of the key and the client's nonce. Not a secret in itself and
/// not a signature, only a check that the other end knows the key before the client hands the key over.
fn proof(key: &str, nonce: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (key, nonce, "tonestrand").hash(&mut h);
    format!("{:016x}", h.finish())
}

/// Make one call to the running app (what `tonestrand --mcp` does for each tool call).
pub fn call(dir: &Path, tool: &str, args: &Value) -> Result<Reply, String> {
    let text = std::fs::read_to_string(dir.join(FILE)).map_err(|_| NOT_RUNNING.to_owned())?;
    let cfg: Value = serde_json::from_str(&text).map_err(|_| NOT_RUNNING.to_owned())?;
    let port = cfg.get("port").and_then(Value::as_u64).ok_or(NOT_RUNNING)? as u16;
    let key = cfg.get("key").and_then(Value::as_str).ok_or(NOT_RUNNING)?;
    let mut s = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), Duration::from_secs(2))
        .map_err(|_| NOT_RUNNING.to_owned())?;
    s.set_read_timeout(Some(ANSWER_WAIT + LISTEN_EXTRA + Duration::from_secs(5))).map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(s.try_clone().map_err(|e| e.to_string())?);
    // First check that whatever listens on this port is the app that wrote the file (the file can be left behind by a
    // crash, and the port reused by another program), and only then send the key.
    let mut nonce = [0u8; 8];
    getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
    let nonce: String = nonce.iter().map(|x| format!("{x:02x}")).collect();
    writeln!(s, "{}", json!({"hello": nonce})).map_err(|e| e.to_string())?;
    let mut hi = String::new();
    reader.read_line(&mut hi).map_err(|_| NOT_RUNNING.to_owned())?;
    let ok = serde_json::from_str::<Value>(&hi).ok().and_then(|v| v.get("text").and_then(Value::as_str).map(str::to_owned));
    if ok.as_deref() != Some(proof(key, &nonce).as_str()) {
        return Err(format!("{NOT_RUNNING} (If ToneStrand was just updated, close it and open it again.)"));
    }
    writeln!(s, "{}", json!({"key": key, "tool": tool, "args": args, "build": protocol::build_id()})).map_err(|e| e.to_string())?;
    let mut line = String::new();
    reader.read_line(&mut line).map_err(|e| format!("no answer from ToneStrand: {e}"))?;
    let v: Value = serde_json::from_str(&line).map_err(|_| "ToneStrand sent something unreadable".to_owned())?;
    Ok(Reply {
        text: v.get("text").and_then(Value::as_str).unwrap_or("").to_owned(),
        is_error: v.get("is_error").and_then(Value::as_bool).unwrap_or(true),
    })
}

/// What a call answers when the AI app's connection to ToneStrand is from another build than the window.
pub const BUILD_MISMATCH: &str = "The AI app is still using an older or newer ToneStrand connection than the open ToneStrand window, \
so it may not know all the tools. Close the AI app completely, open it again and start a new chat.";

pub const NOT_RUNNING: &str =
    "ToneStrand is not running, or the assistant is turned off. Open ToneStrand and turn it on in Settings > Assistant.";

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tonestrand-llm-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    /// Answer every request with the tool's name.
    fn echo(server: &Server) {
        while let Ok(r) = server.rx.recv_timeout(Duration::from_secs(3)) {
            let _ = r.reply.send(Reply::ok(r.call.tool()));
        }
    }

    #[test]
    fn a_call_from_another_build_is_told_to_restart_and_never_reaches_the_app() {
        let d = dir("build");
        let server = Server::start(&d).unwrap();
        let cfg: Value = serde_json::from_str(&std::fs::read_to_string(d.join(FILE)).unwrap()).unwrap();
        let key = cfg["key"].as_str().unwrap().to_owned();
        let (tx, rx) = channel();
        let line = |build: Option<&str>| {
            let mut v = json!({"key": key, "tool": "get_loaded_preset", "args": {}});
            if let Some(b) = build {
                v["build"] = json!(b);
            }
            v.to_string()
        };
        assert_eq!(answer(&line(Some("0000")), &key, &tx), Reply::err(BUILD_MISMATCH));
        assert!(rx.try_recv().is_err());
        // The same build, or a bridge too old to send one, gets through.
        let t = std::thread::spawn(move || {
            let r = rx.recv_timeout(Duration::from_secs(3)).unwrap();
            r.reply.send(Reply::ok("fine")).unwrap();
        });
        assert_eq!(answer(&line(Some(&protocol::build_id())), &key, &tx), Reply::ok("fine"));
        t.join().unwrap();
        drop(server);
    }

    #[test]
    fn a_call_reaches_the_app_and_the_answer_comes_back() {
        let d = dir("ok");
        let server = Server::start(&d).unwrap();
        let d2 = d.clone();
        let client = std::thread::spawn(move || call(&d2, "get_loaded_preset", &json!({})));
        let r = server.rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(r.call.tool(), "get_loaded_preset");
        r.reply.send(Reply::ok("hello")).unwrap();
        assert_eq!(client.join().unwrap().unwrap(), Reply::ok("hello"));
        drop(server);
        assert!(!d.join(FILE).exists(), "the key file goes with the server");
    }

    #[test]
    fn an_unlisted_tool_never_reaches_the_app() {
        let d = dir("deny");
        let server = Server::start(&d).unwrap();
        let r = call(&d, "write_slot", &json!({})).unwrap();
        assert!(r.is_error && r.text.contains("not a tool"), "{r:?}");
        assert!(server.rx.try_recv().is_err());
    }

    #[test]
    fn a_wrong_key_is_refused_and_nothing_reaches_the_app() {
        let d = dir("key");
        let server = Server::start(&d).unwrap();
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, server.port)).unwrap();
        writeln!(s, "{}", json!({"key": "guess", "tool": "get_loaded_preset", "args": {}})).unwrap();
        let mut line = String::new();
        BufReader::new(s).read_line(&mut line).unwrap();
        assert!(line.contains("wrong key"), "{line}");
        assert!(server.rx.try_recv().is_err());
    }

    #[test]
    fn no_server_gives_a_plain_message() {
        let d = dir("none");
        assert_eq!(call(&d, "get_rig", &json!({})), Err(NOT_RUNNING.to_owned()));
    }

    #[test]
    fn the_server_listens_on_the_loopback_only() {
        let d = dir("lo");
        let server = Server::start(&d).unwrap();
        let _ = std::thread::spawn(move || echo(&server));
        let text = std::fs::read_to_string(d.join(FILE)).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        let port = v["port"].as_u64().unwrap() as u16;
        let s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        assert!(s.peer_addr().unwrap().ip().is_loopback());
        assert_eq!(v["key"].as_str().unwrap().len(), 48);
    }

    #[test]
    fn a_half_sent_line_survives_a_pause() {
        let d = dir("partial");
        let server = Server::start(&d).unwrap();
        let key =
            serde_json::from_str::<Value>(&std::fs::read_to_string(d.join(FILE)).unwrap()).unwrap()["key"].as_str().unwrap().to_owned();
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, server.port)).unwrap();
        let req = json!({"key": key, "tool": "get_loaded_preset", "args": {}}).to_string();
        let (a, b) = req.split_at(10);
        s.write_all(a.as_bytes()).unwrap();
        std::thread::sleep(Duration::from_millis(2600)); // longer than the 2 s read timeout
        writeln!(s, "{b}").unwrap();
        let r = server.rx.recv_timeout(Duration::from_secs(3)).expect("the whole line is one request");
        assert_eq!(r.call.tool(), "get_loaded_preset");
        r.reply.send(Reply::ok("fine")).unwrap();
        let mut line = String::new();
        BufReader::new(s).read_line(&mut line).unwrap();
        assert!(line.contains("fine"), "{line}");
    }

    #[test]
    fn connections_are_capped() {
        let d = dir("cap");
        let server = Server::start(&d).unwrap();
        let held: Vec<TcpStream> = (0..MAX_CONNECTIONS).map(|_| TcpStream::connect((Ipv4Addr::LOCALHOST, server.port)).unwrap()).collect();
        std::thread::sleep(Duration::from_millis(500));
        let mut extra = TcpStream::connect((Ipv4Addr::LOCALHOST, server.port)).unwrap();
        extra.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut buf = [0u8; 8];
        assert_eq!(extra.read(&mut buf).unwrap_or(0), 0, "the extra connection is closed without an answer");
        drop(held);
    }

    #[test]
    fn a_connection_that_sends_nothing_is_closed_and_frees_its_place() {
        let d = dir("idle");
        let server = Server::start_with_idle(&d, Duration::from_millis(100)).unwrap();
        let mut held: Vec<TcpStream> =
            (0..MAX_CONNECTIONS).map(|_| TcpStream::connect((Ipv4Addr::LOCALHOST, server.port)).unwrap()).collect();
        // Each read times out after 2 s, so an idle connection is noticed on the next round.
        std::thread::sleep(Duration::from_millis(4500));
        let mut buf = [0u8; 8];
        held[0].set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        assert_eq!(held[0].read(&mut buf).unwrap_or(1), 0, "the idle connection was closed by the app");
        let mut again = TcpStream::connect((Ipv4Addr::LOCALHOST, server.port)).unwrap();
        writeln!(again, "{}", json!({"hello": "x"})).unwrap();
        let mut line = String::new();
        BufReader::new(again).read_line(&mut line).unwrap();
        assert!(line.contains("is_error"), "a new connection is served again: {line}");
    }

    #[test]
    fn a_stale_key_file_with_another_program_on_the_port_gets_no_key() {
        let d = dir("stale");
        std::fs::create_dir_all(&d).unwrap();
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        std::fs::write(d.join(FILE), json!({"port": l.local_addr().unwrap().port(), "key": "secret"}).to_string()).unwrap();
        let t = std::thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut first = String::new();
            r.read_line(&mut first).unwrap();
            let mut s = s;
            writeln!(s, "{}", json!({"text": "wrong", "is_error": false})).unwrap();
            let mut second = String::new();
            let _ = r.read_line(&mut second);
            (first, second)
        });
        assert!(call(&d, "get_rig", &json!({})).is_err());
        let (first, second) = t.join().unwrap();
        assert!(first.contains("hello") && !first.contains("secret"));
        assert!(second.is_empty(), "the key was never sent: {second}");
    }
}
