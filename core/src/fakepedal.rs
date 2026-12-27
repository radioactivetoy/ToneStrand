//! A fake pedal behind the `Wire` trait, for testing `Session` without hardware: it
//! answers channel handshakes, reassembles each channel's byte stream, replies to
//! requests through a script, and can send "still there?" pings or fail a transfer.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::msgpack::Value;
use crate::proto::*;
use crate::session::{Session, SessionError};
use crate::wire::{Wire, TIMEOUT};

/// How the fake pedal answers one request.
pub enum Reply {
    Ok(Value),
    /// Status 255 with this error code.
    Refuse(i64),
    /// No answer at all.
    Silent,
    /// A success with a notification of the pedal's own sent on the same channel, before the reply or behind it.
    WithNotice {
        result: Value,
        event: i64,
        args: Value,
        behind: bool,
    },
}

type Script = Box<dyn FnMut(i64, &Value) -> Reply + Send>;

/// What the test can look at and steer while the session owns the wire.
#[derive(Default)]
pub struct Shared {
    /// Every request the session made: (opcode, args).
    pub requests: Vec<(i64, Value)>,
    /// Every frame the session sent: (pedal-side channel, message type, data bytes).
    pub frames: Vec<(u16, u16, usize)>,
    /// Allow this many more data frames, then fail every send (None: never fail).
    pub sends_left: Option<usize>,
    /// Data frames the session has sent so far.
    pub data_sent: usize,
    /// Fail every read once this many data frames have been sent (None: never fail).
    pub fail_reads_after: Option<usize>,
    /// Transfers waiting to be read by the session.
    pub inbox: VecDeque<Vec<u8>>,
    /// How many times the session called `Wire::idle` (the keepalive of a link such as the Box's).
    pub idles: usize,
    /// After a service on the control channel is opened, queue one more acknowledgement from that channel (as a real
    /// pedal does now and then), which a reader that takes any frame for an answer will mistake for the next one.
    pub stray_ack_after_control_open: bool,
    /// Count (and, with `ignore_early_opens`, ignore) a service opened while the pedal's answer to that channel's
    /// hello is still unread: the session went on before the pedal had been heard.
    pub ignore_early_opens: bool,
    pub early_opens: usize,
    /// Ignore this many service opens altogether (the pedal does not confirm them).
    pub ignore_opens: usize,
}

pub struct FakePedal {
    shared: Arc<Mutex<Shared>>,
    streams: HashMap<u16, StreamReader>,
    seq: HashMap<u16, u16>,
    script: Script,
}

impl FakePedal {
    pub fn new(script: impl FnMut(i64, &Value) -> Reply + Send + 'static) -> (FakePedal, Arc<Mutex<Shared>>) {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let fake = FakePedal { shared: shared.clone(), streams: HashMap::new(), seq: HashMap::new(), script: Box::new(script) };
        (fake, shared)
    }

    fn next_seq(&mut self, ch: u16) -> u16 {
        let s = self.seq.entry(ch).or_insert(0);
        *s = s.wrapping_add(1);
        *s
    }

    /// A frame from the pedal's node `ch` to the computer's node `host`.
    fn frame(&mut self, ch: u16, host: u16, msg_type: u16, body: &[u8]) -> Vec<u8> {
        let mut payload = Vec::new();
        let seq = self.next_seq(ch);
        ChannelHeader { seq, msg_type, ack: 0x1000 }.encode(&mut payload);
        payload.extend_from_slice(body);
        Frame::new(host, ch, payload).encode()
    }

    /// Put a message into the stream from pedal to computer, in frames.
    fn reply(&mut self, ch: u16, host: u16, service: u16, v: &Value) {
        let body = v.encode();
        let mut stream = Vec::new();
        stream.extend_from_slice(&2u16.to_le_bytes());
        stream.extend_from_slice(&service.to_le_bytes());
        stream.extend_from_slice(&(body.len() as u32).to_le_bytes());
        stream.extend_from_slice(&body);
        for chunk in stream.chunks(1024) {
            let f = self.frame(ch, host, MSG_DATA, chunk);
            self.shared.lock().unwrap().inbox.push_back(f);
        }
    }

    fn handle(&mut self, f: Frame) {
        let Some((hdr, body)) = ChannelHeader::decode(&f.payload) else { return };
        let (ch, host) = (f.dst, f.src);
        self.shared.lock().unwrap().frames.push((ch, hdr.msg_type, if hdr.has_data() { body.len() } else { 0 }));
        if f.flags == FLAG_HANDSHAKE || hdr.msg_type == MSG_HELLO {
            let ack = self.frame(ch, host, MSG_ACK, &[]);
            self.shared.lock().unwrap().inbox.push_back(ack);
            return;
        }
        if !hdr.has_data() || body.is_empty() {
            return; // an acknowledgement
        }
        // The service number rides in each message's stream prefix (bytes 2..4).
        let reader = self.streams.entry(ch).or_default();
        reader.push(body);
        for msg in reader.take_messages() {
            let (Some(txn), Some(opcode)) = (msg.get(key::TXN).and_then(Value::as_i64), msg.get(key::OPCODE).and_then(Value::as_i64))
            else {
                // Opening a service: just confirm.
                let unread_hello =
                    self.shared.lock().unwrap().inbox.iter().any(|b| Frame::decode_stream(b).0.iter().any(|fr| fr.src == ch));
                {
                    let mut s = self.shared.lock().unwrap();
                    if unread_hello {
                        s.early_opens += 1;
                    }
                    if (unread_hello && s.ignore_early_opens) || s.ignore_opens > 0 {
                        s.ignore_opens = s.ignore_opens.saturating_sub(1);
                        continue;
                    }
                }
                let ack = self.frame(ch, host, MSG_ACK, &[]);
                self.shared.lock().unwrap().inbox.push_back(ack);
                if ch == ChannelId::CONTROL.device && self.shared.lock().unwrap().stray_ack_after_control_open {
                    let stray = self.frame(ch, host, MSG_ACK, &[]);
                    self.shared.lock().unwrap().inbox.push_back(stray);
                }
                continue;
            };
            let args = msg.get(key::ARGS).cloned().unwrap_or(Value::Nil);
            self.shared.lock().unwrap().requests.push((opcode, args.clone()));
            let service = service_for(opcode);
            match (self.script)(opcode, &args) {
                Reply::Ok(result) => {
                    let v = Value::map(vec![(key::TXN, Value::int(txn)), (key::STATUS, Value::int(0)), (key::RESULT, result)]);
                    self.reply(ch, host, service, &v);
                }
                Reply::Refuse(code) => {
                    let v = Value::map(vec![
                        (key::TXN, Value::int(txn)),
                        (key::STATUS, Value::int(255)),
                        (key::RESULT, Value::map(vec![(key::ERROR_CODE, Value::int(code))])),
                    ]);
                    self.reply(ch, host, service, &v);
                }
                Reply::WithNotice { result, event, args, behind } => {
                    let notice = Value::map(vec![(key::EVENT, Value::int(event)), (key::EVENT_ARGS, args)]);
                    let v = Value::map(vec![(key::TXN, Value::int(txn)), (key::STATUS, Value::int(0)), (key::RESULT, result)]);
                    let order = if behind { [&v, &notice] } else { [&notice, &v] };
                    for m in order {
                        self.reply(ch, host, service, m);
                    }
                }
                Reply::Silent => {}
            }
        }
    }

    /// Queue a notification of the pedal's own (an event number and its arguments) on the events channel.
    pub fn notify(shared: &Arc<Mutex<Shared>>, event: i64, args: Value) {
        let v = Value::map(vec![(key::EVENT, Value::int(event)), (key::EVENT_ARGS, args)]);
        let body = v.encode();
        let mut stream = Vec::new();
        stream.extend_from_slice(&2u16.to_le_bytes());
        stream.extend_from_slice(&4u16.to_le_bytes());
        stream.extend_from_slice(&(body.len() as u32).to_le_bytes());
        stream.extend_from_slice(&body);
        let ch = ChannelId::EVENTS;
        let mut payload = Vec::new();
        ChannelHeader { seq: 100, msg_type: MSG_DATA, ack: 0x1000 }.encode(&mut payload);
        payload.extend_from_slice(&stream);
        shared.lock().unwrap().inbox.push_back(Frame::new(ch.host, ch.device, payload).encode());
    }

    /// Queue the pedal's "still there?" (type 0x10, no data) on a channel.
    pub fn ping(shared: &Arc<Mutex<Shared>>, ch: ChannelId) {
        let mut payload = Vec::new();
        ChannelHeader { seq: 99, msg_type: 0x10, ack: 0x1000 }.encode(&mut payload);
        shared.lock().unwrap().inbox.push_back(Frame::new(ch.host, ch.device, payload).encode());
    }
}

impl Wire for FakePedal {
    fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        let (frames, _) = Frame::decode_stream(bytes);
        for f in frames {
            let carries_data = ChannelHeader::decode(&f.payload).is_some_and(|(h, b)| h.has_data() && !b.is_empty());
            if carries_data {
                let mut s = self.shared.lock().unwrap();
                match s.sends_left {
                    Some(0) => return Err("USB write failed: unplugged".into()),
                    Some(n) => s.sends_left = Some(n - 1),
                    None => {}
                }
                s.data_sent += 1;
            }
            self.handle(f);
        }
        Ok(())
    }

    fn recv(&mut self, timeout: Duration) -> Result<Vec<u8>, String> {
        {
            let mut s = self.shared.lock().unwrap();
            if s.fail_reads_after.is_some_and(|n| s.data_sent >= n) {
                return Err("USB read failed: unplugged".into());
            }
            if let Some(t) = s.inbox.pop_front() {
                return Ok(t);
            }
        }
        std::thread::sleep(timeout.min(Duration::from_millis(2)));
        Err(TIMEOUT.into())
    }

    fn idle(&mut self) -> Result<(), String> {
        self.shared.lock().unwrap().idles += 1;
        Ok(())
    }

    fn describe(&self) -> String {
        "fake pedal".into()
    }
}

/// A pedal that answers preset info, browsing and writes with plain success.
fn friendly(opcode: i64, _args: &Value) -> Reply {
    match opcode {
        op::PRESET_INFO => Reply::Ok(Value::map(vec![
            (key::SETLIST, Value::int(0)),
            (key::PRESET_INDEX, Value::int(4)),
            (key::NAME, Value::str("Clean Tone\0")),
        ])),
        _ => Reply::Ok(Value::Nil),
    }
}

fn open(script: impl FnMut(i64, &Value) -> Reply + Send + 'static) -> (Session, Arc<Mutex<Shared>>) {
    let (fake, shared) = FakePedal::new(script);
    let s = Session::open(Box::new(fake)).unwrap_or_else(|e| panic!("session didn't open: {e}"));
    (s, shared)
}

/// A pedal document big enough to need several 256-byte chunks.
fn big_document() -> Vec<u8> {
    let mut pairs = Vec::new();
    for k in [0i64, 1, 2, 3, 4, 5, 6, 7, 10] {
        pairs.push((Value::int(k), Value::map(vec![(1, Value::str(&"x".repeat(100)))])));
    }
    let mut blob = Value::str("l6-helix\0").encode();
    blob.extend(Value::Bin(vec![0; 48], 0xc4).encode());
    blob.extend(Value::Map(pairs, 0x80).encode());
    // Re-encode so the offset table is right.
    crate::devpreset::DevicePreset::parse(&blob).unwrap().encode()
}

