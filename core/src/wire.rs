//! The two ways bytes reach the pedal: its USB bulk endpoints directly, or a
//! ToneStrand Box on the network that carries those same transfers over a WebSocket.

use nusb::MaybeFuture;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

pub trait Wire: Send {
    /// Send one bulk OUT transfer.
    fn send(&mut self, bytes: &[u8]) -> Result<(), String>;
    /// Receive the next bulk IN transfer, or Err("timeout") when none arrives in time.
    fn recv(&mut self, timeout: Duration) -> Result<Vec<u8>, String>;
    /// Called regularly while idle; the box wants a frame at least every 5 s.
    fn idle(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn describe(&self) -> String;
    /// The pedal's USB product id, when the link knows it: it tells a Helix LT from a Floor, which the name does not.
    fn product_id(&self) -> Option<u16> {
        None
    }
    /// A link that needs gentler pacing of large transfers (the ToneStrand Box relays USB over Wi-Fi).
    fn slow(&self) -> bool {
        false
    }
}

pub const TIMEOUT: &str = "timeout";

/// How long a write to the box may block before the link counts as lost (a stalled peer, a Wi-Fi link that went away).
const BOX_WRITE_TIMEOUT: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 10_000 });
/// How long a box may take to say hello once the link is open, whatever else it sends meanwhile.
const HELLO_WAIT: Duration = Duration::from_millis(if cfg!(test) { 800 } else { 10_000 });

// ---------------------------------------------------------------------- USB ---

/// Line 6's USB vendor id.
pub const LINE6_VID: u16 = 0x0e41;
const EP_OUT: u8 = 0x01;
const EP_IN: u8 = 0x81;

#[derive(Clone, Debug)]
pub struct UsbPedal {
    pub product: String,
    pub pid: u16,
    #[allow(dead_code)] // tells two identical pedals apart; not shown yet
    pub serial: String,
}

/// Every USB device the system lists. nusb 0.2 cannot list devices on Android (it hands out one device at a time
/// through the system's USB service), so there the list is empty and no pedal shows up over USB.
#[cfg(not(target_os = "android"))]
fn usb_devices() -> Result<Vec<nusb::DeviceInfo>, String> {
    nusb::list_devices().wait().map(|d| d.collect()).map_err(|e| e.to_string())
}

#[cfg(target_os = "android")]
fn usb_devices() -> Result<Vec<nusb::DeviceInfo>, String> {
    Ok(Vec::new())
}

pub fn list_usb_pedals() -> Vec<UsbPedal> {
    if crate::offline::is_offline() {
        return Vec::new();
    }
    let Ok(devices) = usb_devices() else {
        return Vec::new();
    };
    devices
        .into_iter()
        .filter(|d| d.vendor_id() == LINE6_VID)
        .map(|d| UsbPedal {
            product: d.product_string().map(|s| s.trim().to_owned()).unwrap_or_else(|| format!("Line 6 device {:04x}", d.product_id())),
            pid: d.product_id(),
            serial: d.serial_number().unwrap_or("").trim().to_owned(),
        })
        .collect()
}

pub struct UsbWire {
    name: String,
    pid: u16,
    _interface: nusb::Interface,
    out_ep: nusb::Endpoint<nusb::transfer::Bulk, nusb::transfer::Out>,
    in_ep: nusb::Endpoint<nusb::transfer::Bulk, nusb::transfer::In>,
    /// Size of each read asked of the pedal: 512 bytes, rounded up to whole packets as nusb requires.
    in_len: usize,
}

