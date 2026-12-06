//! The AirPlay speaker as a service of the app: being found on the local network, taking the sender's connection, and handing the
//! sound to the app at the moment it should be heard.
//!
//! One task per RTSP connection. A connection that reaches SETUP takes the one session of this receiver: three UDP sockets and three
//! small tasks (sound, control, and a ticker that hands out what is due). Whatever way a session ends, `SessionGuard` does the same
//! cleanup from its `Drop`, so the app hears `ended` exactly once if and only if it heard `started`.

use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU16, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use mdns_sd::{ServiceDaemon, ServiceInfo};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use super::playout::Playout;
use super::rtsp::{self, Parsed, Request, Response, RtspError};
use super::{alac, dmap, rsa, rtp, sdp};
use crate::{Error, Result};

/// The sound the app gets: 16 bit samples, left and right in turn, little endian.
pub const SAMPLE_RATE: u32 = 44100;
pub const CHANNELS: u8 = 2;

/// What is playing, as far as the sender tells.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: String,
}

/// What the app hears. Called from tasks of the service, so a call must not block.
pub trait Sink: Send + Sync {
    /// A device started to play here. `sender` is what it calls itself.
    fn started(&self, session: u64, sender: String);
    /// Sound, in order and at the pace it should be heard. `seq` goes up by one with every call of a session.
    fn audio(&self, session: u64, seq: u32, pcm: Vec<u8>);
    /// The sender paused or jumped: what the app still holds is out of date.
    fn flushed(&self, session: u64);
    fn track(&self, session: u64, track: Track);
    fn ended(&self, session: u64);
}

pub struct Options {
    /// The name in the AirPlay menu of the sender.
    pub name: String,
    /// Something that stays the same for this device, so a sender knows it again after a restart.
    pub id: String,
    /// How long the app's own speaker takes: the sound is handed over this much ahead of its moment.
    pub lead: Duration,
}

pub const SERVICE_TYPE: &str = "_raop._tcp.local.";

/// What the sender is told about the sound it may send: 0 is not encrypted, 1 is encrypted with the key of the old base station (RSA for
/// the key of the sound, AES for the sound). Without that key only 0 is offered, since a sender has nothing to wrap its key for. A Mac
/// refuses a speaker that offers only 0, and sends an Apple-Challenge once 1 is offered.
fn encryption_types(has_key: bool) -> &'static str {
    if has_key { "0,1" } else { "0" }
}

fn txt(has_key: bool) -> Vec<(&'static str, &'static str)> {
    vec![
        ("txtvers", "1"),
        ("ch", "2"),
        ("cn", "0,1"),
        ("et", encryption_types(has_key)),
        ("ek", "1"),
        ("sv", "false"),
        ("da", "true"),
        ("sr", "44100"),
        ("ss", "16"),
        ("pw", "false"),
        ("vn", "65537"),
        ("tp", "UDP"),
        ("md", "0,1,2"),
        ("vs", "105.1"),
        ("am", "Tandem"),
        ("sf", "0x4"),
        ("fv", "76400.10"),
    ]
}

/// The sender counts on this receiver adding this much of its own delay (in samples, 250 ms), so the sample to hear now is that much
/// earlier than the one the sync packet names. The same number goes in the answer to RECORD.
const AUDIO_LATENCY: u32 = 11025;
const MAX_CONNECTIONS: usize = 8;
/// Connections at the same time from one address. A sender has one for its session and may start another before it lets go of the
/// old one. More from one address would let one stranger hold all the places.
const MAX_PER_ADDRESS: usize = 3;
const FIRST_REQUEST_WITHIN: Duration = Duration::from_secs(30);
/// A connection that has no session by then is closed, however busy it keeps itself with requests that lead nowhere.
const SETUP_WITHIN: Duration = Duration::from_secs(60);
const SESSION_IDLE: Duration = Duration::from_secs(120);
const WRITE_WITHIN: Duration = Duration::from_secs(10);
const TICK: Duration = Duration::from_millis(4);
const TIMING_EVERY: Duration = Duration::from_secs(3);
const MAX_BAD_IN_A_ROW: u32 = 200;
const MAX_FRAMES_PER_TICK: usize = 1024;
const MAX_PCM_SAMPLES: usize = 16384;
const MAX_FRAME_LENGTH: u32 = 4096;
const PCM_FRAMES_PER_PACKET: u32 = 352;
const MAX_NAME: usize = 64;
/// The longest a DNS label may be.
const MAX_INSTANCE: usize = 63;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A sink that panicked must not turn every later call into a panic too.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Only devices on the local network may talk to this speaker.
fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => v6.to_ipv4_mapped().is_some_and(|v4| is_local(IpAddr::V4(v4))),
    }
}

/// Stands where a hardware address would: the first six bytes of a hash of the id, with the bits of a local unicast address.
pub fn hardware_id(id: &str) -> [u8; 6] {
    let hash = blake3::hash(id.as_bytes());
    let mut out = [0u8; 6];
    out.copy_from_slice(&hash.as_bytes()[..6]);
    out[0] = (out[0] | 0x02) & 0xFE;
    out
}

