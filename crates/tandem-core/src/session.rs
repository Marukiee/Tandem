//! One live connection to one device: the control stream, the datagrams, and the
//! file streams the other side opens.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use quinn::{RecvStream, SendStream};
use tokio::sync::{Notify, mpsc};
use tracing::{debug, info, warn};

use crate::circle::StatementId;
use crate::engine::Inner;
use crate::error::{Error, Result};
use crate::events::Event;
use crate::ids::DeviceId;
use crate::trust::Permission;
use crate::proto::{
    self, Hello, InputMsg, MAX_CONTROL_FRAME, MAX_SMALL_FRAME, Msg, STREAM_CONTROL, STREAM_FILE, STREAM_FS, decode_msg,
};

/// The device checks its connections itself (`Inner::heartbeat`) and says when it is a phone with its screen off (`Status::quiet`). A device
/// without it is of an older version: it sends QUIC keep-alives of its own and never asks, so this device always does the asking.
pub const BEAT_CAP: &str = "beat";

pub(crate) struct Session {
    pub peer: DeviceId,
    pub conn: quinn::Connection,
    pub tx: mpsc::Sender<Msg>,
    /// Whether this device opened the connection. Decides which of two simultaneous
    /// connections survives.
    pub dialer: bool,
    pub remote: SocketAddr,
    pub serial: u64,
    pub pong: Notify,
    /// When something last came in on this connection (`now_ms`): a connection that was heard a moment ago works, and is not asked.
    pub heard_ms: AtomicU64,
    /// When this connection was last asked whether it still works (`probe`), 0 if never.
    pub probed_ms: AtomicU64,
}

/// Stream priority of the control stream. Frames of live video are below it, file transfers below them.
const CONTROL_PRIORITY: i32 = 8;

/// How long a message waits for room in the queue of a connection. The queue holds 256 messages and is emptied as fast as the other
/// device takes them, so one that stays full this long belongs to a device that stopped reading.
const QUEUE_WAIT: Duration = Duration::from_secs(5);

impl Session {
    /// Puts a message in the queue of this connection. Waiting without end for a device that stopped taking messages would hold up
    /// whatever goes to the devices after it: a status, a new device, and the removal of that very device. So its connection is closed.
    pub(crate) async fn queue(&self, msg: Msg) -> Result<()> {
        match tokio::time::timeout(QUEUE_WAIT, self.tx.send(msg)).await {
            Ok(sent) => sent.map_err(|_| Error::NotConnected),
            Err(_) => {
                warn!(peer = %self.peer, "a device stopped taking messages, its connection is closed");
                self.conn.close(4u32.into(), b"not reading");
                Err(Error::NotConnected)
            }
        }
    }
}

const DATAGRAM_POINTER: u8 = 1;
const DATAGRAM_SCROLL: u8 = 2;
const DATAGRAM_AUDIO: u8 = 3;

/// The bytes before the samples in an audio datagram: kind, stream and a counter.
pub const AUDIO_HEADER: usize = 6;

/// The most samples one audio datagram carries. A connection that takes over starts at the smallest path (1200 bytes) and only
/// finds a bigger one later, while a sender keeps the size it learned at the start: a packet cut for the old path does not fit
/// the new one, and is lost until the search is done. This fits every path.
pub const AUDIO_PAYLOAD_MAX: usize = 1100;

/// How many bytes of samples fit in a datagram of at most `max_datagram` bytes.
pub fn audio_payload(max_datagram: usize) -> usize {
    max_datagram.saturating_sub(AUDIO_HEADER).min(AUDIO_PAYLOAD_MAX)
}

/// One piece of sound as a datagram: kind, the stream it belongs to, a counter that goes up by one
/// per packet (so the receiver sees what was lost), then the samples.
pub fn audio_datagram(stream: u8, seq: u32, pcm: &[u8]) -> bytes::Bytes {
    let mut out = Vec::with_capacity(AUDIO_HEADER + pcm.len());
    out.push(DATAGRAM_AUDIO);
    out.push(stream);
    out.extend_from_slice(&seq.to_be_bytes());
    out.extend_from_slice(pcm);
    bytes::Bytes::from(out)
}

fn parse_audio(data: &[u8]) -> Option<(u8, u32, &[u8])> {
    if data.len() <= AUDIO_HEADER || data[0] != DATAGRAM_AUDIO {
        return None;
    }
    Some((data[1], u32::from_be_bytes([data[2], data[3], data[4], data[5]]), &data[AUDIO_HEADER..]))
}

/// Encodes a pointer movement as a datagram: kind, then dx and dy as big-endian i16.
pub fn pointer_datagram(dx: i16, dy: i16) -> bytes::Bytes {
    datagram(DATAGRAM_POINTER, dx, dy)
}

pub fn scroll_datagram(dx: i16, dy: i16) -> bytes::Bytes {
    datagram(DATAGRAM_SCROLL, dx, dy)
}

fn datagram(kind: u8, dx: i16, dy: i16) -> bytes::Bytes {
    let mut out = Vec::with_capacity(5);
    out.push(kind);
    out.extend_from_slice(&dx.to_be_bytes());
    out.extend_from_slice(&dy.to_be_bytes());
    bytes::Bytes::from(out)
}

fn parse_datagram(data: &[u8]) -> Option<InputMsg> {
    if data.len() < 5 {
        return None;
    }
    let dx = i16::from_be_bytes([data[1], data[2]]);
    let dy = i16::from_be_bytes([data[3], data[4]]);
    match data[0] {
        DATAGRAM_POINTER => Some(InputMsg::Pointer { dx, dy }),
        DATAGRAM_SCROLL => Some(InputMsg::Scroll { dx, dy }),
        _ => None,
    }
}

/// How long a device gets to say hello on a new connection. One that takes the connection and then says nothing held an accept
/// slot for as long as it liked, and was dialled again and again. Only the hello is timed: what follows it registers the session,
/// and that is not something to stop halfway.
const HELLO_WAIT: Duration = Duration::from_secs(15);

