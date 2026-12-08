//! A small AirPlay sender for tests and for the `airplay_send` example: it plays the sender's part of a session over RTSP and UDP.
//!
//! The sound it sends is ALAC "not compressed" (what the decoder reads as raw samples), so what comes out of a receiver can be compared
//! with `pcm_of` byte for byte. It keeps every packet it sent and answers resend requests, unless told to stay silent for a number.
#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aes::Aes128;
use anyhow::{anyhow, bail, Result};
use cbc::cipher::{block_padding::NoPadding, BlockModeEncrypt, KeyIvInit};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::task::JoinHandle;
use tokio::time::Instant;

pub const FRAMES: u32 = 352;
pub const AUDIO_LATENCY: u32 = 11025;
pub const ALAC_SDP: &str = "v=0\r\no=iTunes 1 0 IN IP4 127.0.0.1\r\ns=iTunes\r\nc=IN IP4 127.0.0.1\r\nt=0 0\r\nm=audio 0 RTP/AVP 96\r\n\
a=rtpmap:96 AppleLossless\r\na=fmtp:96 352 0 16 40 10 14 2 255 0 0 44100\r\n";

/// The throwaway RSA key and the packed sound key made by `tests/data/airplay/make-rsa-vectors.py`.
const RSA_VECTORS: &str = include_str!("../data/airplay/rsa-test-vectors.txt");

pub fn vector_text(name: &str) -> String {
    let line = RSA_VECTORS.lines().find(|l| l.split(' ').next() == Some(name)).unwrap_or_else(|| panic!("no vector {name}"));
    line.split_once(' ').unwrap().1.trim().to_string()
}

pub fn vector_bytes(name: &str) -> Vec<u8> {
    data_encoding::HEXLOWER.decode(vector_text(name).as_bytes()).unwrap()
}

/// An ANNOUNCE body for sound that is encrypted with the key of the vectors.
pub fn encrypted_sdp() -> String {
    format!(
        "{ALAC_SDP}a=rsaaeskey:{}\r\na=aesiv:{}\r\n",
        data_encoding::BASE64_NOPAD.encode(&vector_bytes("oaep_packed")),
        data_encoding::BASE64_NOPAD.encode(&vector_bytes("aes_iv"))
    )
}

/// What a sender does to a packet of sound: whole blocks of 16 bytes are AES-128-CBC, the tail is left as it is.
pub fn encrypt_sound(payload: &[u8]) -> Vec<u8> {
    let (key, iv) = (vector_bytes("oaep_key"), vector_bytes("aes_iv"));
    let whole = payload.len() & !15;
    let mut out = payload.to_vec();
    let encrypted = cbc::Encryptor::<Aes128>::new_from_slices(&key, &iv).unwrap().encrypt_padded_vec::<NoPadding>(&payload[..whole]);
    out[..whole].copy_from_slice(&encrypted);
    out
}

#[derive(Debug, Clone)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

pub fn ts_of(seq: u16) -> u32 {
    u32::from(seq) * FRAMES
}

/// The samples (left, right in turn) that packet `seq` carries: a pattern that differs from packet to packet and sample to sample.
pub fn pcm_of(seq: u16) -> Vec<i16> {
    let mut out = Vec::with_capacity(FRAMES as usize * 2);
    for i in 0..FRAMES as i32 {
        let l = ((i32::from(seq) * 977 + i * 31) % 20000 - 10000) as i16;
        out.push(l);
        out.push(-(l / 2) - 1);
    }
    out
}

pub fn pcm_bytes(samples: &[i16]) -> Vec<u8> {
    samples.iter().flat_map(|s| s.to_le_bytes()).collect()
}

struct Bits {
    out: Vec<u8>,
    n: usize,
}

impl Bits {
    fn put(&mut self, value: u32, count: u32) {
        for i in (0..count).rev() {
            if self.n % 8 == 0 {
                self.out.push(0);
            }
            if (value >> i) & 1 == 1 {
                if let Some(last) = self.out.last_mut() {
                    *last |= 0x80 >> (self.n % 8);
                }
            }
            self.n += 1;
        }
    }
}

/// A stereo ALAC packet of 352 frames, not compressed.
pub fn alac_payload(samples: &[i16]) -> Vec<u8> {
    let mut b = Bits { out: Vec::new(), n: 0 };
    b.put(1, 3);
    b.put(0, 4);
    b.put(0, 12);
    b.put(0, 1);
    b.put(0, 2);
    b.put(1, 1);
    for s in samples {
        b.put(u32::from(*s as u16), 16);
    }
    b.put(7, 3);
    b.out
}