fn hex_of(id: [u8; 6], upper: bool) -> String {
    id.iter().map(|b| if upper { format!("{b:02X}") } else { format!("{b:02x}") }).collect()
}

/// `<12 hex digits>@<name>`, the name cut at a character boundary so the whole is at most 63 bytes.
fn instance_name(hex: &str, name: &str) -> String {
    let cleaned: String = name.chars().filter(|c| !c.is_control()).collect();
    let cleaned = cleaned.trim();
    let cleaned = if cleaned.is_empty() { "Tandem" } else { cleaned };
    let room = MAX_INSTANCE.saturating_sub(hex.len() + 1);
    let mut end = cleaned.len().min(room);
    while !cleaned.is_char_boundary(end) {
        end -= 1;
    }
    format!("{hex}@{}", &cleaned[..end])
}

/// What the sender calls itself: the name in its own header, else the name in its announcement (all a Mac of today gives), else the
/// program part of its user agent, else where it connects from.
fn sender_name(request: &Request, announced: Option<&str>, peer: IpAddr) -> String {
    let clean = |s: &str| -> String { s.chars().filter(|c| !c.is_control()).take(MAX_NAME).collect::<String>().trim().to_string() };
    let from_client = request.header("X-Apple-Client-Name").map(clean).filter(|s| !s.is_empty());
    let from_announcement = || announced.map(clean).filter(|s| !s.is_empty());
    let from_agent = || request.header("User-Agent").map(|ua| clean(ua.split('/').next().unwrap_or(""))).filter(|s| !s.is_empty());
    from_client.or_else(from_announcement).or_else(from_agent).unwrap_or_else(|| peer.to_string())
}

/// What the sound is, as announced.
enum Codec {
    Pcm,
    Alac(Mutex<alac::Decoder>),
}

/// What an ANNOUNCE said, kept until SETUP.
struct Announced {
    config: Option<alac::Config>,
    /// The key and iv of the sound, when it is encrypted. Never logged.
    cipher: Option<([u8; 16], [u8; 16])>,
    sender: String,
}

fn ntp_now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = since.as_secs().wrapping_add(2_208_988_800) & 0xFFFF_FFFF;
    let fraction = (u64::from(since.subsec_nanos()) << 32) / 1_000_000_000;
    (secs << 32) | fraction
}

/// The volume of the sender: lives with the connection, since a sender may set it before the session exists.
struct Volume {
    db: AtomicU32,
    gain: AtomicU32,
}

impl Volume {
    fn new() -> Volume {
        Volume { db: AtomicU32::new(0.0f32.to_bits()), gain: AtomicU32::new(1.0f32.to_bits()) }
    }
    fn set(&self, db: f32) {
        self.db.store(db.to_bits(), Ordering::Relaxed);
        self.gain.store(rtsp::gain_of_volume(db).to_bits(), Ordering::Relaxed);
    }
    fn db(&self) -> f32 {
        f32::from_bits(self.db.load(Ordering::Relaxed))
    }
    fn gain(&self) -> f32 {
        f32::from_bits(self.gain.load(Ordering::Relaxed))
    }
}

/// What the sink was told, behind one lock so the calls come in a sane order and nothing follows `ended`.
#[derive(Default)]
struct Gate {
    started: bool,
    ended: bool,
    last_track: Option<Track>,
    pending_track: Option<Track>,
}

struct SessionCore {
    id: u64,
    sink: Arc<dyn Sink>,
    lead: Duration,
    /// Cancelling it closes the connection, and with it the session.
    cancel: CancellationToken,
    gate: Mutex<Gate>,
    started: std::sync::atomic::AtomicBool,
    playout: Mutex<Playout>,
    codec: Codec,
    /// The key and iv of the sound, when it is encrypted. Never logged.
    cipher: Option<([u8; 16], [u8; 16])>,
    volume: Arc<Volume>,
    bad_run: AtomicU32,
    dropped: AtomicU64,
    base: Instant,
    activity_ms: AtomicU64,
    peer: IpAddr,
    control_port: u16,
    timing_port: u16,
    seen_control_port: AtomicU16,
}

impl SessionCore {
    fn touch(&self) {
        self.activity_ms.store(self.base.elapsed().as_millis() as u64, Ordering::Relaxed);
    }

    fn idle_deadline(&self) -> Instant {
        self.base + Duration::from_millis(self.activity_ms.load(Ordering::Relaxed)) + SESSION_IDLE
    }

    fn start(&self, sender: &str) {
        let mut gate = lock(&self.gate);
        if gate.started || gate.ended {
            return;
        }
        gate.started = true;
        self.started.store(true, Ordering::Release);
        self.sink.started(self.id, sender.to_string());
        if let Some(track) = gate.pending_track.take() {
            if gate.last_track.as_ref() != Some(&track) {
                gate.last_track = Some(track.clone());
                self.sink.track(self.id, track);
            }
        }
    }

    fn track(&self, track: Track) {
        let mut gate = lock(&self.gate);
        if gate.ended || gate.last_track.as_ref() == Some(&track) {
            return;
        }
        if gate.started {
            gate.last_track = Some(track.clone());
            self.sink.track(self.id, track);
        } else {
            gate.pending_track = Some(track);
        }
    }

