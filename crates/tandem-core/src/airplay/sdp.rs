//! SDP, the small text body of an ANNOUNCE request: which codec the sender will use and how the sound is locked.
//!
//! Only the handful of lines a receiver needs are read, the rest is skipped. The body comes from the network, so it is size capped and every
//! number and base64 value is checked, never trusted.

use data_encoding::BASE64_NOPAD;
use std::fmt;

const MAX_BODY: usize = 16 * 1024;
const MAX_NAME: usize = 64;
const MAX_FMTP: usize = 16;
const MAX_KEY: usize = 512;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Codec {
    /// The numbers of the fmtp line after the payload type.
    Alac { fmtp: Vec<u32> },
    /// 16 bit big endian samples, 44100 Hz, stereo.
    Pcm,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cipher {
    None,
    /// The sound is AES-CBC, its key packed with RSA: (packed key, iv).
    Rsa { key: Vec<u8>, iv: [u8; 16] },
    /// A kind this receiver has no key for.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Announcement {
    pub codec: Codec,
    pub cipher: Cipher,
    /// What the sender calls itself (the `i=` line), when it says so.
    pub name: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SdpError {
    TooLarge,
    Malformed,
    Unsupported,
}

impl fmt::Display for SdpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SdpError::TooLarge => f.write_str("SDP body too large"),
            SdpError::Malformed => f.write_str("malformed SDP body"),
            SdpError::Unsupported => f.write_str("unsupported SDP content"),
        }
    }
}

impl std::error::Error for SdpError {}

/// Senders differ in padding and some wrap or pad with spaces, so both are stripped before a strict unpadded decode.
fn decode_b64(v: &str) -> Option<Vec<u8>> {
    let cleaned: String = v.chars().filter(|c| !c.is_whitespace() && *c != '=').collect();
    BASE64_NOPAD.decode(cleaned.as_bytes()).ok()
}

