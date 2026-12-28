//! Talking to the pedal: channels, frames, acknowledgements, requests and replies.

use super::*;

impl Session {
    /// Why the link can't be used any more (a transfer stopped half way, or the wire failed), if so.
    pub fn broken(&self) -> Option<&str> {
        self.broken.as_deref()
    }

    /// Warnings gathered since the last call.
    pub fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }

    /// The code of the last request the pedal refused since the last call (the window shows a refusal plainly).
    pub fn take_refused(&mut self) -> Option<i64> {
        self.refused.take()
    }

    /// Announce a flash write (op BEGIN). A refusal is passed on as a warning and the write
    /// goes ahead (as it always has); a link that doesn't answer stops it, since a write
    /// over that link could stop half way.
    pub(super) fn begin_write(&mut self) -> Result<()> {
        match self.request(op::BEGIN, Value::empty_map()) {
            Ok(_) => Ok(()),
            Err(SessionError::Refused(code)) => {
                self.warnings.push(format!("the pedal answered the start of the write with code {code}; went ahead"));
                Ok(())
            }
            Err(e) => {
                let msg = format!("the pedal didn't answer the start of the write ({e}); nothing was written");
                Err(if e.is_link_lost() { SessionError::Lost(msg) } else { SessionError::Protocol(msg) })
            }
        }
    }

    pub fn open(wire: Box<dyn Wire>) -> Result<Session> {
        let mut s = Session {
            wire,
            channels: BTreeMap::new(),
            leftover: Vec::new(),
            notifications: Vec::new(),
            broken: None,
            browse_open: false,
            warnings: Vec::new(),
            refused: None,
            frames_seen: 0,
        };
        s.drain();
        // The order the pedal expects: control (service 5, then closed),
        // data (service 6), events (service 4).
        s.open_service(ChannelId::CONTROL, 5)?;
        s.close_service(ChannelId::CONTROL)?;
        s.open_service(ChannelId::DATA, 6)?;
        s.open_service(ChannelId::EVENTS, 4)?;
        // Prove the session answers before handing it over.
        s.preset_info()?;
        Ok(s)
    }

    /// Open a session, and when the pedal answers the opening hello but does not confirm a channel, close that link
    /// and open it once more on a new one after `pause`. By then only the opening steps have gone out (no request, no
    /// write), so nothing on the pedal can have changed, and it is what the person would do by connecting again. No
    /// other failure is tried twice: a link that is gone, or a pedal that does not answer at all, stays as it is.
    pub fn open_retrying(
        mut make_wire: impl FnMut() -> std::result::Result<Box<dyn Wire>, String>,
        pause: Duration,
    ) -> std::result::Result<Session, String> {
        match Session::open(make_wire()?) {
            Err(SessionError::NotConfirmed) => {
                // The failed attempt's wire is dropped by now, which closes its link.
                std::thread::sleep(pause);
                Session::open(make_wire()?).map_err(|e| e.to_string())
            }
            other => other.map_err(|e| e.to_string()),
        }
    }

    /// The connected pedal's USB product id, when the link knows it.
    pub fn product_id(&self) -> Option<u16> {
        self.wire.product_id()
    }

    pub fn describe(&self) -> String {
        self.wire.describe()
    }

    fn drain(&mut self) {
        let give_up = Instant::now() + Duration::from_secs(3);
        let mut quiet = 0;
        while quiet < 3 && Instant::now() < give_up {
            match self.wire.recv(Duration::from_millis(150)) {
                Ok(_) => quiet = 0,
                Err(_) => quiet += 1,
            }
        }
        self.leftover.clear();
    }

    fn write(&mut self, f: &Frame) -> Result<()> {
        // After a transfer stopped half way nothing more goes out, not even an acknowledgement: the pedal may be
        // waiting for the rest of it.
        if let Some(why) = &self.broken {
            return Err(SessionError::Lost(why.clone()));
        }
        let bytes = f.encode();
        if debug() {
            eprintln!("OUT {}", hex(&bytes));
        }
        self.wire.send(&bytes).map_err(SessionError::Wire)
    }

    fn tick(&mut self, id: ChannelId) -> (u16, u32) {
        let ch = self.channels.entry(id.device).or_insert_with(Channel::new);
        let seq = ch.seq;
        ch.seq = ch.seq.wrapping_add(1);
        (seq, ch.ack())
    }

    /// Read one transfer and route its frames. Ok(true) when a frame arrived.
    fn read_once(&mut self, timeout: Duration) -> Result<bool> {
        let data = match self.wire.recv(timeout) {
            Ok(d) => d,
            Err(e) if e == TIMEOUT => return Ok(false),
            Err(e) => {
                self.broken = Some(e.clone());
                return Err(SessionError::Wire(e));
            }
        };
        if data.is_empty() && self.leftover.is_empty() {
            return Ok(false);
        }
        if debug() {
            eprintln!("IN  {}", hex(&data));
        }
        let mut buf = std::mem::take(&mut self.leftover);
        buf.extend_from_slice(&data);
        let (frames, rest) = Frame::decode_stream(&buf);
        self.leftover = rest;
        let any = !frames.is_empty();
        for f in frames {
            if let Some((hdr, body)) = ChannelHeader::decode(&f.payload) {
                self.frames_seen += 1;
                if let Some(ch) = self.channels.get_mut(&f.src) {
                    ch.heard += 1;
                    if hdr.msg_type & MSG_PING != 0 {
                        ch.pinged = true;
                    }
                    if hdr.has_data() && !body.is_empty() {
                        ch.rx_bytes = ch.rx_bytes.wrapping_add(body.len() as u32);
                        ch.reader.push(body);
                    }
                }
            }
        }
        Ok(any)
    }

    /// Wait for the pedal to say something on channel `id` after what was just sent. A frame of another channel does
    /// not count: one that was still on its way from an earlier step (an acknowledgement, the answer to a close) would
    /// otherwise pass for the answer and the next step would go out before the pedal had answered this one. Should the
    /// pedal answer from a node other than the channel's own, what arrived on any channel after the send is taken as
    /// the answer once the time is up.
    fn wait_on_channel(&mut self, id: ChannelId, budget: Duration) -> Result<bool> {
        let heard = |s: &Session| s.channels.get(&id.device).map_or(0, |c| c.heard);
        let (before, seen_before) = (heard(self), self.frames_seen);
        let deadline = Instant::now() + budget;
        while Instant::now() < deadline {
            self.read_once(Duration::from_millis(50))?;
            if heard(self) > before {
                return Ok(true);
            }
        }
        Ok(self.frames_seen > seen_before)
    }

    fn open_service(&mut self, id: ChannelId, service: u16) -> Result<()> {
        self.channels.insert(id.device, Channel::new());
        let mut payload = Vec::new();
        ChannelHeader { seq: 0, msg_type: MSG_HELLO, ack: HELLO_FIELD }.encode(&mut payload);
        payload.extend_from_slice(&HELLO_TAIL);
        let mut hello = Frame::new(id.device, id.host, payload);
        hello.flags = FLAG_HANDSHAKE;
        self.write(&hello)?;
        if !self.wait_on_channel(id, HANDSHAKE_WAIT)? {
            return Err(SessionError::Protocol("the pedal did not answer the opening handshake. Unplug its USB cable, wait 5 seconds, and plug it back in (a shorter pause does not reset it)".into()));
        }
        if let Some(ch) = self.channels.get_mut(&id.device) {
            ch.reader.take_messages();
            ch.rx_bytes = 0;
            // The sequence jumps 0 -> 2 after the handshake.
            ch.seq = 2;
        }
        self.send_stream(id, service, &Value::int(service as i64))?;
        if !self.wait_on_channel(id, HANDSHAKE_WAIT)? {
            return Err(SessionError::NotConfirmed);
        }
        if let Some(ch) = self.channels.get_mut(&id.device) {
            ch.reader.take_messages();
        }
        self.ack_channel(id)
    }

    fn close_service(&mut self, id: ChannelId) -> Result<()> {
        let (seq, ack) = self.tick(id);
        let mut payload = Vec::new();
        ChannelHeader { seq, msg_type: MSG_HELLO, ack }.encode(&mut payload);
        self.write(&Frame::new(id.device, id.host, payload))?;
        self.wait_on_channel(id, HANDSHAKE_WAIT)?;
        Ok(())
    }

    fn ack_channel(&mut self, id: ChannelId) -> Result<()> {
        let (seq, ack) = self.tick(id);
        if let Some(ch) = self.channels.get_mut(&id.device) {
            ch.acked = ch.rx_bytes;
            ch.pinged = false;
        }
        let mut payload = Vec::new();
        ChannelHeader { seq, msg_type: MSG_ACK, ack }.encode(&mut payload);
        self.write(&Frame::new(id.device, id.host, payload))
    }

    /// Acknowledge every channel except `busy` that has unacknowledged bytes.
    fn ack_others(&mut self, busy: Option<ChannelId>) -> Result<()> {
        for id in [ChannelId::CONTROL, ChannelId::EVENTS, ChannelId::DATA] {
            if Some(id) == busy {
                continue;
            }
            let behind = self.channels.get(&id.device).is_some_and(|c| c.rx_bytes != c.acked || c.pinged);
            if behind && id != ChannelId::CONTROL {
                self.ack_channel(id)?;
            }
        }
        Ok(())
    }

    fn send_stream(&mut self, id: ChannelId, service: u16, body: &Value) -> Result<()> {
        if let Some(why) = &self.broken {
            return Err(SessionError::Lost(why.clone()));
        }
        let encoded = body.encode();
        let mut stream = Vec::with_capacity(encoded.len() + 8);
        stream.extend_from_slice(&1u16.to_le_bytes());
        stream.extend_from_slice(&service.to_le_bytes());
        stream.extend_from_slice(&(encoded.len() as u32).to_le_bytes());
        stream.extend_from_slice(&encoded);
        let chunks: Vec<&[u8]> = stream.chunks(CHUNK).collect();
        let n = chunks.len();
        for (i, chunk) in chunks.into_iter().enumerate() {
            let (seq, ack) = self.tick(id);
            let mut payload = Vec::with_capacity(8 + chunk.len());
            ChannelHeader { seq, msg_type: MSG_DATA, ack }.encode(&mut payload);
            payload.extend_from_slice(chunk);
            if let Err(e) = self.write(&Frame::new(id.device, id.host, payload)) {
                if i > 0 {
                    self.broken = Some(format!("a transfer stopped half way ({e}); power-cycle the pedal before reconnecting"));
                }
                return Err(e);
            }
            if i + 1 < n {
                // Keep reading (and acknowledging) for the whole gap; through the Box, a longer
                // gap so its relay to the pedal's USB never falls behind.
                let gap = if self.wire.slow() { BETWEEN_CHUNKS * 3 } else { BETWEEN_CHUNKS };
                let until = Instant::now() + gap;
                while Instant::now() < until {
                    // A failed read means the link is gone with the transfer half sent:
                    // stop here, send no further chunk.
                    if let Err(e) = self.read_once(Duration::from_millis(15)) {
                        self.broken
                            .get_or_insert_with(|| format!("a transfer stopped half way ({e}); power-cycle the pedal before reconnecting"));
                        return Err(e);
                    }
                }
            }
        }
        Ok(())
    }

    /// Collect notifications from every channel that has whole messages.
    fn collect_notifications(&mut self, except: Option<ChannelId>) {
        for (dev, ch) in self.channels.iter_mut() {
            if Some(*dev) == except.map(|c| c.device) {
                continue;
            }
            for v in ch.reader.take_messages() {
                if let Message::Notification { event, args } = Message::from_value(v) {
                    queue_notification(&mut self.notifications, event, args);
                }
            }
        }
    }

    /// Send a request on the data channel and wait for its reply: (status, result).
    pub fn request(&mut self, opcode: i64, args: Value) -> Result<(i64, Value)> {
        let id = ChannelId::DATA;
        // Take and acknowledge what the pedal has been holding first.
        let until = Instant::now() + Duration::from_millis(60);
        while Instant::now() < until {
            if !self.read_once(Duration::from_millis(5))? {
                break;
            }
        }
        self.collect_notifications(Some(id));
        self.ack_others(None)?;
        let behind = self.channels.get(&id.device).is_some_and(|c| c.rx_bytes != c.acked || c.pinged);
        if behind {
            self.ack_channel(id)?;
        }

        let txn = {
            let ch = self.channels.entry(id.device).or_insert_with(Channel::new);
            let t = ch.txn;
            ch.txn += 1;
            t
        };
        let service = service_for(opcode);
        if service != 2 {
            self.browse_open = false;
        }
        self.send_stream(id, service, &request(txn, opcode, args))?;

        let give_up = Instant::now() + REPLY_MAX;
        let mut idle_until = Instant::now() + REPLY_IDLE;
        while Instant::now() < give_up && Instant::now() < idle_until {
            // A slow reply (a flash write) can take longer than the box waits for a silent client: keep the link alive.
            self.wire.idle().map_err(SessionError::Wire)?;
            let before = self.channels.get(&id.device).map_or(0, |c| c.rx_bytes);
            self.read_once(Duration::from_millis(30))?;
            let after = self.channels.get(&id.device).map_or(0, |c| c.rx_bytes);
            let pinged = self.channels.get(&id.device).is_some_and(|c| c.pinged);
            if after != before {
                idle_until = Instant::now() + REPLY_IDLE;
                // One packet in, one acknowledgement out: the pedal paces by it.
                self.ack_channel(id)?;
            } else if pinged {
                self.ack_channel(id)?;
            }
            let ready = self.channels.get_mut(&id.device).map(|c| c.reader.take_messages()).unwrap_or_default();
            // Everything that came in with the reply is looked at: a notification behind it is kept, not lost.
            let mut answer = None;
            for v in ready {
                match Message::from_value(v) {
                    Message::Response { txn: t, status, result } if t == txn && answer.is_none() => {
                        if status == 255 {
                            let code = result.get(key::ERROR_CODE).and_then(Value::as_i64).unwrap_or(0);
                            self.refused = Some(code);
                            answer = Some(Err(SessionError::Refused(code)));
                        } else {
                            answer = Some(Ok((status, result)));
                        }
                    }
                    Message::Notification { event, args } => queue_notification(&mut self.notifications, event, args),
                    _ => {}
                }
            }
            if let Some(a) = answer {
                return a;
            }
            self.collect_notifications(Some(id));
            self.ack_others(Some(id))?;
        }
        if let Some(ch) = self.channels.get_mut(&id.device) {
            ch.reader.clear();
        }
        self.leftover.clear();
        Err(SessionError::Timeout)
    }

    /// The wait after a request that writes flash (a slot, an IR): the pedal is busy for a moment and keeps sending
    /// notifications, so the session keeps reading and acknowledging for as long as the pause lasts instead of
    /// sleeping. A failure here is not reported: the write is done, and the next request finds the link's state.
    pub(super) fn after_flash_write(&mut self) {
        let _ = self.settle(super::SETTLE_FLASH);
    }

    /// Wait for `span`, still reading and acknowledging, so the link stays alive. Notifications that arrive are kept
    /// for the next `idle`. (`idle` stops at the first quiet moment; this one really waits.)
    pub fn settle(&mut self, span: Duration) -> Result<()> {
        let until = Instant::now() + span;
        while Instant::now() < until {
            self.read_once(Duration::from_millis(20))?;
            self.ack_others(None)?;
            self.wire.idle().map_err(SessionError::Wire)?;
        }
        self.collect_notifications(None);
        self.wire.idle().map_err(SessionError::Wire)?;
        Ok(())
    }

    /// Keep things moving while nothing is being asked: read, acknowledge,
    /// gather notifications, and keep the box link alive.
    pub fn idle(&mut self, budget: Duration) -> Result<Vec<(i64, Value)>> {
        if let Some(why) = &self.broken {
            return Err(SessionError::Lost(why.clone()));
        }
        let until = Instant::now() + budget;
        while Instant::now() < until {
            if !self.read_once(Duration::from_millis(20))? {
                break;
            }
            self.ack_others(None)?;
        }
        self.ack_others(None)?;
        self.collect_notifications(None);
        self.wire.idle().map_err(SessionError::Wire)?;
        Ok(std::mem::take(&mut self.notifications))
    }
}

/// The newest notifications kept while a long command runs (the oldest are dropped past this).
const NOTIFICATIONS_KEEP: usize = 256;
/// Once this many are waiting, a message identical to the one just before it is not queued again (a flood of the same
/// message, such as a knob turned fast, would only be replayed as one batch later).
const NOTIFICATIONS_COLLAPSE_AT: usize = 64;

/// Queue a notification for the next `idle`, within bounds: repeats of the last message collapse in a flood, and only the
/// newest `NOTIFICATIONS_KEEP` are kept, so a command that runs for long can't grow the queue without end.
fn queue_notification(queue: &mut Vec<(i64, Value)>, event: i64, args: Value) {
    if queue.len() >= NOTIFICATIONS_COLLAPSE_AT && queue.last().is_some_and(|(e, a)| *e == event && *a == args) {
        return;
    }
    queue.push((event, args));
    if queue.len() > NOTIFICATIONS_KEEP {
        queue.drain(..queue.len() - NOTIFICATIONS_KEEP);
    }
}

/// Set HX_DEBUG to print every transfer.
fn debug() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("HX_DEBUG").is_some())
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