    fn flushed(&self) {
        let gate = lock(&self.gate);
        if gate.started && !gate.ended {
            self.sink.flushed(self.id);
        }
    }

    fn audio(&self, n: u32, pcm: Vec<u8>) {
        let gate = lock(&self.gate);
        if gate.started && !gate.ended {
            self.sink.audio(self.id, n, pcm);
        }
    }

    /// `ended` once, and only when `started` was told.
    fn finish(&self) {
        let mut gate = lock(&self.gate);
        if gate.ended {
            return;
        }
        gate.ended = true;
        if gate.started {
            self.sink.ended(self.id);
        }
    }

    fn resend_target(&self) -> Option<SocketAddr> {
        let port = if self.control_port != 0 { self.control_port } else { self.seen_control_port.load(Ordering::Relaxed) };
        (port != 0).then(|| SocketAddr::new(self.peer, port))
    }

    /// A sound packet from the sender, or one that was sent again.
    fn ingest(&self, seq: u16, timestamp: u32, payload: &[u8]) {
        let plain;
        let payload = match &self.cipher {
            Some((key, iv)) => {
                plain = rsa::decrypt_sound(key, iv, payload);
                &plain[..]
            }
            None => payload,
        };
        let samples = match &self.codec {
            Codec::Pcm => decode_pcm(payload),
            Codec::Alac(decoder) => lock(decoder).decode(payload).ok().filter(|s| !s.is_empty()),
        };
        match samples {
            Some(samples) => {
                self.bad_run.store(0, Ordering::Relaxed);
                lock(&self.playout).push(seq, timestamp, samples, Instant::now());
            }
            None => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
                if self.bad_run.fetch_add(1, Ordering::Relaxed) + 1 >= MAX_BAD_IN_A_ROW {
                    tracing::info!("airplay: session {} ends, {} packets in a row did not decode", self.id, MAX_BAD_IN_A_ROW);
                    self.cancel.cancel();
                }
            }
        }
    }
}

fn decode_pcm(payload: &[u8]) -> Option<Vec<i16>> {
    if payload.len() % 4 != 0 || payload.len() / 2 > MAX_PCM_SAMPLES {
        return None;
    }
    Some(payload.chunks_exact(2).map(|b| i16::from_be_bytes([b[0], b[1]])).collect())
}

/// The key of this receiver, either the built in one or one given for a test.
enum Held {
    Builtin(&'static rsa::Key),
    Owned(rsa::Key),
}

impl Held {
    fn get(&self) -> &rsa::Key {
        match self {
            Held::Builtin(k) => k,
            Held::Owned(k) => k,
        }
    }
}

struct Shared {
    sink: Arc<dyn Sink>,
    key: Option<Held>,
    /// What stands for the hardware address, in the answer to a challenge as in the announcement.
    hardware: [u8; 6],
    lead: Duration,
    shutdown: CancellationToken,
    next_session: AtomicU64,
    /// The one session of this receiver.
    slot: Mutex<Option<Arc<SessionCore>>>,
    /// How many connections each address has now.
    addresses: Mutex<std::collections::HashMap<IpAddr, usize>>,
}

/// A place for one connection of one address, given back when this is dropped.
struct AddressSlot {
    shared: Arc<Shared>,
    ip: IpAddr,
}

impl AddressSlot {
    fn enter(shared: &Arc<Shared>, ip: IpAddr) -> Option<AddressSlot> {
        let mut now = lock(&shared.addresses);
        let count = now.entry(ip).or_insert(0);
        if *count >= MAX_PER_ADDRESS {
            return None;
        }
        *count += 1;
        Some(AddressSlot { shared: shared.clone(), ip })
    }
}

impl Drop for AddressSlot {
    fn drop(&mut self) {
        let mut now = lock(&self.shared.addresses);
        if let Some(count) = now.get_mut(&self.ip) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                now.remove(&self.ip);
            }
        }
    }
}

impl Shared {
    fn release(&self, core: &Arc<SessionCore>) {
        let mut slot = lock(&self.slot);
        if slot.as_ref().is_some_and(|c| Arc::ptr_eq(c, core)) {
            *slot = None;
        }
    }
}

/// Whatever way a session ends, dropping this does the same: tasks stop, the app hears `ended`, the session is free again.
struct SessionGuard {
    shared: Arc<Shared>,
    core: Arc<SessionCore>,
    tasks: Vec<JoinHandle<()>>,
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
        self.core.finish();
        self.shared.release(&self.core);
        tracing::debug!("airplay: session {} closed, {} packets dropped", self.core.id, self.core.dropped.load(Ordering::Relaxed));
    }
}

pub struct AirPlay {
    port: u16,
    shared: Arc<Shared>,
    tasks: Vec<JoinHandle<()>>,
    mdns: Option<(ServiceDaemon, String)>,
}

impl AirPlay {
    /// Starts listening and being found.
    pub async fn start(options: Options, sink: Arc<dyn Sink>) -> Result<AirPlay> {
        Self::start_inner(options, sink, true, rsa::airport().map(Held::Builtin)).await
    }

    /// The same without telling the network, for tests: a test must never put a speaker in someone's AirPlay menu.
    pub async fn start_quiet(options: Options, sink: Arc<dyn Sink>) -> Result<AirPlay> {
        Self::start_inner(options, sink, false, rsa::airport().map(Held::Builtin)).await
    }

