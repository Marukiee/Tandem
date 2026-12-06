//! One connection of Quick Share: frames with a length in front, plain until the handshake is done and then sealed, and the
//! frames of Nearby Connections (payloads, keep alives) that carry the messages of the sharing layer.

use std::collections::{HashMap, HashSet};

use prost::Message;
use ring::rand::{SecureRandom, SystemRandom};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use super::crypto::Channel;
use super::proto::{
    connections::{
        ConnectionResponseFrame as OfflineResponse, KeepAliveFrame, OfflineFrame, PayloadTransferFrame, V1Frame as OfflineV1, offline_frame, payload_transfer_frame::{PacketType, PayloadChunk, PayloadHeader, payload_header::PayloadType}, v1_frame::FrameType as OfflineType, connection_response_frame::ResponseStatus,
    },
    sharing,
};
use crate::{Error, Result};

/// The largest frame that is taken in. A frame carries at most a chunk of a file, so this is generous.
const MAX_FRAME: usize = 8 * 1024 * 1024;

/// How many messages may be unfinished at one time on one connection. A real sender has the messages of the sharing layer and the
/// texts one after the other; a few dozen is room for an introduction with many texts.
pub(crate) const MAX_PARTIAL_PAYLOADS: usize = 32;

/// How much all the unfinished messages together may hold. Each may be as large as a frame, so without this the count alone would
/// still allow 256 MB per connection.
pub(crate) const MAX_PARTIAL_TOTAL: usize = 32 * 1024 * 1024;

/// The size of a chunk of a file as it is sent.
pub const CHUNK: usize = 64 * 1024;

fn bad(what: &str) -> Error {
    Error::protocol(format!("quick share: {what}"))
}

pub fn random_i64() -> i64 {
    let mut bytes = [0u8; 8];
    SystemRandom::new().fill(&mut bytes).expect("the system has randomness");
    i64::from_be_bytes(bytes) & i64::MAX
}

/// What came in, once the keep alives and the pieces of payloads are dealt with.
pub enum Inbound {
    /// A message of the sharing layer, complete.
    Sharing(sharing::Frame),
    /// A piece of a file.
    File { id: i64, offset: i64, data: Vec<u8>, last: bool },
    /// The other side asks for an answer to a keep alive.
    KeepAlive { wants_answer: bool },
    /// A piece of text that was sent along (a link, a note), complete.
    Text { id: i64, data: Vec<u8> },
    /// The other side is leaving.
    Disconnected,
    /// Something this side does not use.
    Other,
}

