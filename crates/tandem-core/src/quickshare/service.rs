//! Quick Share as a service of the app: listening for transfers, being found on the local network, finding others and sending.
//!
//! The app gives a sink for what happens. Receiving waits for the person: the sink is told about the introduction and the app
//! answers with `respond`.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::future::BoxFuture;
use mdns_sd::{RecvTimeoutError, ServiceDaemon, ServiceEvent, ServiceInfo};
use ring::rand::{SecureRandom, SystemRandom};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use super::transfer::{self, DeviceKind, Introduction, Offered, Outcome, Outgoing, OutgoingText, Received, Receiving, Sending, TextKind, encode_endpoint_info, parse_endpoint_info};
use crate::{Error, Result};

/// The service type of Quick Share, made from a hash of "NearbySharing".
pub const SERVICE_TYPE: &str = "_FC9F5ED42C8A._tcp.local.";

/// How long the person has to answer before a transfer is turned down.
const ANSWER_WITHIN: Duration = Duration::from_secs(120);
/// Transfers that may come in at the same time, greetings included.
const MAX_INCOMING: usize = 8;
/// Connections at the same time from one address. One phone sends one transfer at a time; two leaves room for a retry that starts
/// before the old one is noticed as dead. More from one address would let one stranger hold all the places.
const MAX_PER_ADDRESS: usize = 2;
/// How long to wait after `accept` failed, so a lasting error (no files left to open) does not spin.
const ACCEPT_RETRY: Duration = Duration::from_millis(200);
/// Devices that are remembered from the network. A street full of devices is far under this; a flood of made up names is not.
const MAX_PEERS: usize = 300;

#[derive(Clone, Debug)]
pub struct Peer {
    /// What the other side calls itself on the network: four letters.
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub addrs: Vec<SocketAddr>,
}

/// What the app hears. Called from tasks of the service, so a call must not block.
pub trait Sink: Send + Sync {
    fn peer_found(&self, peer: Peer);
    fn peer_lost(&self, id: String);
    /// Somebody wants to send files. Answer with `QuickShare::respond` using this id.
    fn incoming(&self, id: u64, introduction: Introduction);
    fn progress(&self, id: u64, done: u64, total: u64);
    /// Everything of an incoming transfer is in: the files are saved, the texts are here.
    fn received(&self, id: u64, received: Received);
    /// The four digits for an outgoing transfer, to compare with the screen of the other side.
    fn pin(&self, id: u64, pin: String);
    fn sent(&self, id: u64, outcome: Outcome);
    fn failed(&self, id: u64, reason: String);
}

struct Inner {
    sink: Arc<dyn Sink>,
    next: AtomicU64,
    waiting: Mutex<HashMap<u64, oneshot::Sender<Option<PathBuf>>>>,
    peers: Mutex<HashMap<String, Peer>>,
    /// The instance names of the peers, to know which one went away.
    names: Mutex<HashMap<String, String>>,
    own_id: String,
}

pub struct QuickShare {
    inner: Arc<Inner>,
    daemon: ServiceDaemon,
    port: u16,
    tasks: Vec<JoinHandle<()>>,
    registered: String,
    looker: Arc<Looker>,
}

/// What to do with the result of `accept`: a connection is taken, and an error is logged and waited out, because one failed accept
/// (no files left to open, a connection that was reset before it was taken) is no reason to stop listening for good. The loop ends
/// only when the service stops, which aborts its task.
async fn keep_listening<T>(accepted: std::io::Result<T>) -> Option<T> {
    match accepted {
        Ok(connection) => Some(connection),
        Err(e) => {
            tracing::warn!("quick share: accepting a connection failed ({e}), trying again");
            tokio::time::sleep(ACCEPT_RETRY).await;
            None
        }
    }
}

/// How many connections each address has now.
#[derive(Default)]
struct Addresses(Mutex<HashMap<IpAddr, usize>>);

/// A place for one connection of one address, given back when this is dropped.
struct AddressSlot {
    addresses: Arc<Addresses>,
    ip: IpAddr,
}

