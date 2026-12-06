//! Receiving and sending files over one Quick Share connection, from the connection request to the last piece of the last file.
//!
//! Only the mode "Everyone": the checks that tie a transfer to the contacts of someone's account are answered the way a device
//! without that account answers them.

use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::future::BoxFuture;
use ring::rand::{SecureRandom, SystemRandom};
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncRead, AsyncSeekExt, AsyncWrite, AsyncWriteExt};

use super::crypto::{Agreed, Channel, Client, Server};
use super::link::{CHUNK, Inbound, Link, connection_response, is_accepting, is_type, paired_key_encryption, paired_key_result, random_i64, sharing_frame};
use super::proto::{
    connections::{ConnectionRequestFrame, OfflineFrame, V1Frame as OfflineV1, connection_request_frame::Medium, offline_frame, v1_frame::FrameType as OfflineType},
    sharing::{self, file_metadata::Type as FileKind, text_metadata::Type as TextType, v1_frame::FrameType as SharingType},
};
use crate::{Error, Result};

fn bad(what: &str) -> Error {
    Error::protocol(format!("quick share: {what}"))
}

// ---- Who is on the other side -----------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceKind {
    Unknown = 0,
    Phone = 1,
    Tablet = 2,
    Laptop = 3,
}

impl DeviceKind {
    fn from_bits(bits: u8) -> DeviceKind {
        match bits {
            1 => DeviceKind::Phone,
            2 => DeviceKind::Tablet,
            3 => DeviceKind::Laptop,
            _ => DeviceKind::Unknown,
        }
    }
}

/// What a device says about itself while it can be found, and in the connection request: one byte (version, whether it is hidden,
/// what kind of device), sixteen bytes that identify it, and its name with the length in front.
pub fn encode_endpoint_info(name: &str, kind: DeviceKind) -> Vec<u8> {
    let name = name.as_bytes();
    let name = &name[..name.len().min(200)];
    let mut out = Vec::with_capacity(18 + name.len());
    out.push((kind as u8) << 1);
    let mut identity = [0u8; 16];
    SystemRandom::new().fill(&mut identity).expect("the system has randomness");
    out.extend_from_slice(&identity);
    out.push(name.len() as u8);
    out.extend_from_slice(name);
    out
}

pub fn parse_endpoint_info(bytes: &[u8]) -> Option<(String, DeviceKind)> {
    let first = *bytes.first()?;
    let kind = DeviceKind::from_bits((first >> 1) & 0b111);
    let hidden = first & 0b1_0000 != 0;
    if hidden {
        return Some((String::new(), kind));
    }
    let length = *bytes.get(17)? as usize;
    let name = bytes.get(18..18 + length)?;
    Some((String::from_utf8_lossy(name).into_owned(), kind))
}

// ---- Receiving --------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Offered {
    pub payload_id: i64,
    pub name: String,
    pub mime: String,
    pub size: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextKind {
    Text,
    Url,
    Address,
    Phone,
}

impl TextKind {
    fn from_wire(kind: Option<i32>) -> TextKind {
        match kind.and_then(|k| TextType::try_from(k).ok()) {
            Some(TextType::Url) => TextKind::Url,
            Some(TextType::Address) => TextKind::Address,
            Some(TextType::PhoneNumber) => TextKind::Phone,
            _ => TextKind::Text,
        }
    }

    fn to_wire(self) -> i32 {
        (match self {
            TextKind::Text => TextType::Text,
            TextKind::Url => TextType::Url,
            TextKind::Address => TextType::Address,
            TextKind::Phone => TextType::PhoneNumber,
        }) as i32
    }

    /// What kind of text this is, by looking at it: a link when it is one address and nothing else.
    pub fn guess(text: &str) -> TextKind {
        let trimmed = text.trim();
        if (trimmed.starts_with("http://") || trimmed.starts_with("https://")) && !trimmed.contains(char::is_whitespace) {
            TextKind::Url
        } else {
            TextKind::Text
        }
    }
}

/// Text that was announced and is still to come.
#[derive(Clone, Debug)]
pub struct IncomingText {
    pub payload_id: i64,
    /// What the sender says it is: the start of the text, or the whole link.
    pub title: String,
    pub kind: TextKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceivedText {
    pub kind: TextKind,
    pub text: String,
}

/// Everything that came in over one connection.
#[derive(Clone, Debug, Default)]
pub struct Received {
    pub files: Vec<PathBuf>,
    pub texts: Vec<ReceivedText>,
}

#[derive(Clone, Debug)]
pub struct Introduction {
    pub sender: String,
    /// Four digits that are on the screen of the sender too.
    pub pin: String,
    pub files: Vec<Offered>,
    /// Text that was sent along, such as a link.
    pub texts: Vec<IncomingText>,
}

pub trait Receiving: Send {
    /// Asks the person. `Some(folder)` accepts and says where the files go, `None` refuses.
    fn introduced<'a>(&'a mut self, introduction: &'a Introduction) -> BoxFuture<'a, Option<PathBuf>>;
    fn progress(&mut self, _file: &Offered, _received: u64) {}
}

/// How long a sender may take from connecting to saying what it wants to send.
pub(crate) const GREETING_WITHIN: Duration = Duration::from_secs(15);

/// How long nothing at all may come from the other side once a transfer is under way. A sender announces a keep alive every 10
/// seconds and a timeout of 30 in its request to connect, so this is three missed keep alives: a phone that walked out of range
/// sends no end of the connection, and without this its transfer would hold a place for ever.
pub(crate) const IDLE_LIMIT: Duration = Duration::from_secs(30);

/// How long nothing may come while the person on the other side decides. A receiver of Google sends keep alives all through, and
/// this one does while it asks, but not every program that takes Quick Share does: one that is silent while its person reads the
/// question must not be given up on after half a minute. Past this it is no longer someone deciding.
pub(crate) const ANSWER_LIMIT: Duration = Duration::from_secs(150);

/// Waits for the other side, but not longer than [`IDLE_LIMIT`]. Every frame that comes starts the wait again, as one wait per call.
async fn within<T>(wait: impl std::future::Future<Output = Result<T>>) -> Result<T> {
    within_limit(IDLE_LIMIT, wait).await
}

async fn within_limit<T>(limit: Duration, wait: impl std::future::Future<Output = Result<T>>) -> Result<T> {
    tokio::time::timeout(limit, wait).await.map_err(|_| bad("nothing came from the other side in time"))?
}

/// Like `Link::next_sharing`, with the time limit for each frame: the keep alives that come while the other side waits for a person
/// keep it going.
async fn next_sharing_within<S>(link: &mut Link<S>, limit: Duration) -> Result<sharing::Frame>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    loop {
        match within_limit(limit, link.next()).await? {
            Inbound::Sharing(frame) => return Ok(frame),
            Inbound::KeepAlive { wants_answer: true } => link.send_keep_alive(true).await?,
            Inbound::Disconnected => return Err(Error::NotConnected),
            _ => {}
        }
    }
}