async fn in_time<T>(conn: &quinn::Connection, hello: impl std::future::Future<Output = Result<T>>) -> Result<T> {
    match tokio::time::timeout(HELLO_WAIT, hello).await {
        Ok(done) => done,
        Err(_) => {
            conn.close(1u32.into(), b"no hello in time");
            Err(Error::Connection("no hello in time".into()))
        }
    }
}

impl Inner {
    pub(crate) async fn establish_outgoing(
        self: Arc<Self>,
        id: DeviceId,
        conn: quinn::Connection,
        remote: SocketAddr,
    ) -> Result<()> {
        let mine = self.my_hello();
        let (send, recv, hello) = in_time(&conn, async {
            let (mut send, mut recv) = conn.open_bi().await.map_err(Error::connection)?;
            send.write_all(&[STREAM_CONTROL]).await.map_err(Error::connection)?;
            proto::send(&mut send, &mine).await?;
            let hello: Hello = proto::recv(&mut recv, MAX_SMALL_FRAME).await?;
            Ok((send, recv, hello))
        })
        .await?;
        self.register(id, conn, send, recv, hello, true, remote).await
    }

    pub(crate) async fn establish_incoming(
        self: Arc<Self>,
        id: DeviceId,
        conn: quinn::Connection,
        remote: SocketAddr,
    ) -> Result<()> {
        let (mut send, recv, hello) = in_time(&conn, async {
            let (send, mut recv) = conn.accept_bi().await.map_err(Error::connection)?;
            let mut kind = [0u8; 1];
            tokio::io::AsyncReadExt::read_exact(&mut recv, &mut kind).await?;
            if kind[0] != STREAM_CONTROL {
                conn.close(1u32.into(), b"expected the control stream");
                return Err(Error::protocol("first stream was not the control stream"));
            }
            let hello: Hello = proto::recv(&mut recv, MAX_SMALL_FRAME).await?;
            Ok((send, recv, hello))
        })
        .await?;
        proto::send(&mut send, &self.my_hello()).await?;
        self.register(id, conn, send, recv, hello, false, remote).await
    }

    #[allow(clippy::too_many_arguments)]
    async fn register(
        self: Arc<Self>,
        id: DeviceId,
        conn: quinn::Connection,
        send: SendStream,
        recv: RecvStream,
        hello: Hello,
        dialer: bool,
        remote: SocketAddr,
    ) -> Result<()> {
        if hello.proto == 0 {
            conn.close(1u32.into(), b"bad protocol version");
            return Err(Error::protocol("peer speaks protocol 0"));
        }
        // The name in the hello is what the apps show (before the one in the circle), so it is cleaned here, once.
        let hello = Hello { name: crate::circle::clean_device_name(&hello.name), ..hello };
        // Above live video, so a keyframe request or a key press is never stuck behind frames.
        let _ = send.set_priority(CONTROL_PRIORITY);
        let (tx, rx) = mpsc::channel::<Msg>(256);
        let session = Arc::new(Session {
            peer: id,
            conn: conn.clone(),
            tx,
            dialer,
            remote,
            serial: self.session_serial.fetch_add(1, Ordering::Relaxed),
            pong: Notify::new(),
            heard_ms: AtomicU64::new(crate::ids::now_ms()),
            probed_ms: AtomicU64::new(0),
        });

        let kept = {
            let mut peers = self.peers.lock().unwrap();
            let Some(peer) = peers.get_mut(&id) else {
                conn.close(1u32.into(), b"not in the circle");
                return Err(Error::NotTrusted);
            };
            let mut kept = None;
            if let Some(existing) = &peer.session
                && existing.conn.close_reason().is_none() {
                    // Two connections at once: keep the one dialed by the lower id, so
                    // both ends make the same choice without talking about it.
                    let new_dialer = if dialer { self.my_id } else { id };
                    let old_dialer = if existing.dialer { self.my_id } else { id };
                    if new_dialer > old_dialer {
                        kept = Some(existing.clone());
                    } else {
                        retire(existing.conn.clone());
                    }
                }
            if kept.is_none() {
                peer.session = Some(session.clone());
                peer.hello = Some(hello.clone());
                peer.fail_count = 0;
                self.art_held.lock().unwrap().entry(id).or_default().connected(hello.boot_id);
            }
            kept
        };

        // Also when this connection is turned away: the device may have come back on a new port.
        for candidate in &hello.candidates {
            if let Ok(addr) = candidate.parse::<SocketAddr>() {
                self.learn_addr(&id, addr, false);
            }
        }

        if let Some(existing) = kept {
            // The other side may already have sent on this one before it saw the other: what it sent is still read, and the
            // connection goes after a moment. Its session is not the one of the device, so nothing new goes out on it.
            retire(conn.clone());
            let this = self.clone();
            tokio::spawn(async move { this.run_session(session, send, recv, rx).await });
            // The connection that stays may be a dead one, of an app that was killed or updated
            // a moment ago. Ask it, so it goes within seconds and the next attempt gets in,
            // instead of after the idle timeout.
            let plan = self.beat_plan(&existing);
            probe(existing, plan.answer_within, plan.retries);
            return Ok(());
        }

        info!(peer = %id, name = %hello.name, dialer, "connected");
        self.traffic_session_up(&session, &hello.name);
        self.note_seen(id, true);
        self.emit(Event::Connected { id });
        self.emit(Event::DevicesChanged);
        self.sessions_changed.notify_waiters();
        self.live_peer_up(id, hello.boot_id);
        // Which devices are inactive goes first, so both sides know what may pass before anything else is sent.
        let marks = self.inactive_marks();
        if !marks.is_empty() {
            let _ = session.tx.send(Msg::Inactive { marks }).await;
        }
        let inactive = self.link_inactive(&id);
        // What was sent to it while it was away (P3).
        if !inactive {
            let this = self.clone();
            tokio::spawn(async move { this.send_queued(id).await });
        }
        // What was copied here while it was away.
        if let Some(clip) = self.take_missed_clip(&id).filter(|_| !inactive) {
            let this = self.clone();
            tokio::spawn(async move {
                let _ = this.send_to(&id, Msg::Clipboard(clip)).await;
            });
        }

        // Bring the other side up to date, unless one of the two is inactive.
        if !inactive {
            let status = self.my_status.lock().unwrap().clone();
            let _ = session.tx.send(Msg::Status(status)).await;
            if let Some(focus) = self.focus_catch_up(&hello.caps) {
                let _ = session.tx.send(focus).await;
            }
            if let Some(health) = self.health_catch_up(id, &hello.caps) {
                let _ = session.tx.send(health).await;
            }
            if let Some(choices) = self.health_choices_catch_up(id, &hello.caps) {
                let _ = session.tx.send(choices).await;
            }
        }
        self.ble_on_connected(id).await;
        self.wifi_on_connected(id).await;
        let known = self.introductions(&id);
        if !known.is_empty() {
            let _ = session.tx.send(Msg::Introduce { peers: known }).await;
        }
        // And tell everyone else where this device can be found.
        let mut mine: Vec<String> = hello.candidates.clone();
        mine.push(remote.to_string());
        let intro = Msg::Introduce { peers: vec![crate::proto::PeerAddrs { id, addrs: mine, connected: true }] };
        for other in self.connected_ids() {
            if other != id {
                let _ = self.send_to(&other, intro.clone()).await;
            }
        }
        if hello.circle_digest != self.circle.read().unwrap().digest() {
            let statements = self.circle.read().unwrap().statements();
            let _ = session.tx.send(Msg::CircleSync { statements }).await;
        }

        let this = self.clone();
        tokio::spawn(async move { this.run_session(session, send, recv, rx).await });
        Ok(())
    }