    /// The same as `start_quiet` with the key the caller picks, for tests: a key of their own for the encrypted kind of sound, or none
    /// at all for a receiver that only takes sound that is not encrypted.
    pub async fn start_quiet_with(options: Options, sink: Arc<dyn Sink>, key: Option<rsa::Key>) -> Result<AirPlay> {
        Self::start_inner(options, sink, false, key.map(Held::Owned)).await
    }

    async fn start_inner(options: Options, sink: Arc<dyn Sink>, announce: bool, key: Option<Held>) -> Result<AirPlay> {
        let has_key = key.is_some();
        let id = hardware_id(&options.id);
        let listener = TcpListener::bind(("0.0.0.0", 0)).await?;
        let port = listener.local_addr()?.port();
        let shared = Arc::new(Shared {
            sink,
            key,
            hardware: id,
            lead: options.lead,
            shutdown: CancellationToken::new(),
            next_session: AtomicU64::new(1),
            slot: Mutex::new(None),
            addresses: Mutex::new(std::collections::HashMap::new()),
        });
        let mut tasks = Vec::new();
        let mut mdns = None;

        if announce {
            let upper = hex_of(id, true);
            let daemon = ServiceDaemon::new().map_err(|e| Error::Connection(format!("mdns: {e}")))?;
            // The listener takes IPv4 only: an IPv6 address in the announcement would be one that a sender picks and cannot reach.
            let _ = daemon.disable_interface(mdns_sd::IfKind::IPv6);
            let _ = daemon.set_ip_check_interval(crate::discovery::ADDRESS_CHECK_SECS);
            let mut quiet = crate::discovery::QuietInterfaces::default();
            quiet.apply(&daemon);
            let instance = instance_name(&upper, &options.name);
            let host = format!("tandem-airplay-{}.local.", hex_of(id, false));
            let info = ServiceInfo::new(SERVICE_TYPE, &instance, &host, "", port, &txt(has_key)[..])
                .map_err(|e| Error::Connection(format!("mdns service: {e}")))?
                .enable_addr_auto();
            let registered = info.get_fullname().to_string();
            daemon.register(info).map_err(|e| Error::Connection(format!("mdns register: {e}")))?;
            let watched = daemon.clone();
            tasks.push(tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(10)).await;
                    quiet.apply(&watched);
                }
            }));
            mdns = Some((daemon, registered));
        }

        let accepting = shared.clone();
        let room = Arc::new(Semaphore::new(MAX_CONNECTIONS));
        tasks.push(tokio::spawn(async move {
            loop {
                let accepted = tokio::select! {
                    _ = accepting.shutdown.cancelled() => break,
                    a = listener.accept() => a,
                };
                let (stream, peer) = match accepted {
                    Ok(a) => a,
                    Err(_) => {
                        // Out of file handles or the like: do not spin.
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    }
                };
                if !is_local(peer.ip()) {
                    continue;
                }
                // Anyone on the network can connect; past the limit, in all or for one address, a connection is closed at once.
                let Ok(permit) = room.clone().try_acquire_owned() else { continue };
                let Some(place) = AddressSlot::enter(&accepting, peer.ip()) else { continue };
                let _ = stream.set_nodelay(true);
                let keepalive = socket2::TcpKeepalive::new().with_time(Duration::from_secs(15)).with_interval(Duration::from_secs(5));
                let _ = socket2::SockRef::from(&stream).set_tcp_keepalive(&keepalive);
                let shared = accepting.clone();
                tokio::spawn(async move {
                    connection(shared, stream, peer.ip()).await;
                    drop((permit, place));
                });
            }
        }));

        tracing::info!("airplay: listening on port {port}");
        Ok(AirPlay { port, shared, tasks, mdns })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Ends what a sender is playing, as the Stop button of the app does. `ended` follows from the task of the connection.
    pub fn stop_session(&self, session: u64) {
        let core = lock(&self.shared.slot).clone();
        if let Some(core) = core.filter(|c| c.id == session) {
            core.cancel.cancel();
        }
    }

    pub fn stop(&mut self) {
        self.shared.shutdown.cancel();
        // The running session is ended here and now, so the app has heard `ended` when this returns.
        let core = lock(&self.shared.slot).take();
        if let Some(core) = core {
            core.cancel.cancel();
            core.finish();
        }
        for task in self.tasks.drain(..) {
            task.abort();
        }
        if let Some((daemon, name)) = self.mdns.take() {
            let _ = daemon.unregister(&name);
            let _ = daemon.shutdown();
        }
    }
}

impl Drop for AirPlay {
    fn drop(&mut self) {
        self.stop();
    }
}

/// One RTSP connection.
struct Conn {
    shared: Arc<Shared>,
    peer: IpAddr,
    /// The address the sender connected to, which the answer to a challenge names.
    local: Option<IpAddr>,
    token: CancellationToken,
    volume: Arc<Volume>,
    announced: Option<Announced>,
    sender: String,
    opened: Instant,
    last_request: Instant,
    session: Option<SessionGuard>,
}