#[test]
fn opens_and_reads_the_loaded_preset() {
    let (mut s, shared) = open(friendly);
    assert_eq!(s.preset_info().unwrap(), (0, 4, "Clean Tone".to_owned()));
    // The order the pedal expects: control opened then closed, data, events.
    let hellos: Vec<u16> = shared.lock().unwrap().frames.iter().filter(|(_, t, _)| *t == MSG_HELLO).map(|(c, _, _)| *c).collect();
    assert_eq!(hellos, vec![ChannelId::CONTROL.device, ChannelId::CONTROL.device, ChannelId::DATA.device, ChannelId::EVENTS.device]);
}

#[test]
fn a_refusal_carries_the_pedals_reason() {
    let (mut s, _) = open(|op, args| if op == op::SET_PARAM { Reply::Refuse(-306) } else { friendly(op, args) });
    let e = s.set_param(3, 0, 1, Value::F64(0.5)).unwrap_err();
    assert!(matches!(e, SessionError::Refused(-306)));
    assert!(e.to_string().contains("DSP"));
}

#[test]
fn no_answer_is_a_timeout_not_a_hang() {
    let (mut s, _) = open(|op, args| if op == op::SET_ENABLED { Reply::Silent } else { friendly(op, args) });
    let t = std::time::Instant::now();
    assert!(matches!(s.set_enabled(2, true), Err(SessionError::Timeout)));
    assert!(t.elapsed() < Duration::from_secs(5));
    // The session still works afterwards.
    assert!(s.preset_info().is_ok());
}

#[test]
fn a_slot_write_arrives_whole_after_begin() {
    let (mut s, shared) = open(friendly);
    let doc = big_document();
    let sent = s.write_slot(0, 7, "Café Lead", doc.clone()).unwrap();
    assert_eq!(sent, doc);
    let reqs = &shared.lock().unwrap().requests;
    let ops: Vec<i64> = reqs.iter().map(|(o, _)| *o).collect();
    let begin = ops.iter().position(|o| *o == op::BEGIN).expect("BEGIN sent");
    let write = ops.iter().position(|o| *o == op::WRITE_SLOT_NAMED).expect("write sent");
    assert!(begin < write);
    let args = &reqs[write].1;
    assert_eq!(args.get(key::DOCUMENT).and_then(Value::as_bin), Some(&doc[..]), "the document arrives byte for byte");
    assert_eq!(args.get(key::NAME).and_then(Value::as_str), Some("Cafe Lead\0"));
    assert_eq!(args.get(key::PRESET_INDEX).and_then(Value::as_i64), Some(7));
}

/// HXtra's snapshots 4-6 (tone key 0x64) reach the pedal unchanged when a backup is written back to a slot.
#[test]
fn a_slot_write_keeps_hxtras_snapshots_4_to_6() {
    let (mut s, shared) = open(friendly);
    let doc = crate::hxtra::tests::document(Value::Bin(crate::hxtra::tests::sample_blob(), 0xc5)).encode();
    let sent = s.write_slot(0, 7, "Bank B", doc.clone()).unwrap();
    assert_eq!(sent, doc);
    let reqs = &shared.lock().unwrap().requests;
    let write = reqs.iter().find(|(o, _)| *o == op::WRITE_SLOT_NAMED).expect("write sent");
    let arrived = write.1.get(key::DOCUMENT).and_then(Value::as_bin).expect("a document");
    assert_eq!(arrived, &doc[..], "the document arrives byte for byte");
    let back = crate::devpreset::DevicePreset::parse(arrived).unwrap();
    assert!(crate::hxtra::bank_b(&back).is_some());
}

#[test]
fn a_refused_begin_is_a_warning_but_silence_stops_the_write() {
    let (mut s, _) = open(|op, args| if op == op::BEGIN { Reply::Refuse(-1) } else { friendly(op, args) });
    s.write_slot(0, 1, "A", big_document()).unwrap();
    assert_eq!(s.take_warnings().len(), 1);

    let (mut s, shared) = open(|op, args| if op == op::BEGIN { Reply::Silent } else { friendly(op, args) });
    assert!(s.write_slot(0, 1, "A", big_document()).is_err());
    assert!(!shared.lock().unwrap().requests.iter().any(|(o, _)| *o == op::WRITE_SLOT_NAMED), "nothing written");
}

#[test]
fn a_transfer_cut_half_way_stops_all_sending() {
    let (mut s, shared) = open(friendly);
    s.preset_info().unwrap();
    // write_slot first makes three one-frame requests (BROWSE_OPEN, LIST_SETLISTS, BEGIN);
    // let those and the document's first chunk through, then fail its second chunk.
    shared.lock().unwrap().sends_left = Some(3 + 1);
    let e = s.write_slot(0, 1, "A", big_document()).unwrap_err();
    assert!(e.to_string().contains("USB write failed"), "{e}");
    // From now on nothing more is sent: the pedal may be mid-transfer.
    shared.lock().unwrap().sends_left = None;
    let frames_before = shared.lock().unwrap().frames.len();
    let e = s.preset_info().unwrap_err();
    assert!(e.to_string().contains("power-cycle"), "{e}");
    assert_eq!(shared.lock().unwrap().frames.len(), frames_before, "no frame sent after the break");
}

#[test]
fn a_broken_session_neither_idles_nor_acknowledges() {
    let (mut s, shared) = open(friendly);
    s.preset_info().unwrap();
    shared.lock().unwrap().sends_left = Some(3 + 1);
    assert!(s.write_slot(0, 1, "A", big_document()).is_err());
    assert!(s.broken().is_some());
    shared.lock().unwrap().sends_left = None;
    let frames_before = shared.lock().unwrap().frames.len();
    // A ping arrives while the pedal may be mid-transfer: it must not be answered, and the link is not "alive".
    FakePedal::ping(&shared, ChannelId::EVENTS);
    assert!(s.idle(Duration::from_millis(30)).is_err());
    assert_eq!(shared.lock().unwrap().frames.len(), frames_before, "no acknowledgement after the break");
}

#[test]
fn pings_get_acknowledged() {
    let (mut s, shared) = open(friendly);
    let n = shared.lock().unwrap().frames.len();
    FakePedal::ping(&shared, ChannelId::EVENTS);
    s.idle(Duration::from_millis(30)).unwrap();
    let acked = shared.lock().unwrap().frames[n..].iter().any(|(c, t, _)| *c == ChannelId::EVENTS.device && *t == MSG_ACK);
    assert!(acked, "the ping on the events channel must be answered");
}

#[test]
fn waiting_for_a_slow_reply_keeps_the_link_alive() {
    // A reply that never comes: the whole wait is a stretch in which the box would drop a silent client.
    let (mut s, shared) = open(|op, args| if op == op::SET_ENABLED { Reply::Silent } else { friendly(op, args) });
    let before = shared.lock().unwrap().idles;
    assert!(matches!(s.set_enabled(2, true), Err(SessionError::Timeout)));
    let during_request = shared.lock().unwrap().idles - before;
    assert!(during_request >= 5, "the wire's keepalive is offered all through the wait ({during_request})");
    // The same while settling.
    let before = shared.lock().unwrap().idles;
    s.settle(Duration::from_millis(100)).unwrap();
    assert!(shared.lock().unwrap().idles - before >= 3);
}

#[test]
fn a_flood_of_notifications_is_capped_to_the_newest_and_repeats_collapse() {
    let (mut s, shared) = open(friendly);
    for i in 0..400 {
        FakePedal::notify(&shared, 22, Value::map(vec![(key::SNAPSHOT, Value::int(i))]));
    }
    let got = s.idle(Duration::from_millis(500)).unwrap();
    assert_eq!(got.len(), 256, "only the newest are kept");
    let last = got.last().unwrap();
    assert_eq!(last.1.get(key::SNAPSHOT).and_then(Value::as_i64), Some(399), "the newest is the last");
    assert_eq!(got[0].1.get(key::SNAPSHOT).and_then(Value::as_i64), Some(400 - 256), "the oldest were dropped");
    // The same message over and over: a few are kept, then the repeats collapse.
    for _ in 0..400 {
        FakePedal::notify(&shared, 22, Value::map(vec![(key::SNAPSHOT, Value::int(7))]));
    }
    let got = s.idle(Duration::from_millis(500)).unwrap();
    assert_eq!(got.len(), 64);
    // Few messages are all kept as they came, repeats included.
    for _ in 0..10 {
        FakePedal::notify(&shared, 22, Value::map(vec![(key::SNAPSHOT, Value::int(7))]));
    }
    assert_eq!(s.idle(Duration::from_millis(200)).unwrap().len(), 10);
}

#[test]
fn request_keeps_a_notification_that_arrives_with_the_reply() {
    for behind in [false, true] {
        let (mut s, _) = open(move |op, args| {
            if op == op::SET_ENABLED {
                Reply::WithNotice { result: Value::int(5), event: 22, args: Value::map(vec![(key::SNAPSHOT, Value::int(3))]), behind }
            } else {
                friendly(op, args)
            }
        });
        // The request gets its own answer ...
        s.set_enabled(2, true).unwrap_or_else(|e| panic!("behind {behind}: {e}"));
        // ... and the notification next to it is not lost: the next look at the link has it, once.
        let got = s.idle(Duration::from_millis(100)).unwrap();
        assert_eq!(got.len(), 1, "behind {behind}: {got:?}");
        assert_eq!((got[0].0, got[0].1.get(key::SNAPSHOT).and_then(Value::as_i64)), (22, Some(3)));
        assert!(s.idle(Duration::from_millis(30)).unwrap().is_empty(), "not delivered twice");
        // And the session still answers the next request.
        assert!(s.preset_info().is_ok());
    }
}

/// After a slot write the pedal is busy and keeps sending (here: a notification right behind the reply). The wait that
/// follows the write reads and acknowledges it, so nothing is left unread or unacknowledged when the write returns,
/// and the notification is kept for the next look at the link.
#[test]
fn the_wait_after_a_slot_write_keeps_answering_the_pedal() {
    let (mut s, shared) = open(|op, args| {
        if op == op::WRITE_SLOT_NAMED {
            Reply::WithNotice { result: Value::int(0), event: 22, args: Value::map(vec![(key::SNAPSHOT, Value::int(2))]), behind: true }
        } else {
            friendly(op, args)
        }
    });
    let acks = |shared: &Arc<Mutex<Shared>>| shared.lock().unwrap().frames.iter().filter(|(_, t, _)| *t == MSG_ACK).count();
    let before = acks(&shared);
    s.write_slot(0, 7, "Lead", big_document()).unwrap();
    assert!(shared.lock().unwrap().inbox.is_empty(), "what the pedal sent after the reply was read before the write returned");
    assert!(acks(&shared) > before, "and acknowledged");
    let got = s.idle(Duration::from_millis(50)).unwrap();
    assert_eq!(got.len(), 1, "the notification is kept, not lost: {got:?}");
}

// ------------------------------------------------- copying, moving and swapping slots ---

use crate::device::{slot_op, Event, SlotOp};
use crate::msgpack::AUTO;

type Slots = Arc<Mutex<HashMap<i64, (String, Vec<u8>)>>>;

/// A pedal document whose content depends on `tag`.
fn tagged_document(tag: &str) -> Vec<u8> {
    let mut pairs = Vec::new();
    for k in [0i64, 1, 2, 3, 4, 5, 6, 7, 10] {
        pairs.push((Value::int(k), Value::map(vec![(1, Value::str(&format!("{tag}{}", "x".repeat(100))))])));
    }
    let mut blob = Value::str("l6-helix\0").encode();
    blob.extend(Value::Bin(vec![0; 48], 0xc4).encode());
    blob.extend(Value::Map(pairs, 0x80).encode());
    crate::devpreset::DevicePreset::parse(&blob).unwrap().encode()
}