pub fn datagram(seq: u16, ts: u32, payload: &[u8]) -> Vec<u8> {
    let mut d = vec![0x80, 0x60];
    d.extend_from_slice(&seq.to_be_bytes());
    d.extend_from_slice(&ts.to_be_bytes());
    d.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
    d.extend_from_slice(payload);
    d
}

pub struct Sender {
    pub tcp: TcpStream,
    rbuf: Vec<u8>,
    cseq: u32,
    pub sound: UdpSocket,
    pub control: Arc<UdpSocket>,
    pub timing: UdpSocket,
    pub server_ip: std::net::IpAddr,
    pub sound_to: Option<SocketAddr>,
    pub control_to: Option<SocketAddr>,
    pub sent: Arc<Mutex<HashMap<u16, Vec<u8>>>>,
    pub silent: Arc<Mutex<HashSet<u16>>>,
    pub requests: Arc<Mutex<Vec<(u16, u16)>>>,
    /// Encrypt the sound it sends, as an ANNOUNCE with `encrypted_sdp()` promises.
    pub encrypt: bool,
    responder: Option<JoinHandle<()>>,
}

impl Drop for Sender {
    fn drop(&mut self) {
        if let Some(r) = self.responder.take() {
            r.abort();
        }
    }
}

impl Sender {
    pub async fn connect(addr: SocketAddr) -> Result<Sender> {
        let tcp = TcpStream::connect(addr).await?;
        let sound = UdpSocket::bind("127.0.0.1:0").await?;
        let control = Arc::new(UdpSocket::bind("127.0.0.1:0").await?);
        let timing = UdpSocket::bind("127.0.0.1:0").await?;
        Ok(Sender {
            tcp,
            rbuf: Vec::new(),
            cseq: 0,
            sound,
            control,
            timing,
            server_ip: addr.ip(),
            sound_to: None,
            control_to: None,
            sent: Arc::default(),
            silent: Arc::default(),
            requests: Arc::default(),
            encrypt: false,
            responder: None,
        })
    }