    async fn run_session(
        self: Arc<Self>,
        session: Arc<Session>,
        mut send: SendStream,
        mut recv: RecvStream,
        mut rx: mpsc::Receiver<Msg>,
    ) {
        let id = session.peer;
        let conn = session.conn.clone();

        let reader = {
            let this = self.clone();
            let serial = session.serial;
            let heard = session.clone();
            async move {
                loop {
                    match proto::read_frame(&mut recv, MAX_CONTROL_FRAME).await {
                        Ok(Some(frame)) => match decode_msg(&frame).inspect(|msg| this.traffic_received(id, msg, frame.len() + 4)) {
                            Ok(Msg::Unknown) => heard.heard_ms.store(crate::ids::now_ms(), Ordering::Relaxed),
                            Ok(Msg::Bye { .. }) => break,
                            // A connection that lost to another one is still read for a moment, but how the other device is now came again on
                            // the one that stays: read late, the old state would overwrite the new.
                            Ok(msg) if is_state(&msg) && !this.is_current(id, serial) => {}
                            Ok(msg) => {
                                heard.heard_ms.store(crate::ids::now_ms(), Ordering::Relaxed);
                                this.handle_msg(id, msg).await
                            }
                            Err(e) => {
                                warn!(peer = %id, "bad frame: {e}");
                                break;
                            }
                        },
                        Ok(None) => break,
                        Err(e) => {
                            debug!(peer = %id, "control stream ended: {e}");
                            break;
                        }
                    }
                }
            }
        };

        let sender = self.clone();
        let writer = async move {
            // What goes out, by kind, written to the log now and then: with the log of the attempts to dial it explains where the
            // battery of a phone went. Kept here, in the one task that writes, so it costs no lock.
            let mut tally = crate::sent_tally::SentTally::default();
            let mut report = tokio::time::interval_at(tokio::time::Instant::now() + crate::sent_tally::REPORT_EVERY, crate::sent_tally::REPORT_EVERY);
            report.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                let msg = tokio::select! {
                    msg = rx.recv() => match msg {
                        Some(msg) => msg,
                        None => break,
                    },
                    _ = report.tick() => {
                        if let Some(line) = tally.take_line() {
                            info!("sent to {id}: {line}");
                        }
                        continue;
                    }
                };
                let frame = match proto::encode(&msg) {
                    Ok(frame) => frame,
                    Err(e) => {
                        debug!("could not write to the control stream: {e}");
                        break;
                    }
                };
                if let Err(e) = proto::write_frame(&mut send, &frame).await {
                    debug!("could not write to the control stream: {e}");
                    break;
                }
                tally.add(&msg, frame.len() + 4);
                sender.traffic_sent(id, &msg, frame.len() + 4);
            }
            if let Some(line) = tally.take_line() {
                info!("sent to {id}: {line}");
            }
        };

        let files = {
            let this = self.clone();
            let conn = conn.clone();
            async move {
                while let Ok((send, recv)) = conn.accept_bi().await {
                    if !this.still_in(&id) {
                        continue;
                    }
                    let this = this.clone();
                    tokio::spawn(async move {
                        if let Err(e) = this.serve_stream(id, send, recv).await {
                            debug!(peer = %id, "file stream failed: {e}");
                        }
                    });
                }
            }
        };

        // Frames of live video, one unidirectional stream each.
        let frames = {
            let this = self.clone();
            let conn = conn.clone();
            async move {
                while let Ok(recv) = conn.accept_uni().await {
                    tokio::spawn(this.clone().serve_media_stream(id, recv));
                }
            }
        };

        let datagrams = {
            let this = self.clone();
            let conn = conn.clone();
            async move {
                while let Ok(data) = conn.read_datagram().await {
                    if this.link_inactive(&id) || !this.still_in(&id) {
                        continue;
                    }
                    if let Some((session, counter, x, y)) = crate::live::parse_pointer_datagram(&data) {
                        if this.allowed(&id, Permission::Control) {
                            this.live_pointer(id, session, counter, x, y);
                        } else {
                            this.refuse(id, Permission::Control, None).await;
                        }
                    } else if let Some((stream, seq, pcm)) = parse_audio(&data) {
                        // Straight to the app, not through the event channel: that one may drop
                        // events when the app is slow, and sound must never take the others with it.
                        let sink = this.audio.read().unwrap().clone();
                        if let Some(sink) = sink {
                            sink.audio(id, stream, seq, pcm);
                        }
                    } else if let Some(input) = parse_datagram(&data) {
                        if this.allowed(&id, Permission::Control) {
                            this.emit(Event::Input { from: id, input });
                        } else {
                            this.refuse(id, Permission::Control, None).await;
                        }
                    }
                }
            }
        };

