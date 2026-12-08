//! The AirPlay receiver played whole over loopback: a test sender talks RTSP and RTP to it and a sink records what the app would hear.
//!
//! Real time, a multi thread runtime, generous timeouts on waits and tight checks only on content. The receiver is started quiet, so no
//! test ever puts a speaker on the real network.

#[path = "airplay_support/mod.rs"]
mod airplay_support;

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use airplay_support::*;
use tandem_core::airplay::rsa::Key;
use tandem_core::airplay::service::{hardware_id, AirPlay, Options, Sink, Track};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};

#[derive(Debug, Clone, PartialEq)]
enum Ev {
    Started(u64, String),
    Audio(u64, u32, Vec<u8>),
    Flushed(u64),
    Track(u64, Track),
    Ended(u64),
}

#[derive(Default)]
struct Rec {
    events: Mutex<Vec<(Instant, Ev)>>,
}

impl Rec {
    fn push(&self, e: Ev) {
        self.events.lock().unwrap().push((Instant::now(), e));
    }
    fn all(&self) -> Vec<(Instant, Ev)> {
        self.events.lock().unwrap().clone()
    }
    fn audio(&self, session: u64) -> Vec<u8> {
        let mut out = Vec::new();
        for (_, e) in self.all() {
            if let Ev::Audio(s, _, pcm) = e {
                if s == session {
                    out.extend_from_slice(&pcm);
                }
            }
        }
        out
    }
    fn audio_len(&self, session: u64) -> usize {
        self.audio(session).len()
    }
    fn ended(&self, session: u64) -> usize {
        self.all().iter().filter(|(_, e)| *e == Ev::Ended(session)).count()
    }
    fn started(&self) -> Vec<(u64, String)> {
        self.all().into_iter().filter_map(|(_, e)| if let Ev::Started(s, n) = e { Some((s, n)) } else { None }).collect()
    }
}

impl Sink for Rec {
    fn started(&self, session: u64, sender: String) {
        self.push(Ev::Started(session, sender));
    }
    fn audio(&self, session: u64, seq: u32, pcm: Vec<u8>) {
        self.push(Ev::Audio(session, seq, pcm));
    }
    fn flushed(&self, session: u64) {
        self.push(Ev::Flushed(session));
    }
    fn track(&self, session: u64, track: Track) {
        self.push(Ev::Track(session, track));
    }
    fn ended(&self, session: u64) {
        self.push(Ev::Ended(session));
    }
}

async fn wait_until(secs: u64, mut f: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if f() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    f()
}

async fn receiver() -> (AirPlay, Arc<Rec>, SocketAddr) {
    let rec = Arc::new(Rec::default());
    let air = AirPlay::start_quiet_with(Options { name: "Test".into(), id: "test-device".into(), lead: Duration::from_millis(20) }, rec.clone(), None)
        .await
        .unwrap();
    let addr = SocketAddr::from(([127, 0, 0, 1], air.port()));
    (air, rec, addr)
}

/// What packets `first..first+count` should come out as.
fn expected(first: u16, count: u16) -> Vec<u8> {
    (first..first + count).flat_map(|s| pcm_bytes(&pcm_of(s))).collect()
}

fn packet_bytes() -> usize {
    FRAMES as usize * 4
}