impl Addresses {
    fn enter(self: &Arc<Self>, ip: IpAddr) -> Option<AddressSlot> {
        let mut now = self.0.lock().unwrap();
        let count = now.entry(ip).or_insert(0);
        if *count >= MAX_PER_ADDRESS {
            return None;
        }
        *count += 1;
        Some(AddressSlot { addresses: self.clone(), ip })
    }
}

impl Drop for AddressSlot {
    fn drop(&mut self) {
        let mut now = self.addresses.0.lock().unwrap();
        if let Some(count) = now.get_mut(&self.ip) {
            *count -= 1;
            if *count == 0 {
                now.remove(&self.ip);
            }
        }
    }
}

fn endpoint_id() -> String {
    let mut bytes = [0u8; 4];
    SystemRandom::new().fill(&mut bytes).expect("the system has randomness");
    bytes.iter().map(|b| (b'a' + b % 26) as char).collect()
}

/// The 10 bytes of the instance name: a marker, the four letters, the id of the service and two zeros.
fn instance_name(id: &str) -> String {
    let mut raw = vec![0x23u8];
    raw.extend_from_slice(id.as_bytes());
    raw.extend_from_slice(&[0xFC, 0x9F, 0x5E, 0, 0]);
    data_encoding::BASE64URL_NOPAD.encode(&raw)
}

fn id_of_instance(label: &str) -> Option<String> {
    let raw = data_encoding::BASE64URL_NOPAD.decode(label.as_bytes()).ok()?;
    if raw.len() != 10 || raw[0] != 0x23 {
        return None;
    }
    String::from_utf8(raw[1..5].to_vec()).ok()
}

fn useful(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => !(v4.is_loopback() || v4.is_unspecified() || v4.is_link_local()),
        // An address of the link only (fe80::) means nothing without the interface it belongs to, which a name on the network does not
        // carry: connecting to it ends in "no route to host", after the others have waited.
        IpAddr::V6(v6) => !(v6.is_loopback() || v6.is_unspecified() || (v6.segments()[0] & 0xffc0) == 0xfe80),
    }
}

/// Asks the network again who is there. The search of mdns-sd asks less and less often, after an hour once an hour, and a phone that
/// only starts to be seen later is then found only when its own announcement is heard (with the screen off a phone may miss those, and
/// so may the network). So it starts over every few minutes, and at once when the person looks.
struct Looker {
    daemon: ServiceDaemon,
    swap: Mutex<std::sync::mpsc::Sender<mdns_sd::Receiver<ServiceEvent>>>,
    last: Mutex<Option<Instant>>,
}

impl Looker {
    /// Not more than once in ten seconds: a window that asks each time it draws costs nothing then.
    fn look(&self) {
        {
            let mut last = self.last.lock().unwrap();
            if last.is_some_and(|at| at.elapsed() < LOOK_AGAIN_GAP) {
                return;
            }
            *last = Some(Instant::now());
        }
        // The new search gets the devices that are known at once and asks the network again; the reader drops the old one.
        if let Ok(browse) = self.daemon.browse(SERVICE_TYPE) {
            let _ = self.swap.lock().unwrap().send(browse);
        }
    }
}

const LOOK_AGAIN_GAP: Duration = Duration::from_secs(10);
const LOOK_AGAIN_EVERY: Duration = Duration::from_secs(180);