        let heartbeat = self.clone().heartbeat(session.clone());

        tokio::select! {
            _ = reader => {}
            _ = writer => {}
            _ = files => {}
            _ = frames => {}
            _ = datagrams => {}
            _ = heartbeat => {}
            _ = conn.closed() => {}
            _ = self.cancel.cancelled() => {}
        }
        conn.close(0u32.into(), b"bye");
        self.session_ended(&session);
    }

    /// Makes sure this device and the other one still hear each other, at a pace that fits the two (see `beat_plan`): one side asks
    /// (`Msg::Ping`) and the other answers, and both look whether anything at all came in. Returns, closing the connection, when the other
    /// stays silent: after one unanswered question for the side that asks, after two rounds without a word for the other.
    async fn heartbeat(self: Arc<Self>, session: Arc<Session>) {
        let mut heard = session.conn.stats().udp_rx.datagrams;
        let mut silent = 0u32;
        loop {
            let plan = self.beat_plan(&session);
            tokio::select! {
                _ = tokio::time::sleep(plan.every) => {}
                // The pace changed: start the round again at the new one.
                _ = self.beat_changed.notified() => continue,
            }
            if plan.asks {
                // Toward a phone in a pocket once more before giving up: over mobile data a radio that slept for minutes may miss one.
                for attempt in 0..=plan.retries {
                    if session.queue(Msg::Ping { nonce: crate::engine::rand_u64() }).await.is_err() {
                        return;
                    }
                    tokio::time::sleep(plan.answer_within).await;
                    if attempt < plan.retries && session.conn.stats().udp_rx.datagrams != heard {
                        break;
                    }
                }
            }
            let now = session.conn.stats().udp_rx.datagrams;
            if now != heard {
                heard = now;
                silent = 0;
                continue;
            }
            silent += 1;
            if plan.asks || silent >= 2 {
                debug!(peer = %session.peer, asked = plan.asks, "no word from it any more");
                session.conn.close(4u32.into(), b"no answer");
                return;
            }
        }
    }

    fn beat_plan(&self, session: &Session) -> BeatPlan {
        let me = self.quiet.load(Ordering::Relaxed);
        let (them, beats) = {
            let peers = self.peers.lock().unwrap();
            peers.get(&session.peer).map_or((false, false), |peer| {
                (peer.status.quiet == Some(true), peer.hello.as_ref().is_some_and(|h| h.caps.iter().any(|c| c == BEAT_CAP)))
            })
        };
        beat_plan(me, them, beats, session.dialer, self.cfg.tuning)
    }

    fn is_current(&self, id: DeviceId, serial: u64) -> bool {
        self.peers.lock().unwrap().get(&id).and_then(|p| p.session.as_ref()).is_some_and(|s| s.serial == serial)
    }

    fn session_ended(self: &Arc<Self>, session: &Arc<Session>) {
        let id = session.peer;
        self.note_seen(id, true);
        let mut was_current = false;
        {
            let mut peers = self.peers.lock().unwrap();
            if let Some(peer) = peers.get_mut(&id)
                && peer.session.as_ref().map(|s| s.serial) == Some(session.serial) {
                    peer.session = None;
                    peer.next_dial = Instant::now() + Duration::from_millis(400);
                    was_current = true;
                }
        }
        if was_current {
            if let Some(held) = self.art_held.lock().unwrap().get_mut(&id) {
                held.disconnected(Instant::now());
            }
            info!(peer = %id, "disconnected");
            let name = self.peers.lock().unwrap().get(&id).and_then(|p| p.hello.as_ref().map(|h| h.name.clone())).unwrap_or_default();
            self.traffic_session_down(session, &name);
            self.live_peer_down(id);
            self.emit(Event::Disconnected { id });
            self.emit(Event::DevicesChanged);
            self.requeue_unpulled(id);
            self.poke.notify_one();
        }
    }

    async fn serve_stream(self: Arc<Self>, id: DeviceId, send: SendStream, mut recv: RecvStream) -> Result<()> {
        let mut kind = [0u8; 1];
        tokio::io::AsyncReadExt::read_exact(&mut recv, &mut kind).await?;
        // No file and no folder for or from a device that is inactive (see `inactive`).
        if self.link_inactive(&id) {
            return Err(Error::protocol(crate::inactive::REASON_INACTIVE));
        }
        match kind[0] {
            STREAM_FILE => self.serve_file(id, send, recv).await,
            STREAM_FS => self.serve_fs(id, send, recv).await,
            other => Err(Error::protocol(format!("unknown stream kind {other}"))),
        }
    }

    /// A device that was removed stays connected for a moment, so that it hears of it (`sync_peers`). Nothing it says or asks in
    /// that time counts: by the rule of the lowest counter, a removal that it dates before its own would put out the device that
    /// removed it, on every device this one passes it on to.
    pub(crate) fn still_in(&self, id: &DeviceId) -> bool {
        self.circle.read().unwrap().member(id).is_some()
    }

    pub(crate) async fn handle_msg(self: &Arc<Self>, id: DeviceId, msg: Msg) {
        if !self.still_in(&id) {
            return;
        }
        // Between this device and an inactive one only what keeps the connection, ringing and the marks themselves get through. Said to
        // nobody: an older device would only send it again.
        if self.link_inactive(&id) && !crate::inactive::passes(&msg) {
            return;
        }
        // The one gate for what another device asks this one to do (P6): refused here, the app never hears it.
        if let Some(permission) = crate::trust::needed_for(&msg).iter().copied().find(|p| !self.allowed(&id, *p)) {
            self.refuse(id, permission, Some(&msg)).await;
            return;
        }
        match msg {
            Msg::Inactive { marks } => self.on_inactive(id, marks).await,
            Msg::CircleSync { statements } => {
                let before: std::collections::HashSet<StatementId> =
                    self.circle.read().unwrap().statements().iter().map(|s| s.id()).collect();
                let changed = self.circle.write().unwrap().merge(statements);
                if changed {
                    // What the circle kept of it, and not what came: a statement that can never count is not passed on either.
                    let new: Vec<_> = self.circle.read().unwrap().statements().into_iter().filter(|s| !before.contains(&s.id())).collect();
                    self.persist_circle();
                    // Pass it on first: a device that was just removed should still hear it.
                    self.gossip(new, Some(id)).await;
                    self.sync_peers();
                    self.emit(Event::CircleChanged);
                    self.emit(Event::DevicesChanged);
                    if !self.circle.read().unwrap().is_member(&self.identity.public_key()) {
                        warn!("this device was removed from the circle");
                        self.emit(Event::RemovedFromCircle);
                    } else {
                        self.follow_own_name().await;
                    }
                }
            }
            Msg::Status(status) => {
                let alert = {
                    let mut peers = self.peers.lock().unwrap();
                    peers.get_mut(&id).and_then(|peer| {
                        let before = peer.status.battery;
                        let was_quiet = peer.status.quiet;
                        peer.status.merge(&status);
                        // The disk of that device cannot be read: what it had said before is not true any more.
                        if status.free_storage == Some(crate::proto::FREE_STORAGE_UNKNOWN) {
                            peer.status.free_storage = None;
                        }
                        // Only a real change: a status said again on a new connection must not start every heartbeat over.
                        if peer.status.quiet != was_quiet {
                            self.beat_changed.notify_waiters();
                        }
                        let after = peer.status.battery?;
                        let mut said = self.battery_said.lock().unwrap();
                        let said = said.entry(id).or_default();
                        crate::battery_alert::check(before.as_ref(), &after, said).map(|alert| (alert, after.level))
                    })
                };
                if let Some((alert, level)) = alert {
                    self.emit(Event::BatteryAlert { from: id, level, full: alert == crate::battery_alert::BatteryAlert::Full });
                }
                self.note_seen(id, false);
                self.emit(Event::DevicesChanged);
            }
            Msg::Clipboard(clip) => {
                if !self.settings.read().unwrap().for_device(&id).clipboard {
                    return;
                }
                if crate::engine::clip_is_stale(clip.ts, self.local_clip_ts.load(std::sync::atomic::Ordering::Relaxed)) {
                    debug!(peer = %id, "a clipboard from before the last copy here is left out");
                    return;
                }
                *self.last_remote_clip.lock().unwrap() = Some(crate::engine::hash_text(&clip.text));
                self.emit(Event::Clipboard { from: id, text: clip.text, is_url: clip.is_url });
            }
            Msg::ShareOffer(offer) => self.clone().on_share_offer(id, offer),
            Msg::ShareReply(reply) => self.on_share_reply(id, reply),
            Msg::ShareCancel { id: offer } => self.on_share_cancel(id, offer),
            Msg::ShareResume(ask) => self.clone().on_share_resume(id, ask),
            Msg::ShareResumed(answer) => self.on_share_resumed(id, answer),
            Msg::ShareRelay(ask) => self.clone().on_share_relay(id, ask),
            Msg::ShareRelayReply(reply) => self.on_share_relay_reply(id, reply),
            Msg::ShareRelayUpdate(update) => self.on_share_relay_update(id, update),
            Msg::ShareRelayCancel { id: offer } => {
                let this = self.clone();
                tokio::spawn(async move { this.on_share_relay_cancel(id, offer).await });
            }
            Msg::ShareText(text) => {
                self.emit(Event::ShareText { from: id, text: text.text, is_url: text.is_url, open: text.open });
            }
            Msg::Notification(notification) => self.emit(Event::Notification { from: id, notification }),
            Msg::NotificationRemoved { key } => self.emit(Event::NotificationRemoved { from: id, key }),
            Msg::NotificationAction(action) => self.emit(Event::NotificationAction { from: id, action }),
            Msg::AppIcon { app_id, png } => {
                self.emit(Event::AppIcon { from: id, app_id, png: png.into_vec() });
            }
            Msg::Call(call) => self.emit(Event::Call { from: id, call }),
            Msg::CallAction(action) => self.emit(Event::CallAction { from: id, action }),
            Msg::Dial { number } => self.emit(Event::Dial { from: id, number }),
            Msg::Ring { on } => {
                self.find.asked(id, on);
                self.emit(Event::Ring { from: id, on });
            }
            Msg::RingWatch { on } => self.emit(Event::RingWatch { from: id, on }),
            Msg::WatchHeartLive { on } => self.emit(Event::WatchHeartLive { from: id, on }),
            Msg::WatchHeartNow { bpm } => self.emit(Event::WatchHeartNow { from: id, bpm }),
            Msg::RenameWatch { name } => self.emit(Event::RenameWatch { from: id, name }),
            Msg::UnpairWatch {} => self.emit(Event::UnpairWatch { from: id }),
            Msg::SetWatchSettings { change } => self.emit(Event::SetWatchSettings { from: id, change }),
            Msg::StartWatchMouse { table } => self.emit(Event::StartWatchMouse { from: id, table }),
            Msg::StopWatchMouse {} => self.emit(Event::StopWatchMouse { from: id }),
            Msg::SideListen { id: probe, quiet } => self.emit(Event::SideListen { from: id, id: probe, quiet }),
            Msg::SideReady { id: probe } => self.emit(Event::SideReady { from: id, id: probe }),
            Msg::SideMoved => self.emit(Event::SideMoved { from: id }),
            Msg::KeepAwake { on } => self.emit(Event::KeepAwake { from: id, on }),
            Msg::Unlock {} => self.emit(Event::Unlock { from: id }),
            Msg::Lock {} => self.emit(Event::Lock { from: id }),
            // A kind from a newer app means nothing here.
            Msg::SetSoundMode { mode } => {
                if let Some(mode) = crate::proto::SoundMode::from_wire(mode) {
                    self.emit(Event::SoundMode { from: id, mode });
                }
            }
            Msg::OpenSettings { page } => self.emit(Event::OpenSettings { from: id, page }),
            Msg::BackupAsk { id: ask } => self.emit(Event::BackupAsked { from: id, id: ask }),
            Msg::BackupPart { id: ask, settings } => self.emit(Event::BackupPart { from: id, id: ask, settings }),
            // The sound of this device is for one that looks at its screen, which the person allowed. Without that, any device of the
            // circle could listen along without anyone being asked. Stopping is always fine.
            Msg::SoundRequest { on } => {
                if !on || self.hosts_screen_for(&id) {
                    self.emit(Event::SoundRequested { from: id, on });
                } else {
                    warn!("{id} asked for the sound of this device without looking at its screen");
                }
            }
            Msg::MicRequest { on } => self.emit(Event::MicRequested { from: id, on }),
            Msg::BtSpeaker { on, name } => self.emit(Event::BtSpeakerRequested { from: id, on, name }),
            Msg::BtSpeakerState { on, error } => self.emit(Event::BtSpeakerState { from: id, on, error }),
            Msg::SideHeard { id: probe, left, right, heard } => self.emit(Event::SideHeard { from: id, id: probe, left, right, heard }),
            Msg::Input(input) => self.emit(Event::Input { from: id, input }),
            Msg::PointerShare(msg) => {
                if matches!(msg, crate::pointer_share::PointerShareMsg::Leave { .. }) {
                    self.pointer_out.lock().unwrap().remove(&id);
                }
                self.emit(Event::PointerShare { from: id, msg })
            }
            Msg::Hotspot(hotspot) => self.emit(Event::Hotspot { from: id, hotspot }),
            Msg::CaptureRequest(request) => {
                if request.kind == crate::proto::CaptureKind::Other {
                    // Better an answer now than a Mac that waits two minutes for a kind this app cannot make.
                    let why = crate::proto::CaptureWhy::Unavailable;
                    let cancel = crate::proto::CaptureCancel { id: request.id, why };
                    let _ = self.send_to(&id, Msg::CaptureCancel(cancel)).await;
                } else {
                    self.emit(Event::CaptureRequested { from: id, id: request.id, kind: request.kind });
                }
            }
            Msg::CaptureCancel(cancel) => self.emit(Event::CaptureCancelled { from: id, id: cancel.id, why: cancel.why }),
            Msg::BleKey { key } => self.ble_on_key(id, key),
            Msg::Wifi(msg) => {
                if msg.sane() {
                    self.emit(Event::Wifi { from: id, msg });
                }
            }
            Msg::AudioStart { stream, sample_rate, channels } => {
                // Sample rates and channel counts far outside what any device has are a mistake.
                if (8_000..=192_000).contains(&sample_rate) && (1..=2).contains(&channels) {
                    self.emit(Event::AudioStart { from: id, stream, sample_rate, channels });
                }
            }
            Msg::AudioStop { stream } => self.emit(Event::AudioStop { from: id, stream }),
            Msg::CallAudioStart { stream, sample_rate } => {
                if (8_000..=48_000).contains(&sample_rate) {
                    self.emit(Event::CallAudioStart { from: id, stream, sample_rate });
                }
            }
            Msg::CallAudioStop { stream, reason } => {
                // A word, not a story: the apps only know a few.
                let reason = reason.filter(|r| r.len() <= 32);
                self.emit(Event::CallAudioStop { from: id, stream, reason });
            }
            Msg::CallAudioData { stream, seq, data } => {
                if data.len() <= 64_000 {
                    self.emit(Event::CallAudioData { from: id, stream, seq, data: data.into_boxed_slice() });
                }
            }
            Msg::MediaPlayers { mut players } => {
                // A phone has a handful of sessions; more than this is a bug or an abuse.
                players.truncate(16);
                self.emit(Event::MediaPlayers { from: id, players });
            }
            Msg::MediaArt { key, jpeg } => {
                if jpeg.len() <= 512 * 1024 {
                    self.emit(Event::MediaArt { from: id, key, jpeg: jpeg.into_vec() });
                }
            }
            Msg::MediaCommand { player, action, position_ms } => {
                self.emit(Event::MediaCommand { from: id, player, action, position_ms });
            }
            msg @ (Msg::MediaRequest(_)
            | Msg::MediaAccept(_)
            | Msg::MediaDeny { .. }
            | Msg::MediaUpdate { .. }
            | Msg::MediaStop { .. }
            | Msg::MediaKeyframe { .. }
            | Msg::MediaReport(_)
            | Msg::MediaInput { .. }
            | Msg::MediaOffer { .. }
            | Msg::MediaResize(_)) => self.handle_live_msg(id, msg),
            Msg::Candidates { addrs } => {
                for text in addrs {
                    if let Ok(addr) = text.parse::<SocketAddr>() {
                        self.learn_addr(&id, addr, false);
                    }
                }
            }
            Msg::Introduce { peers } => {
                for entry in peers {
                    if entry.id == self.my_id {
                        continue;
                    }
                    for text in entry.addrs {
                        if let Ok(addr) = text.parse::<SocketAddr>() {
                            self.learn_introduced_addr(&entry.id, addr);
                        }
                    }
                    if entry.connected {
                        self.try_now(&entry.id);
                    }
                }
                self.poke.notify_one();
            }
            Msg::Ping { nonce } => {
                let _ = self.send_to(&id, Msg::Pong { nonce }).await;
            }
            Msg::Pong { .. } => {
                if let Some(session) = self.session_of(&id) {
                    session.pong.notify_waiters();
                }
            }
            Msg::Ringing { on } => self.emit(Event::Ringing { from: id, on }),
            Msg::Sms(msg) => self.on_sms(id, msg).await,
            Msg::Focus(change) => self.focus_received(id, change),
            Msg::HealthHave { newest } => self.health_have(id, newest).await,
            Msg::HealthRecords { records } => self.health_received(id, records),
            Msg::HealthForget {} => self.health_forget(id),
            Msg::HealthChoices { choices } => self.health_choices_heard(id, choices).await,
            Msg::Refused { action, reason } => self.on_refused(id, &action, &reason),
            Msg::Bye { .. } | Msg::Unknown => {}
        }
    }

    /// After a move to another network, checks that each connection still works and closes the ones that do not, so they are replaced
    /// within seconds instead of after the idle timeout. A connection that was heard a moment ago, or asked a moment ago, is left alone.
    pub(crate) fn probe_sessions(self: &Arc<Self>) {
        let sessions: Vec<Arc<Session>> = self
            .peers
            .lock()
            .unwrap()
            .values()
            .filter_map(|p| p.session.clone())
            .collect();
        for session in sessions {
            let plan = self.beat_plan(&session);
            probe(session, plan.answer_within, plan.retries);
        }
    }
}