impl UsbWire {
    pub fn open(pid: u16) -> Result<UsbWire, String> {
        if crate::offline::is_offline() {
            return Err(crate::offline::REFUSAL.into());
        }
        let info = usb_devices()?
            .into_iter()
            .find(|d| d.vendor_id() == LINE6_VID && d.product_id() == pid)
            .ok_or("the pedal is no longer plugged in")?;
        let name = info.product_string().unwrap_or("Helix").trim().to_owned();
        let device = info.open().wait().map_err(|e| format!("could not open the pedal ({e}); is another editor running?"))?;
        // Claim, release and claim again: the release clears the pedal's
        // per-channel state left from an earlier connection.
        drop(device.claim_interface(0).wait().map_err(|e| format!("could not claim the pedal: {e}"))?);
        let interface = device.claim_interface(0).wait().map_err(|e| format!("could not claim the pedal: {e}"))?;
        let mut out_ep = interface
            .endpoint::<nusb::transfer::Bulk, nusb::transfer::Out>(EP_OUT)
            .map_err(|e| format!("could not claim the pedal: {e}"))?;
        let mut in_ep =
            interface.endpoint::<nusb::transfer::Bulk, nusb::transfer::In>(EP_IN).map_err(|e| format!("could not claim the pedal: {e}"))?;
        // Before any transfer is queued (clearing a halt with transfers pending is not allowed).
        let _ = out_ep.clear_halt().wait();
        let _ = in_ep.clear_halt().wait();
        let packet = in_ep.max_packet_size().max(1);
        let in_len = 512usize.div_ceil(packet) * packet;
        in_ep.submit(nusb::transfer::Buffer::new(in_len));
        Ok(UsbWire { name, pid, _interface: interface, out_ep, in_ep, in_len })
    }
}

/// Wakes this thread when a USB transfer completes.
struct Unpark(std::thread::Thread);

impl std::task::Wake for Unpark {
    fn wake(self: std::sync::Arc<Self>) {
        self.0.unpark();
    }
    fn wake_by_ref(self: &std::sync::Arc<Self>) {
        self.0.unpark();
    }
}