/// A pedal that really stores presets in eight slots (slot index -> name and document).
/// Writes to `corrupt` come back changed, as a failing flash would.
fn pedal_with(slots: &[(i64, &str, Vec<u8>)], corrupt: Option<i64>) -> (Session, Slots) {
    pedal_with_faults(slots, corrupt, false)
}

/// As `pedal_with`; with `ignore_clear` emptying a slot does nothing.
fn pedal_with_faults(slots: &[(i64, &str, Vec<u8>)], corrupt: Option<i64>, ignore_clear: bool) -> (Session, Slots) {
    let store: Slots = Arc::new(Mutex::new(slots.iter().map(|(i, n, d)| (*i, (n.to_string(), d.clone()))).collect::<HashMap<_, _>>()));
    let st = store.clone();
    let (s, _) = open(move |opcode, args| {
        let index = args.get(key::PRESET_INDEX).and_then(Value::as_i64).unwrap_or(-1);
        match opcode {
            op::LIST_PRESETS => {
                let names: Vec<Value> = (0..8)
                    .map(|i| {
                        let name = st.lock().unwrap().get(&i).map(|(n, _)| n.clone()).unwrap_or_default();
                        Value::Map(vec![(Value::int(i), Value::map(vec![(key::NAME, Value::str(&format!("{name}\0")))]))], AUTO)
                    })
                    .collect();
                Reply::Ok(Value::Array(names, AUTO))
            }
            op::FETCH_PRESET => Reply::Ok(Value::Bin(st.lock().unwrap().get(&index).map(|(_, d)| d.clone()).unwrap_or_default(), 0xc4)),
            op::WRITE_SLOT_NAMED => {
                let name = args.get(key::NAME).and_then(Value::as_str).unwrap_or("").trim_end_matches('\0').to_owned();
                let mut doc = args.get(key::DOCUMENT).and_then(Value::as_bin).unwrap_or(&[]).to_vec();
                if corrupt == Some(index) {
                    let last = doc.len() - 1;
                    doc[last] = b'y';
                }
                st.lock().unwrap().insert(index, (name, doc));
                Reply::Ok(Value::Nil)
            }
            op::CLEAR_SLOT => {
                if !ignore_clear {
                    st.lock().unwrap().remove(&index);
                }
                Reply::Ok(Value::Nil)
            }
            _ => friendly(opcode, args),
        }
    });
    (s, store)
}

fn scratch_dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("tonestrand-slotop-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

/// The documents kept in a backup folder.
fn kept(dir: &std::path::Path) -> Vec<Vec<u8>> {
    // The backups themselves, not the `.name` files kept beside them.
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "hxpreset"))
                .filter_map(|e| std::fs::read(e.path()).ok())
                .collect()
        })
        .unwrap_or_default()
}

fn quiet(_: Event) {}