impl QuickShare {
    /// Starts listening and being found, and looking for others.
    pub async fn start(device_name: &str, kind: DeviceKind, sink: Arc<dyn Sink>) -> Result<QuickShare> {
        let listener = TcpListener::bind(("0.0.0.0", 0)).await?;
        let port = listener.local_addr()?.port();
        let own_id = endpoint_id();

        let daemon = ServiceDaemon::new().map_err(|e| Error::Connection(format!("mdns: {e}")))?;
        // The listener above takes IPv4 only: an IPv6 address in the announcement would be one that a sender picks and cannot reach.
        let _ = daemon.disable_interface(mdns_sd::IfKind::IPv6);
        let _ = daemon.set_ip_check_interval(crate::discovery::ADDRESS_CHECK_SECS);
        let mut quiet = crate::discovery::QuietInterfaces::default();
        quiet.apply(&daemon);
        let instance = instance_name(&own_id);
        let info = encode_endpoint_info(device_name, kind);
        let txt = data_encoding::BASE64URL_NOPAD.encode(&info);
        let host = format!("tandem-{own_id}.local.");
        let service = ServiceInfo::new(SERVICE_TYPE, &instance, &host, "", port, &[("n", txt.as_str())][..])
            .map_err(|e| Error::Connection(format!("mdns service: {e}")))?
            .enable_addr_auto();
        let registered = service.get_fullname().to_string();
        daemon.register(service).map_err(|e| Error::Connection(format!("mdns register: {e}")))?;
        let browse = daemon.browse(SERVICE_TYPE).map_err(|e| Error::Connection(format!("mdns browse: {e}")))?;
        let (swap, swaps) = std::sync::mpsc::channel::<mdns_sd::Receiver<ServiceEvent>>();
        let looker = Arc::new(Looker { daemon: daemon.clone(), swap: Mutex::new(swap), last: Mutex::new(Some(Instant::now())) });

        let inner = Arc::new(Inner {
            sink,
            next: AtomicU64::new(1),
            waiting: Mutex::new(HashMap::new()),
            peers: Mutex::new(HashMap::new()),
            names: Mutex::new(HashMap::new()),
            own_id,
        });

        let mut tasks = Vec::new();

        let watched = daemon.clone();
        tasks.push(tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(10)).await;
                quiet.apply(&watched);
            }
        }));

        let again = looker.clone();
        tasks.push(tokio::spawn(async move {
            loop {
                tokio::time::sleep(LOOK_AGAIN_EVERY).await;
                again.look();
            }
        }));

        // Others who can be found. The receiver is a blocking channel, so it is read on a thread of its own.
        let seen = inner.clone();
        std::thread::Builder::new()
            .name("tandem-quickshare-mdns".into())
            .spawn(move || {
                let mut browse = browse;
                loop {
                    // A newer search takes the place of the old one, which stops asking once its receiver is gone.
                    while let Ok(newer) = swaps.try_recv() {
                        browse = newer;
                    }
                    let event = match browse.recv_timeout(Duration::from_millis(500)) {
                        Ok(event) => event,
                        Err(RecvTimeoutError::Timeout) => continue,
                        Err(RecvTimeoutError::Disconnected) => match swaps.recv() {
                            Ok(newer) => {
                                browse = newer;
                                continue;
                            }
                            Err(_) => break,
                        },
                    };
                    match event {
                        ServiceEvent::ServiceResolved(resolved) => {
                            let fullname = resolved.get_fullname().to_string();
                            let label = fullname.split('.').next().unwrap_or("");
                            let Some(id) = id_of_instance(label) else { continue };
                            if id == seen.own_id {
                                continue;
                            }
                            let Some(text) = resolved.get_property_val_str("n") else { continue };
                            let Ok(raw) = data_encoding::BASE64URL_NOPAD.decode(text.trim_end_matches('=').as_bytes()) else { continue };
                            let Some((name, kind)) = parse_endpoint_info(&raw) else { continue };
                            let port = resolved.get_port();
                            let addrs: Vec<SocketAddr> = resolved
                                .get_addresses()
                                .iter()
                                .map(|a| a.to_ip_addr())
                                .filter(|ip| useful(*ip))
                                .map(|ip| SocketAddr::new(ip, port))
                                .collect();
                            if addrs.is_empty() {
                                continue;
                            }
                            let peer = Peer { id: id.clone(), name, kind, addrs };
                            if !seen.remember(peer.clone(), fullname) {
                                continue;
                            }
                            seen.sink.peer_found(peer);
                        }
                        ServiceEvent::ServiceRemoved(_, fullname) => {
                            let id = seen.names.lock().unwrap().remove(&fullname);
                            if let Some(id) = id {
                                seen.peers.lock().unwrap().remove(&id);
                                seen.sink.peer_lost(id);
                            }
                        }
                        _ => {}
                    }
                }
            })
            .map_err(Error::from)?;

        // Transfers that come in.
        let accepting = inner.clone();
        let room = Arc::new(tokio::sync::Semaphore::new(MAX_INCOMING));
        let addresses = Arc::new(Addresses::default());
        tasks.push(tokio::spawn(async move {
            loop {
                let Some((stream, from)) = keep_listening(listener.accept().await).await else { continue };
                // Anyone on the network can connect; past the limit, in all or for one address, a connection is closed at once.
                let Ok(permit) = room.clone().try_acquire_owned() else { continue };
                let Some(slot) = addresses.enter(from.ip()) else { continue };
                let _ = stream.set_nodelay(true);
                let inner = accepting.clone();
                tokio::spawn(async move {
                    inner.take_in(stream).await;
                    drop((permit, slot));
                });
            }
        }));

        Ok(QuickShare { inner, daemon, port, tasks, registered, looker })
    }

    /// Asks the network again who is there, for when the person looks for a device to send to.
    pub fn look_again(&self) {
        self.looker.look();
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn peers(&self) -> Vec<Peer> {
        self.inner.peers.lock().unwrap().values().cloned().collect()
    }

    /// The answer of the person to an incoming transfer: `Some(folder)` takes it in, `None` turns it down.
    pub fn respond(&self, id: u64, folder: Option<PathBuf>) {
        if let Some(answer) = self.inner.waiting.lock().unwrap().remove(&id) {
            let _ = answer.send(folder);
        }
    }

    /// Sends files to a peer that was found. Gives the id of the transfer at once; what happens after comes to the sink.
    pub fn send(&self, peer_id: &str, own_name: &str, own_kind: DeviceKind, files: Vec<Outgoing>) -> Result<u64> {
        self.send_items(peer_id, own_name, own_kind, files, Vec::new())
    }

    /// Sends a link or a note.
    pub fn send_text(&self, peer_id: &str, own_name: &str, own_kind: DeviceKind, text: String) -> Result<u64> {
        let kind = TextKind::guess(&text);
        self.send_items(peer_id, own_name, own_kind, Vec::new(), vec![OutgoingText { kind, text }])
    }

    fn send_items(&self, peer_id: &str, own_name: &str, own_kind: DeviceKind, files: Vec<Outgoing>, texts: Vec<OutgoingText>) -> Result<u64> {
        let peer = self.inner.peers.lock().unwrap().get(peer_id).cloned().ok_or(Error::NotConnected)?;
        let id = self.inner.next.fetch_add(1, Ordering::SeqCst);
        let inner = self.inner.clone();
        let own_name = own_name.to_string();
        tokio::spawn(async move {
            let stream = connect(&peer.addrs).await;
            let outcome = match stream {
                Ok(stream) => {
                    let mut watcher = Watcher { id, inner: inner.clone() };
                    transfer::send(stream, &own_name, own_kind, &files, &texts, &mut watcher).await
                }
                Err(e) => Err(e),
            };
            match outcome {
                Ok(outcome) => inner.sink.sent(id, outcome),
                Err(e) => inner.sink.failed(id, e.to_string()),
            }
        });
        Ok(id)
    }

    pub fn stop(&mut self) {
        for task in self.tasks.drain(..) {
            task.abort();
        }
        let _ = self.daemon.unregister(&self.registered);
        let _ = self.daemon.shutdown();
    }
}