/// Wait for a cancel-safe future until `deadline`, sleeping in between: the transfer's own
/// wake-up unparks the thread, so nothing spins. None when the deadline passes first (the
/// future is then dropped, which nusb's `next_complete` allows).
fn wait_until<F: std::future::Future>(f: F, deadline: Instant) -> Option<F::Output> {
    use std::task::{Context, Poll, Waker};
    let waker = Waker::from(std::sync::Arc::new(Unpark(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut f = std::pin::pin!(f);
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return Some(v);
        }
        let now = Instant::now();
        if now >= deadline {
            return None;
        }
        // Wakes early on unpark (or spuriously); the loop just polls again.
        std::thread::park_timeout(deadline - now);
    }
}

impl Wire for UsbWire {
    fn product_id(&self) -> Option<u16> {
        Some(self.pid)
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        let mut buf = nusb::transfer::Buffer::new(bytes.len());
        buf.extend_from_slice(bytes);
        self.out_ep.submit(buf);
        if let Some(c) = wait_until(self.out_ep.next_complete(), Instant::now() + Duration::from_secs(2)) {
            return c.status.map_err(|e| format!("USB write failed: {e}"));
        }
        self.out_ep.cancel_all();
        // Collect the cancelled transfer now, or the next send would take its
        // "cancelled" result for its own.
        let until = Instant::now() + Duration::from_millis(500);
        while self.out_ep.pending() > 0 && wait_until(self.out_ep.next_complete(), until).is_some() {}
        Err("USB write timed out".into())
    }

    fn recv(&mut self, timeout: Duration) -> Result<Vec<u8>, String> {
        let c = wait_until(self.in_ep.next_complete(), Instant::now() + timeout).ok_or_else(|| TIMEOUT.to_string())?;
        let data = c.buffer.into_vec();
        // Always keep one read waiting, even after a failed one: an empty queue
        // would leave every later read with nothing to wait on.
        self.in_ep.submit(nusb::transfer::Buffer::new(self.in_len));
        c.status.map_err(|e| format!("USB read failed: {e}"))?;
        Ok(data)
    }

    fn describe(&self) -> String {
        format!("{} (USB)", self.name)
    }
}

// --------------------------------------------------------------- ToneStrand Box ---

pub struct BoxWire {
    name: String,
    /// As the box's hello gives it.
    pid: Option<u16>,
    ws: tungstenite::WebSocket<BoxStream>,
    last_sent: Instant,
}

impl BoxWire {
    /// Open `ws://<host>/raw` with the box's token and read its hello.
    pub fn open(host: &str, token: &str, label: &str) -> Result<BoxWire, String> {
        use tungstenite::client::IntoClientRequest;
        if crate::offline::is_offline() {
            return Err(crate::offline::REFUSAL.into());
        }
        // "192.168.1.5" or, for a box behind a forwarder, "192.168.1.5:8080".
        let (host, port) = split_port(host);
        let url_host = crate::boxes::url_host(host);
        let addr: SocketAddr = format!("{url_host}:{port}")
            .to_socket_addrs()
            .map_err(|e| format!("could not find {host}: {e}"))?
            .next()
            .ok_or_else(|| format!("could not find {host}"))?;
        let stream =
            TcpStream::connect_timeout(&addr, Duration::from_secs(4)).map_err(|e| format!("the box at {host} did not answer: {e}"))?;
        let _ = stream.set_nodelay(true);
        // No socket timeouts at all: after one, Windows leaves the socket's state undefined and a reply that arrives at
        // that moment can be lost. `BoxStream` reads on a thread of its own and does the timing itself.
        let stream = BoxStream::new(stream, BOX_WRITE_TIMEOUT).map_err(|e| e.to_string())?;
        let at = if port == 80 { url_host.clone() } else { format!("{url_host}:{port}") };
        let mut req = format!("ws://{at}/raw").into_client_request().map_err(|e| e.to_string())?;
        req.headers_mut().insert("Authorization", format!("Bearer {token}").parse().map_err(|_| "bad token")?);
        let mut stream = stream;
        stream.wait_for_reads = Some(Duration::from_secs(5));
        let (mut ws, _) = tungstenite::client(req, stream).map_err(|e| format!("the box refused the link: {e}"))?;

        // The hello comes first, before any transfer.
        // Anything else (pings, stray data) is skipped, but only for so long: a box that keeps sending it and never says hello
        // would otherwise hold the connection for ever.
        let hello_by = Instant::now() + HELLO_WAIT;
        let hello = loop {
            match ws.read() {
                Ok(tungstenite::Message::Text(t)) => break t.to_string(),
                Ok(tungstenite::Message::Close(_)) => return Err("the box closed the link".into()),
                Ok(_) if Instant::now() < hello_by => continue,
                Ok(_) => return Err("the box did not say hello in time".into()),
                Err(e) => return Err(format!("the box did not say hello: {e}")),
            }
        };
        ws.get_mut().wait_for_reads = None;
        let v: serde_json::Value = serde_json::from_str(&hello).map_err(|e| e.to_string())?;
        match v.get("t").and_then(|t| t.as_str()) {
            Some("hello") => {}
            Some("error") => {
                let code = v.get("code").and_then(|c| c.as_str()).unwrap_or("?");
                return Err(explain_box_error(code));
            }
            _ => return Err(format!("unexpected first message from the box: {hello}")),
        }
        let proto = v.get("proto").and_then(|p| p.as_i64()).unwrap_or(-1);
        if proto != 0 {
            return Err(format!("the box speaks relay protocol {proto}; this app knows 0"));
        }
        if v.get("pid").is_none_or(|p| p.is_null()) {
            return Err("no pedal is plugged into the box".into());
        }
        let product = v.get("product").and_then(|p| p.as_str()).unwrap_or("Helix").trim().to_owned();
        let pid = v.get("pid").and_then(|p| p.as_u64()).and_then(|p| u16::try_from(p).ok());
        Ok(BoxWire { name: format!("{product} via {label}"), pid, ws, last_sent: Instant::now() })
    }
}

/// A box address with an optional port ("192.168.1.5", "192.168.1.5:8080"; an IPv6 address has none): the host and the port.
fn split_port(addr: &str) -> (&str, u16) {
    if let Some((h, p)) = addr.rsplit_once(':') {
        if !h.contains(':') && !p.is_empty() {
            if let Ok(p) = p.parse::<u16>() {
                return (h, p);
            }
        }
    }
    (addr, 80)
}

pub fn explain_box_error(code: &str) -> String {
    match code {
        "relay_unavailable" => "relay mode is off on the box - turn it on in the box panel".into(),
        "busy" => "another computer is using the pedal through this box".into(),
        "box_session_open" => "the box is using the pedal itself; turn relay mode on and replug the pedal".into(),
        "unauthorized" => "the box did not accept this computer's pairing; pair again".into(),
        "origin_not_allowed" => "the box refused the connection's origin".into(),
        "oversize" => "a message was too big for the box".into(),
        "usb_error" => "the box lost USB contact with the pedal".into(),
        other => format!("the box reported: {other}"),
    }
}

/// The socket to a box, as tungstenite sees it, with no timeout set on the socket itself.
///
/// A receive timeout on a Windows socket (SO_RCVTIMEO) leaves the socket in an undefined state: the read may be
/// cancelled just as data arrives, and that data is lost (Rust then reports error 997 or 10060). Reading on after it
/// breaks the WebSocket framing. So reads happen on a thread that blocks without any timeout and hands over what it
/// got; "nothing yet" is `WouldBlock` for tungstenite, which keeps a half-read frame and carries on. Writes go through
/// a thread too, so a stalled box ends a write by closing the socket instead of by a send timeout.
struct BoxStream {
    sock: TcpStream,
    chunks: std::sync::mpsc::Receiver<std::io::Result<Vec<u8>>>,
    /// What came in and has not been read yet; `pos` is how much of `ready` is used.
    ready: Vec<u8>,
    pos: usize,
    /// An error (or end of stream) that came in while waiting; handed out once the data before it is read.
    failed: Option<std::io::Result<()>>,
    out: Option<std::sync::mpsc::Sender<Vec<u8>>>,
    out_done: std::sync::mpsc::Receiver<std::io::Result<()>>,
    write_timeout: Duration,
    /// While set, a read waits this long for data instead of returning `WouldBlock` (the handshake and the hello).
    wait_for_reads: Option<Duration>,
}

impl BoxStream {
    fn new(sock: TcpStream, write_timeout: Duration) -> std::io::Result<Self> {
        use std::io::Read as _;
        use std::io::Write as _;
        let (tx, chunks) = std::sync::mpsc::channel();
        let mut reader = sock.try_clone()?;
        std::thread::Builder::new().name("box-read".into()).spawn(move || {
            let mut buf = vec![0u8; 16 * 1024];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break, // the sender is dropped: end of stream
                    Ok(n) => {
                        if tx.send(Ok(buf[..n].to_vec())).is_err() {
                            break;
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        break;
                    }
                }
            }
        })?;
        let (out, out_rx) = std::sync::mpsc::channel::<Vec<u8>>();
        let (done_tx, out_done) = std::sync::mpsc::channel();
        let mut writer = sock.try_clone()?;
        std::thread::Builder::new().name("box-write".into()).spawn(move || {
            while let Ok(bytes) = out_rx.recv() {
                let r = writer.write_all(&bytes).and_then(|_| writer.flush());
                if done_tx.send(r).is_err() {
                    break;
                }
            }
        })?;
        Ok(BoxStream {
            sock,
            chunks,
            ready: Vec::new(),
            pos: 0,
            failed: None,
            out: Some(out),
            out_done,
            write_timeout,
            wait_for_reads: None,
        })
    }

    fn take_incoming(&mut self, got: Result<std::io::Result<Vec<u8>>, ()>) {
        match got {
            Ok(Ok(v)) => {
                self.ready = v;
                self.pos = 0;
            }
            Ok(Err(e)) => self.failed = Some(Err(e)),
            Err(()) => self.failed = Some(Ok(())),
        }
    }

    /// Wait up to `t` for something to read; true when there is (data, or the end of the stream, or an error).
    fn wait_readable(&mut self, t: Duration) -> bool {
        use std::sync::mpsc::RecvTimeoutError::{Disconnected, Timeout};
        if self.pos < self.ready.len() || self.failed.is_some() {
            return true;
        }
        match self.chunks.recv_timeout(t) {
            Ok(c) => self.take_incoming(Ok(c)),
            Err(Timeout) => return false,
            Err(Disconnected) => self.take_incoming(Err(())),
        }
        true
    }
}