/// How a connection is kept: how often, how long an answer may take, and whether this side asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BeatPlan {
    pub every: Duration,
    pub answer_within: Duration,
    pub asks: bool,
    /// Questions asked again before the side that asks gives up.
    pub retries: u32,
}

/// `me` and `them`: this device and the other one are phones with the screen off. `beats`: the other one keeps its connections this way
/// too. Seldom when either is quiet, so a phone in a pocket is woken every few minutes and not every half minute. One side asks: the one
/// that is awake, or the one that dialed when both are the same; toward a device of an older version always this one, which never asks.
pub(crate) fn beat_plan(me: bool, them: bool, beats: bool, dialer: bool, tuning: crate::tls::Tuning) -> BeatPlan {
    let every = if me || them { tuning.beat_quiet } else { tuning.beat_awake };
    let answer_within = if them { tuning.answer_within_quiet } else { tuning.answer_within };
    let asks = !beats || if me == them { dialer } else { !me };
    BeatPlan { every, answer_within, asks, retries: u32::from(them) }
}

/// A connection that was heard this recently works, and is not asked.
const PROBE_SKIP_IF_HEARD_MS: u64 = 3_000;
/// A connection is asked at most this often.
const PROBE_MIN_GAP_MS: u64 = 20_000;

/// Asks a connection whether the other end still answers, and closes it if not. It is given as long as the heartbeat gives it
/// (`answer_within`, and another try toward a phone that sleeps): a radio that has to wake first takes a few seconds, and closing a
/// connection that works costs a new one with everything on it sent again (R-V15, 3 seconds closed one in two of them).
pub(crate) fn probe(session: Arc<Session>, answer_within: Duration, retries: u32) {
    let now = crate::ids::now_ms();
    if now.saturating_sub(session.heard_ms.load(Ordering::Relaxed)) < PROBE_SKIP_IF_HEARD_MS {
        return;
    }
    let before = session.probed_ms.swap(now, Ordering::Relaxed);
    if now.saturating_sub(before) < PROBE_MIN_GAP_MS {
        session.probed_ms.store(before, Ordering::Relaxed);
        return;
    }
    tokio::spawn(async move {
        for _ in 0..=retries {
            let waiter = session.pong.notified();
            tokio::pin!(waiter);
            waiter.as_mut().enable();
            let asked = crate::ids::now_ms();
            if session.queue(Msg::Ping { nonce: crate::engine::rand_u64() }).await.is_err() {
                return;
            }
            let answered = tokio::time::timeout(answer_within, waiter).await.is_ok();
            // Anything that came in since the question says the path works, whatever it was.
            if answered || session.heard_ms.load(Ordering::Relaxed) >= asked {
                return;
            }
        }
        debug!(peer = %session.peer, "connection did not answer");
        session.conn.close(4u32.into(), b"path lost");
    });
}