impl Drop for QuickShare {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Tries every address a device gave at once and takes the first that answers: one of them may be a network that cannot be reached from
/// here (a second adapter, a VPN), and it would only answer with a time-out while the right one waits.
async fn connect(addrs: &[SocketAddr]) -> Result<TcpStream> {
    use futures_util::StreamExt;
    let mut pending = futures_util::stream::FuturesUnordered::new();
    for addr in addrs {
        let addr = *addr;
        pending.push(async move { tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(addr)).await });
    }
    let mut last = Error::NotConnected;
    while let Some(result) = pending.next().await {
        match result {
            Ok(Ok(stream)) => {
                let _ = stream.set_nodelay(true);
                return Ok(stream);
            }
            Ok(Err(e)) => last = e.into(),
            Err(_) => last = Error::NotConnected,
        }
    }
    Err(last)
}

impl Inner {
    async fn take_in(self: Arc<Self>, stream: TcpStream) {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let mut bridge = Bridge { id, inner: self.clone(), sizes: HashMap::new(), received: HashMap::new(), total: 0, announced: false };
        match transfer::receive(stream, &mut bridge).await {
            Ok(received) if received.files.is_empty() && received.texts.is_empty() => {}
            Ok(received) => self.sink.received(id, received),
            // The app only knows a transfer it was told about. A connection that never got as far as an introduction (a probe, a
            // port scan, rubbish) would be a notice about something nobody saw, as often as anyone cares to connect.
            Err(e) if bridge.announced => self.sink.failed(id, e.to_string()),
            Err(e) => tracing::debug!("quick share: a connection ended before an introduction ({e})"),
        }
    }