/// The most files and texts in all that one introduction may announce. Someone who sends 300 photos in one go is real; a card with
/// more than a couple of thousand lines is not something a person reads, and each line costs an object in the app.
pub(crate) const MAX_ANNOUNCED: usize = 2000;

/// The longest name of a file that is kept, in bytes. Most file systems stop at 255 for a whole name, and " (9999)" or a number is
/// added to it; the cleaner of the core cuts at characters, which for text in other scripts is up to four times as many bytes.
const MAX_FILE_NAME_BYTES: usize = 200;

/// A file name from the other side, the way the rest of the core treats a name from another device (`folders::safe_part`): no
/// folders, no control characters, nothing hidden, nothing Windows keeps for a device. Also what the person is asked about, so the
/// question and the saved file agree.
fn clean_file_name(wanted: &str) -> String {
    let base = Path::new(wanted).file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let mut name = crate::folders::safe_part(base);
    while name.len() > MAX_FILE_NAME_BYTES {
        name.pop();
    }
    name
}

/// The names a file may get in a folder, safe to write there, in the order they are tried: `a.txt`, `a (1).txt`, ...
fn candidates(folder: &Path, wanted: &str) -> impl Iterator<Item = PathBuf> {
    let base = clean_file_name(wanted);
    let (stem, extension) = match base.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem.to_string(), format!(".{extension}")),
        _ => (base.clone(), String::new()),
    };
    let folder = folder.to_path_buf();
    std::iter::once(folder.join(&base)).chain((1..10_000).map(move |n| folder.join(format!("{stem} ({n}){extension}"))))
}

/// A name that is safe to write in a folder and not taken yet.
#[cfg(test)]
fn free_name(folder: &Path, wanted: &str) -> PathBuf {
    let mut all = candidates(folder, wanted);
    let first = all.next().unwrap_or_else(|| folder.join("file"));
    if !first.exists() {
        return first;
    }
    all.find(|p| !p.exists()).unwrap_or(first)
}

/// Takes a free name by creating it empty, so nobody else can take it in between; the whole file is then renamed over it.
fn claim_name(folder: &Path, wanted: &str) -> std::io::Result<PathBuf> {
    for candidate in candidates(folder, wanted) {
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(_) => return Ok(candidate),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "no free name left"))
}