/// A connection that lost to another one between the same two devices (both dialed at once). Closing it at once lost what was
/// already on its way on it, a message sent the moment the devices met; so it is still read for a moment, then closed. Both ends
/// make the same choice, so the other end stops sending on it too.
/// How a device is now, said again in full by every connection when it starts.
fn is_state(msg: &Msg) -> bool {
    matches!(msg, Msg::Status(_) | Msg::Focus(_) | Msg::Wifi(crate::wifi::WifiMsg::Network { .. }))
}

fn retire(conn: quinn::Connection) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(2)).await;
        conn.close(2u32.into(), b"duplicate connection");
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An engine on loopback with its own folder: in the crate, so a test can speak as a device that lies.
    async fn started(name: &str) -> (crate::Engine, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let mut cfg = crate::EngineConfig::new(&data, name);
        cfg.port = 0;
        cfg.enable_mdns = false;
        cfg.loopback = true;
        let secrets = Arc::new(crate::store::FileSecretStore::new(crate::store::Store::new(&data).unwrap()));
        let files = Arc::new(crate::platform::DesktopFiles { download_dir: dir.path().join("downloads") });
        (crate::Engine::start(cfg, secrets, files).await.unwrap(), dir)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_device_that_stops_reading_does_not_hold_up_the_others_or_its_own_removal() {
        let (phone, _phone_dir) = started("Phone").await;
        let (laptop, _laptop_dir) = started("Laptop").await;
        let offer = phone.create_pairing_offer().unwrap();
        laptop.pair_with_uri(&offer.uri).await.unwrap();
        let laptop_id = laptop.id();
        let identity = laptop.inner.identity.clone();
        let hello = laptop.inner.my_hello();
        laptop.shutdown().await;
        let gone = Instant::now();
        while phone.is_connected(&laptop_id) {
            assert!(gone.elapsed() < Duration::from_secs(20), "the laptop never went away");
            tokio::time::sleep(Duration::from_millis(40)).await;
        }

        // The laptop comes back as a device that says hello and then never reads again, with room for next to nothing.
        let tuning = crate::tls::Tuning::default();
        let endpoint = crate::net::make_endpoint(&identity, 0, tuning).unwrap();
        let mut config = crate::tls::client_config(&identity, Some(phone.inner.identity.public_key()), crate::tls::ALPN_MAIN, tuning).unwrap();
        let mut small = quinn::TransportConfig::default();
        small.stream_receive_window(1024u32.into());
        config.transport_config(Arc::new(small));
        let addr: SocketAddr = format!("127.0.0.1:{}", phone.port()).parse().unwrap();
        let conn = endpoint.connect_with(config, addr, crate::tls::SERVER_NAME).unwrap().await.unwrap();
        let (mut send, mut recv) = conn.open_bi().await.unwrap();
        send.write_all(&[STREAM_CONTROL]).await.unwrap();
        proto::send(&mut send, &hello).await.unwrap();
        let _theirs: Hello = proto::recv(&mut recv, MAX_SMALL_FRAME).await.unwrap();
        let back = Instant::now();
        while !phone.is_connected(&laptop_id) {
            assert!(back.elapsed() < Duration::from_secs(20), "the laptop never came back");
            tokio::time::sleep(Duration::from_millis(40)).await;
        }

        // More than its window and its queue hold. Without a limit the last of these waits for ever, and with it everything that
        // is sent to every device in turn.
        let flood = async {
            for nonce in 0..2_000u64 {
                if phone.inner.send_to(&laptop_id, Msg::Ping { nonce }).await.is_err() {
                    return true;
                }
            }
            false
        };
        let refused = tokio::time::timeout(Duration::from_secs(30), flood).await.expect("sending to a device that does not read never returned");
        assert!(refused, "the queue never filled, so this test shows nothing");
        tokio::time::timeout(Duration::from_secs(10), phone.remove_device(laptop_id)).await.expect("the removal waited for the device it removes").unwrap();
        assert!(phone.inner.circle.read().unwrap().is_removed(&laptop_id));
        drop((send, recv));
        phone.shutdown().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_device_that_was_removed_is_no_longer_listened_to() {
        use crate::circle::{Action, Statement};

        let (phone, _phone_dir) = started("Phone").await;
        let (laptop, _laptop_dir) = started("Laptop").await;
        let offer = phone.create_pairing_offer().unwrap();
        laptop.pair_with_uri(&offer.uri).await.unwrap();
        // Something happens in the circle after the laptop came in, and then the laptop is removed.
        phone.rename_device(&phone.id(), "Phone of Mark").await.unwrap();
        phone.remove_device(laptop.id()).await.unwrap();
        assert!(phone.inner.circle.read().unwrap().is_removed(&laptop.id()));

        // The laptop answers on the connection that is still open with a removal of the phone, dated before its own removal. By the
        // rule of the lowest counter that one wins, so it must not be taken from a device that is out.
        let backdated = Statement::create(&laptop.inner.identity, 3, Action::Remove { subject: phone.id() });
        phone.inner.handle_msg(laptop.id(), Msg::CircleSync { statements: vec![backdated] }).await;
        assert!(phone.is_member(), "the removed device put out the one that removed it");
        assert!(phone.inner.circle.read().unwrap().is_removed(&laptop.id()));
        phone.shutdown().await;
        laptop.shutdown().await;
    }

    #[test]
    fn a_phone_with_its_screen_off_is_asked_seldom_and_by_the_other() {
        let tuning = crate::tls::Tuning::default();
        // Both awake: every half minute, the one that dialed asks.
        assert_eq!(
            beat_plan(false, false, true, true, tuning),
            BeatPlan { every: tuning.beat_awake, answer_within: tuning.answer_within, asks: true, retries: 0 }
        );
        assert!(!beat_plan(false, false, true, false, tuning).asks);
        // The other is a phone with its screen off: seldom, this side asks, and gives it time to wake.
        let toward_quiet = beat_plan(false, true, true, false, tuning);
        assert_eq!(toward_quiet, BeatPlan { every: tuning.beat_quiet, answer_within: tuning.answer_within_quiet, asks: true, retries: 1 });
        // This one is: seldom, and it only answers.
        let quiet_here = beat_plan(true, false, true, true, tuning);
        assert_eq!((quiet_here.every, quiet_here.asks), (tuning.beat_quiet, false));
        // Two phones in pockets: the one that dialed asks.
        assert!(beat_plan(true, true, true, true, tuning).asks);
        assert!(!beat_plan(true, true, true, false, tuning).asks);
        // A device of an older version never asks: this one always does.
        assert!(beat_plan(true, false, false, false, tuning).asks);
    }

    #[test]
    fn audio_datagrams_round_trip() {
        let pcm = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let data = audio_datagram(9, 0x0102_0304, &pcm);
        assert_eq!(data.len(), AUDIO_HEADER + pcm.len());
        assert_eq!(parse_audio(&data), Some((9, 0x0102_0304, &pcm[..])));
        // Without samples, or of another kind, it is not audio.
        assert_eq!(parse_audio(&data[..AUDIO_HEADER]), None);
        assert_eq!(parse_audio(&pointer_datagram(1, 2)), None);
    }

    #[test]
    fn sound_is_cut_to_fit_the_smallest_path_a_new_connection_starts_on() {
        // The most a datagram holds at the start of a connection, and after the path search on Wi-Fi.
        for max_datagram in [1162, 1416] {
            assert_eq!(audio_payload(max_datagram), AUDIO_PAYLOAD_MAX);
        }
        assert!(AUDIO_HEADER + AUDIO_PAYLOAD_MAX <= 1162);
        assert_eq!(audio_payload(800), 800 - AUDIO_HEADER);
        assert_eq!(audio_payload(0), 0);
    }

    #[test]
    fn pointer_datagrams_round_trip() {
        let data = pointer_datagram(-12, 300);
        assert_eq!(parse_datagram(&data), Some(InputMsg::Pointer { dx: -12, dy: 300 }));
        let data = scroll_datagram(0, -4);
        assert_eq!(parse_datagram(&data), Some(InputMsg::Scroll { dx: 0, dy: -4 }));
        assert_eq!(parse_datagram(&[9, 0, 0, 0, 0]), None);
        assert_eq!(parse_datagram(&[1, 0]), None);
    }
}