    /// Keeps a device that was found, unless the lists are full and it is a new one. Returns whether it was kept.
    fn remember(&self, peer: Peer, fullname: String) -> bool {
        let mut peers = self.peers.lock().unwrap();
        let mut names = self.names.lock().unwrap();
        if (!peers.contains_key(&peer.id) && peers.len() >= MAX_PEERS) || (!names.contains_key(&fullname) && names.len() >= MAX_PEERS) {
            return false;
        }
        names.insert(fullname, peer.id.clone());
        peers.insert(peer.id.clone(), peer);
        true
    }
}

struct Bridge {
    id: u64,
    inner: Arc<Inner>,
    sizes: HashMap<i64, u64>,
    received: HashMap<i64, u64>,
    total: u64,
    /// The introduction was passed on to the app.
    announced: bool,
}

/// Takes the question of an incoming transfer out of `waiting` when it ends or is dropped, whichever way.
struct Waiting {
    inner: Arc<Inner>,
    id: u64,
}

impl Drop for Waiting {
    fn drop(&mut self) {
        self.inner.waiting.lock().unwrap().remove(&self.id);
    }
}

impl Receiving for Bridge {
    fn introduced<'a>(&'a mut self, introduction: &'a Introduction) -> BoxFuture<'a, Option<PathBuf>> {
        self.sizes = introduction.files.iter().map(|f| (f.payload_id, f.size)).collect();
        // Sizes are what the sender says, so the sum may not wrap.
        self.total = introduction.files.iter().fold(0u64, |all, f| all.saturating_add(f.size));
        let (answer, wait) = oneshot::channel();
        self.inner.waiting.lock().unwrap().insert(self.id, answer);
        self.announced = true;
        self.inner.sink.incoming(self.id, introduction.clone());
        // When the sender drops during the question `receive` returns and this future is dropped, not finished.
        let waiting = Waiting { inner: self.inner.clone(), id: self.id };
        Box::pin(async move {
            let choice = tokio::time::timeout(ANSWER_WITHIN, wait).await;
            drop(waiting);
            match choice {
                Ok(Ok(folder)) => folder,
                _ => None,
            }
        })
    }

    fn progress(&mut self, file: &Offered, received: u64) {
        self.received.insert(file.payload_id, received);
        let done = self.received.values().fold(0u64, |all, n| all.saturating_add(*n));
        self.inner.sink.progress(self.id, done, self.total);
    }
}

struct Watcher {
    id: u64,
    inner: Arc<Inner>,
}

impl Sending for Watcher {
    fn pin(&mut self, pin: &str) {
        self.inner.sink.pin(self.id, pin.to_string());
    }

    fn progress(&mut self, sent: u64, total: u64) {
        self.inner.sink.progress(self.id, sent, total);
    }
}

impl Outgoing {
    /// A file on disk, with the type it has by its name.
    pub fn from_path(path: PathBuf) -> std::io::Result<Outgoing> {
        let size = std::fs::metadata(&path)?.len();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string();
        let mime = mime_of(&name).to_string();
        Ok(Outgoing { path, name, mime, size })
    }
}