/// A sender whose connection is accepted, also right after a crowd of connections went away.
async fn ready(addr: SocketAddr) -> Sender {
    for _ in 0..200 {
        if let Ok(mut s) = Sender::connect(addr).await {
            if s.request("OPTIONS", &[], b"").await.is_ok() {
                return s;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the receiver does not serve");
}

/// A short normal session on the receiver, checked completely: it is what must still work after every kind of abuse.
async fn normal_session(rec: &Arc<Rec>, addr: SocketAddr) {
    let before = rec.started().len();
    let mut s = ready(addr).await;
    s.start("Normal").await.unwrap();
    s.play(0, 30, 300, &[]).await.unwrap();
    assert!(wait_until(5, || rec.started().len() > before).await);
    let id = rec.started()[before].0;
    assert!(wait_until(5, || rec.audio_len(id) >= 30 * packet_bytes()).await, "sound of the normal session is missing");
    assert_eq!(rec.audio(id), expected(0, 30));
    assert_eq!(s.teardown().await.unwrap().status, 200);
    assert!(wait_until(5, || rec.ended(id) == 1).await);
}

fn lcg(seed: &mut u64) -> u8 {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    (*seed >> 33) as u8
}

/// Sends bytes and reads until the other side closes (or 5 seconds).
async fn raw(addr: SocketAddr, bytes: &[u8]) -> Vec<u8> {
    let mut tcp = TcpStream::connect(addr).await.unwrap();
    let _ = tcp.write_all(bytes).await;
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), tcp.read_to_end(&mut out)).await;
    out
}

fn status_of(reply: &[u8]) -> String {
    String::from_utf8_lossy(reply).split("\r\n").next().unwrap_or("").to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_whole_session() {
    let (_air, rec, addr) = receiver().await;
    let mut s = Sender::connect(addr).await.unwrap();
    s.start("Mark's iPhone").await.unwrap();
    assert!(wait_until(5, || !rec.started().is_empty()).await);
    assert_eq!(rec.started(), vec![(1, "Mark's iPhone".to_string())]);

    assert_eq!(s.set_track("Song", "Artist", "Album").await.unwrap().status, 200);
    // the same track again is not told twice
    assert_eq!(s.set_track("Song", "Artist", "Album").await.unwrap().status, 200);
    s.play(0, 250, 300, &[]).await.unwrap();
    assert!(wait_until(8, || rec.audio_len(1) >= 250 * packet_bytes()).await);
    assert_eq!(rec.audio(1), expected(0, 250), "the sound is not what was sent");

    assert_eq!(s.flush(250).await.unwrap().status, 200);
    assert!(wait_until(5, || rec.all().iter().any(|(_, e)| *e == Ev::Flushed(1))).await);
    assert_eq!(s.teardown().await.unwrap().status, 200);
    assert!(wait_until(5, || rec.ended(1) == 1).await);
    tokio::time::sleep(Duration::from_millis(200)).await;

    let events = rec.all();
    assert_eq!(events.iter().filter(|(_, e)| matches!(e, Ev::Track(..))).count(), 1);
    let tracks: Vec<_> = events.iter().filter_map(|(_, e)| if let Ev::Track(_, t) = e { Some(t.clone()) } else { None }).collect();
    assert_eq!(tracks, vec![Track { title: "Song".into(), artist: "Artist".into(), album: "Album".into() }]);
    let numbers: Vec<u32> = events.iter().filter_map(|(_, e)| if let Ev::Audio(_, n, _) = e { Some(*n) } else { None }).collect();
    assert_eq!(numbers, (0..numbers.len() as u32).collect::<Vec<_>>());
    assert!(matches!(events.first(), Some((_, Ev::Started(1, _)))));
    assert!(matches!(events.last(), Some((_, Ev::Ended(1)))));
    assert_eq!(rec.ended(1), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sound_comes_at_its_moment() {
    let (_air, rec, addr) = receiver().await;
    let mut s = Sender::connect(addr).await.unwrap();
    s.start("Timing").await.unwrap();
    // The sync says sample ts(0) is what the sender is at now. The receiver adds AUDIO_LATENCY of its own (250 ms) before it plays, so
    // packet 0 is due 250 ms after the sync, and the app wants it `lead` (20 ms) earlier: 230 ms after the sync.
    let sync_at = Instant::now();
    s.send_sync(ts_of(0), true).await.unwrap();
    for seq in 0..10 {
        s.send_audio(seq, false).await.unwrap();
    }
    assert!(wait_until(5, || rec.audio_len(1) >= packet_bytes()).await);
    let first = rec.all().into_iter().find(|(_, e)| matches!(e, Ev::Audio(..))).unwrap().0;
    let after = first.duration_since(sync_at);
    let expected_at = Duration::from_millis(230);
    assert!(after + Duration::from_millis(60) >= expected_at && after <= expected_at + Duration::from_millis(150), "came after {after:?}, expected about {expected_at:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lost_packets_are_asked_for_again() {
    let (_air, rec, addr) = receiver().await;
    let mut s = Sender::connect(addr).await.unwrap();
    s.start("Loss").await.unwrap();
    s.play(0, 120, 300, &[50, 51, 52]).await.unwrap();
    assert!(wait_until(8, || rec.audio_len(1) >= 120 * packet_bytes()).await);
    assert_eq!(rec.audio(1), expected(0, 120));
    let asked = s.requests.lock().unwrap().clone();
    assert!(asked.iter().any(|(first, count)| *first <= 50 && first + count > 52), "asked for {asked:?}");
    s.teardown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_packet_that_never_comes_is_silence() {
    let (_air, rec, addr) = receiver().await;
    let mut s = Sender::connect(addr).await.unwrap();
    s.start("Silence").await.unwrap();
    s.silent.lock().unwrap().insert(50);
    s.play(0, 120, 300, &[50]).await.unwrap();
    assert!(wait_until(8, || rec.audio_len(1) >= 120 * packet_bytes()).await);
    let mut want = expected(0, 120);
    want[50 * packet_bytes()..51 * packet_bytes()].fill(0);
    assert_eq!(rec.audio(1), want);
    s.teardown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn volume() {
    let (_air, rec, addr) = receiver().await;
    let mut s = Sender::connect(addr).await.unwrap();
    s.start("Volume").await.unwrap();
    let loud = s.get_volume().await.unwrap();
    assert_eq!(String::from_utf8_lossy(&loud.body), "volume: 0.000000\r\n");
    assert_eq!(loud.header("Content-Type"), Some("text/parameters"));

    s.set_volume(-144.0).await.unwrap();
    s.play(0, 40, 300, &[]).await.unwrap();
    assert!(wait_until(8, || rec.audio_len(1) >= 40 * packet_bytes()).await);
    assert!(rec.audio(1).iter().all(|b| *b == 0), "muted sound is not silent");
    assert_eq!(String::from_utf8_lossy(&s.get_volume().await.unwrap().body), "volume: -144.000000\r\n");

    s.set_volume(-15.0).await.unwrap();
    s.play(40, 40, 300, &[]).await.unwrap();
    assert!(wait_until(8, || rec.audio_len(1) >= 80 * packet_bytes()).await);
    let all = rec.audio(1);
    let quiet: Vec<u8> = (40..80).flat_map(|seq| pcm_of(seq)).flat_map(|v| (((f32::from(v)) * 0.25).round() as i16).to_le_bytes()).collect();
    assert_eq!(&all[40 * packet_bytes()..80 * packet_bytes()], &quiet[..]);
    assert_eq!(String::from_utf8_lossy(&s.get_volume().await.unwrap().body), "volume: -15.000000\r\n");
    // without "volume" in the body there is nothing to report
    let none = s.request("GET_PARAMETER", &[("Content-Type", "text/parameters")], b"other\r\n").await.unwrap();
    assert_eq!((none.status, none.body.len()), (200, 0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hostile_input_does_not_hurt() {
    let (_air, rec, addr) = receiver().await;
    let mut seed = 7u64;

    // random bytes
    let noise: Vec<u8> = (0..3000).map(|_| lcg(&mut seed)).collect();
    let r = raw(addr, &noise).await;
    assert!(r.is_empty() || status_of(&r).contains("400") || status_of(&r).contains("413"), "{}", status_of(&r));
    normal_session(&rec, addr).await;

    // a head that never ends, a body that is too big, a length that is no number
    let mut head = b"OPTIONS * RTSP/1.0\r\nX: ".to_vec();
    head.extend(std::iter::repeat_n(b'a', 9 * 1024));
    assert!(status_of(&raw(addr, &head).await).contains("413"));
    assert!(status_of(&raw(addr, b"ANNOUNCE rtsp://x/1 RTSP/1.0\r\nCSeq: 1\r\nContent-Length: 1048577\r\n\r\n").await).contains("413"));
    assert!(status_of(&raw(addr, b"ANNOUNCE rtsp://x/1 RTSP/1.0\r\nCSeq: 1\r\nContent-Length: abc\r\n\r\n").await).contains("400"));
    normal_session(&rec, addr).await;

    // encrypted sound is refused and takes no session
    let before = rec.started().len();
    let mut s = ready(addr).await;
    let sdp = format!("{ALAC_SDP}a=rsaaeskey:AAAAAAAAAAAAAAAAAAAAAAAA\r\na=aesiv:AAAAAAAAAAAAAAAAAAAAAA\r\n");
    assert_eq!(s.announce("Encrypted", &sdp).await.unwrap().status, 501);
    assert_eq!(s.setup().await.unwrap().status, 455);
    assert_eq!(s.record().await.unwrap().status, 455);
    assert_eq!(rec.started().len(), before);
    drop(s);
    normal_session(&rec, addr).await;

    // SETUP and RECORD without what goes before
    let mut s = ready(addr).await;
    assert_eq!(s.setup().await.unwrap().status, 455);
    assert_eq!(s.record().await.unwrap().status, 455);
    assert_eq!(s.request("BOGUS", &[], b"").await.unwrap().status, 501);
    drop(s);
    normal_session(&rec, addr).await;

    // a crowd of idle connections from one address: at most 3 of them stay open, so one stranger cannot take every place
    let mut crowd = Vec::new();
    for _ in 0..20 {
        crowd.push(TcpStream::connect(addr).await.unwrap());
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    let mut open = 0;
    for tcp in crowd.iter_mut() {
        let mut b = [0u8; 16];
        if tokio::time::timeout(Duration::from_millis(300), tcp.read(&mut b)).await.is_err() {
            open += 1;
        }
    }
    assert!(open <= 3 && open >= 1, "{open} connections stayed open");
    drop(crowd);
    normal_session(&rec, addr).await;

    // random and cut datagrams on the sound and control ports during a session
    let before = rec.started().len();
    let mut s = ready(addr).await;
    s.start("Noise").await.unwrap();
    assert!(wait_until(5, || rec.started().len() > before).await);
    let id = rec.started()[before].0;
    let noise_socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let (sound_to, control_to) = (s.sound_to.unwrap(), s.control_to.unwrap());
    for i in 0..60usize {
        let len = [0, 1, 2, 11, 12, 13, 20, 100, 1400, 2048, 2049, 4000][i % 12];
        let d: Vec<u8> = (0..len).map(|_| lcg(&mut seed)).collect();
        noise_socket.send_to(&d, sound_to).await.unwrap();
        noise_socket.send_to(&d, control_to).await.unwrap();
    }
    let real = datagram(1000, ts_of(1000), &alac_payload(&pcm_of(1000)));
    for cut in [0, 1, 5, 11, 12, 13, 20, 100, 500, 1000] {
        s.send_sound(&real[..cut]).await.unwrap();
    }
    s.send_control(&[0x80, 0xD4, 0, 7, 1, 2, 3]).await.unwrap();
    s.send_control(&[0x80, 0xD6, 0, 1, 0x80, 0x60]).await.unwrap();
    s.play(0, 60, 300, &[]).await.unwrap();
    assert!(wait_until(8, || rec.audio_len(id) >= 60 * packet_bytes()).await);
    assert_eq!(rec.audio(id), expected(0, 60));
    s.teardown().await.unwrap();
    assert!(wait_until(5, || rec.ended(id) == 1).await);

    // garbage sound from the sender itself ends the session
    let before = rec.started().len();
    let mut s = ready(addr).await;
    s.start("Garbage").await.unwrap();
    assert!(wait_until(5, || rec.started().len() > before).await);
    let id = rec.started()[before].0;
    for seq in 0..250u16 {
        s.send_sound(&datagram(seq, ts_of(seq), &[0xA0; 16])).await.unwrap();
        if seq % 20 == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
    assert!(s.closed_within(Duration::from_secs(5)).await, "the session did not end");
    assert!(wait_until(5, || rec.ended(id) == 1).await);
    drop(s);
    normal_session(&rec, addr).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(rec.ended(id), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_session_at_a_time() {
    let (_air, rec, addr) = receiver().await;
    let mut a = Sender::connect(addr).await.unwrap();
    a.start("First").await.unwrap();
    let mut b = Sender::connect(addr).await.unwrap();
    assert_eq!(b.announce("Second", ALAC_SDP).await.unwrap().status, 200);
    assert_eq!(b.setup().await.unwrap().status, 453);
    assert_eq!(b.record().await.unwrap().status, 455);

    a.play(0, 40, 300, &[]).await.unwrap();
    assert!(wait_until(5, || rec.audio_len(1) >= 40 * packet_bytes()).await);
    assert_eq!(rec.audio(1), expected(0, 40));
    assert_eq!(rec.ended(1), 0);

    assert_eq!(a.teardown().await.unwrap().status, 200);
    assert!(wait_until(5, || rec.ended(1) == 1).await);
    assert_eq!(b.setup().await.unwrap().status, 200);
    assert_eq!(b.record().await.unwrap().status, 200);
    assert!(wait_until(5, || rec.started().len() == 2).await);
    assert_eq!(rec.started()[1], (2, "Second".to_string()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stopping_a_session() {
    let (_air, rec, addr) = receiver().await;
    let mut s = Sender::connect(addr).await.unwrap();
    s.start("Stopped").await.unwrap();
    assert!(wait_until(5, || !rec.started().is_empty()).await);
    // another number does nothing
    _air.stop_session(77);
    assert_eq!(s.request("OPTIONS", &[], b"").await.unwrap().status, 200);
    assert_eq!(rec.ended(1), 0);

    _air.stop_session(1);
    assert!(s.closed_within(Duration::from_secs(5)).await);
    assert!(wait_until(5, || rec.ended(1) == 1).await);
    _air.stop_session(1);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(rec.ended(1), 1);
    // and the receiver is free again
    normal_session(&rec, addr).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stopping_the_service() {
    let (mut air, rec, addr) = receiver().await;
    let mut s = Sender::connect(addr).await.unwrap();
    s.start("Stopped").await.unwrap();
    assert!(wait_until(5, || !rec.started().is_empty()).await);
    air.stop();
    assert_eq!(rec.ended(1), 1);
    assert!(s.closed_within(Duration::from_secs(5)).await);
    assert!(wait_until(5, || std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_err()).await, "the port is still open");
    air.stop();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(rec.ended(1), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sender_that_just_closes() {
    let (_air, rec, addr) = receiver().await;
    let mut s = Sender::connect(addr).await.unwrap();
    s.start("Vanishing").await.unwrap();
    assert!(wait_until(5, || !rec.started().is_empty()).await);
    drop(s);
    assert!(wait_until(5, || rec.ended(1) == 1).await);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(rec.ended(1), 1);
    normal_session(&rec, addr).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_session_that_never_records_is_not_told() {
    let (_air, rec, addr) = receiver().await;
    let mut s = Sender::connect(addr).await.unwrap();
    assert_eq!(s.announce("Quiet", ALAC_SDP).await.unwrap().status, 200);
    assert_eq!(s.setup().await.unwrap().status, 200);
    drop(s);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(rec.all().is_empty());
    normal_session(&rec, addr).await;
}

fn vector_key() -> Key {
    Key::from_hex(&vector_text("n"), &vector_text("d")).unwrap()
}

async fn keyed_receiver() -> (AirPlay, Arc<Rec>, SocketAddr) {
    let rec = Arc::new(Rec::default());
    let air = AirPlay::start_quiet_with(Options { name: "Test".into(), id: "test-device".into(), lead: Duration::from_millis(20) }, rec.clone(), Some(vector_key()))
        .await
        .unwrap();
    let addr = SocketAddr::from(([127, 0, 0, 1], air.port()));
    (air, rec, addr)
}

/// A short session with encrypted sound, checked completely.
async fn encrypted_session(rec: &Arc<Rec>, addr: SocketAddr) {
    let before = rec.started().len();
    let mut s = ready(addr).await;
    s.start_encrypted("Encrypted").await.unwrap();
    s.play(0, 30, 300, &[]).await.unwrap();
    assert!(wait_until(5, || rec.started().len() > before).await);
    let id = rec.started()[before].0;
    assert!(wait_until(5, || rec.audio_len(id) >= 30 * packet_bytes()).await, "sound of the encrypted session is missing");
    assert_eq!(rec.audio(id), expected(0, 30));
    assert_eq!(s.teardown().await.unwrap().status, 200);
    assert!(wait_until(5, || rec.ended(id) == 1).await);
}

/// An ANNOUNCE with these two lines on the ALAC body, on a fresh connection.
async fn announce_with(addr: SocketAddr, key_line: &str, iv_line: &str) -> u16 {
    let mut s = ready(addr).await;
    let status = s.announce("Broken", &format!("{ALAC_SDP}{key_line}{iv_line}")).await.unwrap().status;
    // nothing was taken: SETUP has nothing to set up
    assert_eq!(s.setup().await.unwrap().status, 455);
    status
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_encrypted_session() {
    let (_air, rec, addr) = keyed_receiver().await;
    let mut s = Sender::connect(addr).await.unwrap();
    s.start_encrypted("Mark's Mac").await.unwrap();
    assert!(wait_until(5, || !rec.started().is_empty()).await);
    // some packets come only after a resend request, and they are encrypted too
    s.play(0, 120, 300, &[50, 51, 52]).await.unwrap();
    assert!(wait_until(8, || rec.audio_len(1) >= 120 * packet_bytes()).await);
    assert_eq!(rec.audio(1), expected(0, 120), "the sound is not what was sent");
    assert_eq!(s.teardown().await.unwrap().status, 200);
    assert!(wait_until(5, || rec.ended(1) == 1).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_challenge_is_answered() {
    let (_air, _rec, addr) = keyed_receiver().await;
    let key = vector_key();
    let challenge: Vec<u8> = (0..16).map(|i| i * 13 + 5).collect();
    let want = key.sign_challenge(&challenge, "127.0.0.1".parse().unwrap(), hardware_id("test-device")).unwrap();
    let mut s = Sender::connect(addr).await.unwrap();
    let plain = data_encoding::BASE64_NOPAD.encode(&challenge);
    for header in [plain.clone(), format!("{plain}=="), format!(" {plain}  ")] {
        let reply = s.request("OPTIONS", &[("Apple-Challenge", &header)], b"").await.unwrap();
        assert_eq!(reply.status, 200);
        let answer = reply.header("Apple-Response").expect("no Apple-Response");
        assert!(!answer.contains('='), "the answer must not be padded");
        assert_eq!(data_encoding::BASE64_NOPAD.decode(answer.as_bytes()).unwrap(), want.to_vec());
    }
    let reply = s.request("OPTIONS", &[], b"").await.unwrap();
    assert_eq!(reply.status, 200);
    assert!(reply.header("Apple-Response").is_none());

    // a receiver without a key does not answer
    let (_plain_air, _rec, plain_addr) = receiver().await;
    let mut s = Sender::connect(plain_addr).await.unwrap();
    let reply = s.request("OPTIONS", &[("Apple-Challenge", &plain)], b"").await.unwrap();
    assert_eq!(reply.status, 200);
    assert!(reply.header("Apple-Response").is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn broken_encryption_is_refused_and_the_receiver_goes_on() {
    let (_air, rec, addr) = keyed_receiver().await;
    let b64 = |b: &[u8]| data_encoding::BASE64_NOPAD.encode(b);
    let good_key = format!("a=rsaaeskey:{}\r\n", b64(&vector_bytes("oaep_packed")));
    let good_iv = format!("a=aesiv:{}\r\n", b64(&vector_bytes("aes_iv")));

    let mut seed = 99u64;
    let random: Vec<u8> = (0..256).map(|_| lcg(&mut seed)).collect();
    assert_eq!(announce_with(addr, &format!("a=rsaaeskey:{}\r\n", b64(&random)), &good_iv).await, 400);
    encrypted_session(&rec, addr).await;
    assert_eq!(announce_with(addr, &format!("a=rsaaeskey:{}\r\n", b64(&random[..10])), &good_iv).await, 400);
    encrypted_session(&rec, addr).await;
    assert_eq!(announce_with(addr, &good_key, &format!("a=aesiv:{}\r\n", b64(&random[..8]))).await, 400);
    encrypted_session(&rec, addr).await;

    // a challenge that is no base64, or too long once decoded, is ignored and the request is still answered
    let mut s = ready(addr).await;
    let garbage = "!?".repeat(100);
    let long = b64(&random[..150]);
    for header in [garbage.as_str(), long.as_str()] {
        let reply = s.request("OPTIONS", &[("Apple-Challenge", header)], b"").await.unwrap();
        assert_eq!(reply.status, 200);
        assert!(reply.header("Apple-Response").is_none());
    }
    drop(s);
    encrypted_session(&rec, addr).await;

    // encrypted sound in a session announced as plain, and the other way round: no harm done
    for announced_encrypted in [false, true] {
        let before = rec.started().len();
        let mut s = ready(addr).await;
        if announced_encrypted {
            s.start_encrypted("Mixed").await.unwrap();
        } else {
            s.start("Mixed").await.unwrap();
        }
        s.encrypt = !announced_encrypted;
        s.play(0, 20, 300, &[]).await.unwrap();
        assert!(wait_until(5, || rec.started().len() > before).await);
        let id = rec.started()[before].0;
        let _ = s.teardown().await;
        drop(s);
        assert!(wait_until(5, || rec.ended(id) == 1).await);
        encrypted_session(&rec, addr).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_receiver_with_a_key_still_takes_plain_sound() {
    let (_air, rec, addr) = keyed_receiver().await;
    normal_session(&rec, addr).await;
    encrypted_session(&rec, addr).await;
    normal_session(&rec, addr).await;
}