    /// Reads one RTSP answer.
    pub async fn read_reply(&mut self) -> Result<Reply> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(end) = self.rbuf.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4) {
                let head = String::from_utf8_lossy(&self.rbuf[..end]).to_string();
                let mut lines = head.split("\r\n");
                let status = lines.next().and_then(|l| l.split(' ').nth(1)).and_then(|c| c.parse().ok()).ok_or_else(|| anyhow!("bad status line"))?;
                let headers: Vec<(String, String)> =
                    lines.filter_map(|l| l.split_once(':')).map(|(n, v)| (n.trim().to_string(), v.trim().to_string())).collect();
                let length: usize = headers
                    .iter()
                    .find(|(n, _)| n.eq_ignore_ascii_case("content-length"))
                    .and_then(|(_, v)| v.parse().ok())
                    .unwrap_or(0);
                if self.rbuf.len() >= end + length {
                    let body = self.rbuf[end..end + length].to_vec();
                    self.rbuf.drain(..end + length);
                    return Ok(Reply { status, headers, body });
                }
            }
            let mut chunk = [0u8; 4096];
            let n = tokio::time::timeout_at(deadline, self.tcp.read(&mut chunk)).await.map_err(|_| anyhow!("no answer"))??;
            if n == 0 {
                bail!("connection closed");
            }
            self.rbuf.extend_from_slice(&chunk[..n]);
        }
    }

    /// Sends a request and reads the answer.
    pub async fn request(&mut self, method: &str, headers: &[(&str, &str)], body: &[u8]) -> Result<Reply> {
        self.cseq += 1;
        let mut head = format!("{method} rtsp://127.0.0.1/1 RTSP/1.0\r\nCSeq: {}\r\n", self.cseq);
        for (n, v) in headers {
            head.push_str(&format!("{n}: {v}\r\n"));
        }
        if !body.is_empty() {
            head.push_str(&format!("Content-Length: {}\r\n", body.len()));
        }
        head.push_str("\r\n");
        let mut bytes = head.into_bytes();
        bytes.extend_from_slice(body);
        self.tcp.write_all(&bytes).await?;
        let reply = self.read_reply().await?;
        let expected = self.cseq.to_string();
        if reply.header("CSeq") != Some(expected.as_str()) {
            bail!("CSeq of the answer is {:?}, expected {expected}", reply.header("CSeq"));
        }
        Ok(reply)
    }

    pub async fn announce(&mut self, name: &str, sdp: &str) -> Result<Reply> {
        self.request("ANNOUNCE", &[("Content-Type", "application/sdp"), ("X-Apple-Client-Name", name)], sdp.as_bytes()).await
    }

    pub async fn setup(&mut self) -> Result<Reply> {
        let transport = format!(
            "RTP/AVP/UDP;unicast;interleaved=0-1;mode=record;control_port={};timing_port={}",
            self.control.local_addr()?.port(),
            self.timing.local_addr()?.port()
        );
        let reply = self.request("SETUP", &[("Transport", &transport)], b"").await?;
        if reply.status == 200 {
            let t = reply.header("Transport").unwrap_or("").to_string();
            let find = |key: &str| t.split(';').find_map(|p| p.strip_prefix(key)).and_then(|v| v.parse::<u16>().ok());
            self.sound_to = find("server_port=").map(|p| SocketAddr::new(self.server_ip, p));
            self.control_to = find("control_port=").map(|p| SocketAddr::new(self.server_ip, p));
            self.start_responder();
        }
        Ok(reply)
    }

    pub async fn record(&mut self) -> Result<Reply> {
        self.request("RECORD", &[("Range", "npt=0-"), ("RTP-Info", "seq=0;rtptime=0")], b"").await
    }

    /// OPTIONS, ANNOUNCE (ALAC), SETUP and RECORD, each of which must answer 200.
    pub async fn start(&mut self, name: &str) -> Result<()> {
        let options = self.request("OPTIONS", &[("Apple-Challenge", "AAAAAAAAAAAAAAAAAAAAAA")], b"").await?;
        if options.status != 200 {
            bail!("OPTIONS: {}", options.status);
        }
        for (what, reply) in [("ANNOUNCE", self.announce(name, ALAC_SDP).await?), ("SETUP", self.setup().await?), ("RECORD", self.record().await?)] {
            if reply.status != 200 {
                bail!("{what}: {}", reply.status);
            }
        }
        Ok(())
    }

    /// The same as `start`, with the encrypted kind of sound.
    pub async fn start_encrypted(&mut self, name: &str) -> Result<()> {
        self.encrypt = true;
        let options = self.request("OPTIONS", &[("Apple-Challenge", "AAAAAAAAAAAAAAAAAAAAAA")], b"").await?;
        if options.status != 200 {
            bail!("OPTIONS: {}", options.status);
        }
        for (what, reply) in [("ANNOUNCE", self.announce(name, &encrypted_sdp()).await?), ("SETUP", self.setup().await?), ("RECORD", self.record().await?)] {
            if reply.status != 200 {
                bail!("{what}: {}", reply.status);
            }
        }
        Ok(())
    }

    fn start_responder(&mut self) {
        let (control, sent, silent, requests) = (self.control.clone(), self.sent.clone(), self.silent.clone(), self.requests.clone());
        self.responder = Some(tokio::spawn(async move {
            let mut buf = [0u8; 2048];
            let mut own: u16 = 0;
            while let Ok((n, from)) = control.recv_from(&mut buf).await {
                if n != 8 || buf[1] & 0x7f != 0x55 {
                    continue;
                }
                let first = u16::from_be_bytes([buf[4], buf[5]]);
                let count = u16::from_be_bytes([buf[6], buf[7]]);
                requests.lock().unwrap().push((first, count));
                for i in 0..count.min(64) {
                    let seq = first.wrapping_add(i);
                    if silent.lock().unwrap().contains(&seq) {
                        continue;
                    }
                    let original = sent.lock().unwrap().get(&seq).cloned();
                    if let Some(original) = original {
                        own = own.wrapping_add(1);
                        let mut d = vec![0x80, 0xD6];
                        d.extend_from_slice(&own.to_be_bytes());
                        d.extend_from_slice(&original);
                        let _ = control.send_to(&d, from).await;
                    }
                }
            }
        }));
    }

    /// Keeps the packet and sends it, or only keeps it (`hold`) so a resend request can still be answered.
    pub async fn send_audio(&mut self, seq: u16, hold: bool) -> Result<()> {
        let payload = alac_payload(&pcm_of(seq));
        let d = datagram(seq, ts_of(seq), &if self.encrypt { encrypt_sound(&payload) } else { payload });
        self.sent.lock().unwrap().insert(seq, d.clone());
        if !hold {
            self.send_sound(&d).await?;
        }
        Ok(())
    }

    pub async fn send_sound(&self, d: &[u8]) -> Result<()> {
        self.sound.send_to(d, self.sound_to.ok_or_else(|| anyhow!("no SETUP"))?).await?;
        Ok(())
    }

    pub async fn send_control(&self, d: &[u8]) -> Result<()> {
        self.control.send_to(d, self.control_to.ok_or_else(|| anyhow!("no SETUP"))?).await?;
        Ok(())
    }

    /// A sync packet that says `now_playing` is the sample the sender is at now.
    pub async fn send_sync(&self, now_playing: u32, first: bool) -> Result<()> {
        let mut d = vec![if first { 0x90 } else { 0x80 }, 0xD4, 0, 7];
        d.extend_from_slice(&now_playing.to_be_bytes());
        d.extend_from_slice(&[0; 8]);
        d.extend_from_slice(&now_playing.wrapping_add(FRAMES).to_be_bytes());
        self.send_control(&d).await
    }

    /// The `now_playing` of a sync for a sender whose sample `ts0` should be heard `latency_ms` from now, `elapsed` after that moment.
    pub fn now_playing(ts0: u32, latency_ms: u32, elapsed: Duration) -> u32 {
        let latency = latency_ms * 44100 / 1000;
        let passed = (elapsed.as_secs_f64() * 44100.0) as u32;
        ts0.wrapping_add(AUDIO_LATENCY).wrapping_sub(latency).wrapping_add(passed)
    }

    /// Plays packets `first..first+count` in real time (one every 352 samples), with a sync every 250 ms. Packets in `hold` are kept
    /// but not sent. Returns the moment of the first sync.
    pub async fn play(&mut self, first: u16, count: u16, latency_ms: u32, hold: &[u16]) -> Result<Instant> {
        let t0 = Instant::now();
        let ts0 = ts_of(first);
        let mut next_sync = t0;
        self.send_sync(Self::now_playing(ts0, latency_ms, Duration::ZERO), true).await?;
        for k in 0..count {
            let at = t0 + Duration::from_secs_f64(f64::from(k) * f64::from(FRAMES) / 44100.0);
            tokio::time::sleep_until(at).await;
            if Instant::now() >= next_sync + Duration::from_millis(250) {
                next_sync = Instant::now();
                self.send_sync(Self::now_playing(ts0, latency_ms, t0.elapsed()), false).await?;
            }
            let seq = first.wrapping_add(k);
            self.send_audio(seq, hold.contains(&seq)).await?;
        }
        Ok(t0)
    }

    pub async fn flush(&mut self, seq: u16) -> Result<Reply> {
        let info = format!("seq={seq};rtptime={}", ts_of(seq));
        self.request("FLUSH", &[("RTP-Info", &info)], b"").await
    }

    pub async fn set_volume(&mut self, db: f32) -> Result<Reply> {
        self.request("SET_PARAMETER", &[("Content-Type", "text/parameters")], format!("volume: {db:.6}\r\n").as_bytes()).await
    }

    pub async fn get_volume(&mut self) -> Result<Reply> {
        self.request("GET_PARAMETER", &[("Content-Type", "text/parameters")], b"volume\r\n").await
    }

    pub async fn set_track(&mut self, title: &str, artist: &str, album: &str) -> Result<Reply> {
        let item = |code: &[u8; 4], data: &str| {
            let mut v = code.to_vec();
            v.extend_from_slice(&(data.len() as u32).to_be_bytes());
            v.extend_from_slice(data.as_bytes());
            v
        };
        let inner = [item(b"minm", title), item(b"asar", artist), item(b"asal", album)].concat();
        let mut body = b"mlit".to_vec();
        body.extend_from_slice(&(inner.len() as u32).to_be_bytes());
        body.extend_from_slice(&inner);
        self.request("SET_PARAMETER", &[("Content-Type", "application/x-dmap-tagged")], &body).await
    }

    pub async fn teardown(&mut self) -> Result<Reply> {
        self.request("TEARDOWN", &[], b"").await
    }

    /// True when the other side closes the connection within `within`.
    pub async fn closed_within(&mut self, within: Duration) -> bool {
        let mut chunk = [0u8; 1024];
        let deadline = Instant::now() + within;
        loop {
            match tokio::time::timeout_at(deadline, self.tcp.read(&mut chunk)).await {
                Err(_) => return false,
                Ok(Ok(0)) | Ok(Err(_)) => return true,
                Ok(Ok(_)) => {}
            }
        }
    }
}