#[test]
fn copy_leaves_the_source_and_keeps_the_preset_it_replaces() {
    let (a, b) = (tagged_document("A"), tagged_document("B"));
    let (mut s, slots) = pedal_with(&[(1, "Alpha", a.clone()), (2, "Beta", b.clone())], None);
    let dir = scratch_dir("copy");
    slot_op(&mut s, &quiet, 0, 1, 2, SlotOp::Copy, &dir).unwrap();
    let st = slots.lock().unwrap();
    assert_eq!(st[&2], ("Alpha".to_owned(), a.clone()));
    assert_eq!(st[&1], ("Alpha".to_owned(), a));
    assert_eq!(kept(&dir), vec![b], "the replaced preset is in the backup folder");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn move_empties_the_source_and_keeps_it() {
    let a = tagged_document("A");
    let (mut s, slots) = pedal_with(&[(1, "Alpha", a.clone())], None);
    let dir = scratch_dir("move");
    slot_op(&mut s, &quiet, 0, 1, 3, SlotOp::Move, &dir).unwrap();
    let st = slots.lock().unwrap();
    assert_eq!(st[&3], ("Alpha".to_owned(), a.clone()));
    assert!(!st.contains_key(&1));
    assert_eq!(kept(&dir), vec![a], "the source is kept before it is emptied (the empty target needs nothing)");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn swap_exchanges_the_two_and_keeps_both() {
    let (a, b) = (tagged_document("A"), tagged_document("B"));
    let (mut s, slots) = pedal_with(&[(1, "Alpha", a.clone()), (2, "Beta", b.clone())], None);
    let dir = scratch_dir("swap");
    slot_op(&mut s, &quiet, 0, 1, 2, SlotOp::Swap, &dir).unwrap();
    let st = slots.lock().unwrap();
    assert_eq!(st[&1], ("Beta".to_owned(), b.clone()));
    assert_eq!(st[&2], ("Alpha".to_owned(), a.clone()));
    let mut got = kept(&dir);
    got.sort();
    let mut want = vec![a, b];
    want.sort();
    assert_eq!(got, want);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn swapping_with_an_empty_slot_is_a_move() {
    let a = tagged_document("A");
    let (mut s, slots) = pedal_with(&[(1, "Alpha", a.clone())], None);
    let dir = scratch_dir("swap-empty");
    slot_op(&mut s, &quiet, 0, 1, 5, SlotOp::Swap, &dir).unwrap();
    let st = slots.lock().unwrap();
    assert_eq!(st[&5], ("Alpha".to_owned(), a));
    assert!(!st.contains_key(&1));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_bad_read_back_stops_before_the_source_is_touched() {
    let (a, b) = (tagged_document("A"), tagged_document("B"));
    let (mut s, slots) = pedal_with(&[(1, "Alpha", a.clone()), (2, "Beta", b.clone())], Some(2));
    let dir = scratch_dir("corrupt");
    let e = slot_op(&mut s, &quiet, 0, 1, 2, SlotOp::Move, &dir).unwrap_err();
    assert!(e.contains("reads back different"), "{e}");
    let st = slots.lock().unwrap();
    assert_eq!(st[&1], ("Alpha".to_owned(), a), "the source was not emptied");
    assert!(kept(&dir).contains(&b), "the preset that was overwritten is in the backup folder");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_empty_source_or_the_same_slot_is_refused_without_writing() {
    let (mut s, slots) = pedal_with(&[(1, "Alpha", tagged_document("A"))], None);
    let dir = scratch_dir("refuse");
    assert!(slot_op(&mut s, &quiet, 0, 4, 1, SlotOp::Copy, &dir).unwrap_err().contains("empty"));
    assert!(slot_op(&mut s, &quiet, 0, 1, 1, SlotOp::Swap, &dir).is_err());
    assert_eq!(slots.lock().unwrap().len(), 1);
    assert!(kept(&dir).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_snapshot_copy_uses_the_pedals_copy_and_paste_on_the_current_snapshot() {
    let (mut s, shared) = open(friendly);
    s.copy_snapshot(0, 2, "LEAD").unwrap();
    let reqs: Vec<(i64, i64)> = shared
        .lock()
        .unwrap()
        .requests
        .iter()
        .filter(|(o, _)| [op::SELECT_SNAPSHOT, op::COPY_SNAPSHOT, op::PASTE_SNAPSHOT, op::RENAME_SNAPSHOT].contains(o))
        .map(|(o, a)| (*o, a.get(key::SNAPSHOT).and_then(Value::as_i64).unwrap_or(-1)))
        .collect();
    // Switch to the source, copy, switch to the destination, paste, then put its name back.
    assert_eq!(
        reqs,
        vec![(op::SELECT_SNAPSHOT, 0), (op::COPY_SNAPSHOT, 0), (op::SELECT_SNAPSHOT, 2), (op::PASTE_SNAPSHOT, 2), (op::RENAME_SNAPSHOT, 2)]
    );
}

#[test]
fn an_edit_buffer_write_sends_the_document_with_op_21_and_nothing_else_is_saved() {
    let (mut s, shared) = open(friendly);
    let doc = big_document();
    s.write_edit_buffer(doc.clone()).unwrap();
    let reqs = shared.lock().unwrap().requests.clone();
    let sent: Vec<&(i64, Value)> = reqs.iter().filter(|(o, _)| *o == op::WRITE_EDIT_BUFFER).collect();
    assert_eq!(sent.len(), 1);
    assert!(matches!(sent[0].1.get(key::DOCUMENT), Some(Value::Bin(b, _)) if *b == doc));
    assert!(!reqs.iter().any(|(o, _)| [op::WRITE_SLOT_NAMED, op::SAVE_PRESET].contains(o)), "no slot is written, nothing saved");
    // Something that isn't a pedal document is refused before it is sent.
    assert!(s.write_edit_buffer(b"nonsense".to_vec()).is_err());
    assert_eq!(shared.lock().unwrap().requests.iter().filter(|(o, _)| *o == op::WRITE_EDIT_BUFFER).count(), 1);
}

#[test]
fn a_refused_effect_change_is_reported_plainly() {
    use crate::device::{Cmd, Event, RefusedAction};
    let (mut s, _) = open(|op, args| if op == op::SET_MODEL { Reply::Refuse(-306) } else { friendly(op, args) });
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(Cmd::SetModel { block: 3, model: 77, paired: None }).unwrap();
    tx.send(Cmd::Disconnect).unwrap();
    let events = Mutex::new(Vec::new());
    crate::device::run(&mut s, &rx, &|e| events.lock().unwrap().push(e));
    let events = events.into_inner().unwrap();
    let refused: Vec<(i64, RefusedAction)> = events
        .iter()
        .filter_map(|e| match e {
            Event::Refused { code, action } => Some((*code, action.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(refused, vec![(-306, RefusedAction::Change { block: 3, model: 77 })]);
    assert!(events.iter().any(|e| matches!(e, Event::Error(m) if m.contains("DSP"))), "the Activity log still gets it");
}

#[test]
fn the_last_refusal_is_kept_until_taken() {
    let (mut s, _) = open(|op, args| if op == op::SET_PARAM { Reply::Refuse(-3) } else { friendly(op, args) });
    assert!(s.set_param(3, 0, 1, Value::F64(0.5)).is_err());
    assert_eq!(s.take_refused(), Some(-3));
    assert_eq!(s.take_refused(), None, "taken once");
}

/// A pedal holding a loaded preset: a read gives it, "clear block" empties a place, "add block" puts the slot sent
/// there unless `refuse_add` says no (not enough DSP), and op 21 replaces it.
fn holding(
    doc: crate::devpreset::DevicePreset,
    refuse_add: impl Fn(&Value) -> bool + Send + 'static,
) -> (Session, Arc<Mutex<Shared>>, Arc<Mutex<crate::devpreset::DevicePreset>>) {
    use crate::devpreset::{key as dkey, DevicePreset};
    let pedal = Arc::new(Mutex::new(doc));
    let held = pedal.clone();
    let place = |args: &Value| args.get(key::BLOCK).and_then(Value::as_i64).map(|b| (b / 20, (b % 20) as usize)).unwrap();
    let (s, shared) = open(move |opcode, args| match opcode {
        op::READ_PRESET => Reply::Ok(Value::Bin(held.lock().unwrap().encode_checked().unwrap(), 0xc4)),
        op::CLEAR_BLOCK => {
            let (path, position) = place(args);
            held.lock().unwrap().clear_slot(path, position);
            Reply::Ok(Value::Nil)
        }
        op::ADD_BLOCK => {
            let slot = args.get(99).cloned().unwrap();
            if refuse_add(&slot) {
                return Reply::Refuse(-306);
            }
            let (path, position) = place(args);
            if let Some(Value::Array(items, _)) = held.lock().unwrap().tone.at_mut(&[path, dkey::SLOTS]) {
                items[position] = slot;
            }
            Reply::Ok(Value::Nil)
        }
        op::WRITE_EDIT_BUFFER => {
            *held.lock().unwrap() = DevicePreset::parse(args.get(key::DOCUMENT).and_then(Value::as_bin).unwrap()).unwrap();
            Reply::Ok(Value::Nil)
        }
        _ => friendly(opcode, args),
    });
    (s, shared, pedal)
}

/// Run one live command through the pedal thread's loop; the events it sent.
fn run_one(s: &mut Session, cmd: crate::device::Cmd) -> Vec<Event> {
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(cmd).unwrap();
    tx.send(crate::device::Cmd::Disconnect).unwrap();
    let events = Mutex::new(Vec::new());
    crate::device::run(s, &rx, &|e| events.lock().unwrap().push(e));
    events.into_inner().unwrap()
}

/// A replacement the pedal refuses: (the slot's old amp, the delay sent instead, the pedal and its requests, the events).
fn refused_replacement(refuse_twice: bool) -> (i64, i64, crate::devpreset::DevicePreset, Vec<(i64, Value)>, Vec<Event>) {
    use crate::devpreset::{block_slot, key as dkey, DevicePreset};
    let cat = crate::catalog::Catalog::load(&crate::catalog::test_support::mini_hx_edit_dir()).unwrap();
    let amp = cat.number_of_symbol("TS_TestAmp").unwrap();
    let delay = cat.number_of_symbol("TS_TestDelayStereo").unwrap();
    let empty = Value::map(vec![(dkey::KIND, Value::int(8)), (dkey::BODY, Value::Nil)]);
    let doc = DevicePreset::path_for_tests(vec![block_slot(&cat, amp, None, true, true), empty]);
    let model = |slot: &Value| slot.at(&[dkey::BODY, dkey::MODEL_REF, dkey::MODEL]).and_then(Value::as_i64);
    let (mut s, shared, pedal) = holding(doc, move |slot| refuse_twice || model(slot) == Some(delay));
    let events = run_one(&mut s, crate::device::Cmd::ReplaceBlock { block: 0, slot: block_slot(&cat, delay, None, true, false) });
    let requests = shared.lock().unwrap().requests.clone();
    let held = pedal.lock().unwrap().clone();
    (amp, delay, held, requests, events)
}

fn refusals(events: &[Event]) -> Vec<(i64, crate::device::RefusedAction)> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Refused { code, action } => Some((*code, action.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_refused_replacement_puts_the_old_effect_back() {
    use crate::device::RefusedAction;
    use crate::devpreset::key as dkey;
    let (amp, delay, held, requests, events) = refused_replacement(false);
    let slot = held.slots().into_iter().find(|s| s.path == 0 && s.position == 0).unwrap();
    assert_eq!(slot.model, Some(amp), "the pedal has the old amp in its place again");
    assert!(!slot.values.is_empty(), "with its knobs");
    let adds: Vec<Option<i64>> = requests
        .iter()
        .filter(|(o, _)| *o == op::ADD_BLOCK)
        .map(|(_, a)| a.at(&[99, dkey::BODY, dkey::MODEL_REF, dkey::MODEL]).and_then(Value::as_i64))
        .collect();
    assert_eq!(adds, vec![Some(delay), Some(amp)], "the new effect, refused, then the old one added back");
    let refused = refusals(&events);
    assert_eq!(refused, vec![(-306, RefusedAction::Replace { block: 0, model: Some(delay), restored: true })]);
    assert!(crate::device::refusal_message(-306, &refused[0].1, |_| "Delay".into()).ends_with("The previous effect was put back."));
    assert!(events.iter().any(|e| matches!(e, Event::Error(m) if m.contains("DSP"))), "the Activity log still gets it");
    assert!(events.iter().any(|e| matches!(e, Event::Document { live: true, .. })), "the live preset is read again");
}

#[test]
fn a_replacement_whose_old_effect_is_refused_too_says_the_place_is_empty() {
    use crate::device::RefusedAction;
    use crate::devpreset::Kind;
    let (_, delay, held, requests, events) = refused_replacement(true);
    let slot = held.slots().into_iter().find(|s| s.path == 0 && s.position == 0).unwrap();
    assert_eq!(slot.kind, Kind::Empty);
    assert_eq!(requests.iter().filter(|(o, _)| *o == op::ADD_BLOCK).count(), 2, "the old effect was tried");
    assert!(!requests.iter().any(|(o, _)| *o == op::WRITE_EDIT_BUFFER), "nothing to bring knobs back to");
    let refused = refusals(&events);
    assert_eq!(refused, vec![(-306, RefusedAction::Replace { block: 0, model: Some(delay), restored: false })]);
    assert!(crate::device::refusal_message(-306, &refused[0].1, |_| "Delay".into()).contains("now empty on the pedal"));
}

#[test]
fn an_accepted_replacement_leaves_the_new_effect() {
    use crate::devpreset::{block_slot, key as dkey, DevicePreset};
    let cat = crate::catalog::Catalog::load(&crate::catalog::test_support::mini_hx_edit_dir()).unwrap();
    let (amp, delay) = (cat.number_of_symbol("TS_TestAmp").unwrap(), cat.number_of_symbol("TS_TestDelayStereo").unwrap());
    let empty = Value::map(vec![(dkey::KIND, Value::int(8)), (dkey::BODY, Value::Nil)]);
    let (mut s, shared, pedal) = holding(DevicePreset::path_for_tests(vec![block_slot(&cat, amp, None, true, true), empty]), |_| false);
    let events = run_one(&mut s, crate::device::Cmd::ReplaceBlock { block: 0, slot: block_slot(&cat, delay, None, true, false) });
    assert_eq!(pedal.lock().unwrap().slots()[0].model, Some(delay));
    assert!(refusals(&events).is_empty() && events.iter().any(|e| matches!(e, Event::Done(m) if m == "Effect replaced")));
    assert_eq!(shared.lock().unwrap().requests.iter().filter(|(o, _)| *o == op::ADD_BLOCK).count(), 1);
}

#[test]
fn a_failed_read_between_chunks_stops_the_transfer() {
    let (mut s, shared) = open(friendly);
    s.preset_info().unwrap();
    // The three one-frame requests and the document's first chunk go out; then reads fail.
    let sent_before = shared.lock().unwrap().data_sent;
    shared.lock().unwrap().fail_reads_after = Some(sent_before + 3 + 1);
    let e = s.write_slot(0, 1, "A", big_document()).unwrap_err();
    assert!(e.to_string().contains("USB read failed"), "{e}");
    assert_eq!(shared.lock().unwrap().data_sent, sent_before + 4, "no chunk is sent after the failed read");
    // The session is marked broken: nothing more goes out.
    shared.lock().unwrap().fail_reads_after = None;
    let e = s.preset_info().unwrap_err();
    assert!(e.to_string().contains("power-cycle") || e.to_string().contains("USB read failed"), "{e}");
    assert_eq!(shared.lock().unwrap().data_sent, sent_before + 4);
}

#[test]
fn an_empty_slot_is_empty_but_an_odd_reply_is_an_error() {
    // Zero-length binary: a slot with nothing in it.
    let (mut s, _) = open(|op, args| if op == op::FETCH_PRESET { Reply::Ok(Value::Bin(vec![], 0xc4)) } else { friendly(op, args) });
    assert_eq!(s.fetch_slot(0, 3).unwrap(), None);
    // Anything else that isn't a preset document (or Nil, a cleared slot) is not "empty".
    let (mut s, _) = open(|op, args| if op == op::FETCH_PRESET { Reply::Ok(Value::int(1)) } else { friendly(op, args) });
    assert!(s.fetch_slot(0, 3).is_err());
    let (mut s, _) =
        open(|op, args| if op == op::FETCH_PRESET { Reply::Ok(Value::Bin(b"junk".to_vec(), 0xc4)) } else { friendly(op, args) });
    assert!(s.fetch_slot(0, 3).is_err());
}

#[test]
fn an_odd_reply_while_backing_up_stops_the_write() {
    use crate::device::Cmd;
    use crate::devpreset::{key as dkey, DevicePreset};
    let empty = || Value::map(vec![(dkey::KIND, Value::int(8)), (dkey::BODY, Value::Nil)]);
    let loaded = DevicePreset::path_for_tests(vec![empty(), empty()]).encode_checked().unwrap();
    let doc = loaded.clone();
    let dir = scratch_dir("odd-fetch");
    let (mut s, shared) = open(move |op, args| match op {
        op::READ_PRESET => Reply::Ok(Value::Bin(loaded.clone(), 0xc4)),
        op::FETCH_PRESET => Reply::Ok(Value::int(1)),
        _ => friendly(op, args),
    });
    let events = run_one(&mut s, Cmd::WriteSlot { setlist: 0, index: 2, name: "A".into(), doc, backup: dir.clone() });
    assert!(events.iter().any(|e| matches!(e, Event::Error(_))));
    assert_eq!(writes_made(&shared), 0, "no backup, no write");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A pedal whose slot 2 holds `stored` under the name "Old".
fn holding_slot(stored: Vec<u8>) -> (Session, Arc<Mutex<Shared>>) {
    open(move |opcode, args| match opcode {
        op::FETCH_PRESET => Reply::Ok(Value::Bin(stored.clone(), 0xc4)),
        op::LIST_PRESETS => {
            let name = |n: &str| Value::Map(vec![(Value::int(0), Value::map(vec![(key::NAME, Value::str(n))]))], AUTO);
            Reply::Ok(Value::Array(vec![name("\0"), name("\0"), name("Old\0")], AUTO))
        }
        _ => friendly(opcode, args),
    })
}

#[test]
fn save_on_pedal_keeps_the_stored_preset_first_and_not_twice() {
    use crate::device::Cmd;
    let old = tagged_document("OLD");
    let dir = scratch_dir("save-current");
    let (mut s, shared) = holding_slot(old.clone());
    let save = || Cmd::SaveCurrent { setlist: 0, index: 2, name: "New".into(), backup: dir.clone() };
    let events = run_one(&mut s, save());
    assert!(events.iter().any(|e| matches!(e, Event::Info(m) if m.contains("was kept in"))));
    assert!(events.iter().any(|e| matches!(e, Event::Done(m) if m.starts_with("Saved"))));
    assert_eq!(kept(&dir), vec![old.clone()]);
    let ops: Vec<i64> = shared.lock().unwrap().requests.iter().map(|(o, _)| *o).collect();
    let fetched = ops.iter().position(|o| *o == op::FETCH_PRESET).expect("the slot was read");
    let saved = ops.iter().position(|o| *o == op::SAVE_PRESET).expect("saved");
    assert!(fetched < saved);
    // The slot still holds the same: no second copy, but the note says where the first one is.
    let events = run_one(&mut s, save());
    assert!(events.iter().any(|e| matches!(e, Event::Info(m) if m.contains("already kept in"))));
    assert_eq!(kept(&dir), vec![old]);
    // Another setlist has copies of its own, named after the time.
    run_one(&mut s, Cmd::SaveCurrent { setlist: 2, index: 2, name: "New".into(), backup: dir.clone() });
    assert_eq!(kept(&dir).len(), 2);
    assert!(std::fs::read_dir(&dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().ends_with(" sl2.hxpreset")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn save_on_pedal_does_nothing_when_no_backup_can_be_made() {
    use crate::device::Cmd;
    let dir = scratch_dir("save-blocked");
    std::fs::create_dir_all(&dir).unwrap();
    // A file where the backup folder should be.
    let blocked = dir.join("Pedal backups");
    std::fs::write(&blocked, b"in the way").unwrap();
    let (mut s, shared) = holding_slot(tagged_document("OLD"));
    let events = run_one(&mut s, Cmd::SaveCurrent { setlist: 0, index: 2, name: "New".into(), backup: blocked });
    assert!(events.iter().any(|e| matches!(e, Event::Error(m) if m.contains("nothing was written"))));
    assert!(!shared.lock().unwrap().requests.iter().any(|(o, _)| *o == op::SAVE_PRESET), "not saved");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn clearing_a_slot_keeps_its_preset_first() {
    use crate::device::Cmd;
    let old = tagged_document("OLD");
    let dir = scratch_dir("clear-slot");
    let (mut s, shared) = holding_slot(old.clone());
    let events = run_one(&mut s, Cmd::Clear { setlist: 0, index: 2, backup: dir.clone() });
    assert!(events.iter().any(|e| matches!(e, Event::Info(m) if m.contains("was kept in"))));
    assert_eq!(kept(&dir), vec![old]);
    let ops: Vec<i64> = shared.lock().unwrap().requests.iter().map(|(o, _)| *o).collect();
    let fetched = ops.iter().position(|o| *o == op::FETCH_PRESET).expect("the slot was read");
    let cleared = ops.iter().position(|o| *o == op::CLEAR_SLOT).expect("cleared");
    assert!(fetched < cleared);
    let _ = std::fs::remove_dir_all(&dir);

    // No folder to keep it in: the slot is left as it is.
    std::fs::create_dir_all(&dir).unwrap();
    let blocked = dir.join("Pedal backups");
    std::fs::write(&blocked, b"in the way").unwrap();
    let (mut s, shared) = holding_slot(tagged_document("OLD"));
    let events = run_one(&mut s, Cmd::Clear { setlist: 0, index: 2, backup: blocked });
    assert!(events.iter().any(|e| matches!(e, Event::Error(m) if m.contains("nothing was written"))));
    assert!(!shared.lock().unwrap().requests.iter().any(|(o, _)| *o == op::CLEAR_SLOT), "not cleared");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A cleared slot answers Nil: it is empty, so it can be written (a backup restored into it) with nothing to keep.
#[test]
fn a_cleared_slot_counts_as_empty() {
    let (mut s, _) = open(|opcode, args| match opcode {
        op::FETCH_PRESET => Reply::Ok(Value::Nil),
        _ => friendly(opcode, args),
    });
    assert!(matches!(s.fetch_slot(0, 2), Ok(None)));
}

fn writes_made(shared: &Arc<Mutex<Shared>>) -> usize {
    shared.lock().unwrap().requests.iter().filter(|(o, _)| [op::WRITE_SLOT_NAMED, op::BEGIN].contains(o)).count()
}

#[test]
fn a_slot_write_is_refused_when_the_loaded_preset_cant_be_read() {
    use crate::device::Cmd;
    let dir = scratch_dir("no-template");
    // `friendly` answers the read of the loaded preset with nothing.
    let (mut s, shared) = open(friendly);
    let events = run_one(&mut s, Cmd::WriteSlot { setlist: 0, index: 2, name: "A".into(), doc: tagged_document("A"), backup: dir.clone() });
    assert!(events.iter().any(|e| matches!(e, Event::Error(m) if m.contains("nothing was written"))), "{}", events.len());
    assert_eq!(writes_made(&shared), 0);
    assert!(kept(&dir).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_slot_write_is_refused_for_an_unreadable_document_or_another_unit() {
    use crate::device::Cmd;
    use crate::devpreset::{key as dkey, DevicePreset};
    let empty = || Value::map(vec![(dkey::KIND, Value::int(8)), (dkey::BODY, Value::Nil)]);
    let dir = scratch_dir("bad-doc");
    let (mut s, shared, _) = holding(DevicePreset::path_for_tests(vec![empty(), empty()]), |_| false);
    let events = run_one(&mut s, Cmd::WriteSlot { setlist: 0, index: 2, name: "A".into(), doc: b"garbage".to_vec(), backup: dir.clone() });
    assert!(events.iter().any(|e| matches!(e, Event::Error(m) if m.contains("isn't readable"))));
    assert_eq!(writes_made(&shared), 0);
    // A document with another shape than the loaded preset's.
    let events = run_one(&mut s, Cmd::WriteSlot { setlist: 0, index: 2, name: "A".into(), doc: tagged_document("A"), backup: dir.clone() });
    assert!(events.iter().any(|e| matches!(e, Event::Error(m) if m.contains("another unit"))));
    assert_eq!(writes_made(&shared), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_slot_outside_the_pedal_is_refused_before_anything_is_sent() {
    let (mut s, shared) = open(friendly);
    s.preset_info().unwrap();
    let sent_before = shared.lock().unwrap().requests.len();
    for bad in [-1, 128, 5000, i64::MAX] {
        assert!(s.write_slot(0, bad, "A", big_document()).is_err(), "write {bad}");
        assert!(s.rename_slot(0, bad, "A").is_err(), "rename {bad}");
        assert!(s.clear_slot(0, bad).is_err(), "clear {bad}");
        assert!(s.save_current(0, bad, "A").is_err(), "save {bad}");
    }
    let e = s.clear_slot(0, -1).unwrap_err().to_string();
    assert!(e.contains("no preset slot -1"), "{e}");
    assert_eq!(shared.lock().unwrap().requests.len(), sent_before, "nothing reached the pedal");
    // The first and the last slot are fine.
    s.rename_slot(0, 0, "A").unwrap();
    s.rename_slot(0, 127, "A").unwrap();
}

#[test]
fn relinking_an_ir_slot_backs_up_writes_and_leaves_other_presets_alone() {
    use crate::devpreset::{block_slot, DevicePreset};
    let (_, pack) = crate::catalog::builtin().expect("a built-in catalog");
    let cat = Arc::new(crate::catalog::Catalog::from_pack(pack).unwrap());
    let ir = cat.number_of_symbol("HD2_ImpulseResponse1024Mono").expect("an IR block");
    let linked = DevicePreset::path_for_tests(vec![block_slot(&cat, ir, None, true, true)]).encode_checked().unwrap();
    let other = tagged_document("B");
    let (mut s, slots) = pedal_with(&[(1, "Linked", linked.clone()), (2, "Other", other.clone())], None);
    let dir = scratch_dir("relink");
    let events = run_one(
        &mut s,
        crate::device::Cmd::RelinkIr { setlist: 0, from: 1, to: 9, indices: vec![1, 2], cat: cat.clone(), backup: dir.clone() },
    );
    assert!(events.iter().any(|e| matches!(e, Event::Done(_))), "it finishes (events: {})", events.len());
    let st = slots.lock().unwrap();
    let after = DevicePreset::parse(&st[&1].1).unwrap();
    assert_eq!(crate::irusage::refs(&after, &cat).iter().map(|r| r.slot).collect::<Vec<_>>(), vec![9]);
    assert_eq!(st[&1].0, "Linked", "the name is kept");
    assert_eq!(st[&2].1, other, "a preset with no such slot is not written");
    assert_eq!(kept(&dir), vec![linked], "the preset is kept as it was before the write");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A pedal that says it is on the new preset at once but sends the old preset's document until `stale` has passed
/// since the switch (the lead in docs/REVIEW-2026-12.md: the number changes before the preset). Not seen on a real
/// pedal; this is the worst case the code should survive.
fn slow_switching_pedal(stale: Duration) -> (Session, Vec<u8>) {
    let (old, new) = (tagged_document("OLD"), tagged_document("NEW"));
    let state = Arc::new(Mutex::new((4i64, std::time::Instant::now())));
    let (o, n) = (old.clone(), new.clone());
    let (s, _) = open(move |opcode, args| match opcode {
        op::SELECT_PRESET => {
            *state.lock().unwrap() = (args.get(key::PRESET_INDEX).and_then(Value::as_i64).unwrap_or(0), std::time::Instant::now());
            Reply::Ok(Value::Nil)
        }
        op::PRESET_INFO => Reply::Ok(Value::map(vec![
            (key::SETLIST, Value::int(0)),
            (key::PRESET_INDEX, Value::int(state.lock().unwrap().0)),
            (key::NAME, Value::str("Clean Tone\0")),
        ])),
        op::READ_PRESET => {
            let st = state.lock().unwrap();
            Reply::Ok(Value::Bin(if st.0 == 5 && st.1.elapsed() < stale { o.clone() } else { n.clone() }, 0xc4))
        }
        _ => friendly(opcode, args),
    });
    (s, new)
}

#[test]
fn loading_a_preset_reads_the_new_document_not_the_one_before_the_switch_finished() {
    use crate::device::Cmd;
    let (mut s, new) = slow_switching_pedal(Duration::from_millis(25));
    let events = run_one(&mut s, Cmd::Select(0, 5));
    let docs: Vec<&Vec<u8>> = events
        .iter()
        .filter_map(|e| if let Event::Document { live: true, index: 5, blob: Some(b), .. } = e { Some(b) } else { None })
        .collect();
    assert_eq!(docs.len(), 1);
    assert!(docs[0] == &new, "the live tab got the previous preset's document");
}

/// A pedal that, for `lag` after a preset is loaded, still reports the snapshot it was on before (snapshot 3) in the
/// document it hands over, while the preset itself is the new one on snapshot 1.
fn lagging_snapshot_pedal(lag: Duration) -> Session {
    // The slot itself stores the preset on snapshot 1.
    let doc = |snapshot: usize| {
        let mut d = crate::devpreset::DevicePreset::parse(&tagged_document("NEW")).unwrap().with_snapshots_for_tests(3);
        d.tone_for_tests_set_current_snapshot(snapshot);
        d.encode()
    };
    let (stale, right) = (doc(2), doc(0));
    let state = Arc::new(Mutex::new((4i64, std::time::Instant::now())));
    let (s, _) = open(move |opcode, args| match opcode {
        op::SELECT_PRESET => {
            *state.lock().unwrap() = (args.get(key::PRESET_INDEX).and_then(Value::as_i64).unwrap_or(0), std::time::Instant::now());
            Reply::Ok(Value::Nil)
        }
        op::PRESET_INFO => Reply::Ok(Value::map(vec![
            (key::SETLIST, Value::int(0)),
            (key::PRESET_INDEX, Value::int(state.lock().unwrap().0)),
            (key::NAME, Value::str("Clean Tone\0")),
        ])),
        op::FETCH_PRESET => Reply::Ok(Value::Bin(right.clone(), 0xc4)),
        op::READ_PRESET => {
            let st = state.lock().unwrap();
            Reply::Ok(Value::Bin(if st.1.elapsed() < lag { stale.clone() } else { right.clone() }, 0xc4))
        }
        _ => friendly(opcode, args),
    });
    s
}

#[test]
fn a_loaded_preset_is_not_shown_on_the_snapshot_the_pedal_was_on_before_the_load() {
    use crate::device::Cmd;
    let mut s = lagging_snapshot_pedal(Duration::from_millis(100));
    let events = run_one(&mut s, Cmd::Select(0, 5));
    let docs: Vec<&Vec<u8>> = events
        .iter()
        .filter_map(|e| if let Event::Document { live: true, index: 5, blob: Some(b), .. } = e { Some(b) } else { None })
        .collect();
    assert_eq!(docs.len(), 1);
    let shown = crate::devpreset::DevicePreset::parse(docs[0]).unwrap().current_snapshot();
    assert_eq!(shown, 0, "the live tab was given the snapshot from before the load");
}

#[test]
fn when_the_pedal_keeps_the_old_snapshot_too_long_the_window_is_told_it_is_unsure() {
    use crate::device::Cmd;
    let mut s = lagging_snapshot_pedal(Duration::from_secs(30));
    let events = run_one(&mut s, Cmd::Select(0, 5));
    assert!(
        events.iter().any(|e| matches!(e, Event::Info(t) if t.contains("stored on snapshot 1") && t.contains("reports snapshot 3"))),
        "{:?}",
        events.iter().filter_map(|e| if let Event::Info(t) = e { Some(t.clone()) } else { None }).collect::<Vec<_>>()
    );
}

#[test]
fn after_a_failed_edit_the_edits_queued_behind_it_are_not_sent() {
    use crate::device::Cmd;
    // A swap of two effects is three moves, sent together. The pedal refuses the first one.
    let mut refused_first = false;
    let (mut s, shared) = open(move |opcode, args| {
        if opcode == op::MOVE_BLOCK && !std::mem::replace(&mut refused_first, true) {
            Reply::Refuse(-3)
        } else {
            friendly(opcode, args)
        }
    });
    let (tx, rx) = std::sync::mpsc::channel();
    for (from, to) in [(0, 2), (1, 0), (2, 1)] {
        tx.send(Cmd::MoveBlock { from, to }).unwrap();
    }
    tx.send(Cmd::Disconnect).unwrap();
    let events = Mutex::new(Vec::new());
    crate::device::run(&mut s, &rx, &|e| events.lock().unwrap().push(e));
    let moves = shared.lock().unwrap().requests.iter().filter(|(o, _)| *o == op::MOVE_BLOCK).count();
    assert_eq!(moves, 1, "the later moves of the same edit must not run after the first one failed");
}

#[test]
fn a_failed_save_on_the_pedal_says_so_and_is_not_taken_for_a_failed_edit() {
    use crate::device::Cmd;
    let (mut s, _) = open(|opcode, args| if opcode == op::SAVE_PRESET { Reply::Refuse(-3) } else { friendly(opcode, args) });
    let events = run_one(&mut s, Cmd::SaveCurrent { setlist: 0, index: 4, name: "Clean".into(), backup: scratch_dir("save-failed") });
    assert!(events.iter().any(|e| matches!(e, Event::SaveFailed)));
    assert!(!events.iter().any(|e| matches!(e, Event::EditFailed)));
}

#[test]
fn repairing_the_table_puts_it_in_order_on_the_pedal_and_keeps_the_values() {
    use crate::device::Cmd;
    use crate::devpreset::DevicePreset;
    let bad = crate::devpreset::tests::pneuma_like();
    assert!(!bad.controller_table_problems().is_empty());
    let values: Vec<_> = bad.controllers().iter().map(|c| c.snaps.clone()).collect();
    let pedal = Arc::new(Mutex::new(bad));
    let held = pedal.clone();
    let (mut s, _) = open(move |opcode, args| match opcode {
        // The pedal hands over what it holds, as it is.
        op::READ_PRESET => Reply::Ok(Value::Bin(held.lock().unwrap().encode_as_is(), 0xc4)),
        op::WRITE_EDIT_BUFFER => {
            *held.lock().unwrap() = DevicePreset::parse(args.get(key::DOCUMENT).and_then(Value::as_bin).unwrap()).unwrap();
            Reply::Ok(Value::Nil)
        }
        _ => friendly(opcode, args),
    });
    let events = run_one(&mut s, Cmd::RepairTable);
    assert!(events.iter().any(|e| matches!(e, Event::Done(m) if m.contains("in order"))), "{:?}", events.len());
    let now = pedal.lock().unwrap().clone();
    assert_eq!(now.controller_table_problems(), Vec::<String>::new());
    assert_eq!(now.assignment_count_mismatch(), None);
    assert_eq!(now.controllers().iter().map(|c| c.snaps.clone()).collect::<Vec<_>>(), values);
    // Run again: nothing to do, nothing written.
    let before = pedal.lock().unwrap().encode_as_is();
    let events = run_one(&mut s, Cmd::RepairTable);
    assert!(events.iter().any(|e| matches!(e, Event::Done(m) if m.contains("already"))));
    assert_eq!(pedal.lock().unwrap().encode_as_is(), before);
}

/// A pedal whose edit buffer holds `doc` as it is and whose slot 2 holds an older preset; saves are counted by `Shared`.
fn pedal_holding_unsaved(
    doc: crate::devpreset::DevicePreset,
    refuse_write: bool,
) -> (Session, Arc<Mutex<Shared>>, Arc<Mutex<crate::devpreset::DevicePreset>>) {
    use crate::devpreset::DevicePreset;
    let held = Arc::new(Mutex::new(doc));
    let h = held.clone();
    let stored = tagged_document("OLD");
    let (s, shared) = open(move |opcode, args| match opcode {
        op::READ_PRESET => Reply::Ok(Value::Bin(h.lock().unwrap().encode_as_is(), 0xc4)),
        op::WRITE_EDIT_BUFFER if refuse_write => Reply::Refuse(-3),
        op::WRITE_EDIT_BUFFER => {
            *h.lock().unwrap() = DevicePreset::parse(args.get(key::DOCUMENT).and_then(Value::as_bin).unwrap()).unwrap();
            Reply::Ok(Value::Nil)
        }
        op::FETCH_PRESET => Reply::Ok(Value::Bin(stored.clone(), 0xc4)),
        op::LIST_PRESETS => {
            let name = |n: &str| Value::Map(vec![(Value::int(0), Value::map(vec![(key::NAME, Value::str(n))]))], AUTO);
            Reply::Ok(Value::Array(vec![name("\0"), name("\0"), name("Old\0")], AUTO))
        }
        _ => friendly(opcode, args),
    });
    (s, shared, held)
}

fn ops_of(shared: &Arc<Mutex<Shared>>) -> Vec<i64> {
    shared.lock().unwrap().requests.iter().map(|(o, _)| *o).collect()
}

#[test]
fn save_on_pedal_puts_a_table_the_pedal_cannot_recall_in_order_first_and_changes_nothing_else() {
    use crate::device::Cmd;
    let dir = scratch_dir("save-repair");
    let bad = crate::devpreset::tests::pneuma_like();
    assert!(!bad.controller_table_problems().is_empty());
    let (snapshot, values, stored) = (
        bad.current_snapshot(),
        bad.slots().iter().map(|s| s.values.clone()).collect::<Vec<_>>(),
        bad.controllers().iter().map(|c| c.snaps.clone()).collect::<Vec<_>>(),
    );
    let (mut s, shared, held) = pedal_holding_unsaved(bad, false);
    let events = run_one(&mut s, Cmd::SaveCurrent { setlist: 0, index: 2, name: "New".into(), backup: dir.clone() });
    assert!(events.iter().any(|e| matches!(e, Event::Info(m) if m.contains("put in order"))));
    assert!(events.iter().any(|e| matches!(e, Event::Done(m) if m.starts_with("Saved"))));
    let ops = ops_of(&shared);
    let (wrote, saved) =
        (ops.iter().position(|o| *o == op::WRITE_EDIT_BUFFER).unwrap(), ops.iter().position(|o| *o == op::SAVE_PRESET).unwrap());
    assert!(wrote < saved, "put in order, then saved");
    let now = held.lock().unwrap().clone();
    assert_eq!(now.controller_table_problems(), Vec::<String>::new());
    assert_eq!(now.current_snapshot(), snapshot, "the active snapshot is left alone");
    assert_eq!(now.slots().iter().map(|s| s.values.clone()).collect::<Vec<_>>(), values, "so are the knobs' values");
    assert_eq!(now.controllers().iter().map(|c| c.snaps.clone()).collect::<Vec<_>>(), stored, "and every snapshot's stored values");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn save_on_pedal_writes_nothing_to_the_edit_buffer_when_the_pedal_can_recall_the_table() {
    use crate::device::Cmd;
    // Every layout the pedal itself leaves, gaps and its empty marks included, is saved as the pedal holds it.
    for (what, doc) in crate::devpreset::tests::layouts_the_pedal_leaves() {
        let dir = scratch_dir("save-in-order");
        let (mut s, shared, _) = pedal_holding_unsaved(doc, false);
        let events = run_one(&mut s, Cmd::SaveCurrent { setlist: 0, index: 2, name: "New".into(), backup: dir.clone() });
        let ops = ops_of(&shared);
        assert!(!ops.contains(&op::WRITE_EDIT_BUFFER), "{what}: nothing to put in order");
        assert!(ops.contains(&op::SAVE_PRESET), "{what}");
        assert!(!events.iter().any(|e| matches!(e, Event::Info(m) if m.contains("put in order"))), "{what}: nothing said");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_save_stops_when_the_table_cannot_be_put_in_order() {
    use crate::device::Cmd;
    let dir = scratch_dir("save-repair-refused");
    let (mut s, shared, _) = pedal_holding_unsaved(crate::devpreset::tests::pneuma_like(), true);
    let events = run_one(&mut s, Cmd::SaveCurrent { setlist: 0, index: 2, name: "New".into(), backup: dir.clone() });
    assert!(events.iter().any(|e| matches!(e, Event::Error(m) if m.contains("nothing was saved"))), "{}", events.len());
    assert!(!ops_of(&shared).contains(&op::SAVE_PRESET));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The Trails switch of a delay the pedal holds without it: the pedal stores it only once it has been set, so the document is
/// written back to the edit buffer with the value added (and no slot is written).
#[test]
fn the_live_trails_switch_adds_the_value_the_pedal_does_not_have_yet() {
    use crate::device::Cmd;
    use crate::devpreset::block_slot;
    let cat = crate::catalog::Catalog::load(&crate::catalog::test_support::mini_hx_edit_dir()).unwrap();
    let delay = cat.number_of_symbol("TS_TestDelayStereo").unwrap();
    let doc = crate::devpreset::DevicePreset::path_for_tests(vec![block_slot(&cat, delay, None, true, true)]);
    assert_eq!(doc.slot_at(0).unwrap().values.len(), 2, "the pedal has no Trails value yet");
    let (mut s, shared, pedal) = holding(doc, |_| false);
    run_one(&mut s, Cmd::SetHidden { block: 0, cab: false, index: 2, value: Value::Bool(true) });
    let held = pedal.lock().unwrap().clone();
    assert_eq!(held.slot_at(0).unwrap().values.get(2), Some(&Value::Bool(true)), "Trails is on");
    let reqs = shared.lock().unwrap().requests.clone();
    assert!(!reqs.iter().any(|(o, _)| [op::WRITE_SLOT_NAMED, op::SAVE_PRESET].contains(o)), "nothing is saved");
}

/// A one-block document with two snapshots, a table of assignments big enough for any unit and a knob on snapshots.
fn doc_for_block_cc() -> crate::devpreset::DevicePreset {
    use crate::devpreset::block_slot;
    let cat = crate::catalog::Catalog::load(&crate::catalog::test_support::mini_hx_edit_dir()).unwrap();
    let amp = cat.number_of_symbol("TS_TestAmp").unwrap();
    let mut doc = crate::devpreset::DevicePreset::path_for_tests(vec![block_slot(&cat, amp, None, true, true)]).with_snapshots_for_tests(2);
    if let Some(t) = doc.tone.get_mut(4) {
        *t = Value::Array((0..24).map(|_| Value::Nil).collect(), crate::msgpack::AUTO);
    }
    assert!(doc.put_on_snapshots(0, 1, Value::F32(0.0), Value::F32(1.0)));
    doc
}

/// A block's on/off on a MIDI CC goes through the edit buffer only: one write of the document, read back and checked, nothing
/// stored in a slot, nothing saved; taking it off writes again, and the knob's snapshot values stay as they were.
#[test]
fn a_blocks_midi_cc_is_written_to_the_edit_buffer_only_and_read_back() {
    use crate::device::Cmd;
    let doc = doc_for_block_cc();
    let snaps = doc.snapshot_controlled();
    let (mut s, shared, pedal) = holding(doc, |_| false);
    run_one(&mut s, Cmd::SetBlockCc { block: 0, cc: Some(102) });
    assert_eq!(pedal.lock().unwrap().block_cc(0), Some(102));
    assert_eq!(pedal.lock().unwrap().snapshot_controlled(), snaps);
    let events = run_one(&mut s, Cmd::SetBlockCc { block: 0, cc: None });
    assert_eq!(pedal.lock().unwrap().block_cc(0), None);
    assert!(events.iter().any(|e| matches!(e, Event::Done(m) if m.contains("taken off"))), "{:?}", events.len());
    let reqs = shared.lock().unwrap().requests.clone();
    assert_eq!(reqs.iter().filter(|(o, _)| *o == op::WRITE_EDIT_BUFFER).count(), 2, "one write each time");
    assert!(!reqs.iter().any(|(o, _)| [op::WRITE_SLOT_NAMED, op::SAVE_PRESET].contains(o)), "no slot is written, nothing is saved");
}

/// A document the change can't be made in is refused before anything is written.
#[test]
fn a_blocks_midi_cc_is_refused_without_writing_when_the_document_has_no_room() {
    use crate::device::Cmd;
    let cat = crate::catalog::Catalog::load(&crate::catalog::test_support::mini_hx_edit_dir()).unwrap();
    let amp = cat.number_of_symbol("TS_TestAmp").unwrap();
    let doc = crate::devpreset::DevicePreset::path_for_tests(vec![crate::devpreset::block_slot(&cat, amp, None, true, true)]);
    let (mut s, shared, _) = holding(doc, |_| false);
    let events = run_one(&mut s, Cmd::SetBlockCc { block: 0, cc: Some(5) });
    assert!(events.iter().any(|e| matches!(e, Event::Error(m) if m.contains("no room"))));
    assert!(!shared.lock().unwrap().requests.iter().any(|(o, _)| *o == op::WRITE_EDIT_BUFFER));
}

#[test]
fn a_swap_that_fails_on_the_second_write_says_what_each_slot_holds() {
    let (a, b) = (tagged_document("A"), tagged_document("B"));
    // The first write (slot 2) is fine; the second (slot 1) comes back changed.
    let (mut s, slots) = pedal_with(&[(1, "Alpha", a.clone()), (2, "Beta", b.clone())], Some(1));
    let dir = scratch_dir("swap-second");
    let e = slot_op(&mut s, &quiet, 0, 1, 2, SlotOp::Swap, &dir).unwrap_err();
    assert!(e.contains("\"Alpha\" (written and read back)") && e.contains("reads back different") && e.contains("restore \"Beta\""), "{e}");
    assert_eq!(slots.lock().unwrap()[&2], ("Alpha".to_owned(), a.clone()), "the first slot holds the copy");
    let mut got = kept(&dir);
    got.sort();
    let mut want = vec![a, b];
    want.sort();
    assert_eq!(got, want, "both old presets are in the backup folder");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_move_whose_source_is_not_really_emptied_is_reported_and_loses_nothing() {
    let a = tagged_document("A");
    let (mut s, slots) = pedal_with_faults(&[(1, "Alpha", a.clone())], None, true);
    let dir = scratch_dir("move-clear");
    let e = slot_op(&mut s, &quiet, 0, 1, 3, SlotOp::Move, &dir).unwrap_err();
    assert!(e.contains("still holds a preset after it was emptied") && e.contains("in both"), "{e}");
    let st = slots.lock().unwrap();
    assert_eq!(st[&1].1, a);
    assert_eq!(st[&3].1, a);
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a write that broke off leaves in a slot: the start of a preset document, cut short.
fn cut_short_document() -> Vec<u8> {
    let whole = tagged_document("CUT");
    let cut = whole[..whole.len() / 2].to_vec();
    assert!(crate::devpreset::DevicePreset::parse(&cut).is_err(), "the test document must not parse");
    cut
}

fn damaged_files(dir: &std::path::Path) -> Vec<Vec<u8>> {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "damaged"))
                .filter_map(|e| std::fs::read(e.path()).ok())
                .collect()
        })
        .unwrap_or_default()
}

/// A slot a write cut short can still be cleared, saved over and restored into: its raw bytes are kept, and the person is told.
#[test]
fn a_damaged_slot_can_be_written_over_after_its_bytes_are_kept() {
    use crate::device::Cmd;
    use crate::devpreset::{key as dkey, DevicePreset};
    let cut = cut_short_document();
    let note = |events: &[Event]| events.iter().any(|e| matches!(e, Event::Info(m) if m.contains("no ordinary backup")));

    // Clear
    let dir = scratch_dir("damaged-clear");
    let (mut s, shared) = holding_slot(cut.clone());
    let events = run_one(&mut s, Cmd::Clear { setlist: 0, index: 2, backup: dir.clone() });
    assert!(note(&events), "the person is told");
    assert!(ops_of(&shared).contains(&op::CLEAR_SLOT), "cleared");
    assert_eq!(damaged_files(&dir), vec![cut.clone()]);
    let _ = std::fs::remove_dir_all(&dir);

    // Save on pedal
    let dir = scratch_dir("damaged-save");
    let (mut s, shared) = holding_slot(cut.clone());
    let events = run_one(&mut s, Cmd::SaveCurrent { setlist: 0, index: 2, name: "New".into(), backup: dir.clone() });
    assert!(note(&events));
    assert!(ops_of(&shared).contains(&op::SAVE_PRESET));
    assert_eq!(damaged_files(&dir), vec![cut.clone()]);
    let _ = std::fs::remove_dir_all(&dir);

    // Restore / the assistant's save to a slot (both are a slot write)
    let empty = || Value::map(vec![(dkey::KIND, Value::int(8)), (dkey::BODY, Value::Nil)]);
    let loaded = DevicePreset::path_for_tests(vec![empty(), empty()]).encode_checked().unwrap();
    let doc = loaded.clone();
    let dir = scratch_dir("damaged-write");
    let stored = cut.clone();
    let (mut s, shared) = open(move |opcode, args| match opcode {
        op::READ_PRESET => Reply::Ok(Value::Bin(loaded.clone(), 0xc4)),
        op::FETCH_PRESET => Reply::Ok(Value::Bin(stored.clone(), 0xc4)),
        _ => friendly(opcode, args),
    });
    let events = run_one(&mut s, Cmd::WriteSlot { setlist: 0, index: 2, name: "A".into(), doc, backup: dir.clone() });
    assert!(note(&events));
    assert_eq!(writes_made(&shared), 2, "BEGIN and the write went out");
    assert_eq!(damaged_files(&dir), vec![cut.clone()]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Only a preset cut short may be written over. A dead link, or an answer that is not a preset at all, still stops the write.
#[test]
fn a_failed_read_still_stops_the_write_but_a_damaged_slot_does_not() {
    use crate::device::Cmd;
    // The pedal does not answer the read: the link is bad, not the slot.
    let dir = scratch_dir("silent-fetch");
    let (mut s, shared) = open(|opcode, args| if opcode == op::FETCH_PRESET { Reply::Silent } else { friendly(opcode, args) });
    let events = run_one(&mut s, Cmd::Clear { setlist: 0, index: 2, backup: dir.clone() });
    assert!(events.iter().any(|e| matches!(e, Event::Error(_))));
    assert!(!ops_of(&shared).contains(&op::CLEAR_SLOT), "not cleared");
    assert!(damaged_files(&dir).is_empty());
    let _ = std::fs::remove_dir_all(&dir);

    // An answer that is not a preset (no header): not a damaged preset, so the slot is left alone.
    for reply in [Value::int(1), Value::Bin(b"junk junk junk".to_vec(), 0xc4)] {
        let dir = scratch_dir("odd-answer");
        let (mut s, shared) =
            open(move |opcode, args| if opcode == op::FETCH_PRESET { Reply::Ok(reply.clone()) } else { friendly(opcode, args) });
        let events = run_one(&mut s, Cmd::Clear { setlist: 0, index: 2, backup: dir.clone() });
        assert!(events.iter().any(|e| matches!(e, Event::Error(_))));
        assert!(!ops_of(&shared).contains(&op::CLEAR_SLOT));
        assert!(damaged_files(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Copy and move may land on a damaged slot (its bytes are kept); a swap with it is refused before anything is written.
#[test]
fn a_damaged_slot_can_be_copied_onto_but_not_swapped() {
    use crate::device::{Cmd, SlotOp};
    let cut = cut_short_document();
    let good = tagged_document("GOOD");
    let run = |op_kind: SlotOp| {
        let dir = scratch_dir("damaged-slotop");
        let (cut, good) = (cut.clone(), good.clone());
        let (mut s, shared) = open(move |opcode, args| match opcode {
            op::FETCH_PRESET => {
                let i = args.get(key::PRESET_INDEX).and_then(Value::as_i64).unwrap_or(-1);
                Reply::Ok(Value::Bin(if i == 3 { cut.clone() } else { good.clone() }, 0xc4))
            }
            op::LIST_PRESETS => {
                let name = |n: &str| Value::Map(vec![(Value::int(0), Value::map(vec![(key::NAME, Value::str(n))]))], AUTO);
                Reply::Ok(Value::Array(vec![name("\0"), name("\0"), name("Good\0"), name("Cut\0")], AUTO))
            }
            _ => friendly(opcode, args),
        });
        let events = run_one(&mut s, Cmd::SlotOp { setlist: 0, from: 2, to: 3, op: op_kind, backup: dir.clone() });
        let wrote = writes_made(&shared) > 0;
        let kept_cut = damaged_files(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        (events, wrote, kept_cut)
    };
    let (events, wrote, kept_cut) = run(SlotOp::Copy);
    assert!(wrote, "{:?}", events.iter().filter_map(|e| if let Event::Error(m) = e { Some(m.clone()) } else { None }).collect::<Vec<_>>());
    assert_eq!(kept_cut, vec![cut.clone()]);
    let (_, wrote, _) = run(SlotOp::Move);
    assert!(wrote);
    let (events, wrote, kept_cut) = run(SlotOp::Swap);
    assert!(!wrote && kept_cut.is_empty());
    assert!(events.iter().any(|e| matches!(e, Event::Error(m) if m.contains("damaged"))));
}

#[test]
fn a_late_frame_from_an_earlier_step_is_not_taken_for_the_answer_to_the_next_hello() {
    // The pedal sends one acknowledgement more than the session expects while the control channel is opened. Taken
    // for the next channel's answer, it sent the data channel's service open before the pedal had answered its hello,
    // and a pedal that ignores such an open left the session unconfirmed.
    let (fake, shared) = FakePedal::new(friendly);
    {
        let mut s = shared.lock().unwrap();
        s.stray_ack_after_control_open = true;
        s.ignore_early_opens = true;
    }
    let mut s = Session::open(Box::new(fake)).unwrap_or_else(|e| panic!("session didn't open: {e}"));
    assert_eq!(shared.lock().unwrap().early_opens, 0, "every service open waited for its own hello's answer");
    assert_eq!(s.preset_info().unwrap().1, 4);
}

#[test]
fn a_channel_the_pedal_does_not_confirm_is_tried_once_more_on_a_new_link() {
    let made = Arc::new(Mutex::new(Vec::<Arc<Mutex<Shared>>>::new()));
    let log = made.clone();
    let session = Session::open_retrying(
        move || {
            let (fake, shared) = FakePedal::new(friendly);
            // The first link: the pedal does not confirm the first service that is opened.
            if log.lock().unwrap().is_empty() {
                shared.lock().unwrap().ignore_opens = 1;
            }
            log.lock().unwrap().push(shared);
            Ok(Box::new(fake) as Box<dyn Wire>)
        },
        Duration::from_millis(1),
    );
    let mut s = session.unwrap_or_else(|e| panic!("did not open: {e}"));
    assert_eq!(s.preset_info().unwrap().1, 4);
    let made = made.lock().unwrap();
    assert_eq!(made.len(), 2, "one retry");
    // Nothing but opening steps went out on the first link: no request, no data beyond the service opens.
    assert!(made[0].lock().unwrap().requests.is_empty());
}

#[test]
fn a_second_failure_and_other_failures_are_not_tried_again() {
    // Never confirmed on either link: one retry, then the error.
    let tries = Arc::new(Mutex::new(0));
    let t = tries.clone();
    let e = Session::open_retrying(
        move || {
            *t.lock().unwrap() += 1;
            let (fake, shared) = FakePedal::new(friendly);
            shared.lock().unwrap().ignore_opens = 100;
            Ok(Box::new(fake) as Box<dyn Wire>)
        },
        Duration::from_millis(1),
    )
    .err()
    .expect("it cannot open");
    assert!(e.contains("did not confirm"), "{e}");
    assert_eq!(*tries.lock().unwrap(), 2);

    // A link that fails is not tried again.
    let tries = Arc::new(Mutex::new(0));
    let t = tries.clone();
    let e = Session::open_retrying(
        move || {
            *t.lock().unwrap() += 1;
            Err("the box did not answer".to_string())
        },
        Duration::from_millis(1),
    )
    .err()
    .expect("no wire");
    assert!(e.contains("did not answer"));
    assert_eq!(*tries.lock().unwrap(), 1);
}

/// How the fake pedal treats a knob's new MIDI assignment.
#[derive(Clone, Copy, PartialEq)]
enum Assigns {
    /// Every command takes effect at once.
    Honest,
    /// A new assignment is finalised at the first read of the preset: it goes back to CC 1 and -15 to +15 whatever was set
    /// before that read (the pedal's creating the assignment is not done when its answer comes).
    ResetsAtFirstRead,
    /// The number and ends are acknowledged and never kept.
    Ignores,
}

const DEFAULT_ENDS: (f32, f32) = (-15.0, 15.0);

/// A pedal holding a loaded preset that also takes the controller commands (assign, ends, number) as `how` says.
fn holding_controllers(doc: crate::devpreset::DevicePreset, how: Assigns) -> (Session, Arc<Mutex<crate::devpreset::DevicePreset>>) {
    use crate::devpreset::Ctl;
    let pedal = Arc::new(Mutex::new(doc));
    let held = pedal.clone();
    let fresh: Arc<Mutex<Option<(i64, usize, bool)>>> = Arc::new(Mutex::new(None));
    let (s, _) = open(move |opcode, args| {
        let (block, index, cab) = (
            args.get(key::BLOCK).and_then(Value::as_i64).unwrap_or(0),
            args.get(key::PARAM_INDEX).and_then(Value::as_i64).unwrap_or(0) as usize,
            args.get(key::PATH).and_then(Value::as_i64).unwrap_or(0) != 0,
        );
        let edit = |f: &dyn Fn(&mut Ctl)| {
            let mut d = held.lock().unwrap();
            let mut list = d.controllers();
            if let Some(c) = list.iter_mut().find(|c| c.kind == 0 && c.wire == block && c.index == index && c.cab == cab) {
                f(c);
            }
            d.set_controllers(&list);
        };
        match opcode {
            op::READ_PRESET => {
                if let Some((b, i, c)) = fresh.lock().unwrap().take() {
                    let (lo, hi) = DEFAULT_ENDS;
                    let mut d = held.lock().unwrap();
                    let mut list = d.controllers();
                    if let Some(x) = list.iter_mut().find(|x| x.kind == 0 && x.wire == b && x.index == i && x.cab == c) {
                        (x.cc, x.min, x.max) = (1, Value::F32(lo), Value::F32(hi));
                    }
                    d.set_controllers(&list);
                }
                Reply::Ok(Value::Bin(held.lock().unwrap().encode_checked().unwrap(), 0xc4))
            }
            op::ASSIGN_CONTROLLER => {
                let controller = args.get(74).and_then(Value::as_i64).unwrap_or(0);
                let mut d = held.lock().unwrap();
                let mut list = d.controllers();
                list.retain(|c| !(c.kind == 0 && c.wire == block && c.index == index && c.cab == cab));
                if controller != 0 {
                    let mut c = Ctl::knob(controller, block, index);
                    c.cab = cab;
                    (c.cc, c.min, c.max) =
                        (args.get(71).and_then(Value::as_i64).unwrap_or(1), Value::F32(DEFAULT_ENDS.0), Value::F32(DEFAULT_ENDS.1));
                    c.snaps = vec![None; d.snapshot_names().len()];
                    let at =
                        list.iter().position(|x| (x.controller, x.wire, x.index) > (c.controller, c.wire, c.index)).unwrap_or(list.len());
                    list.insert(at, c);
                    if how == Assigns::ResetsAtFirstRead {
                        *fresh.lock().unwrap() = Some((block, index, cab));
                    }
                }
                d.set_controllers(&list);
                Reply::Ok(Value::Nil)
            }
            op::CONTROLLER_MIN | op::CONTROLLER_MAX if how != Assigns::Ignores => {
                let v = args.get(key::VALUE).cloned().unwrap_or(Value::Nil);
                edit(&|c| if opcode == op::CONTROLLER_MAX { c.max = v.clone() } else { c.min = v.clone() });
                Reply::Ok(Value::Nil)
            }
            op::CONTROLLER_CC if how != Assigns::Ignores => {
                let n = args.get(71).and_then(Value::as_i64).unwrap_or(1);
                edit(&|c| c.cc = n);
                Reply::Ok(Value::Nil)
            }
            _ => friendly(opcode, args),
        }
    });
    (s, pedal)
}

fn midi_of(doc: &crate::devpreset::DevicePreset) -> i64 {
    crate::snapshots::family_of_device(doc.guess_device()).midi_ctrl
}

/// What the pedal holds for knob 0 of block 0: (controller, CC, low end, high end).
fn knob0(doc: &crate::devpreset::DevicePreset) -> Option<(i64, i64, f64, f64)> {
    doc.controllers()
        .into_iter()
        .find(|c| c.kind == 0 && c.wire == 0 && c.index == 0)
        .map(|c| (c.controller, c.cc, c.min.as_f64().unwrap_or(f64::NAN), c.max.as_f64().unwrap_or(f64::NAN)))
}

fn last_document(events: &[Event]) -> Option<crate::devpreset::DevicePreset> {
    events.iter().rev().find_map(|e| match e {
        Event::Document { blob: Some(b), .. } => crate::devpreset::DevicePreset::parse(b).ok(),
        _ => None,
    })
}

fn assign_knob_cc() -> crate::device::Cmd {
    let doc = doc_for_block_cc();
    crate::device::Cmd::AssignKnobCc {
        block: 0,
        cab: false,
        index: 0,
        controller: midi_of(&doc),
        cc: 5,
        min: Value::F32(-10.0),
        max: Value::F32(10.0),
    }
}

#[test]
fn a_knob_on_a_midi_cc_is_checked_on_the_pedal_and_the_window_ends_up_with_the_pedals_own_copy() {
    for how in [Assigns::Honest, Assigns::ResetsAtFirstRead] {
        let doc = doc_for_block_cc();
        let midi = midi_of(&doc);
        let (mut s, pedal) = holding_controllers(doc, how);
        let events = run_one(&mut s, assign_knob_cc());
        assert!(events.iter().any(|e| matches!(e, Event::Done(m) if m.starts_with("Knob on MIDI CC"))), "{:?}", events.len());
        assert_eq!(knob0(&pedal.lock().unwrap()), Some((midi, 5, -10.0, 10.0)));
        assert_eq!(knob0(&last_document(&events).unwrap()), Some((midi, 5, -10.0, 10.0)), "the last copy the window gets is the pedal's");
        // Changing the number and range of the same knob goes the same way.
        let mut again = assign_knob_cc();
        if let crate::device::Cmd::AssignKnobCc { cc, max, .. } = &mut again {
            (*cc, *max) = (6, Value::F32(3.0));
        }
        let events = run_one(&mut s, again);
        assert!(events.iter().any(|e| matches!(e, Event::Done(_))));
        assert_eq!(knob0(&pedal.lock().unwrap()), Some((midi, 6, -10.0, 3.0)));
    }
}

/// What the old way left behind: the four commands one after the other, each with the refresh the assign command does, so the
/// last copy the window got was the one from before the number and ends were set.
#[test]
fn sending_the_assign_and_then_the_values_separately_leaves_the_window_with_a_stale_copy() {
    use crate::device::Cmd;
    let doc = doc_for_block_cc();
    let midi = midi_of(&doc);
    let (mut s, pedal) = holding_controllers(doc, Assigns::ResetsAtFirstRead);
    let (tx, rx) = std::sync::mpsc::channel();
    for c in [
        Cmd::AssignController { block: 0, cab: false, index: 0, controller: midi, cc: 1 },
        Cmd::ControllerBound { max: false, block: 0, cab: false, index: 0, value: Value::F32(-10.0) },
        Cmd::ControllerBound { max: true, block: 0, cab: false, index: 0, value: Value::F32(10.0) },
        Cmd::ControllerCc { block: 0, cab: false, index: 0, cc: 5 },
        Cmd::Disconnect,
    ] {
        tx.send(c).unwrap();
    }
    let events = Mutex::new(Vec::new());
    crate::device::run(&mut s, &rx, &|e| events.lock().unwrap().push(e));
    let events = events.into_inner().unwrap();
    assert_eq!(knob0(&pedal.lock().unwrap()), Some((midi, 5, -10.0, 10.0)), "the pedal itself did take the values");
    assert_eq!(
        knob0(&last_document(&events).unwrap()),
        Some((midi, 1, f64::from(DEFAULT_ENDS.0), f64::from(DEFAULT_ENDS.1))),
        "but the window was last given the copy from right after the assign"
    );
}

#[test]
fn a_pedal_that_does_not_keep_the_number_and_range_is_reported_with_what_it_holds() {
    let doc = doc_for_block_cc();
    let midi = midi_of(&doc);
    let (mut s, pedal) = holding_controllers(doc, Assigns::Ignores);
    let events = run_one(&mut s, assign_knob_cc());
    let err = events.iter().find_map(|e| match e {
        Event::Error(m) if m.contains("did not keep") => Some(m.clone()),
        _ => None,
    });
    let err = err.expect("an error");
    assert!(err.contains("holds CC 1 from -15") && err.contains("asked CC 5 from -10"), "{err}");
    assert!(!events.iter().any(|e| matches!(e, Event::Done(m) if m.starts_with("Knob on MIDI CC"))));
    assert_eq!(knob0(&last_document(&events).unwrap()), knob0(&pedal.lock().unwrap()), "the window shows what the pedal holds");
    assert_eq!(knob0(&pedal.lock().unwrap()).map(|k| k.0), Some(midi));
}

#[test]
fn a_knob_on_another_controller_is_left_alone_by_the_midi_command() {
    let doc = doc_for_block_cc();
    let (mut s, pedal) = holding_controllers(doc, Assigns::Honest);
    run_one(&mut s, crate::device::Cmd::AssignController { block: 0, cab: false, index: 0, controller: 1, cc: 4 });
    let events = run_one(&mut s, assign_knob_cc());
    assert!(events.iter().any(|e| matches!(e, Event::Error(m) if m.contains("another controller"))));
    assert_eq!(pedal.lock().unwrap().controllers().iter().filter(|c| c.wire == 0 && c.index == 0).count(), 1);
    assert_eq!(knob0(&pedal.lock().unwrap()).map(|k| k.0), Some(1));
}