/// Takes one transfer in over a connection that was just accepted. Gives the files that were saved.
pub async fn receive<S>(stream: S, events: &mut dyn Receiving) -> Result<Received>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut link = Link::new(stream);

    // Anyone on the network can connect, so a greeting that never ends must not hold a connection forever.
    let (sender_info, agreed, introduction) = tokio::time::timeout(GREETING_WITHIN, async {
        // The request, then the key exchange, then both sides say they accept the connection.
        let request = link.recv_offline_plain().await?;
        let sender_info = request.connection_request.and_then(|r| r.endpoint_info).and_then(|info| parse_endpoint_info(&info));
        let first = link.read_raw().await?;
        let (server, answer) = Server::start(&first)?;
        link.write_raw(&answer).await?;
        let last = link.read_raw().await?;
        let agreed: Agreed = server.finish(&last)?;
        link.send_plain(&connection_response(true)).await?;
        link.encrypt_with(Channel::new(&agreed.next_secret, false));
        let theirs = link.recv_offline().await?;
        if !is_accepting(&theirs) {
            return Err(bad("the sender does not go on"));
        }

        // The exchange that stands in for the check of certificates.
        let mut got_encryption = false;
        let mut got_result = false;
        let introduction = loop {
            let frame = link.next_sharing().await?;
            if is_type(&frame, SharingType::PairedKeyEncryption) {
                got_encryption = true;
                link.send_sharing(&paired_key_encryption()).await?;
            } else if is_type(&frame, SharingType::PairedKeyResult) {
                got_result = true;
                link.send_sharing(&paired_key_result()).await?;
            } else if is_type(&frame, SharingType::Introduction) {
                let _ = (got_encryption, got_result);
                let introduction = frame.v1.and_then(|v1| v1.introduction).ok_or_else(|| bad("an introduction is empty"))?;
                // Before the person sees it and before the list goes over to the app, which makes an object for each.
                if introduction.file_metadata.len() + introduction.text_metadata.len() > MAX_ANNOUNCED {
                    return Err(bad("an introduction announces too many files"));
                }
                break introduction;
            }
        };
        Ok::<_, Error>((sender_info, agreed, introduction))
    })
    .await
    .map_err(|_| bad("the greeting took too long"))??;

    let (sender, _) = sender_info.unwrap_or_else(|| (String::new(), DeviceKind::Unknown));
    // It is on the screen of the person in the question, so it gets what the core gives every name from another device.
    let sender = crate::circle::clean_device_name(&sender);
    let offered: Vec<Offered> = introduction
        .file_metadata
        .iter()
        .map(|f| Offered {
            payload_id: f.payload_id.unwrap_or(0),
            name: clean_file_name(f.name.as_deref().unwrap_or_default()),
            mime: f.mime_type.clone().unwrap_or_default(),
            size: f.size.unwrap_or(0).max(0) as u64,
        })
        .collect();
    let texts: Vec<IncomingText> = introduction
        .text_metadata
        .iter()
        .map(|t| IncomingText { payload_id: t.payload_id.unwrap_or(0), title: crate::circle::clean_device_name(t.text_title.as_deref().unwrap_or_default()), kind: TextKind::from_wire(t.r#type) })
        .collect();
    let intro = Introduction { sender, pin: agreed.pin(), files: offered.clone(), texts: texts.clone() };

    // The person decides while the connection is kept alive.
    let folder = {
        let mut ticker = tokio::time::interval(Duration::from_secs(8));
        let mut deciding = events.introduced(&intro);
        loop {
            tokio::select! {
                choice = &mut deciding => break choice,
                _ = ticker.tick() => link.send_keep_alive(false).await?,
            }
        }
    };
    let Some(folder) = folder else {
        link.send_sharing(&answer_frame(sharing::connection_response_frame::Status::Reject)).await?;
        link.disconnect().await;
        return Ok(Received::default());
    };
    link.expect_text(texts.iter().map(|t| t.payload_id));
    link.send_sharing(&answer_frame(sharing::connection_response_frame::Status::Accept)).await?;

    // The files. Each is written under a temporary name and only takes its own when it is whole, so a transfer that
    // stops halfway leaves nothing that looks like a file. A file is opened when its first bytes come and closed at its last,
    // so a transfer of hundreds of photos does not run into the limit on open files.
    struct Open {
        /// Only while pieces of it are still coming.
        file: Option<File>,
        /// Set when the first bytes came.
        part: Option<PathBuf>,
        offered: Offered,
        written: u64,
        done: bool,
    }
    let mut open: Vec<Open> = offered.iter().map(|offered| Open { file: None, part: None, offered: offered.clone(), written: 0, done: offered.size == 0 }).collect();
    let mut got_texts: Vec<ReceivedText> = Vec::new();
    let taken = async {
        while open.iter().any(|f| !f.done) || got_texts.len() < texts.len() {
            match within(link.next()).await? {
                Inbound::Text { id, data } => {
                    let kind = texts.iter().find(|t| t.payload_id == id).map(|t| t.kind).unwrap_or(TextKind::Text);
                    got_texts.push(ReceivedText { kind, text: String::from_utf8_lossy(&data).into_owned() });
                }
                Inbound::File { id, offset, data, last } => {
                    let Some(target) = open.iter_mut().find(|f| f.offered.payload_id == id) else { continue };
                    if offset as u64 != target.written {
                        return Err(bad("a piece of a file came out of order"));
                    }
                    if target.written + data.len() as u64 > target.offered.size {
                        return Err(bad("more came than the sender announced"));
                    }
                    if target.part.is_none() && target.offered.size > 0 {
                        // The name of the part is a number and not the name of the file: a long name would not fit with the rest.
                        let part = folder.join(format!(".tandem-{:x}.part", random_i64()));
                        // Set before the open, so a part that was made is also removed when something goes wrong right after.
                        target.part = Some(part.clone());
                        target.file = Some(tokio::fs::OpenOptions::new().write(true).create_new(true).open(&part).await?);
                    }
                    if let Some(file) = target.file.as_mut() {
                        file.write_all(&data).await?;
                    }
                    target.written += data.len() as u64;
                    events.progress(&target.offered, target.written);
                    if last {
                        if target.written != target.offered.size {
                            return Err(bad("less came than the sender announced"));
                        }
                        if let Some(mut file) = target.file.take() {
                            file.flush().await?;
                            file.sync_all().await?;
                        }
                        target.done = true;
                    }
                }
                Inbound::KeepAlive { wants_answer } => {
                    if wants_answer {
                        link.send_keep_alive(true).await?;
                    }
                }
                Inbound::Sharing(frame) if is_type(&frame, SharingType::Cancel) => return Err(bad("the sender cancelled")),
                Inbound::Disconnected => return Err(Error::NotConnected),
                _ => {}
            }
        }
        let mut saved = Vec::new();
        for file in &mut open {
            // The name is claimed now, not at the start, and claimed by creating it, so two transfers of the same name that end
            // together never take the same one.
            let (folder, name) = (folder.clone(), file.offered.name.clone());
            let path = tokio::task::spawn_blocking(move || claim_name(&folder, &name)).await.map_err(|e| Error::transfer(e))??;
            // A file without bytes has no part: the claimed name is the empty file.
            if let Some(part) = file.part.take() {
                if let Err(e) = tokio::fs::rename(&part, &path).await {
                    file.part = Some(part);
                    let _ = tokio::fs::remove_file(&path).await;
                    return Err(e.into());
                }
            }
            saved.push(path);
        }
        Ok(saved)
    }
    .await;
    let saved = match taken {
        Ok(saved) => saved,
        Err(e) => {
            // A file that is still open cannot be removed on Windows.
            open.iter_mut().for_each(|f| f.file = None);
            for part in open.iter().filter_map(|f| f.part.as_ref()) {
                let _ = tokio::fs::remove_file(part).await;
            }
            return Err(e);
        }
    };
    link.disconnect().await;
    Ok(Received { files: saved, texts: got_texts })
}

fn answer_frame(status: sharing::connection_response_frame::Status) -> sharing::Frame {
    sharing_frame(SharingType::Response, |v1| {
        v1.connection_response = Some(sharing::ConnectionResponseFrame { status: Some(status as i32), ..Default::default() });
    })
}

// ---- Sending ----------------------------------------------------------------------------------------------------------------

/// A piece of text to send: a link, a note.
#[derive(Clone, Debug)]
pub struct OutgoingText {
    pub kind: TextKind,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct Outgoing {
    pub path: PathBuf,
    pub name: String,
    pub mime: String,
    pub size: u64,
}

pub trait Sending: Send {
    /// The four digits to compare with the screen of the receiver.
    fn pin(&mut self, _pin: &str) {}
    fn progress(&mut self, _sent: u64, _total: u64) {}
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Sent,
    /// The person on the other side said no, or there was no room.
    Refused,
}

fn file_kind(mime: &str) -> FileKind {
    match mime.split('/').next().unwrap_or("") {
        "image" => FileKind::Image,
        "video" => FileKind::Video,
        "audio" => FileKind::Audio,
        _ => FileKind::Unknown,
    }
}

/// Sends files over a connection that was just made. `own_name` is what the other side shows.
pub async fn send<S>(stream: S, own_name: &str, own_kind: DeviceKind, files: &[Outgoing], texts: &[OutgoingText], events: &mut dyn Sending) -> Result<Outcome>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut link = Link::new(stream);

    let mut endpoint = [0u8; 4];
    SystemRandom::new().fill(&mut endpoint).expect("the system has randomness");
    let endpoint_id: String = endpoint.iter().map(|b| (b'a' + b % 26) as char).collect();
    let info = encode_endpoint_info(own_name, own_kind);
    link.send_plain(&OfflineFrame {
        version: Some(offline_frame::Version::V1 as i32),
        v1: Some(OfflineV1 {
            r#type: Some(OfflineType::ConnectionRequest as i32),
            connection_request: Some(ConnectionRequestFrame {
                endpoint_id: Some(endpoint_id),
                endpoint_name: Some(own_name.to_string()),
                endpoint_info: Some(info),
                mediums: vec![Medium::WifiLan as i32],
                nonce: Some(random_i64() as i32),
                keep_alive_interval_millis: Some(10_000),
                keep_alive_timeout_millis: Some(30_000),
                ..Default::default()
            }),
            ..Default::default()
        }),
    })
    .await?;

    let (client, first) = Client::start()?;
    link.write_raw(&first).await?;
    let answer = within(link.read_raw()).await?;
    let (last, agreed) = client.finish(&answer)?;
    link.write_raw(&last).await?;
    link.send_plain(&connection_response(true)).await?;
    link.encrypt_with(Channel::new(&agreed.next_secret, true));
    let theirs = within(link.recv_offline()).await?;
    if !is_accepting(&theirs) {
        return Err(bad("the receiver does not go on"));
    }
    events.pin(&agreed.pin());

    link.send_sharing(&paired_key_encryption()).await?;
    link.send_sharing(&paired_key_result()).await?;
    // The receiver answers both; what it says does not matter here.
    let mut answers = 0;
    while answers < 2 {
        let frame = next_sharing_within(&mut link, IDLE_LIMIT).await?;
        if is_type(&frame, SharingType::PairedKeyEncryption) || is_type(&frame, SharingType::PairedKeyResult) {
            answers += 1;
        }
    }

    let ids: Vec<i64> = files.iter().map(|_| random_i64()).collect();
    let text_ids: Vec<i64> = texts.iter().map(|_| random_i64()).collect();
    link.send_sharing(&sharing_frame(SharingType::Introduction, |v1| {
        v1.introduction = Some(sharing::IntroductionFrame {
            file_metadata: files
                .iter()
                .zip(&ids)
                .map(|(f, id)| sharing::FileMetadata {
                    name: Some(f.name.clone()),
                    r#type: Some(file_kind(&f.mime) as i32),
                    payload_id: Some(*id),
                    size: Some(f.size as i64),
                    mime_type: Some(f.mime.clone()),
                    id: Some(*id),
                    ..Default::default()
                })
                .collect(),
            text_metadata: texts
                .iter()
                .zip(&text_ids)
                .map(|(t, id)| sharing::TextMetadata {
                    text_title: Some(t.text.chars().take(80).collect()),
                    r#type: Some(t.kind.to_wire()),
                    payload_id: Some(*id),
                    size: Some(t.text.len() as i64),
                    id: Some(*id),
                    is_sensitive_text: None,
                })
                .collect(),
            ..Default::default()
        });
    }))
    .await?;

    // The person on the other side decides.
    let response = loop {
        let frame = next_sharing_within(&mut link, ANSWER_LIMIT).await?;
        if is_type(&frame, SharingType::Response) {
            break frame.v1.and_then(|v1| v1.connection_response).and_then(|r| r.status);
        }
    };
    if response != Some(sharing::connection_response_frame::Status::Accept as i32) {
        link.disconnect().await;
        return Ok(Outcome::Refused);
    }

    for (text, id) in texts.iter().zip(&text_ids) {
        link.send_bytes(*id, text.text.clone().into_bytes()).await?;
    }
    let total: u64 = files.iter().map(|f| f.size).sum();
    let mut sent = 0u64;
    for (file, id) in files.iter().zip(&ids) {
        let mut source = File::open(&file.path).await?;
        source.seek(std::io::SeekFrom::Start(0)).await?;
        let mut offset = 0i64;
        let mut buffer = vec![0u8; CHUNK];
        loop {
            let n = source.read(&mut buffer).await?;
            if n == 0 {
                break;
            }
            link.send_file_piece(*id, &file.name, file.size as i64, offset, buffer[..n].to_vec(), false).await?;
            offset += n as i64;
            sent += n as u64;
            events.progress(sent, total);
        }
        link.send_file_piece(*id, &file.name, file.size as i64, offset, Vec::new(), true).await?;
    }
    link.send_keep_alive(false).await?;
    // Give the receiver the time to take the last piece in before the connection goes.
    let _ = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match link.next().await {
                Ok(Inbound::Disconnected) | Err(_) => break,
                Ok(_) => {}
            }
        }
    })
    .await;
    link.disconnect().await;
    Ok(Outcome::Sent)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Saves {
        folder: Option<PathBuf>,
        seen: Option<Introduction>,
    }

    impl Receiving for Saves {
        fn introduced<'a>(&'a mut self, introduction: &'a Introduction) -> BoxFuture<'a, Option<PathBuf>> {
            self.seen = Some(introduction.clone());
            let folder = self.folder.clone();
            Box::pin(async move { folder })
        }
    }

    #[derive(Default)]
    struct Watches {
        pin: String,
        last: u64,
    }

    impl Sending for Watches {
        fn pin(&mut self, pin: &str) {
            self.pin = pin.to_string();
        }
        fn progress(&mut self, sent: u64, _total: u64) {
            self.last = sent;
        }
    }

    fn pattern(length: usize, seed: u8) -> Vec<u8> {
        (0..length).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect()
    }

    #[tokio::test]
    async fn files_go_from_a_sender_to_a_receiver_intact() {
        let from = tempfile::tempdir().unwrap();
        let to = tempfile::tempdir().unwrap();
        let (a, b) = (pattern(300_000, 1), pattern(10, 2));
        std::fs::write(from.path().join("big.bin"), &a).unwrap();
        std::fs::write(from.path().join("small.txt"), &b).unwrap();
        let files = vec![
            Outgoing { path: from.path().join("big.bin"), name: "big.bin".into(), mime: "application/octet-stream".into(), size: a.len() as u64 },
            Outgoing { path: from.path().join("small.txt"), name: "small.txt".into(), mime: "text/plain".into(), size: b.len() as u64 },
        ];
        let (left, right) = tokio::io::duplex(1 << 20);
        let mut saves = Saves { folder: Some(to.path().to_path_buf()), seen: None };
        let mut watches = Watches::default();
        let (sent, received) = tokio::join!(send(left, "Test Laptop", DeviceKind::Laptop, &files, &[], &mut watches), receive(right, &mut saves));
        assert_eq!(sent.unwrap(), Outcome::Sent);
        let paths = received.unwrap().files;
        assert_eq!(paths.len(), 2);
        assert_eq!(std::fs::read(&paths[0]).unwrap(), a);
        assert_eq!(std::fs::read(&paths[1]).unwrap(), b);
        let seen = saves.seen.unwrap();
        assert_eq!(seen.sender, "Test Laptop");
        assert_eq!(seen.files.len(), 2);
        assert_eq!(seen.files[0].size, a.len() as u64);
        assert_eq!(seen.pin, watches.pin);
        assert_eq!(watches.last, (a.len() + b.len()) as u64);
    }

    #[tokio::test]
    async fn a_refused_transfer_sends_nothing() {
        let from = tempfile::tempdir().unwrap();
        std::fs::write(from.path().join("a.txt"), b"secret").unwrap();
        let files = vec![Outgoing { path: from.path().join("a.txt"), name: "a.txt".into(), mime: "text/plain".into(), size: 6 }];
        let (left, right) = tokio::io::duplex(1 << 16);
        let mut saves = Saves { folder: None, seen: None };
        let mut watches = Watches::default();
        let (sent, received) = tokio::join!(send(left, "x", DeviceKind::Phone, &files, &[], &mut watches), receive(right, &mut saves));
        assert_eq!(sent.unwrap(), Outcome::Refused);
        assert!(received.unwrap().files.is_empty());
    }

    #[tokio::test]
    async fn a_link_and_a_note_arrive_with_their_kind_next_to_a_file() {
        let from = tempfile::tempdir().unwrap();
        let to = tempfile::tempdir().unwrap();
        std::fs::write(from.path().join("a.txt"), b"file").unwrap();
        let files = vec![Outgoing { path: from.path().join("a.txt"), name: "a.txt".into(), mime: "text/plain".into(), size: 4 }];
        let texts = vec![
            OutgoingText { kind: TextKind::guess("https://example.com/a?b=1"), text: "https://example.com/a?b=1".into() },
            OutgoingText { kind: TextKind::Text, text: "een notitie met é en een regeleinde\nen nog een".into() },
        ];
        let (left, right) = tokio::io::duplex(1 << 16);
        let mut saves = Saves { folder: Some(to.path().to_path_buf()), seen: None };
        let mut watches = Watches::default();
        let (sent, received) = tokio::join!(send(left, "Telefoon", DeviceKind::Phone, &files, &texts, &mut watches), receive(right, &mut saves));
        assert_eq!(sent.unwrap(), Outcome::Sent);
        let received = received.unwrap();
        assert_eq!(received.files.len(), 1);
        assert_eq!(received.texts.len(), 2);
        assert_eq!(received.texts[0], ReceivedText { kind: TextKind::Url, text: "https://example.com/a?b=1".into() });
        assert_eq!(received.texts[1].text, "een notitie met é en een regeleinde\nen nog een");
        assert_eq!(saves.seen.unwrap().texts.len(), 2);
    }

    impl Outgoing {
        fn from_path_for_test(path: PathBuf) -> Outgoing {
            let size = std::fs::metadata(&path).unwrap().len();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            Outgoing { path, name, mime: "image/jpeg".into(), size }
        }
    }

    fn names_in(folder: &Path) -> Vec<String> {
        std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect()
    }

    #[tokio::test]
    async fn more_than_announced_is_refused_and_leaves_nothing_behind() {
        let from = tempfile::tempdir().unwrap();
        let to = tempfile::tempdir().unwrap();
        std::fs::write(from.path().join("ok.txt"), b"fine").unwrap();
        std::fs::write(from.path().join("big.bin"), pattern(300_000, 3)).unwrap();
        // The second one says it is 10 bytes and then keeps coming.
        let files = vec![
            Outgoing { path: from.path().join("ok.txt"), name: "ok.txt".into(), mime: "text/plain".into(), size: 4 },
            Outgoing { path: from.path().join("big.bin"), name: "big.bin".into(), mime: "application/octet-stream".into(), size: 10 },
        ];
        let (left, right) = tokio::io::duplex(1 << 20);
        let mut saves = Saves { folder: Some(to.path().to_path_buf()), seen: None };
        let mut watches = Watches::default();
        let (_, received) = tokio::join!(send(left, "x", DeviceKind::Phone, &files, &[], &mut watches), receive(right, &mut saves));
        assert!(received.is_err());
        assert!(names_in(to.path()).is_empty(), "left behind: {:?}", names_in(to.path()));
    }

    #[tokio::test]
    async fn a_transfer_that_stops_halfway_leaves_nothing_behind() {
        let from = tempfile::tempdir().unwrap();
        let to = tempfile::tempdir().unwrap();
        let data = pattern(2_000_000, 4);
        std::fs::write(from.path().join("big.bin"), &data).unwrap();
        let files = vec![Outgoing { path: from.path().join("big.bin"), name: "big.bin".into(), mime: "application/octet-stream".into(), size: data.len() as u64 }];
        let (left, right) = tokio::io::duplex(1 << 16);
        let mut saves = Saves { folder: Some(to.path().to_path_buf()), seen: None };
        let mut watches = Watches::default();
        // The sender goes away as soon as some of the file is out.
        struct Quits<'a>(&'a mut Watches, tokio::sync::mpsc::UnboundedSender<()>);
        impl Sending for Quits<'_> {
            fn pin(&mut self, pin: &str) { self.0.pin(pin) }
            fn progress(&mut self, sent: u64, total: u64) {
                if sent > 500_000 {
                    let _ = self.1.send(());
                }
                self.0.progress(sent, total);
            }
        }
        let (quit, mut quitting) = tokio::sync::mpsc::unbounded_channel();
        let mut quits = Quits(&mut watches, quit);
        let sender = async {
            tokio::select! {
                _ = send(left, "x", DeviceKind::Phone, &files, &[], &mut quits) => {}
                _ = quitting.recv() => {}
            }
        };
        let (_, received) = tokio::join!(sender, receive(right, &mut saves));
        assert!(received.is_err());
        assert!(names_in(to.path()).is_empty(), "left behind: {:?}", names_in(to.path()));
    }

    #[tokio::test]
    async fn less_than_announced_is_refused_and_leaves_nothing_behind() {
        let from = tempfile::tempdir().unwrap();
        let to = tempfile::tempdir().unwrap();
        std::fs::write(from.path().join("short.bin"), pattern(1_000, 5)).unwrap();
        // It says 5,000 bytes and ends after 1,000.
        let files = vec![Outgoing { path: from.path().join("short.bin"), name: "short.bin".into(), mime: "application/octet-stream".into(), size: 5_000 }];
        let (left, right) = tokio::io::duplex(1 << 20);
        let mut saves = Saves { folder: Some(to.path().to_path_buf()), seen: None };
        let mut watches = Watches::default();
        let (_, received) = tokio::join!(send(left, "x", DeviceKind::Phone, &files, &[], &mut watches), receive(right, &mut saves));
        let err = received.unwrap_err();
        assert!(err.to_string().contains("less came"), "{err}");
        assert!(names_in(to.path()).is_empty(), "left behind: {:?}", names_in(to.path()));
    }

    #[test]
    fn a_name_is_claimed_so_two_files_of_the_same_name_never_share_it() {
        let folder = tempfile::tempdir().unwrap();
        let first = claim_name(folder.path(), "a.txt").unwrap();
        let second = claim_name(folder.path(), "a.txt").unwrap();
        assert_eq!(first, folder.path().join("a.txt"));
        assert_eq!(second, folder.path().join("a (1).txt"), "the first claim holds the name before any byte is in it");
        // Many at once, as transfers that end together: every one gets a name of its own.
        let claimed: Vec<PathBuf> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..16).map(|_| scope.spawn(|| claim_name(folder.path(), "b.txt").unwrap())).collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let unique: std::collections::HashSet<&PathBuf> = claimed.iter().collect();
        assert_eq!(unique.len(), 16);
    }

    #[tokio::test]
    async fn two_transfers_of_the_same_name_that_end_together_keep_both() {
        let from = tempfile::tempdir().unwrap();
        let to = tempfile::tempdir().unwrap();
        let (a, b) = (pattern(200_000, 6), pattern(200_000, 7));
        std::fs::create_dir(from.path().join("1")).unwrap();
        std::fs::create_dir(from.path().join("2")).unwrap();
        std::fs::write(from.path().join("1/same.bin"), &a).unwrap();
        std::fs::write(from.path().join("2/same.bin"), &b).unwrap();
        let one = vec![Outgoing { path: from.path().join("1/same.bin"), name: "same.bin".into(), mime: "application/octet-stream".into(), size: a.len() as u64 }];
        let two = vec![Outgoing { path: from.path().join("2/same.bin"), name: "same.bin".into(), mime: "application/octet-stream".into(), size: b.len() as u64 }];
        let (l1, r1) = tokio::io::duplex(1 << 20);
        let (l2, r2) = tokio::io::duplex(1 << 20);
        let (mut s1, mut s2) = (Saves { folder: Some(to.path().to_path_buf()), seen: None }, Saves { folder: Some(to.path().to_path_buf()), seen: None });
        let (mut w1, mut w2) = (Watches::default(), Watches::default());
        let (_, _, got1, got2) = tokio::join!(
            send(l1, "x", DeviceKind::Phone, &one, &[], &mut w1),
            send(l2, "y", DeviceKind::Phone, &two, &[], &mut w2),
            receive(r1, &mut s1),
            receive(r2, &mut s2)
        );
        let (p1, p2) = (got1.unwrap().files.remove(0), got2.unwrap().files.remove(0));
        assert_ne!(p1, p2);
        assert_eq!(std::fs::read(p1).unwrap(), a);
        assert_eq!(std::fs::read(p2).unwrap(), b);
        assert_eq!(names_in(to.path()).len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_greeting_that_never_ends_is_dropped() {
        let (_left, right) = tokio::io::duplex(1 << 16);
        let mut saves = Saves { folder: None, seen: None };
        let err = receive(right, &mut saves).await.unwrap_err();
        assert!(err.to_string().contains("greeting"), "{err}");
    }

    #[test]
    fn a_link_is_one_address_and_nothing_else() {
        assert_eq!(TextKind::guess("https://example.com"), TextKind::Url);
        assert_eq!(TextKind::guess("  http://a.nl/x  "), TextKind::Url);
        assert_eq!(TextKind::guess("see https://example.com"), TextKind::Text);
        assert_eq!(TextKind::guess("hello"), TextKind::Text);
    }

    #[test]
    fn endpoint_info_round_trips_and_names_are_kept_short() {
        let info = encode_endpoint_info("Pixel 9", DeviceKind::Phone);
        assert_eq!(parse_endpoint_info(&info), Some(("Pixel 9".to_string(), DeviceKind::Phone)));
        let long = "x".repeat(500);
        let (name, _) = parse_endpoint_info(&encode_endpoint_info(&long, DeviceKind::Laptop)).unwrap();
        assert_eq!(name.len(), 200);
        assert_eq!(parse_endpoint_info(&[]), None);
    }

    #[test]
    fn names_of_files_cannot_leave_the_folder_and_are_not_reused() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(free_name(folder.path(), "../../etc/passwd"), folder.path().join("passwd"));
        assert_eq!(free_name(folder.path(), ".hidden"), folder.path().join("hidden"));
        std::fs::write(folder.path().join("a.txt"), "x").unwrap();
        assert_eq!(free_name(folder.path(), "a.txt"), folder.path().join("a (1).txt"));
    }

    #[test]
    fn names_from_a_stranger_are_cleaned_like_names_from_other_devices() {
        let folder = tempfile::tempdir().unwrap();
        let name = |wanted: &str| free_name(folder.path(), wanted).file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(name("a\nb.txt"), "a_b.txt", "no line breaks");
        assert_eq!(name("a\u{7}b"), "a_b", "no control characters");
        assert_eq!(name("CON"), "_CON", "not a device on Windows");
        assert_eq!(name("nul.txt"), "_nul.txt");
        assert_eq!(name("a.txt:b"), "a.txt_b", "no alternate data stream on Windows");
        assert_eq!(name("name. "), "name");
        let long = format!("{}.txt", "x".repeat(250));
        assert!(name(&long).len() <= MAX_FILE_NAME_BYTES, "the part and the number must fit too");
        let wide = "\u{1F600}".repeat(100);
        assert!(name(&wide).len() <= MAX_FILE_NAME_BYTES);
        assert!(name(&wide).chars().all(|c| c == '\u{1F600}'), "cut at a character, not in the middle of one");
    }

    #[tokio::test]
    async fn the_sender_and_the_files_in_the_question_are_cleaned_and_a_name_that_is_too_long_still_arrives() {
        let to = tempfile::tempdir().unwrap();
        let (left, right) = tokio::io::duplex(1 << 20);
        let mut saves = Saves { folder: Some(to.path().to_path_buf()), seen: None };
        let long = format!("{}.txt", "y".repeat(250));
        let sender = async {
            let mut link = sender_handshake_as(left, "Evil\nName\u{202E}").await;
            let texts = vec![sharing::TextMetadata { text_title: Some("line one\nline two\u{202E}".into()), payload_id: Some(-5), ..Default::default() }];
            introduce(&mut link, vec![announced(1, "a\nb.txt", 3), announced(2, &long, 3)], texts).await;
            assert!(the_answer(&mut link).await.is_some());
            link.send_bytes(-5, b"hi".to_vec()).await.unwrap();
            for id in [1, 2] {
                link.send_file_piece(id, "x", 3, 0, b"abc".to_vec(), false).await.unwrap();
                link.send_file_piece(id, "x", 3, 3, Vec::new(), true).await.unwrap();
            }
            let _ = link.next().await;
        };
        let (_, received) = tokio::join!(sender, receive(right, &mut saves));
        let received = received.unwrap();
        assert_eq!(received.files.len(), 2);
        let seen = saves.seen.unwrap();
        assert_eq!(seen.sender, "Evil Name");
        assert_eq!(seen.files[0].name, "a_b.txt");
        assert_eq!(seen.texts[0].title, "line one line two");
        assert_eq!(std::fs::read(&received.files[1]).unwrap(), b"abc");
    }

    // ---- Hand made sender: what a stranger can send that `send` never does ----

    use tokio::io::DuplexStream;

    /// The sender side of the handshake, up to the point where it may send an introduction.
    async fn sender_handshake(stream: DuplexStream) -> Link<DuplexStream> {
        sender_handshake_as(stream, "Stranger").await
    }

    async fn sender_handshake_as(stream: DuplexStream, name: &str) -> Link<DuplexStream> {
        let mut link = Link::new(stream);
        link.send_plain(&OfflineFrame {
            version: Some(offline_frame::Version::V1 as i32),
            v1: Some(OfflineV1 {
                r#type: Some(OfflineType::ConnectionRequest as i32),
                connection_request: Some(ConnectionRequestFrame {
                    endpoint_id: Some("test".into()),
                    endpoint_info: Some(encode_endpoint_info(name, DeviceKind::Phone)),
                    mediums: vec![Medium::WifiLan as i32],
                    ..Default::default()
                }),
                ..Default::default()
            }),
        })
        .await
        .unwrap();
        let (client, first) = Client::start().unwrap();
        link.write_raw(&first).await.unwrap();
        let answer = link.read_raw().await.unwrap();
        let (last, agreed) = client.finish(&answer).unwrap();
        link.write_raw(&last).await.unwrap();
        link.send_plain(&connection_response(true)).await.unwrap();
        link.encrypt_with(Channel::new(&agreed.next_secret, true));
        assert!(is_accepting(&link.recv_offline().await.unwrap()));
        link.send_sharing(&paired_key_encryption()).await.unwrap();
        link.send_sharing(&paired_key_result()).await.unwrap();
        let mut answers = 0;
        while answers < 2 {
            let frame = link.next_sharing().await.unwrap();
            if is_type(&frame, SharingType::PairedKeyEncryption) || is_type(&frame, SharingType::PairedKeyResult) {
                answers += 1;
            }
        }
        link
    }

    async fn introduce(link: &mut Link<DuplexStream>, files: Vec<sharing::FileMetadata>, texts: Vec<sharing::TextMetadata>) {
        link.send_sharing(&sharing_frame(SharingType::Introduction, |v1| {
            v1.introduction = Some(sharing::IntroductionFrame { file_metadata: files, text_metadata: texts, ..Default::default() });
        }))
        .await
        .unwrap();
    }

    fn announced(id: i64, name: &str, size: i64) -> sharing::FileMetadata {
        sharing::FileMetadata { name: Some(name.into()), payload_id: Some(id), size: Some(size), id: Some(id), ..Default::default() }
    }

    /// Waits for the answer of the receiver to the introduction.
    async fn the_answer(link: &mut Link<DuplexStream>) -> Option<i32> {
        loop {
            let frame = link.next_sharing().await.ok()?;
            if is_type(&frame, SharingType::Response) {
                return frame.v1.and_then(|v1| v1.connection_response).and_then(|r| r.status);
            }
        }
    }

    #[tokio::test]
    async fn an_introduction_with_too_many_files_is_refused_before_anyone_is_asked() {
        let to = tempfile::tempdir().unwrap();
        let (left, right) = tokio::io::duplex(1 << 20);
        let mut saves = Saves { folder: Some(to.path().to_path_buf()), seen: None };
        let sender = async {
            let mut link = sender_handshake(left).await;
            // Files and texts count together.
            let files = (0..MAX_ANNOUNCED as i64).map(|n| announced(n + 1, "a.txt", 1)).collect();
            let texts = vec![sharing::TextMetadata { payload_id: Some(-1), ..Default::default() }];
            introduce(&mut link, files, texts).await;
            let _ = the_answer(&mut link).await;
        };
        let (_, received) = tokio::join!(sender, receive(right, &mut saves));
        let err = received.unwrap_err();
        assert!(err.to_string().contains("too many"), "{err}");
        assert!(saves.seen.is_none(), "the person must not be asked about it");
        assert!(names_in(to.path()).is_empty());
    }

    #[tokio::test]
    async fn an_introduction_with_the_most_files_is_still_asked() {
        let (left, right) = tokio::io::duplex(1 << 20);
        let mut saves = Saves { folder: None, seen: None };
        let sender = async {
            let mut link = sender_handshake(left).await;
            let files = (0..MAX_ANNOUNCED as i64).map(|n| announced(n + 1, "a.txt", 1)).collect();
            introduce(&mut link, files, Vec::new()).await;
            let _ = the_answer(&mut link).await;
        };
        let (_, received) = tokio::join!(sender, receive(right, &mut saves));
        assert!(received.unwrap().files.is_empty());
        assert_eq!(saves.seen.unwrap().files.len(), MAX_ANNOUNCED);
    }

    /// The files this process has open, to see that a transfer of many does not hold them all at once.
    #[cfg(unix)]
    fn open_files() -> usize {
        std::fs::read_dir("/dev/fd").map(|d| d.count()).unwrap_or(0)
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn many_files_do_not_stay_open_at_once() {
        struct Counts {
            folder: PathBuf,
            most: usize,
        }
        impl Receiving for Counts {
            fn introduced<'a>(&'a mut self, _: &'a Introduction) -> BoxFuture<'a, Option<PathBuf>> {
                let folder = self.folder.clone();
                Box::pin(async move { Some(folder) })
            }
            fn progress(&mut self, _file: &Offered, _received: u64) {
                self.most = self.most.max(open_files());
            }
        }
        let from = tempfile::tempdir().unwrap();
        let to = tempfile::tempdir().unwrap();
        let count = 500;
        let files: Vec<Outgoing> = (0..count)
            .map(|n| {
                let path = from.path().join(format!("photo{n}.jpg"));
                std::fs::write(&path, format!("photo number {n}")).unwrap();
                Outgoing::from_path_for_test(path)
            })
            .collect();
        let before = open_files();
        let (left, right) = tokio::io::duplex(1 << 20);
        let mut counts = Counts { folder: to.path().to_path_buf(), most: 0 };
        let mut watches = Watches::default();
        let (sent, received) = tokio::join!(send(left, "Phone", DeviceKind::Phone, &files, &[], &mut watches), receive(right, &mut counts));
        assert_eq!(sent.unwrap(), Outcome::Sent);
        let saved = received.unwrap().files;
        assert_eq!(saved.len(), count);
        assert_eq!(std::fs::read_to_string(&saved[499]).unwrap(), "photo number 499");
        // Other tests run in this process too, so allow some room; 500 at once is far over it.
        assert!(counts.most < before + 100, "{} files were open at once (before: {before})", counts.most);
        assert_eq!(names_in(to.path()).len(), count);
    }

    #[tokio::test(start_paused = true)]
    async fn a_sender_that_goes_silent_after_the_yes_is_dropped_and_leaves_nothing() {
        let to = tempfile::tempdir().unwrap();
        let (left, right) = tokio::io::duplex(1 << 20);
        let mut saves = Saves { folder: Some(to.path().to_path_buf()), seen: None };
        let sender = async {
            let mut link = sender_handshake(left).await;
            introduce(&mut link, vec![announced(1, "a.bin", 1000)], Vec::new()).await;
            assert_eq!(the_answer(&mut link).await, Some(sharing::connection_response_frame::Status::Accept as i32));
            link.send_file_piece(1, "a.bin", 1000, 0, vec![1; 500], false).await.unwrap();
            // Half a file, then nothing, and the connection stays up: a phone that walked out of range.
            std::future::pending::<()>().await
        };
        let result = tokio::select! {
            result = tokio::time::timeout(Duration::from_secs(600), receive(right, &mut saves)) => result,
            _ = sender => unreachable!(),
        };
        let err = result.expect("the receiver must give up by itself").unwrap_err();
        assert!(err.to_string().contains("nothing came"), "{err}");
        assert!(names_in(to.path()).is_empty(), "left behind: {:?}", names_in(to.path()));
    }

    #[tokio::test(start_paused = true)]
    async fn a_sender_waiting_on_a_receiver_that_says_nothing_gives_up() {
        let (left, _right) = tokio::io::duplex(1 << 16);
        let mut watches = Watches::default();
        let files = vec![Outgoing { path: PathBuf::from("/nonexistent"), name: "a".into(), mime: "text/plain".into(), size: 1 }];
        let result = tokio::time::timeout(Duration::from_secs(600), send(left, "x", DeviceKind::Phone, &files, &[], &mut watches)).await;
        let err = result.expect("the sender must give up by itself").unwrap_err();
        assert!(err.to_string().contains("nothing came"), "{err}");
    }

    #[tokio::test(start_paused = true)]
    async fn keep_alives_while_the_person_decides_do_not_end_the_wait_of_the_sender() {
        // The person takes a minute to answer; the receiver keeps the line alive meanwhile, so the sender may not give up.
        struct Slow(PathBuf);
        impl Receiving for Slow {
            fn introduced<'a>(&'a mut self, _: &'a Introduction) -> BoxFuture<'a, Option<PathBuf>> {
                let folder = self.0.clone();
                Box::pin(async move {
                    tokio::time::sleep(Duration::from_secs(90)).await;
                    Some(folder)
                })
            }
        }
        let from = tempfile::tempdir().unwrap();
        let to = tempfile::tempdir().unwrap();
        std::fs::write(from.path().join("a.txt"), b"hello").unwrap();
        let files = vec![Outgoing { path: from.path().join("a.txt"), name: "a.txt".into(), mime: "text/plain".into(), size: 5 }];
        let (left, right) = tokio::io::duplex(1 << 16);
        let mut watches = Watches::default();
        let mut slow = Slow(to.path().to_path_buf());
        let (sent, received) = tokio::join!(send(left, "x", DeviceKind::Phone, &files, &[], &mut watches), receive(right, &mut slow));
        assert_eq!(sent.unwrap(), Outcome::Sent);
        assert_eq!(received.unwrap().files.len(), 1);
    }
}