impl std::io::Read for BoxStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.ready.len() && self.failed.is_none() {
            let got = match self.wait_for_reads {
                Some(t) => self.chunks.recv_timeout(t).map_err(|e| match e {
                    std::sync::mpsc::RecvTimeoutError::Timeout => Some(std::io::Error::from(std::io::ErrorKind::TimedOut)),
                    std::sync::mpsc::RecvTimeoutError::Disconnected => None,
                }),
                None => self.chunks.try_recv().map_err(|e| match e {
                    std::sync::mpsc::TryRecvError::Empty => Some(std::io::Error::from(std::io::ErrorKind::WouldBlock)),
                    std::sync::mpsc::TryRecvError::Disconnected => None,
                }),
            };
            match got {
                Ok(c) => self.take_incoming(Ok(c)),
                Err(Some(e)) => return Err(e),
                Err(None) => self.take_incoming(Err(())),
            }
        }
        if self.pos < self.ready.len() {
            let n = buf.len().min(self.ready.len() - self.pos);
            buf[..n].copy_from_slice(&self.ready[self.pos..self.pos + n]);
            self.pos += n;
            return Ok(n);
        }
        match self.failed.take() {
            Some(Err(e)) => Err(e),
            _ => {
                self.failed = Some(Ok(()));
                Ok(0)
            }
        }
    }
}