pub struct Link<S> {
    stream: S,
    inbox: Vec<u8>,
    channel: Option<Channel>,
    /// Pieces of messages that are still coming, by payload id.
    partial: HashMap<i64, Vec<u8>>,
    /// The payloads that are text and not messages of the sharing layer, by id: the introduction said which.
    text_ids: HashSet<i64>,
    keep_alive: u32,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Link<S> {
    pub fn new(stream: S) -> Link<S> {
        Link { stream, inbox: Vec::new(), channel: None, partial: HashMap::new(), text_ids: HashSet::new(), keep_alive: 0 }
    }

    /// These payloads are text. Without this they would be taken for messages of the sharing layer.
    pub fn expect_text(&mut self, ids: impl IntoIterator<Item = i64>) {
        self.text_ids.extend(ids);
    }

    pub fn encrypt_with(&mut self, channel: Channel) {
        self.channel = Some(channel);
    }

    // ---- Frames ------------------------------------------------------------------------------------------------------------

    /// The next frame, as bytes. Nothing is lost when this is dropped in the middle of waiting, so it can be one arm of a select.
    pub async fn read_raw(&mut self) -> Result<Vec<u8>> {
        loop {
            if self.inbox.len() >= 4 {
                let length = u32::from_be_bytes(self.inbox[..4].try_into().expect("four bytes")) as usize;
                if length > MAX_FRAME {
                    return Err(bad("a frame is too large"));
                }
                if self.inbox.len() >= 4 + length {
                    let frame = self.inbox[4..4 + length].to_vec();
                    self.inbox.drain(..4 + length);
                    return Ok(frame);
                }
            }
            if self.stream.read_buf(&mut self.inbox).await? == 0 {
                return Err(Error::NotConnected);
            }
        }
    }

    pub async fn write_raw(&mut self, bytes: &[u8]) -> Result<()> {
        let mut framed = Vec::with_capacity(4 + bytes.len());
        framed.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        framed.extend_from_slice(bytes);
        self.stream.write_all(&framed).await?;
        self.stream.flush().await?;
        Ok(())
    }

    pub async fn send_plain(&mut self, frame: &OfflineFrame) -> Result<()> {
        self.write_raw(&frame.encode_to_vec()).await
    }

    pub async fn send_offline(&mut self, frame: &OfflineFrame) -> Result<()> {
        let channel = self.channel.as_mut().ok_or_else(|| bad("there is no encryption yet"))?;
        let sealed = channel.seal(&frame.encode_to_vec());
        self.write_raw(&sealed).await
    }

    /// Opens a frame that came in. A plain one is the answer to the connection request: the only thing that is not sealed after
    /// the handshake.
    fn open(&mut self, bytes: &[u8]) -> Result<OfflineFrame> {
        if let Ok(plain) = OfflineFrame::decode(bytes)
            && plain.v1.as_ref().and_then(|v1| v1.r#type) == Some(OfflineType::ConnectionResponse as i32) {
                return Ok(plain);
            }
        let channel = self.channel.as_mut().ok_or_else(|| bad("a sealed message came before the handshake was done"))?;
        let message = channel.open(bytes)?;
        OfflineFrame::decode(message.as_slice()).map_err(|_| bad("a frame does not parse"))
    }

    /// The first frame of a connection, which is not sealed: the request to connect.
    pub async fn recv_offline_plain(&mut self) -> Result<OfflineV1> {
        let bytes = self.read_raw().await?;
        parse_connection_request(&bytes)
    }

    pub async fn recv_offline(&mut self) -> Result<OfflineFrame> {
        let bytes = self.read_raw().await?;
        self.open(&bytes)
    }

    // ---- Payloads and the messages in them ---------------------------------------------------------------------------------

    fn payload_frame(header: PayloadHeader, chunk: PayloadChunk) -> OfflineFrame {
        OfflineFrame {
            version: Some(offline_frame::Version::V1 as i32),
            v1: Some(OfflineV1 {
                r#type: Some(OfflineType::PayloadTransfer as i32),
                payload_transfer: Some(PayloadTransferFrame {
                    packet_type: Some(PacketType::Data as i32),
                    payload_header: Some(header),
                    payload_chunk: Some(chunk),
                    control_message: None,
                }),
                ..Default::default()
            }),
        }
    }

    /// A message of the sharing layer goes as a payload of bytes: the message in one piece, then an empty piece that says it was
    /// the last.
    pub async fn send_sharing(&mut self, frame: &sharing::Frame) -> Result<()> {
        self.send_bytes(random_i64(), frame.encode_to_vec()).await
    }

    /// A payload of bytes with this id: the bytes in one piece, then an empty piece that says it was the last.
    pub async fn send_bytes(&mut self, id: i64, body: Vec<u8>) -> Result<()> {
        let header = PayloadHeader {
            id: Some(id),
            r#type: Some(PayloadType::Bytes as i32),
            total_size: Some(body.len() as i64),
            ..Default::default()
        };
        let total = body.len() as i64;
        self.send_offline(&Self::payload_frame(header.clone(), PayloadChunk { flags: Some(0), offset: Some(0), body: Some(body), index: None }))
            .await?;
        self.send_offline(&Self::payload_frame(header, PayloadChunk { flags: Some(1), offset: Some(total), body: Some(Vec::new()), index: None }))
            .await
    }

    /// One piece of a file. The last piece is empty and says so.
    pub async fn send_file_piece(&mut self, id: i64, name: &str, total: i64, offset: i64, data: Vec<u8>, last: bool) -> Result<()> {
        let header = PayloadHeader {
            id: Some(id),
            r#type: Some(PayloadType::File as i32),
            total_size: Some(total),
            file_name: Some(name.to_string()),
            ..Default::default()
        };
        self.send_offline(&Self::payload_frame(header, PayloadChunk { flags: Some(i32::from(last)), offset: Some(offset), body: Some(data), index: None }))
            .await
    }

    pub async fn send_keep_alive(&mut self, answer: bool) -> Result<()> {
        self.keep_alive += 1;
        let frame = OfflineFrame {
            version: Some(offline_frame::Version::V1 as i32),
            v1: Some(OfflineV1 {
                r#type: Some(OfflineType::KeepAlive as i32),
                keep_alive: Some(KeepAliveFrame { ack: Some(answer), seq_num: Some(self.keep_alive) }),
                ..Default::default()
            }),
        };
        self.send_offline(&frame).await
    }

    /// The next thing of use. Can be dropped while waiting, like `read_raw`.
    pub async fn next(&mut self) -> Result<Inbound> {
        loop {
            let frame = self.recv_offline().await?;
            let Some(v1) = frame.v1 else { continue };
            match OfflineType::try_from(v1.r#type.unwrap_or(0)) {
                Ok(OfflineType::KeepAlive) => {
                    let ack = v1.keep_alive.and_then(|k| k.ack).unwrap_or(false);
                    return Ok(Inbound::KeepAlive { wants_answer: !ack });
                }
                Ok(OfflineType::Disconnection) => return Ok(Inbound::Disconnected),
                Ok(OfflineType::PayloadTransfer) => {
                    let Some(transfer) = v1.payload_transfer else { continue };
                    if transfer.packet_type != Some(PacketType::Data as i32) {
                        continue;
                    }
                    let (Some(header), Some(chunk)) = (transfer.payload_header, transfer.payload_chunk) else { continue };
                    let id = header.id.unwrap_or(0);
                    let last = chunk.flags.unwrap_or(0) & 1 != 0;
                    if header.r#type == Some(PayloadType::File as i32) {
                        return Ok(Inbound::File { id, offset: chunk.offset.unwrap_or(0), data: chunk.body.unwrap_or_default(), last });
                    }
                    if header.r#type == Some(PayloadType::Bytes as i32) {
                        if !self.partial.contains_key(&id) && self.partial.len() >= MAX_PARTIAL_PAYLOADS {
                            return Err(bad("too many unfinished messages"));
                        }
                        let buffer = self.partial.entry(id).or_default();
                        buffer.extend_from_slice(&chunk.body.unwrap_or_default());
                        if buffer.len() > MAX_FRAME {
                            return Err(bad("a message is too large"));
                        }
                        if self.partial.values().map(Vec::len).sum::<usize>() > MAX_PARTIAL_TOTAL {
                            return Err(bad("the unfinished messages hold too much"));
                        }
                        if last {
                            let done = self.partial.remove(&id).unwrap_or_default();
                            if self.text_ids.remove(&id) {
                                return Ok(Inbound::Text { id, data: done });
                            }
                            if done.is_empty() {
                                continue;
                            }
                            let message = sharing::Frame::decode(done.as_slice()).map_err(|_| bad("a message of the sharing layer does not parse"))?;
                            return Ok(Inbound::Sharing(message));
                        }
                        continue;
                    }
                    return Ok(Inbound::Other);
                }
                _ => return Ok(Inbound::Other),
            }
        }
    }

    /// The next message of the sharing layer, whatever else comes before it. Keep alives are answered.
    pub async fn next_sharing(&mut self) -> Result<sharing::Frame> {
        loop {
            match self.next().await? {
                Inbound::Sharing(frame) => return Ok(frame),
                Inbound::KeepAlive { wants_answer } => {
                    if wants_answer {
                        self.send_keep_alive(true).await?;
                    }
                }
                Inbound::Disconnected => return Err(Error::NotConnected),
                _ => {}
            }
        }
    }

    pub async fn disconnect(&mut self) {
        let frame = OfflineFrame {
            version: Some(offline_frame::Version::V1 as i32),
            v1: Some(OfflineV1 { r#type: Some(OfflineType::Disconnection as i32), ..Default::default() }),
        };
        let _ = self.send_offline(&frame).await;
        let _ = self.stream.shutdown().await;
    }
}

// ---- Frames that are made often ---------------------------------------------------------------------------------------------

#[allow(deprecated)]
pub fn connection_response(accept: bool) -> OfflineFrame {
    OfflineFrame {
        version: Some(offline_frame::Version::V1 as i32),
        v1: Some(OfflineV1 {
            r#type: Some(OfflineType::ConnectionResponse as i32),
            connection_response: Some(OfflineResponse {
                response: Some(if accept { ResponseStatus::Accept } else { ResponseStatus::Reject } as i32),
                status: Some(if accept { 0 } else { 1 }),
                ..Default::default()
            }),
            ..Default::default()
        }),
    }
}

pub fn is_accepting(frame: &OfflineFrame) -> bool {
    frame.v1.as_ref().and_then(|v1| v1.connection_response.as_ref()).and_then(|r| r.response) == Some(ResponseStatus::Accept as i32)
}

pub fn sharing_frame(kind: sharing::v1_frame::FrameType, fill: impl FnOnce(&mut sharing::V1Frame)) -> sharing::Frame {
    let mut v1 = sharing::V1Frame { r#type: Some(kind as i32), ..Default::default() };
    fill(&mut v1);
    sharing::Frame { version: Some(sharing::frame::Version::V1 as i32), v1: Some(v1) }
}

/// The two messages that stand in for the check of the certificates, which "Everyone" does not do: random bytes where a real
/// check would have signed data, and an answer that says the check could not be done.
pub fn paired_key_encryption() -> sharing::Frame {
    let mut secret_id_hash = [0u8; 6];
    let mut signed = [0u8; 72];
    let rng = SystemRandom::new();
    rng.fill(&mut secret_id_hash).expect("the system has randomness");
    rng.fill(&mut signed).expect("the system has randomness");
    sharing_frame(sharing::v1_frame::FrameType::PairedKeyEncryption, |v1| {
        v1.paired_key_encryption = Some(sharing::PairedKeyEncryptionFrame {
            signed_data: Some(signed.to_vec()),
            secret_id_hash: Some(secret_id_hash.to_vec()),
            optional_signed_data: None,
            qr_code_handshake_data: None,
        });
    })
}

pub fn paired_key_result() -> sharing::Frame {
    sharing_frame(sharing::v1_frame::FrameType::PairedKeyResult, |v1| {
        v1.paired_key_result = Some(sharing::PairedKeyResultFrame {
            status: Some(sharing::paired_key_result_frame::Status::Unable as i32),
            os_type: None,
        });
    })
}

pub fn is_type(frame: &sharing::Frame, kind: sharing::v1_frame::FrameType) -> bool {
    frame.v1.as_ref().and_then(|v1| v1.r#type) == Some(kind as i32)
}

/// The request to connect, the first frame of a connection. Of all it carries only its kind and the endpoint info (the name and kind of
/// the sender) are used. A sender that fills one of the other fields differently than the spec this was made from (a name that is not
/// text, a device block of a newer form) failed the whole request, and with it every transfer from that sender (Mark saw it on the
/// Mac, 2026-12-05). So when the full request does not parse, only those two are read, and the rest is skipped.
pub(crate) fn parse_connection_request(bytes: &[u8]) -> Result<OfflineV1> {
    let v1 = match OfflineFrame::decode(bytes) {
        Ok(frame) => frame.v1.ok_or_else(|| bad("the request to connect is empty"))?,
        Err(strict) => {
            // What a sender really sends first is the one thing that tells what is different, so it goes in the log.
            let head: String = bytes.iter().take(48).map(|b| format!("{b:02x}")).collect();
            tracing::info!("quick share: the request to connect does not parse in full ({strict}; {} bytes: {head}), reading only what is used", bytes.len());
            let lenient = lenient::Frame::decode(bytes)
                .map_err(|e| bad(&format!("the request to connect does not parse ({e}; {} bytes: {head})", bytes.len())))?;
            let v1 = lenient.v1.ok_or_else(|| bad("the request to connect is empty"))?;
            OfflineV1 {
                r#type: v1.r#type,
                connection_request: v1.connection_request.map(|request| super::proto::connections::ConnectionRequestFrame {
                    endpoint_info: request.endpoint_info,
                    ..Default::default()
                }),
                ..Default::default()
            }
        }
    };
    if v1.r#type != Some(OfflineType::ConnectionRequest as i32) {
        return Err(bad("the first frame is not a request to connect"));
    }
    Ok(v1)
}

/// The fields of the request to connect that are used, with the same numbers as in `offline_wire_formats.proto`. Every other field is
/// unknown here and skipped, whatever its form.
mod lenient {
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct Frame {
        #[prost(message, optional, tag = "2")]
        pub v1: Option<V1>,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct V1 {
        #[prost(int32, optional, tag = "1")]
        pub r#type: Option<i32>,
        #[prost(message, optional, tag = "2")]
        pub connection_request: Option<Request>,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct Request {
        #[prost(bytes = "vec", optional, tag = "6")]
        pub endpoint_info: Option<Vec<u8>>,
    }
}

#[cfg(test)]
mod request_tests {
    use super::*;

    /// A field written as a varint, tag and value, by hand: what a sender of another form might send.
    fn varint(out: &mut Vec<u8>, mut value: u64) {
        loop {
            let byte = (value & 0x7f) as u8;
            value >>= 7;
            if value == 0 {
                out.push(byte);
                break;
            }
            out.push(byte | 0x80);
        }
    }

    fn field_bytes(out: &mut Vec<u8>, number: u64, data: &[u8]) {
        varint(out, (number << 3) | 2);
        varint(out, data.len() as u64);
        out.extend_from_slice(data);
    }

    fn frame_around(request: &[u8]) -> Vec<u8> {
        let mut v1 = Vec::new();
        varint(&mut v1, 1 << 3);
        varint(&mut v1, OfflineType::ConnectionRequest as u64);
        field_bytes(&mut v1, 2, request);
        let mut frame = Vec::new();
        varint(&mut frame, 1 << 3);
        varint(&mut frame, 1);
        field_bytes(&mut frame, 2, &v1);
        frame
    }

    #[test]
    fn a_request_that_follows_the_spec_parses_as_before() {
        let frame = OfflineFrame {
            version: Some(1),
            v1: Some(OfflineV1 {
                r#type: Some(OfflineType::ConnectionRequest as i32),
                connection_request: Some(super::super::proto::connections::ConnectionRequestFrame {
                    endpoint_id: Some("ABCD".into()),
                    endpoint_name: Some("Phone".into()),
                    endpoint_info: Some(vec![1, 2, 3]),
                    ..Default::default()
                }),
                ..Default::default()
            }),
        };
        let v1 = parse_connection_request(&frame.encode_to_vec()).unwrap();
        let request = v1.connection_request.unwrap();
        assert_eq!(request.endpoint_name.as_deref(), Some("Phone"));
        assert_eq!(request.endpoint_info, Some(vec![1, 2, 3]));
    }

    #[test]
    fn a_name_that_is_not_text_and_a_device_of_another_form_do_not_stop_the_request() {
        let mut request = Vec::new();
        field_bytes(&mut request, 1, b"ABCD");
        // The name as bytes that are not UTF-8.
        field_bytes(&mut request, 2, &[0xff, 0xfe, 0x41]);
        field_bytes(&mut request, 6, &[7, 8, 9]);
        // The device block as a number, where the spec has a message.
        varint(&mut request, 12 << 3);
        varint(&mut request, 5);
        let bytes = frame_around(&request);
        assert!(OfflineFrame::decode(bytes.as_slice()).is_err(), "the full form must fail, or this tests nothing");
        let v1 = parse_connection_request(&bytes).unwrap();
        assert_eq!(v1.connection_request.unwrap().endpoint_info, Some(vec![7, 8, 9]));
    }

    #[test]
    fn something_that_is_not_a_request_is_still_refused() {
        let mut v1 = Vec::new();
        varint(&mut v1, 1 << 3);
        varint(&mut v1, OfflineType::KeepAlive as u64);
        let mut frame = Vec::new();
        field_bytes(&mut frame, 2, &v1);
        assert!(parse_connection_request(&frame).is_err());
        assert!(parse_connection_request(&[0xff, 0xff, 0xff]).is_err());
    }
}

#[cfg(test)]
mod partial_tests {
    use super::*;

    /// A sender and a receiver with the encryption done, over memory.
    fn pair_of_links() -> (Link<tokio::io::DuplexStream>, Link<tokio::io::DuplexStream>) {
        let (a, b) = tokio::io::duplex(1 << 26);
        let (mut sender, mut receiver) = (Link::new(a), Link::new(b));
        let secret = [7u8; 32];
        sender.encrypt_with(Channel::new(&secret, true));
        receiver.encrypt_with(Channel::new(&secret, false));
        (sender, receiver)
    }

    /// A piece of a payload of bytes that is not the last.
    async fn unfinished_piece(link: &mut Link<tokio::io::DuplexStream>, id: i64, body: Vec<u8>) {
        let header = PayloadHeader { id: Some(id), r#type: Some(PayloadType::Bytes as i32), total_size: Some(0), ..Default::default() };
        let chunk = PayloadChunk { flags: Some(0), offset: Some(0), body: Some(body), index: None };
        link.send_offline(&Link::<tokio::io::DuplexStream>::payload_frame(header, chunk)).await.unwrap();
    }

    #[tokio::test]
    async fn pieces_of_many_unfinished_messages_end_the_connection() {
        let (mut sender, mut receiver) = pair_of_links();
        for id in 0..100 {
            unfinished_piece(&mut sender, id, vec![1; 10]).await;
        }
        // Without a limit this would wait for the rest until the sender goes.
        drop(sender);
        let err = receiver.next().await.err().expect("an error").to_string();
        assert!(err.contains("unfinished"), "{err}");
        assert!(receiver.partial.len() <= MAX_PARTIAL_PAYLOADS);
    }

    #[tokio::test]
    async fn unfinished_messages_may_not_hold_more_than_a_total_in_all() {
        let (mut sender, mut receiver) = pair_of_links();
        // Few ids, each well under the size of a frame, together over the total.
        for id in 0..(MAX_PARTIAL_TOTAL / (4 * 1024 * 1024) + 2) as i64 {
            unfinished_piece(&mut sender, id, vec![1; 4 * 1024 * 1024]).await;
        }
        drop(sender);
        let err = receiver.next().await.err().expect("an error").to_string();
        assert!(err.contains("unfinished"), "{err}");
    }

    #[tokio::test]
    async fn a_few_unfinished_messages_are_fine() {
        let (mut sender, mut receiver) = pair_of_links();
        for id in 0..MAX_PARTIAL_PAYLOADS as i64 {
            unfinished_piece(&mut sender, id, vec![1; 10]).await;
        }
        sender.send_bytes(5, b"whole".to_vec()).await.unwrap();
        // Id 5 was unfinished and now ends; it is not a message of the sharing layer, so it parses as nothing.
        drop(sender);
        let result = receiver.next().await;
        assert!(!matches!(&result, Err(e) if e.to_string().contains("unfinished")), "{:?}", result.err());
    }
}