/// When a connection without a session is closed: after a silence, and in any case some time after it was opened.
fn sessionless_deadline(opened: Instant, last_request: Instant) -> Instant {
    (last_request + FIRST_REQUEST_WITHIN).min(opened + SETUP_WITHIN)
}

async fn connection(shared: Arc<Shared>, stream: TcpStream, peer: IpAddr) {
    let token = shared.shutdown.child_token();
    let local = stream.local_addr().ok().map(|a| a.ip().to_canonical());
    let mut conn = Conn {
        shared,
        peer,
        local,
        token: token.clone(),
        volume: Arc::new(Volume::new()),
        announced: None,
        sender: String::new(),
        opened: Instant::now(),
        last_request: Instant::now(),
        session: None,
    };
    tokio::select! {
        _ = token.cancelled() => {}
        _ = serve(&mut conn, stream) => {}
    }
    // `conn` goes here, and with it the guard of the session.
}

async fn write_all(stream: &mut TcpStream, bytes: &[u8]) -> bool {
    matches!(tokio::time::timeout(WRITE_WITHIN, stream.write_all(bytes)).await, Ok(Ok(())))
}

async fn serve(conn: &mut Conn, mut stream: TcpStream) {
    const MAX_BUFFER: usize = rtsp::MAX_HEAD + rtsp::MAX_BODY;
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; 16 * 1024];
    loop {
        // Requests that come without a pause never reach the wait below, so the limit is looked at here too.
        if conn.session.is_none() && conn.idle_deadline() <= Instant::now() {
            return;
        }
        match rtsp::parse(&buf) {
            Err(e) => {
                let code = if e == RtspError::TooLarge { 413 } else { 400 };
                write_all(&mut stream, &Response::status(code).to_bytes(None)).await;
                return;
            }
            Ok(Parsed::Done { request, used }) => {
                buf.drain(..used);
                // The names of the headers say which kind of sender this is, without what it plays or who it is.
                tracing::debug!(
                    "airplay: {} {} ({} bytes) with {}",
                    request.method,
                    request.uri,
                    request.body.len(),
                    request.headers.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>().join(", ")
                );
                let (response, close) = conn.handle(&request).await;
                if !write_all(&mut stream, &response.to_bytes(request.header("CSeq"))).await || close {
                    return;
                }
                conn.last_request = Instant::now();
                continue;
            }
            Ok(Parsed::Incomplete) => {}
        }
        let room = MAX_BUFFER.saturating_sub(buf.len());
        if room == 0 {
            write_all(&mut stream, &Response::status(413).to_bytes(None)).await;
            return;
        }
        let want = room.min(chunk.len());
        let deadline = conn.idle_deadline();
        let read = tokio::select! {
            r = stream.read(&mut chunk[..want]) => r,
            _ = tokio::time::sleep_until(deadline.into()) => {
                // A sound packet may have come in meanwhile and moved the deadline.
                if conn.idle_deadline() <= Instant::now() {
                    return;
                }
                continue;
            }
        };
        match read {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
}

impl Conn {
    fn idle_deadline(&self) -> Instant {
        match &self.session {
            Some(guard) => guard.core.idle_deadline(),
            None => sessionless_deadline(self.opened, self.last_request),
        }
    }

    fn core(&self) -> Option<&Arc<SessionCore>> {
        self.session.as_ref().map(|g| &g.core)
    }

    /// The answer, and whether the connection ends after it.
    async fn handle(&mut self, request: &Request) -> (Response, bool) {
        if let Some(core) = self.core() {
            core.touch();
        }
        let (response, close) = self.respond(request).await;
        (self.answer_challenge(request, response), close)
    }

    /// With a key, the proof that this receiver has it, for a sender that asks. What does not decode is ignored: the request still counts.
    fn answer_challenge(&self, request: &Request, response: Response) -> Response {
        let (Some(held), Some(local), Some(challenge)) = (&self.shared.key, self.local, request.header("Apple-Challenge")) else { return response };
        let cleaned: String = challenge.chars().filter(|c| !c.is_whitespace() && *c != '=').collect();
        let Ok(bytes) = data_encoding::BASE64_NOPAD.decode(cleaned.as_bytes()) else { return response };
        match held.get().sign_challenge(&bytes, local, self.shared.hardware) {
            Some(signed) => response.header("Apple-Response", &data_encoding::BASE64_NOPAD.encode(&signed)),
            None => response,
        }
    }

    async fn respond(&mut self, request: &Request) -> (Response, bool) {
        let response = match request.method.as_str() {
            "OPTIONS" => Response::ok().header("Public", "ANNOUNCE, SETUP, RECORD, PAUSE, FLUSH, TEARDOWN, OPTIONS, GET_PARAMETER, SET_PARAMETER"),
            "ANNOUNCE" => self.announce(request),
            "SETUP" => self.setup(request).await,
            "RECORD" => self.record(),
            "FLUSH" | "PAUSE" => self.flush(request),
            "SET_PARAMETER" => self.set_parameter(request),
            "GET_PARAMETER" => self.get_parameter(request),
            "TEARDOWN" => return (Response::ok().header("Connection", "close"), true),
            _ => Response::status(501),
        };
        (response, false)
    }

    fn announce(&mut self, request: &Request) -> Response {
        if self.session.is_some() {
            return Response::status(455);
        }
        let Ok(announcement) = sdp::parse(&request.body) else { return Response::status(400) };
        let cipher = match announcement.cipher {
            sdp::Cipher::None => None,
            sdp::Cipher::Rsa { key, iv } => {
                // Without a key of its own this receiver never offered the encrypted kind.
                let Some(held) = &self.shared.key else { return Response::status(501) };
                match held.get().unwrap_key(&key) {
                    Some(sound_key) => Some((sound_key, iv)),
                    None => return Response::status(400),
                }
            }
            sdp::Cipher::Other => return Response::status(501),
        };
        let config = match announcement.codec {
            sdp::Codec::Pcm => None,
            sdp::Codec::Alac { fmtp } => match alac::Config::from_fmtp(&fmtp) {
                Ok(c) if c.frame_length <= MAX_FRAME_LENGTH && c.sample_rate == SAMPLE_RATE && c.channels == CHANNELS => Some(c),
                _ => return Response::status(501),
            },
        };
        self.announced = Some(Announced { config, cipher, sender: sender_name(request, announcement.name.as_deref(), self.peer) });
        Response::ok()
    }

    async fn setup(&mut self, request: &Request) -> Response {
        if self.session.is_some() {
            return Response::status(455);
        }
        let Some(announced) = &self.announced else { return Response::status(455) };
        let transport = request.header("Transport").map(rtsp::parse_transport).unwrap_or_default();
        let (codec, frames) = match &announced.config {
            Some(config) => (Codec::Alac(Mutex::new(alac::Decoder::new(config.clone()))), config.frame_length),
            None => (Codec::Pcm, PCM_FRAMES_PER_PACKET),
        };
        let sender = announced.sender.clone();
        let core = {
            let mut slot = lock(&self.shared.slot);
            if slot.is_some() {
                return Response::status(453);
            }
            let id = self.shared.next_session.fetch_add(1, Ordering::Relaxed);
            let core = Arc::new(SessionCore {
                id,
                sink: self.shared.sink.clone(),
                lead: self.shared.lead,
                cancel: self.token.clone(),
                gate: Mutex::new(Gate::default()),
                started: std::sync::atomic::AtomicBool::new(false),
                playout: Mutex::new(Playout::new(SAMPLE_RATE, CHANNELS, frames)),
                codec,
                cipher: announced.cipher,
                volume: self.volume.clone(),
                bad_run: AtomicU32::new(0),
                dropped: AtomicU64::new(0),
                base: Instant::now(),
                activity_ms: AtomicU64::new(0),
                peer: self.peer,
                control_port: transport.control_port.unwrap_or(0),
                timing_port: transport.timing_port.unwrap_or(0),
                seen_control_port: AtomicU16::new(0),
            });
            *slot = Some(core.clone());
            core
        };
        // From here the guard frees the session again on every way out.
        let mut guard = SessionGuard { shared: self.shared.clone(), core: core.clone(), tasks: Vec::new() };
        let sockets = async {
            let sound = UdpSocket::bind(("0.0.0.0", 0)).await?;
            let control = UdpSocket::bind(("0.0.0.0", 0)).await?;
            let timing = UdpSocket::bind(("0.0.0.0", 0)).await?;
            std::io::Result::Ok((sound, control, timing))
        };
        let Ok((sound, control, timing)) = sockets.await else { return Response::status(500) };
        let ports = (sound.local_addr().map(|a| a.port()), control.local_addr().map(|a| a.port()), timing.local_addr().map(|a| a.port()));
        let (Ok(sound_port), Ok(control_port), Ok(timing_port)) = ports else { return Response::status(500) };
        let (sound, control, timing) = (Arc::new(sound), Arc::new(control), Arc::new(timing));
        core.touch();
        guard.tasks.push(tokio::spawn(sound_task(core.clone(), sound)));
        guard.tasks.push(tokio::spawn(control_task(core.clone(), control.clone())));
        guard.tasks.push(tokio::spawn(ticker_task(core.clone(), control, timing)));
        self.sender = sender;
        self.session = Some(guard);
        Response::ok()
            .header("Transport", &format!("RTP/AVP/UDP;unicast;mode=record;server_port={sound_port};control_port={control_port};timing_port={timing_port}"))
            .header("Session", "1")
            .header("Audio-Jack-Status", "connected; type=analog")
    }

    fn record(&mut self) -> Response {
        let Some(core) = self.core() else { return Response::status(455) };
        core.start(&self.sender);
        Response::ok().header("Audio-Latency", &AUDIO_LATENCY.to_string()).header("Audio-Jack-Status", "connected; type=analog")
    }

    fn flush(&mut self, request: &Request) -> Response {
        if let Some(core) = self.core() {
            let until = request.header("RTP-Info").and_then(|v| rtsp::parse_rtp_info(v).seq);
            lock(&core.playout).flush(until);
            core.flushed();
        }
        Response::ok()
    }

    fn set_parameter(&mut self, request: &Request) -> Response {
        let kind = request.header("Content-Type").map(|v| v.split(';').next().unwrap_or("").trim().to_ascii_lowercase()).unwrap_or_default();
        if kind == "text/parameters" {
            for (name, value) in rtsp::parse_parameters(&request.body) {
                if name == "volume" {
                    if let Some(db) = value.parse::<f32>().ok().filter(|v| v.is_finite()) {
                        self.volume.set(db);
                    }
                }
            }
        } else if kind == "application/x-dmap-tagged" {
            let parsed = dmap::parse(&request.body);
            if parsed.title.is_some() || parsed.artist.is_some() || parsed.album.is_some() {
                if let Some(core) = self.core() {
                    core.track(Track {
                        title: parsed.title.unwrap_or_default(),
                        artist: parsed.artist.unwrap_or_default(),
                        album: parsed.album.unwrap_or_default(),
                    });
                }
            }
        }
        // Cover art and everything else is accepted and left alone.
        Response::ok()
    }

    fn get_parameter(&self, request: &Request) -> Response {
        if String::from_utf8_lossy(&request.body).contains("volume") {
            Response::ok().body("text/parameters", format!("volume: {:.6}\r\n", self.volume.db()).into_bytes())
        } else {
            Response::ok()
        }
    }
}

/// A UDP datagram never counts when it does not come from the sender's address.
async fn sound_task(core: Arc<SessionCore>, socket: Arc<UdpSocket>) {
    let mut buf = vec![0u8; rtp::MAX_DATAGRAM + 1];
    let mut errors = 0u32;
    loop {
        let (n, from) = match socket.recv_from(&mut buf).await {
            Ok(r) => {
                errors = 0;
                r
            }
            Err(_) => {
                errors += 1;
                if errors > 50 {
                    core.cancel.cancel();
                    return;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
                continue;
            }
        };
        if from.ip() != core.peer || n > rtp::MAX_DATAGRAM {
            continue;
        }
        if let Some(packet) = rtp::parse_audio(&buf[..n]) {
            core.touch();
            core.ingest(packet.seq, packet.timestamp, packet.payload);
        }
    }
}

async fn control_task(core: Arc<SessionCore>, socket: Arc<UdpSocket>) {
    let mut buf = vec![0u8; rtp::MAX_DATAGRAM + 1];
    let mut errors = 0u32;
    loop {
        let (n, from) = match socket.recv_from(&mut buf).await {
            Ok(r) => {
                errors = 0;
                r
            }
            Err(_) => {
                errors += 1;
                if errors > 50 {
                    core.cancel.cancel();
                    return;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
                continue;
            }
        };
        if from.ip() != core.peer || n > rtp::MAX_DATAGRAM {
            continue;
        }
        match rtp::parse_control(&buf[..n]) {
            Some(rtp::Control::Sync(sync)) => {
                core.seen_control_port.store(from.port(), Ordering::Relaxed);
                lock(&core.playout).sync(sync.now_playing.wrapping_sub(AUDIO_LATENCY), Instant::now());
            }
            Some(rtp::Control::Resent(packet)) => {
                core.seen_control_port.store(from.port(), Ordering::Relaxed);
                core.ingest(packet.seq, packet.timestamp, packet.payload);
            }
            None => {}
        }
    }
}

fn to_bytes(samples: &[i16], gain: f32) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 2);
    for s in samples {
        let v = if gain >= 1.0 {
            *s
        } else if gain <= 0.0 {
            0
        } else {
            (f32::from(*s) * gain).round().clamp(-32768.0, 32767.0) as i16
        };
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// Hands out what is due, asks again for what is missing, and now and then asks the sender's clock.
async fn ticker_task(core: Arc<SessionCore>, control: Arc<UdpSocket>, timing: Arc<UdpSocket>) {
    let mut interval = tokio::time::interval(TICK);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut n: u32 = 0;
    let mut ticks: u32 = 0;
    let mut own_seq: u16 = 0;
    let mut next_timing = Instant::now();
    loop {
        interval.tick().await;
        ticks = ticks.wrapping_add(1);
        let now = Instant::now();
        if core.started.load(Ordering::Acquire) {
            for _ in 0..MAX_FRAMES_PER_TICK {
                // The lock is let go before the app is called.
                let frame = lock(&core.playout).pop(Instant::now(), core.lead);
                let Some(frame) = frame else { break };
                core.audio(n, to_bytes(&frame.pcm, core.volume.gain()));
                n = n.wrapping_add(1);
            }
        }
        if ticks % 5 == 0 {
            let ranges = lock(&core.playout).missing(now);
            if let Some(target) = core.resend_target() {
                for (first, count) in ranges {
                    own_seq = own_seq.wrapping_add(1);
                    let _ = control.send_to(&rtp::resend_request(own_seq, first, count), target).await;
                }
            }
        }
        if now >= next_timing {
            next_timing = now + TIMING_EVERY;
            if core.timing_port != 0 {
                let _ = timing.send_to(&rtp::timing_request(ntp_now()), SocketAddr::new(core.peer, core.timing_port)).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn a_connection_without_a_session_ends_after_a_silence_or_after_its_time() {
        let opened = Instant::now();
        assert_eq!(sessionless_deadline(opened, opened), opened + FIRST_REQUEST_WITHIN);
        // Kept busy: the silence never comes, the time since it was opened does.
        let busy = opened + Duration::from_secs(55);
        assert_eq!(sessionless_deadline(opened, busy), opened + SETUP_WITHIN);
    }

    #[test]
    fn the_encrypted_kind_is_offered_only_with_a_key() {
        let et = |has_key| txt(has_key).iter().find(|(k, _)| *k == "et").map(|(_, v)| *v);
        assert_eq!(et(true), Some("0,1"));
        assert_eq!(et(false), Some("0"));
    }

    #[test]
    fn local_addresses() {
        for yes in ["127.0.0.1", "127.9.9.9", "10.0.0.1", "10.255.255.255", "172.16.0.1", "172.31.255.255", "192.168.1.20", "169.254.3.4", "::ffff:192.168.1.2"] {
            assert!(is_local(ip(yes)), "{yes}");
        }
        for no in ["8.8.8.8", "172.15.0.1", "172.32.0.1", "192.169.0.1", "11.0.0.1", "100.64.0.1", "169.253.0.1", "0.0.0.0", "::1", "fe80::1", "2001:db8::1", "::ffff:8.8.8.8"] {
            assert!(!is_local(ip(no)), "{no}");
        }
        assert!(!is_local(IpAddr::V4(Ipv4Addr::BROADCAST)));
    }

    #[test]
    fn hardware_id_is_stable_and_local_unicast() {
        let a = hardware_id("device one");
        assert_eq!(a, hardware_id("device one"));
        assert_ne!(a, hardware_id("device two"));
        assert_eq!(a[0] & 0x03, 0x02);
        let expected = blake3::hash(b"device one");
        assert_eq!(&a[1..], &expected.as_bytes()[1..6]);
        assert_eq!(hex_of(a, true).len(), 12);
        assert_eq!(hex_of(a, true).to_lowercase(), hex_of(a, false));
    }

    #[test]
    fn instance_names() {
        let hex = hex_of(hardware_id("x"), true);
        assert_eq!(instance_name(&hex, "Living room"), format!("{hex}@Living room"));
        assert_eq!(instance_name(&hex, "  \t "), format!("{hex}@Tandem"));
        assert_eq!(instance_name(&hex, ""), format!("{hex}@Tandem"));
        assert_eq!(instance_name(&hex, " Ke\u{7}ll\nar "), format!("{hex}@Kellar"));
        // 13 bytes are taken by the hex digits and the @, so 50 are left. Each of these characters is 3 bytes: 16 fit, 17 would be 51.
        let long = instance_name(&hex, &"\u{20ac}".repeat(40));
        assert_eq!(long, format!("{hex}@{}", "\u{20ac}".repeat(16)));
        assert!(long.len() <= 63);
        let ascii = instance_name(&hex, &"a".repeat(200));
        assert_eq!(ascii.len(), 63);
    }

    fn request(headers: &[(&str, &str)]) -> Request {
        Request {
            method: "ANNOUNCE".into(),
            uri: "*".into(),
            headers: headers.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect(),
            body: Vec::new(),
        }
    }

    #[test]
    fn sender_names() {
        let peer = ip("192.168.1.9");
        assert_eq!(sender_name(&request(&[("X-Apple-Client-Name", "Mark's iPhone"), ("User-Agent", "AirPlay/380")]), Some("Other"), peer), "Mark's iPhone");
        // A Mac of today names itself only in the announcement, and its user agent is just the program.
        assert_eq!(sender_name(&request(&[("User-Agent", "AirPlay/940.23.1")]), Some("Mark's MacBook"), peer), "Mark's MacBook");
        assert_eq!(sender_name(&request(&[("User-Agent", "iTunes/12.1 (Windows)")]), None, peer), "iTunes");
        assert_eq!(sender_name(&request(&[("X-Apple-Client-Name", " \t "), ("User-Agent", "AirPlay/380")]), None, peer), "AirPlay");
        assert_eq!(sender_name(&request(&[]), None, peer), "192.168.1.9");
        assert_eq!(sender_name(&request(&[("User-Agent", "/1.0")]), None, peer), "192.168.1.9");
        let long = "n".repeat(300);
        assert_eq!(sender_name(&request(&[("X-Apple-Client-Name", &long)]), None, peer).chars().count(), 64);
        assert_eq!(sender_name(&request(&[("X-Apple-Client-Name", "a\u{1}b")]), None, peer), "ab");
    }

    #[test]
    fn gain_is_applied_with_rounding() {
        assert_eq!(to_bytes(&[1000, -1000], 1.0), [0xE8, 0x03, 0x18, 0xFC]);
        assert_eq!(to_bytes(&[1000, -1000], 0.0), [0, 0, 0, 0]);
        assert_eq!(to_bytes(&[5, -5], 0.25), [1, 0, 0xFF, 0xFF]);
    }

    #[test]
    fn pcm_decoding() {
        assert_eq!(decode_pcm(&[0x01, 0x02, 0xFF, 0xFE]), Some(vec![0x0102, -2]));
        assert_eq!(decode_pcm(&[0, 1, 2]), None);
        assert_eq!(decode_pcm(&vec![0u8; MAX_PCM_SAMPLES * 2 + 4]), None);
        assert!(decode_pcm(&vec![0u8; MAX_PCM_SAMPLES * 2]).is_some());
    }
}