impl std::io::Write for BoxStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let gone = || std::io::Error::from(std::io::ErrorKind::BrokenPipe);
        self.out.as_ref().ok_or_else(gone)?.send(buf.to_vec()).map_err(|_| gone())?;
        match self.out_done.recv_timeout(self.write_timeout) {
            Ok(Ok(())) => Ok(buf.len()),
            Ok(Err(e)) => Err(e),
            Err(_) => {
                // The box does not take data. Closing the socket frees the writer thread; the link is over.
                let _ = self.sock.shutdown(std::net::Shutdown::Both);
                self.out = None;
                Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "the box stopped taking data"))
            }
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Drop for BoxStream {
    fn drop(&mut self) {
        // Frees the reader and writer threads.
        let _ = self.sock.shutdown(std::net::Shutdown::Both);
    }
}

impl Wire for BoxWire {
    fn product_id(&self) -> Option<u16> {
        self.pid
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.last_sent = Instant::now();
        self.ws.send(tungstenite::Message::Binary(bytes.to_vec().into())).map_err(|e| format!("lost the box: {e}"))
    }

    fn recv(&mut self, timeout: Duration) -> Result<Vec<u8>, String> {
        let deadline = Instant::now() + timeout.max(Duration::from_millis(1));
        loop {
            match self.ws.read() {
                Ok(tungstenite::Message::Binary(b)) => return Ok(b.to_vec()),
                Ok(tungstenite::Message::Text(text)) => {
                    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
                    match v.get("t").and_then(|t| t.as_str()) {
                        Some("pong") => continue,
                        Some("pedal_detached") => return Err("the pedal was unplugged from the box".into()),
                        Some("closing") => return Err("the box closed the link (it heard nothing for too long)".into()),
                        Some("error") => {
                            let code = v.get("code").and_then(|c| c.as_str()).unwrap_or("?");
                            return Err(explain_box_error(code));
                        }
                        _ => continue,
                    }
                }
                Ok(tungstenite::Message::Close(_)) => return Err("the box closed the link".into()),
                Ok(_) => continue,
                // Nothing more yet. A half-read frame stays in tungstenite; the next call goes on with it.
                Err(tungstenite::Error::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if !self.ws.get_mut().wait_readable(left) {
                        return Err(TIMEOUT.into());
                    }
                }
                Err(e) => return Err(format!("lost the box: {e}")),
            }
        }
    }