pub(crate) fn mime_of(name: &str) -> &'static str {
    match name.rsplit('.').next().map(str::to_ascii_lowercase).as_deref() {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("heic") => "image/heic",
        Some("mp4") => "video/mp4",
        Some("mov") => "video/quicktime",
        Some("mkv") => "video/x-matroska",
        Some("mp3") => "audio/mpeg",
        Some("m4a") => "audio/mp4",
        Some("wav") => "audio/wav",
        Some("flac") => "audio/flac",
        Some("pdf") => "application/pdf",
        Some("txt") => "text/plain",
        Some("zip") => "application/zip",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_instance_name_holds_the_four_letters_and_gives_them_back() {
        let name = instance_name("abcd");
        assert_eq!(name.len(), 14);
        assert_eq!(id_of_instance(&name), Some("abcd".to_string()));
        assert_eq!(id_of_instance("not-a-name"), None);
    }

    #[test]
    fn files_get_the_type_of_their_name() {
        assert_eq!(mime_of("Photo.JPG"), "image/jpeg");
        assert_eq!(mime_of("noextension"), "application/octet-stream");
    }

    /// Writes down what the app is told.
    #[derive(Default)]
    struct Notes {
        failed: Mutex<Vec<String>>,
        incoming: Mutex<Vec<u64>>,
    }

    impl Sink for Notes {
        fn peer_found(&self, _peer: Peer) {}
        fn peer_lost(&self, _id: String) {}
        fn incoming(&self, id: u64, _introduction: Introduction) {
            self.incoming.lock().unwrap().push(id);
        }
        fn progress(&self, _id: u64, _done: u64, _total: u64) {}
        fn received(&self, _id: u64, _received: Received) {}
        fn pin(&self, _id: u64, _pin: String) {}
        fn sent(&self, _id: u64, _outcome: Outcome) {}
        fn failed(&self, _id: u64, reason: String) {
            self.failed.lock().unwrap().push(reason);
        }
    }

    fn inner_with(sink: Arc<dyn Sink>) -> Arc<Inner> {
        Arc::new(Inner {
            sink,
            next: AtomicU64::new(1),
            waiting: Mutex::new(HashMap::new()),
            peers: Mutex::new(HashMap::new()),
            names: Mutex::new(HashMap::new()),
            own_id: "test".into(),
        })
    }

    /// A connection to `take_in` over the loopback, and the other end of it.
    async fn connection() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
        let (server, _) = listener.accept().await.unwrap();
        (server, client)
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_accept_is_waited_out_and_listening_goes_on() {
        let start = tokio::time::Instant::now();
        let after_error = keep_listening::<u8>(Err(std::io::Error::other("too many open files"))).await;
        assert_eq!(after_error, None, "an error is not a connection, and not the end either");
        assert!(start.elapsed() >= ACCEPT_RETRY, "it must wait, or a lasting error spins");
        assert_eq!(keep_listening(Ok(5u8)).await, Some(5));
    }

    #[tokio::test]
    async fn a_connection_that_never_introduces_itself_is_not_told_to_the_app() {
        use tokio::io::AsyncWriteExt;
        let notes = Arc::new(Notes::default());
        let inner = inner_with(notes.clone());

        // Connects and closes, like a probe.
        let (server, client) = connection().await;
        drop(client);
        inner.clone().take_in(server).await;

        // Sends rubbish and closes.
        let (server, mut client) = connection().await;
        client.write_all(&[0, 0, 0, 4, 1, 2, 3, 4]).await.unwrap();
        drop(client);
        inner.clone().take_in(server).await;

        assert!(notes.failed.lock().unwrap().is_empty(), "the app heard of: {:?}", notes.failed.lock().unwrap());
    }

    #[tokio::test]
    async fn a_transfer_that_was_announced_and_then_fails_is_told_to_the_app() {
        let notes = Arc::new(Notes::default());
        let inner = inner_with(notes.clone());
        let from = tempfile::tempdir().unwrap();
        let to = tempfile::tempdir().unwrap();
        std::fs::write(from.path().join("short.bin"), [1u8; 100]).unwrap();
        // It says 5,000 bytes and ends after 100.
        let files = vec![Outgoing { path: from.path().join("short.bin"), name: "short.bin".into(), mime: "application/octet-stream".into(), size: 5_000 }];
        let (server, client) = connection().await;
        struct Quiet;
        impl Sending for Quiet {}
        let sender = async move { transfer::send(client, "Phone", DeviceKind::Phone, &files, &[], &mut Quiet).await };
        let receiver = inner.clone().take_in(server);
        let answerer = async {
            loop {
                let waiting = inner.waiting.lock().unwrap().keys().next().copied();
                if let Some(id) = waiting {
                    let answer = inner.waiting.lock().unwrap().remove(&id).unwrap();
                    let _ = answer.send(Some(to.path().to_path_buf()));
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        let _ = tokio::join!(sender, receiver, answerer);
        assert_eq!(notes.incoming.lock().unwrap().len(), 1);
        assert_eq!(notes.failed.lock().unwrap().len(), 1, "{:?}", notes.failed.lock().unwrap());
    }

    #[test]
    fn one_address_gets_two_places_and_gives_them_back() {
        let addresses = Arc::new(Addresses::default());
        let (one, other) = ("192.168.1.5".parse().unwrap(), "192.168.1.6".parse().unwrap());
        let first = addresses.enter(one).expect("the first place");
        let _second = addresses.enter(one).expect("the second place");
        assert!(addresses.enter(one).is_none(), "a third at once is refused");
        assert!(addresses.enter(other).is_some(), "another address is not held up by it");
        drop(first);
        assert!(addresses.enter(one).is_some(), "a place that was given back can be taken again");
        drop(_second);
        assert!(addresses.0.lock().unwrap().len() <= 2, "addresses with no connection are not kept");
    }

    #[tokio::test]
    async fn a_question_that_was_abandoned_leaves_nothing_waiting() {
        let inner = inner_with(Arc::new(Notes::default()));
        let mut bridge = Bridge { id: 7, inner: inner.clone(), sizes: HashMap::new(), received: HashMap::new(), total: 0, announced: false };
        let intro = Introduction { sender: "x".into(), pin: "1234".into(), files: Vec::new(), texts: Vec::new() };
        let question = bridge.introduced(&intro);
        assert_eq!(inner.waiting.lock().unwrap().len(), 1);
        // The sender dropped: `receive` returns and the question is dropped without being answered.
        drop(question);
        assert!(inner.waiting.lock().unwrap().is_empty());
    }

    #[test]
    fn what_is_remembered_from_the_network_is_bounded() {
        let inner = inner_with(Arc::new(Notes::default()));
        let peer = |n: usize| Peer { id: format!("p{n}"), name: "x".into(), kind: DeviceKind::Phone, addrs: Vec::new() };
        for n in 0..MAX_PEERS * 2 {
            inner.remember(peer(n), format!("name{n}"));
        }
        assert_eq!(inner.peers.lock().unwrap().len(), MAX_PEERS);
        assert_eq!(inner.names.lock().unwrap().len(), MAX_PEERS);
        // One that is known may still change its address when the lists are full.
        assert!(inner.remember(peer(0), "name0".into()));
        assert!(!inner.remember(peer(MAX_PEERS * 3), "new".into()));
    }

    #[test]
    fn absurd_sizes_from_a_sender_do_not_overflow() {
        let inner = inner_with(Arc::new(Notes::default()));
        let mut bridge = Bridge { id: 1, inner, sizes: HashMap::new(), received: HashMap::new(), total: 0, announced: false };
        let offered = |id: i64| Offered { payload_id: id, name: "a".into(), mime: String::new(), size: u64::MAX };
        let intro = Introduction { sender: "x".into(), pin: "1234".into(), files: vec![offered(1), offered(2)], texts: Vec::new() };
        drop(bridge.introduced(&intro));
        assert_eq!(bridge.total, u64::MAX);
        bridge.progress(&offered(1), u64::MAX);
        bridge.progress(&offered(2), u64::MAX);
    }
}

#[cfg(test)]
mod network_tests {
    use super::*;
    use tokio::sync::mpsc;

    /// Collects what the sink hears.
    struct Hears {
        peers: mpsc::UnboundedSender<Peer>,
        incoming: mpsc::UnboundedSender<(u64, Introduction)>,
        received: mpsc::UnboundedSender<Vec<PathBuf>>,
        sent: mpsc::UnboundedSender<Outcome>,
    }

    impl Sink for Hears {
        fn peer_found(&self, peer: Peer) {
            let _ = self.peers.send(peer);
        }
        fn peer_lost(&self, _id: String) {}
        fn incoming(&self, id: u64, introduction: Introduction) {
            let _ = self.incoming.send((id, introduction));
        }
        fn progress(&self, _id: u64, _done: u64, _total: u64) {}
        fn received(&self, _id: u64, received: Received) {
            let _ = self.received.send(received.files);
        }
        fn pin(&self, _id: u64, _pin: String) {}
        fn sent(&self, _id: u64, outcome: Outcome) {
            let _ = self.sent.send(outcome);
        }
        fn failed(&self, _id: u64, reason: String) {
            panic!("a transfer failed: {reason}");
        }
    }

    /// Two instances on one machine find each other over multicast DNS and send a file over a real connection. Needs a network
    /// that allows multicast, so it is not part of the ordinary run: `cargo test -- --ignored quickshare`.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn two_instances_find_each_other_and_send_a_file() {
        let (peers_a, _seen_a) = mpsc::unbounded_channel();
        let (incoming_a, mut asked_a) = mpsc::unbounded_channel();
        let (received_a, mut got_a) = mpsc::unbounded_channel();
        let (sent_a, _) = mpsc::unbounded_channel();
        let a = QuickShare::start("Receiver", DeviceKind::Laptop, Arc::new(Hears { peers: peers_a, incoming: incoming_a, received: received_a, sent: sent_a }))
            .await
            .unwrap();

        let (peers_b, mut seen_b) = mpsc::unbounded_channel();
        let (incoming_b, _) = mpsc::unbounded_channel();
        let (received_b, _) = mpsc::unbounded_channel();
        let (sent_b, mut done_b) = mpsc::unbounded_channel();
        let b = QuickShare::start("Sender", DeviceKind::Phone, Arc::new(Hears { peers: peers_b, incoming: incoming_b, received: received_b, sent: sent_b }))
            .await
            .unwrap();

        let found = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                let peer = seen_b.recv().await.unwrap();
                if peer.name == "Receiver" {
                    return peer;
                }
            }
        })
        .await
        .expect("the receiver is found over multicast DNS");

        let from = tempfile::tempdir().unwrap();
        let to = tempfile::tempdir().unwrap();
        std::fs::write(from.path().join("hello.txt"), b"hello from the sender").unwrap();
        b.send(&found.id, "Sender", DeviceKind::Phone, vec![Outgoing::from_path(from.path().join("hello.txt")).unwrap()]).unwrap();
        let (id, intro) = tokio::time::timeout(Duration::from_secs(10), asked_a.recv()).await.unwrap().unwrap();
        assert_eq!(intro.sender, "Sender");
        a.respond(id, Some(to.path().to_path_buf()));
        let paths = tokio::time::timeout(Duration::from_secs(10), got_a.recv()).await.unwrap().unwrap();
        assert_eq!(std::fs::read(&paths[0]).unwrap(), b"hello from the sender");
        assert_eq!(tokio::time::timeout(Duration::from_secs(10), done_b.recv()).await.unwrap().unwrap(), Outcome::Sent);
    }

    /// After a new search the device that was found comes again from what is known, and the search goes on: one that starts later is
    /// found too. Needs multicast like the test above.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn looking_again_finds_the_known_ones_and_keeps_looking() {
        fn hears() -> (Arc<Hears>, mpsc::UnboundedReceiver<Peer>) {
            let (peers, seen) = mpsc::unbounded_channel();
            let (incoming, _) = mpsc::unbounded_channel();
            let (received, _) = mpsc::unbounded_channel();
            let (sent, _) = mpsc::unbounded_channel();
            (Arc::new(Hears { peers, incoming, received, sent }), seen)
        }
        async fn finds(seen: &mut mpsc::UnboundedReceiver<Peer>, name: &str) {
            tokio::time::timeout(Duration::from_secs(20), async {
                while seen.recv().await.unwrap().name != name {}
            })
            .await
            .unwrap_or_else(|_| panic!("{name} is found"));
        }
        let (sink, mut seen) = hears();
        let looker = QuickShare::start("Looker", DeviceKind::Laptop, sink).await.unwrap();
        let (sink, _) = hears();
        let _first = QuickShare::start("First", DeviceKind::Phone, sink).await.unwrap();
        finds(&mut seen, "First").await;
        // Past the gap that keeps it from asking too often.
        *looker.looker.last.lock().unwrap() = None;
        looker.look_again();
        finds(&mut seen, "First").await;
        let (sink, _) = hears();
        let _later = QuickShare::start("Later", DeviceKind::Phone, sink).await.unwrap();
        finds(&mut seen, "Later").await;
    }
}