pub fn parse(body: &[u8]) -> Result<Announcement, SdpError> {
    if body.len() > MAX_BODY {
        return Err(SdpError::TooLarge);
    }
    let text = std::str::from_utf8(body).map_err(|_| SdpError::Malformed)?;
    let mut rtpmap: Option<&str> = None;
    let mut fmtps: Vec<&str> = Vec::new();
    let mut rsa: Option<&str> = None;
    let mut fp = false;
    let mut iv: Option<&str> = None;
    let mut name: Option<String> = None;
    for line in text.lines() {
        if let Some(v) = line.trim().strip_prefix("i=") {
            // A name is text of a stranger: no control characters, and not longer than a name is.
            let cleaned: String = v.chars().filter(|c| !c.is_control()).take(MAX_NAME).collect::<String>().trim().to_string();
            if name.is_none() && !cleaned.is_empty() {
                name = Some(cleaned);
            }
            continue;
        }
        let Some(a) = line.trim().strip_prefix("a=") else { continue };
        if let Some(v) = a.strip_prefix("rtpmap:") {
            rtpmap.get_or_insert(v.trim());
        } else if let Some(v) = a.strip_prefix("fmtp:") {
            fmtps.push(v.trim());
        } else if let Some(v) = a.strip_prefix("rsaaeskey:") {
            rsa.get_or_insert(v);
        } else if a.starts_with("fpaeskey:") {
            fp = true;
        } else if let Some(v) = a.strip_prefix("aesiv:") {
            iv.get_or_insert(v);
        }
    }
    let rtpmap = rtpmap.ok_or(SdpError::Unsupported)?;
    let mut words = rtpmap.split_whitespace();
    let (pt, encoding) = match (words.next(), words.next()) {
        (Some(p), Some(e)) => (p, e),
        _ => return Err(SdpError::Unsupported),
    };
    let codec = if encoding.eq_ignore_ascii_case("AppleLossless") {
        // The format line belongs to the payload type of the rtpmap line.
        let fmtp = fmtps
            .iter()
            .find_map(|l| {
                let mut w = l.split_whitespace();
                (w.next() == Some(pt)).then(|| w.collect::<Vec<_>>())
            })
            .ok_or(SdpError::Malformed)?;
        if fmtp.len() > MAX_FMTP {
            return Err(SdpError::Malformed);
        }
        let numbers = fmtp.iter().map(|n| n.parse::<u32>().map_err(|_| SdpError::Malformed)).collect::<Result<Vec<_>, _>>()?;
        Codec::Alac { fmtp: numbers }
    } else {
        let mut parts = encoding.split('/');
        let name = parts.next().unwrap_or("");
        if !name.eq_ignore_ascii_case("L16") || parts.next() != Some("44100") || parts.next() != Some("2") || parts.next().is_some() {
            return Err(SdpError::Unsupported);
        }
        Codec::Pcm
    };
    let cipher = if let Some(k) = rsa {
        let key = decode_b64(k).filter(|k| !k.is_empty() && k.len() <= MAX_KEY).ok_or(SdpError::Malformed)?;
        let iv: [u8; 16] = iv.and_then(decode_b64).and_then(|v| v.try_into().ok()).ok_or(SdpError::Malformed)?;
        Cipher::Rsa { key, iv }
    } else if fp {
        Cipher::Other
    } else {
        Cipher::None
    };
    Ok(Announcement { codec, cipher, name })
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8"; // 32 bytes, unpadded
    const IV: &str = "AAECAwQFBgcICQoLDA0ODw"; // 16 bytes, unpadded

    fn alac(extra: &str) -> String {
        format!(
            "v=0\r\no=iTunes 3413821438 0 IN IP4 192.168.1.2\r\ns=iTunes\r\nc=IN IP4 192.168.1.3\r\nt=0 0\r\nm=audio 0 RTP/AVP 96\r\n\
             a=rtpmap:96 AppleLossless\r\na=fmtp:96 352 0 16 40 10 14 2 255 0 0 44100\r\n{}",
            extra
        )
    }

    #[test]
    fn alac_without_cipher() {
        let a = parse(alac("").as_bytes()).unwrap();
        assert_eq!(a.codec, Codec::Alac { fmtp: vec![352, 0, 16, 40, 10, 14, 2, 255, 0, 0, 44100] });
        assert_eq!(a.cipher, Cipher::None);
    }

    #[test]
    fn alac_with_rsa_both_line_endings() {
        let crlf = alac(&format!("a=rsaaeskey:{}\r\na=aesiv:{}\r\n", KEY, IV));
        let lf = crlf.replace("\r\n", "\n");
        for body in [crlf, lf] {
            let a = parse(body.as_bytes()).unwrap();
            match a.cipher {
                Cipher::Rsa { key, iv } => {
                    assert_eq!(key.len(), 32);
                    assert_eq!(key[31], 31);
                    assert_eq!(iv[15], 15);
                }
                other => panic!("{:?}", other),
            }
        }
    }

    #[test]
    fn base64_padding_and_spaces() {
        let body = alac(&format!("a=rsaaeskey:{}= \r\na=aesiv: {}==\r\n", KEY, IV));
        assert!(matches!(parse(body.as_bytes()).unwrap().cipher, Cipher::Rsa { .. }));
        let spaced = alac(&format!("a=rsaaeskey:{} {}\r\na=aesiv:{}\r\n", &KEY[..10], &KEY[10..], IV));
        assert!(matches!(parse(spaced.as_bytes()).unwrap().cipher, Cipher::Rsa { .. }));
    }

    #[test]
    fn pcm_and_other_cipher() {
        let body = "m=audio 0 RTP/AVP 96\r\na=rtpmap:96 L16/44100/2\r\na=fpaeskey:AAAA\r\n";
        let a = parse(body.as_bytes()).unwrap();
        assert_eq!(a.codec, Codec::Pcm);
        assert_eq!(a.cipher, Cipher::Other);
    }

    #[test]
    fn unsupported_codecs() {
        for rtpmap in ["96 L16/48000/2", "96 L16/44100/1", "96 L16/44100", "96 L16/44100/2/1", "96 opus/48000/2", "96", "96 AAC"] {
            let body = format!("a=rtpmap:{}\r\n", rtpmap);
            assert_eq!(parse(body.as_bytes()), Err(SdpError::Unsupported), "{}", rtpmap);
        }
        assert_eq!(parse(b"v=0\r\ns=x\r\n"), Err(SdpError::Unsupported));
        assert_eq!(parse(b""), Err(SdpError::Unsupported));
    }

    #[test]
    fn malformed_cases() {
        assert_eq!(parse(b"a=rtpmap:96 AppleLossless\r\n"), Err(SdpError::Malformed));
        assert_eq!(parse(b"a=rtpmap:96 AppleLossless\r\na=fmtp:97 1 2\r\n"), Err(SdpError::Malformed));
        assert_eq!(parse(b"a=rtpmap:96 AppleLossless\r\na=fmtp:96 1 x 3\r\n"), Err(SdpError::Malformed));
        assert_eq!(parse(b"a=rtpmap:96 AppleLossless\r\na=fmtp:96 4294967296\r\n"), Err(SdpError::Malformed));
        let many = format!("a=rtpmap:96 AppleLossless\r\na=fmtp:96{}\r\n", " 1".repeat(17));
        assert_eq!(parse(many.as_bytes()), Err(SdpError::Malformed));
        let sixteen = format!("a=rtpmap:96 AppleLossless\r\na=fmtp:96{}\r\n", " 1".repeat(16));
        assert!(parse(sixteen.as_bytes()).is_ok());
        assert_eq!(parse(&[0xff, 0xfe, b'a']), Err(SdpError::Malformed));
        // a key without a valid iv
        assert_eq!(parse(alac(&format!("a=rsaaeskey:{}\r\n", KEY)).as_bytes()), Err(SdpError::Malformed));
        assert_eq!(parse(alac(&format!("a=rsaaeskey:{}\r\na=aesiv:AAAA\r\n", KEY)).as_bytes()), Err(SdpError::Malformed));
        assert_eq!(parse(alac(&format!("a=rsaaeskey:{}\r\na=aesiv:!!!!\r\n", KEY)).as_bytes()), Err(SdpError::Malformed));
        assert_eq!(parse(alac(&format!("a=rsaaeskey:!!!\r\na=aesiv:{}\r\n", IV)).as_bytes()), Err(SdpError::Malformed));
        assert_eq!(parse(alac(&format!("a=rsaaeskey:\r\na=aesiv:{}\r\n", IV)).as_bytes()), Err(SdpError::Malformed));
    }

    #[test]
    fn key_size_limit() {
        let big = BASE64_NOPAD.encode(&[7u8; 513]);
        assert_eq!(parse(alac(&format!("a=rsaaeskey:{}\r\na=aesiv:{}\r\n", big, IV)).as_bytes()), Err(SdpError::Malformed));
        let ok = BASE64_NOPAD.encode(&[7u8; 512]);
        assert!(parse(alac(&format!("a=rsaaeskey:{}\r\na=aesiv:{}\r\n", ok, IV)).as_bytes()).is_ok());
    }

    #[test]
    fn too_large_and_garbage() {
        assert_eq!(parse(&vec![b'a'; 16 * 1024 + 1]), Err(SdpError::TooLarge));
        assert_eq!(parse(&vec![b'a'; 16 * 1024]), Err(SdpError::Unsupported));
        assert_eq!(parse(b"\x00\x01\x02 garbage\n=\n a=\n a=rtpmap:\n"), Err(SdpError::Unsupported));
        assert_eq!(parse(b"a=rtpmap:\r\n"), Err(SdpError::Unsupported));
    }

    #[test]
    fn error_display() {
        assert_eq!(SdpError::TooLarge.to_string(), "SDP body too large");
    }

    #[test]
    fn the_name_of_the_sender_comes_from_the_information_line() {
        let body = b"v=0\r\no=AirTunes 1 0 IN IP4 192.168.1.5\r\ns=AirTunes\r\ni=Mark\xe2\x80\x99s MacBook Pro\r\nc=IN IP4 192.168.1.9\r\nm=audio 0 RTP/AVP 96\r\na=rtpmap:96 AppleLossless\r\na=fmtp:96 352 0 16 40 10 14 2 255 0 0 44100\r\n";
        assert_eq!(parse(body).unwrap().name.as_deref(), Some("Mark\u{2019}s MacBook Pro"));
        let without = b"v=0\r\nm=audio 0 RTP/AVP 96\r\na=rtpmap:96 AppleLossless\r\na=fmtp:96 352 0 16 40 10 14 2 255 0 0 44100\r\n";
        assert_eq!(parse(without).unwrap().name, None);
        let odd = format!("i= \t\r\ni=a\u{7}b{}\r\na=rtpmap:96 L16/44100/2\r\n", "n".repeat(300));
        let name = parse(odd.as_bytes()).unwrap().name.unwrap();
        assert!(name.starts_with("abn") && name.chars().count() == 64, "{name}");
    }
}