    fn idle(&mut self) -> Result<(), String> {
        // The box drops a client that sends nothing for 6 s; ping after 3 s of quiet. (The session calls this while it waits
        // for a reply too, so a slow one doesn't cost the link.)
        if self.last_sent.elapsed() > Duration::from_secs(3) {
            self.last_sent = Instant::now();
            self.ws.send(tungstenite::Message::Text(r#"{"t":"ping"}"#.into())).map_err(|e| format!("lost the box: {e}"))?;
        }
        Ok(())
    }

    fn describe(&self) -> String {
        self.name.clone()
    }

    fn slow(&self) -> bool {
        true
    }
}

impl Drop for BoxWire {
    fn drop(&mut self) {
        let _ = self.ws.close(None);
        let _ = self.ws.flush();
    }
}

#[cfg(test)]
mod split_port_tests {
    use super::split_port;

    #[test]
    fn a_box_address_splits_into_host_and_port() {
        assert_eq!(split_port("192.168.1.5"), ("192.168.1.5", 80));
        assert_eq!(split_port("192.168.1.5:8080"), ("192.168.1.5", 8080));
        assert_eq!(split_port("box.local:1"), ("box.local", 1));
        // An IPv6 address has colons of its own and no port.
        assert_eq!(split_port("fe80::1"), ("fe80::1", 80));
        assert_eq!(split_port("::1"), ("::1", 80));
        // Not a port: the whole text is the host.
        assert_eq!(split_port("host:"), ("host:", 80));
        assert_eq!(split_port("host:70000"), ("host:70000", 80));
        assert_eq!(split_port("host:abc"), ("host:abc", 80));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll, Waker};

    /// Ready once another thread says so, waking whoever waits.
    #[derive(Default)]
    struct Flag {
        done: bool,
        waker: Option<Waker>,
    }
    struct Waiting(Arc<Mutex<Flag>>);
    impl std::future::Future for Waiting {
        type Output = ();
        fn poll(self: std::pin::Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
            let mut f = self.0.lock().unwrap();
            if f.done {
                Poll::Ready(())
            } else {
                f.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }

    #[test]
    fn wait_until_wakes_on_completion_and_gives_up_at_the_deadline() {
        let flag = Arc::new(Mutex::new(Flag::default()));
        let other = flag.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            let mut f = other.lock().unwrap();
            f.done = true;
            if let Some(w) = f.waker.take() {
                w.wake();
            }
        });
        let t = Instant::now();
        assert_eq!(wait_until(Waiting(flag), t + Duration::from_secs(5)), Some(()));
        let took = t.elapsed();
        assert!(took >= Duration::from_millis(40) && took < Duration::from_secs(2), "{took:?}");

        let never = Arc::new(Mutex::new(Flag::default()));
        let t = Instant::now();
        assert_eq!(wait_until(Waiting(never), t + Duration::from_millis(60)), None);
        assert!(t.elapsed() >= Duration::from_millis(60));
    }
}

#[cfg(test)]
mod box_tests {
    use super::*;

    /// A box that keeps pinging and never says hello does not hold the connection for ever.
    #[test]
    fn a_box_that_only_pings_is_given_up_on() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            while done_rx.try_recv().is_err() {
                if ws.send(tungstenite::Message::Ping(Default::default())).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        let started = Instant::now();
        let r = BoxWire::open(&format!("127.0.0.1:{port}"), "token", "test box");
        assert!(r.is_err_and(|e| e.contains("hello")), "gave up with an error about the hello");
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
        let _ = done_tx.send(());
        server.join().unwrap();
    }

    /// A box that says hello and then never reads again.
    #[test]
    fn a_stalled_box_ends_a_write_with_an_error_instead_of_blocking() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            ws.send(tungstenite::Message::Text(r#"{"t":"hello","proto":0,"pid":1,"product":"Test"}"#.into())).unwrap();
            // Hold the connection open without reading until the test is over.
            let _ = done_rx.recv();
        });
        let mut wire = BoxWire::open(&format!("127.0.0.1:{port}"), "token", "test box").unwrap();
        let chunk = vec![0u8; 64 * 1024];
        let started = Instant::now();
        let mut failed = None;
        // Fill the socket buffers on both sides; then a write can only wait.
        for _ in 0..4000 {
            if let Err(e) = wire.send(&chunk) {
                failed = Some(e);
                break;
            }
        }
        let e = failed.expect("a write to a peer that never reads must fail at some point");
        assert!(e.contains("lost the box"), "{e}");
        assert!(started.elapsed() < Duration::from_secs(20), "it gave up by itself ({:?})", started.elapsed());
        let _ = done_tx.send(());
        drop(wire);
        server.join().unwrap();
    }

    /// One server frame by hand: FIN and opcode, then the length and the payload (unmasked, as a server sends them).
    fn frame(fin: bool, opcode: u8, payload: &[u8]) -> Vec<u8> {
        let mut f = vec![(if fin { 0x80 } else { 0 }) | opcode];
        match payload.len() {
            n if n < 126 => f.push(n as u8),
            n => {
                f.push(126);
                f.extend_from_slice(&(n as u16).to_be_bytes());
            }
        }
        f.extend_from_slice(payload);
        f
    }

    /// A box whose frames arrive in small pieces with pauses about as long as the reader's wait: every message must
    /// still come out whole and in order, however often a wait runs out in the middle of a frame.
    #[test]
    fn frames_that_arrive_in_pieces_around_the_wait_come_out_whole() {
        use std::io::Write as _;
        const MESSAGES: usize = 300;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            ws.send(tungstenite::Message::Text(r#"{"t":"hello","proto":0,"pid":1,"product":"Test"}"#.into())).unwrap();
            let raw = ws.get_mut();
            raw.set_nodelay(true).unwrap();
            let mut seed = 12345u32;
            let mut next = move || {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 16) as usize
            };
            for i in 0..MESSAGES {
                let payload: Vec<u8> = (0..(40 + i % 90)).map(|k| (i + k) as u8).collect();
                // Every third message is split in two WebSocket frames, with a pong in between (as the box's keepalive).
                let mut bytes = if i % 3 == 0 {
                    let (a, b) = payload.split_at(payload.len() / 2);
                    let mut v = frame(false, 2, a);
                    v.extend(frame(true, 10, b""));
                    v.extend(frame(true, 0, b));
                    v
                } else {
                    frame(true, 2, &payload)
                };
                // Cut it into pieces of 1 to 12 bytes, pausing 0 to 7 ms between them.
                while !bytes.is_empty() {
                    let n = (1 + next() % 12).min(bytes.len());
                    raw.write_all(&bytes[..n]).unwrap();
                    bytes.drain(..n);
                    let pause = next() % 8;
                    if pause > 0 {
                        std::thread::sleep(Duration::from_millis(pause as u64));
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(200));
        });
        let mut wire = BoxWire::open(&format!("127.0.0.1:{port}"), "token", "test box").unwrap();
        let mut timeouts = 0;
        let mut got = 0;
        while got < MESSAGES {
            // A wait of 1 to 6 ms, so that many of them end in the middle of a frame.
            match wire.recv(Duration::from_millis(1 + (got % 6) as u64)) {
                Ok(b) => {
                    let want: Vec<u8> = (0..(40 + got % 90)).map(|k| (got + k) as u8).collect();
                    assert_eq!(b, want, "message {got}");
                    got += 1;
                }
                Err(e) if e == TIMEOUT => timeouts += 1,
                Err(e) => panic!("after {got} messages: {e}"),
            }
        }
        assert!(timeouts > 50, "the waits should often run out ({timeouts})");
        drop(wire);
        server.join().unwrap();
    }

    /// A box that closes the link ends the read with an error, not with a wait that never finishes.
    #[test]
    fn a_closed_link_is_an_error_not_a_timeout() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            ws.send(tungstenite::Message::Text(r#"{"t":"hello","proto":0,"pid":1,"product":"Test"}"#.into())).unwrap();
            std::thread::sleep(Duration::from_millis(100));
            // Dropped: the socket closes.
        });
        let mut wire = BoxWire::open(&format!("127.0.0.1:{port}"), "token", "test box").unwrap();
        let started = Instant::now();
        let e = wire.recv(Duration::from_secs(5)).unwrap_err();
        assert!(e.contains("lost the box") || e.contains("closed"), "{e}");
        assert!(started.elapsed() < Duration::from_secs(3));
        server.join().unwrap();
    }
}
