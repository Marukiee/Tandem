//! RTSP, the control language an AirPlay sender speaks over TCP: requests in, responses out.
//!
//! This is sans-io: `parse` is given the bytes that have arrived so far and says whether a whole request is in there yet. Anyone on the
//! home network can connect and send bytes, so every size is capped before anything is allocated, and nothing here can panic on odd input.

use std::fmt;

pub const MAX_HEAD: usize = 8 * 1024; // request line and headers together
pub const MAX_BODY: usize = 1024 * 1024; // cover art fits, nothing a sender needs is bigger
pub const MAX_HEADERS: usize = 64;

const MAX_URI: usize = 1024;
const MAX_METHOD: usize = 32;
const MAX_PARAMETER_LINES: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub uri: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    /// Header names are case-insensitive on the wire, so the lookup is too. The first one wins.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RtspError {
    TooLarge,
    Malformed,
}

impl fmt::Display for RtspError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RtspError::TooLarge => f.write_str("RTSP request too large"),
            RtspError::Malformed => f.write_str("malformed RTSP request"),
        }
    }
}

impl std::error::Error for RtspError {}

#[derive(Debug, PartialEq, Eq)]
pub enum Parsed {
    Incomplete,
    Done { request: Request, used: usize },
}

/// Where the blank line that ends the head is: the index just after it.
fn head_end(window: &[u8]) -> Option<usize> {
    for (i, b) in window.iter().enumerate() {
        if *b == b'\n' {
            let rest = &window[i + 1..];
            if rest.starts_with(b"\n") {
                return Some(i + 2);
            }
            if rest.starts_with(b"\r\n") {
                return Some(i + 3);
            }
        }
    }
    None
}

fn parse_request_line(line: &str) -> Result<(String, String), RtspError> {
    let mut parts = line.split(' ');
    let (method, uri, proto) = match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(m), Some(u), Some(p), None) => (m, u, p),
        _ => return Err(RtspError::Malformed),
    };
    let method_ok = !method.is_empty() && method.len() <= MAX_METHOD && method.bytes().all(|b| b.is_ascii_uppercase() || b == b'_');
    let uri_ok = !uri.is_empty() && uri.len() <= MAX_URI && uri.bytes().all(|b| (0x21..=0x7e).contains(&b));
    if !method_ok || !uri_ok || !proto.starts_with("RTSP/") {
        return Err(RtspError::Malformed);
    }
    Ok((method.to_string(), uri.to_string()))
}

/// Looks at the bytes that came in so far. `used` is how many of them this request took.
pub fn parse(buf: &[u8]) -> Result<Parsed, RtspError> {
    // Empty lines before the request line are skipped, but they count against the head limit like anything else.
    let mut skipped = 0usize;
    loop {
        let rest = &buf[skipped..];
        if rest.starts_with(b"\n") {
            skipped += 1;
        } else if rest.starts_with(b"\r\n") {
            skipped += 2;
        } else {
            break;
        }
        if skipped > MAX_HEAD {
            return Err(RtspError::TooLarge);
        }
    }
    let rest = &buf[skipped..];
    let window = &rest[..rest.len().min(MAX_HEAD)];
    let end = match head_end(window) {
        Some(e) => e,
        None if rest.len() >= MAX_HEAD => return Err(RtspError::TooLarge),
        None => return Ok(Parsed::Incomplete),
    };
    let head = std::str::from_utf8(&window[..end]).map_err(|_| RtspError::Malformed)?;
    let mut lines = head.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l));
    let (method, uri) = parse_request_line(lines.next().ok_or(RtspError::Malformed)?)?;
    let mut headers = Vec::new();
    for line in lines {
        if line.is_empty() {
            break;
        }
        if headers.len() >= MAX_HEADERS {
            return Err(RtspError::TooLarge);
        }
        let (name, value) = line.split_once(':').ok_or(RtspError::Malformed)?;
        let name = name.trim();
        if name.is_empty() {
            return Err(RtspError::Malformed);
        }
        headers.push((name.to_string(), value.trim().to_string()));
    }
    let mut request = Request { method, uri, headers, body: Vec::new() };
    let length = match request.header("Content-Length") {
        None => 0,
        Some(v) => {
            if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
                return Err(RtspError::Malformed);
            }
            // All digits but too many for a usize is a huge number, not a malformed one.
            v.parse::<usize>().map_err(|_| RtspError::TooLarge)?
        }
    };
    if length > MAX_BODY {
        return Err(RtspError::TooLarge);
    }
    let total = skipped + end + length;
    if buf.len() < total {
        return Ok(Parsed::Incomplete);
    }
    request.body = buf[skipped + end..total].to_vec();
    Ok(Parsed::Done { request, used: total })
}

#[derive(Clone, Debug)]
pub struct Response {
    code: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

fn clean(s: &str) -> String {
    s.chars().filter(|c| *c != '\r' && *c != '\n').collect()
}

impl Response {
    pub fn ok() -> Response {
        Response::status(200)
    }

    pub fn status(code: u16) -> Response {
        Response { code, headers: Vec::new(), body: Vec::new() }
    }

    /// CR and LF are dropped from name and value: a value echoed from a request must not be able to add lines to the response.
    pub fn header(mut self, name: &str, value: &str) -> Response {
        self.headers.push((clean(name), clean(value)));
        self
    }

    pub fn body(mut self, content_type: &str, body: Vec<u8>) -> Response {
        self = self.header("Content-Type", content_type);
        self.body = body;
        self
    }

    fn reason(&self) -> &'static str {
        match self.code {
            200 => "OK",
            400 => "Bad Request",
            401 => "Unauthorized",
            413 => "Request Entity Too Large",
            453 => "Not Enough Bandwidth",
            454 => "Session Not Found",
            455 => "Method Not Valid in This State",
            461 => "Unsupported Transport",
            500 => "Internal Server Error",
            501 => "Not Implemented",
            _ => "Error",
        }
    }

    /// `RTSP/1.0 200 OK`, then `CSeq` (when given), `Server: AirTunes/105.1`, the headers, `Content-Length` (always), blank line, body.
    pub fn to_bytes(&self, cseq: Option<&str>) -> Vec<u8> {
        let mut out = format!("RTSP/1.0 {} {}\r\n", self.code, self.reason());
        if let Some(c) = cseq {
            out.push_str(&format!("CSeq: {}\r\n", clean(c)));
        }
        out.push_str("Server: AirTunes/105.1\r\n");
        for (n, v) in &self.headers {
            out.push_str(&format!("{}: {}\r\n", n, v));
        }
        out.push_str(&format!("Content-Length: {}\r\n\r\n", self.body.len()));
        let mut bytes = out.into_bytes();
        bytes.extend_from_slice(&self.body);
        bytes
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Transport {
    pub control_port: Option<u16>,
    pub timing_port: Option<u16>,
}

fn port(v: &str) -> Option<u16> {
    v.trim().parse::<u16>().ok().filter(|p| *p != 0)
}

/// From `RTP/AVP/UDP;unicast;interleaved=0-1;mode=record;control_port=6001;timing_port=6002`. Unknown parts are skipped.
pub fn parse_transport(value: &str) -> Transport {
    let mut t = Transport::default();
    for part in value.split(';') {
        if let Some((k, v)) = part.split_once('=') {
            let k = k.trim();
            if k.eq_ignore_ascii_case("control_port") {
                t.control_port = port(v);
            } else if k.eq_ignore_ascii_case("timing_port") {
                t.timing_port = port(v);
            }
        }
    }
    t
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RtpInfo {
    pub seq: Option<u16>,
    pub rtptime: Option<u32>,
}

/// From `seq=1234;rtptime=567890`.
pub fn parse_rtp_info(value: &str) -> RtpInfo {
    let mut info = RtpInfo::default();
    for part in value.split(';') {
        if let Some((k, v)) = part.split_once('=') {
            let k = k.trim();
            if k.eq_ignore_ascii_case("seq") {
                info.seq = v.trim().parse().ok();
            } else if k.eq_ignore_ascii_case("rtptime") {
                info.rtptime = v.trim().parse().ok();
            }
        }
    }
    info
}

/// The lines of a `text/parameters` body: `volume: -20.5`. Name lowercased and trimmed, value trimmed. At most 16 lines are kept.
pub fn parse_parameters(body: &[u8]) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(body);
    let mut out = Vec::new();
    for line in text.split('\n') {
        if out.len() >= MAX_PARAMETER_LINES {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            let name = name.trim().to_lowercase();
            if !name.is_empty() {
                out.push((name, value.trim().to_string()));
            }
        }
    }
    out
}

/// A sender gives the volume in decibel: -30.0 (softest) to 0.0 (full), -144.0 for mute. To a factor 0.0 to 1.0, squared so a slider feels even.
pub fn gain_of_volume(db: f32) -> f32 {
    if db.is_nan() || db <= -30.0 {
        return 0.0;
    }
    if db >= 0.0 {
        return 1.0;
    }
    let p = (db + 30.0) / 30.0;
    p * p
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPTIONS: &[u8] = b"OPTIONS * RTSP/1.0\r\nCSeq: 1\r\nUser-Agent: iTunes/12\r\nApple-Challenge: abcd\r\n\r\n";

    fn done(buf: &[u8]) -> (Request, usize) {
        match parse(buf) {
            Ok(Parsed::Done { request, used }) => (request, used),
            other => panic!("expected Done, got {:?}", other),
        }
    }

    #[test]
    fn full_options_request() {
        let (r, used) = done(OPTIONS);
        assert_eq!(used, OPTIONS.len());
        assert_eq!(r.method, "OPTIONS");
        assert_eq!(r.uri, "*");
        assert_eq!(r.headers.len(), 3);
        assert_eq!(r.header("cseq"), Some("1"));
        assert!(r.body.is_empty());
    }

    #[test]
    fn bare_lf_is_accepted() {
        let (r, used) = done(b"OPTIONS * RTSP/1.0\nCSeq: 7\n\n");
        assert_eq!(used, 28);
        assert_eq!(r.header("CSeq"), Some("7"));
    }

    #[test]
    fn split_at_every_byte() {
        for cut in 0..OPTIONS.len() {
            assert_eq!(parse(&OPTIONS[..cut]), Ok(Parsed::Incomplete), "cut at {}", cut);
        }
        assert!(matches!(parse(OPTIONS), Ok(Parsed::Done { .. })));
    }

    #[test]
    fn split_with_body_at_every_byte() {
        let msg = b"SET_PARAMETER rtsp://x/1 RTSP/1.0\r\nCSeq: 3\r\nContent-Length: 10\r\n\r\nvolume: -1";
        for cut in 0..msg.len() {
            assert_eq!(parse(&msg[..cut]), Ok(Parsed::Incomplete), "cut at {}", cut);
        }
        let (r, used) = done(msg);
        assert_eq!(used, msg.len());
        assert_eq!(r.body, b"volume: -1");
    }

    #[test]
    fn two_requests_in_one_buffer() {
        let mut buf = OPTIONS.to_vec();
        buf.extend_from_slice(b"TEARDOWN rtsp://x/1 RTSP/1.0\r\nCSeq: 2\r\n\r\n");
        let (a, used) = done(&buf);
        assert_eq!(a.method, "OPTIONS");
        assert_eq!(used, OPTIONS.len());
        let (b, used2) = done(&buf[used..]);
        assert_eq!(b.method, "TEARDOWN");
        assert_eq!(used + used2, buf.len());
    }

    #[test]
    fn leading_empty_lines_are_skipped_and_counted() {
        let mut buf = b"\r\n\n\r\n".to_vec();
        buf.extend_from_slice(OPTIONS);
        let (r, used) = done(&buf);
        assert_eq!(r.method, "OPTIONS");
        assert_eq!(used, buf.len());
        assert_eq!(parse(b"\r\n\r\n"), Ok(Parsed::Incomplete));
        assert_eq!(parse(b"\r"), Ok(Parsed::Incomplete));
        assert_eq!(parse(b""), Ok(Parsed::Incomplete));
    }

    #[test]
    fn only_empty_lines_run_into_the_head_limit() {
        let buf = vec![b'\n'; MAX_HEAD + 10];
        assert_eq!(parse(&buf), Err(RtspError::TooLarge));
    }

    #[test]
    fn body_handling() {
        let msg = b"ANNOUNCE rtsp://x/1 RTSP/1.0\r\nCSeq: 2\r\nContent-Length: 4\r\n\r\nabcdEXTRA";
        let (r, used) = done(msg);
        assert_eq!(r.body, b"abcd");
        assert_eq!(used, msg.len() - 5);
        let (r0, _) = done(b"OPTIONS * RTSP/1.0\r\nContent-Length: 0\r\n\r\n");
        assert!(r0.body.is_empty());
        let (r1, _) = done(b"OPTIONS * RTSP/1.0\r\ncontent-length:   3 \r\n\r\nxyz");
        assert_eq!(r1.body, b"xyz");
    }

    #[test]
    fn head_too_long() {
        let mut buf = b"OPTIONS * RTSP/1.0\r\nX: ".to_vec();
        buf.extend(std::iter::repeat_n(b'a', MAX_HEAD));
        buf.extend_from_slice(b"\r\n\r\n");
        assert_eq!(parse(&buf), Err(RtspError::TooLarge));
        // a head that exactly fits is fine
        let mut ok = b"OPTIONS * RTSP/1.0\r\nX: ".to_vec();
        let pad = MAX_HEAD - ok.len() - 4;
        ok.extend(std::iter::repeat_n(b'a', pad));
        ok.extend_from_slice(b"\r\n\r\n");
        assert_eq!(ok.len(), MAX_HEAD);
        assert!(matches!(parse(&ok), Ok(Parsed::Done { .. })));
    }

    #[test]
    fn too_many_headers() {
        let mut buf = b"OPTIONS * RTSP/1.0\r\n".to_vec();
        for i in 0..MAX_HEADERS {
            buf.extend_from_slice(format!("H{}: v\r\n", i).as_bytes());
        }
        let mut exact = buf.clone();
        exact.extend_from_slice(b"\r\n");
        assert!(matches!(parse(&exact), Ok(Parsed::Done { .. })));
        buf.extend_from_slice(b"One-More: v\r\n\r\n");
        assert_eq!(parse(&buf), Err(RtspError::TooLarge));
    }

    #[test]
    fn body_limits_and_bad_length() {
        let big = format!("ANNOUNCE x RTSP/1.0\r\nContent-Length: {}\r\n\r\n", MAX_BODY + 1);
        assert_eq!(parse(big.as_bytes()), Err(RtspError::TooLarge));
        let huge = "ANNOUNCE x RTSP/1.0\r\nContent-Length: 99999999999999999999999999\r\n\r\n";
        assert_eq!(parse(huge.as_bytes()), Err(RtspError::TooLarge));
        let max = format!("ANNOUNCE x RTSP/1.0\r\nContent-Length: {}\r\n\r\n", MAX_BODY);
        assert_eq!(parse(max.as_bytes()), Ok(Parsed::Incomplete));
        for bad in ["abc", "-1", "+5", "1.5", "", "0x10"] {
            let m = format!("ANNOUNCE x RTSP/1.0\r\nContent-Length: {}\r\n\r\n", bad);
            assert_eq!(parse(m.as_bytes()), Err(RtspError::Malformed), "{:?}", bad);
        }
    }

    #[test]
    fn bad_request_lines() {
        for line in [
            "options * RTSP/1.0",
            "OPTIONS * HTTP/1.1",
            "OPTIONS *",
            "OPTIONS * RTSP/1.0 extra",
            "OPTIONS  * RTSP/1.0",
            " OPTIONS * RTSP/1.0",
            "OPT1ONS * RTSP/1.0",
            "OPTIONS \u{e9} RTSP/1.0",
            "",
        ] {
            let m = format!("{}\r\nCSeq: 1\r\n\r\n", line);
            let r = parse(m.as_bytes());
            if line.is_empty() {
                // an empty first line is just skipped, and then "CSeq: 1" is not a request line
                assert_eq!(r, Err(RtspError::Malformed));
            } else {
                assert_eq!(r, Err(RtspError::Malformed), "{:?}", line);
            }
        }
        let long_uri = format!("OPTIONS {} RTSP/1.0\r\n\r\n", "a".repeat(1025));
        assert_eq!(parse(long_uri.as_bytes()), Err(RtspError::Malformed));
        let long_method = format!("{} * RTSP/1.0\r\n\r\n", "A".repeat(33));
        assert_eq!(parse(long_method.as_bytes()), Err(RtspError::Malformed));
        assert!(matches!(parse(b"SET_PARAMETER * RTSP/1.0\r\n\r\n"), Ok(Parsed::Done { .. })));
    }

    #[test]
    fn header_without_colon_and_garbage() {
        assert_eq!(parse(b"OPTIONS * RTSP/1.0\r\nNo colon here\r\n\r\n"), Err(RtspError::Malformed));
        assert_eq!(parse(b"OPTIONS * RTSP/1.0\r\n: value\r\n\r\n"), Err(RtspError::Malformed));
        let garbage: Vec<u8> = (0..200u32).map(|i| (i * 37 % 256) as u8).chain(*b"\n\n").collect();
        assert!(parse(&garbage).is_err());
        assert_eq!(parse(b"OPTIONS * RTSP/1.0\r\nX: \xff\xfe\r\n\r\n"), Err(RtspError::Malformed));
    }

    #[test]
    fn long_run_without_newline() {
        let buf = vec![b'A'; 100 * 1024];
        assert_eq!(parse(&buf), Err(RtspError::TooLarge));
        assert_eq!(parse(&buf[..MAX_HEAD - 1]), Ok(Parsed::Incomplete));
        assert_eq!(parse(&buf[..MAX_HEAD]), Err(RtspError::TooLarge));
    }

    #[test]
    fn header_lookup_ignores_case_and_takes_first() {
        let (r, _) = done(b"OPTIONS * RTSP/1.0\r\nX-Thing:   one  \r\nx-thing: two\r\n\r\n");
        assert_eq!(r.header("X-THING"), Some("one"));
        assert_eq!(r.header("x-thing"), Some("one"));
        assert_eq!(r.header("missing"), None);
    }

    #[test]
    fn response_bytes_exact() {
        let bytes = Response::ok().header("Public", "OPTIONS, ANNOUNCE").to_bytes(Some("5"));
        assert_eq!(
            String::from_utf8(bytes).unwrap(),
            "RTSP/1.0 200 OK\r\nCSeq: 5\r\nServer: AirTunes/105.1\r\nPublic: OPTIONS, ANNOUNCE\r\nContent-Length: 0\r\n\r\n"
        );
        let with_body = Response::status(453).body("text/plain", b"hi".to_vec()).to_bytes(None);
        assert_eq!(
            String::from_utf8(with_body).unwrap(),
            "RTSP/1.0 453 Not Enough Bandwidth\r\nServer: AirTunes/105.1\r\nContent-Type: text/plain\r\nContent-Length: 2\r\n\r\nhi"
        );
    }

    #[test]
    fn response_reasons() {
        for (code, text) in [(400, "Bad Request"), (401, "Unauthorized"), (454, "Session Not Found"), (461, "Unsupported Transport"), (501, "Not Implemented"), (999, "Error")] {
            let s = String::from_utf8(Response::status(code).to_bytes(None)).unwrap();
            assert!(s.starts_with(&format!("RTSP/1.0 {} {}\r\n", code, text)), "{}", s);
        }
    }

    #[test]
    fn crlf_injection_is_neutralised() {
        let bytes = Response::ok().header("X-Echo", "a\r\nEvil: 1\r\n\r\nbody").header("Bad\r\nName", "v").to_bytes(Some("1\r\nEvil: 2"));
        let s = String::from_utf8(bytes).unwrap();
        assert_eq!(s.matches("\r\n").count(), 7, "{:?}", s);
        assert!(s.contains("CSeq: 1Evil: 2\r\n"));
        assert!(s.contains("X-Echo: aEvil: 1body\r\n"));
        assert!(s.contains("BadName: v\r\n"));
        assert!(!s.contains("\nEvil"));
    }

    #[test]
    fn transport_cases() {
        let t = parse_transport("RTP/AVP/UDP;unicast;interleaved=0-1;mode=record;control_port=6001;timing_port=6002");
        assert_eq!(t, Transport { control_port: Some(6001), timing_port: Some(6002) });
        assert_eq!(parse_transport("RTP/AVP/UDP;unicast;control_port=0;timing_port=abc"), Transport::default());
        assert_eq!(parse_transport("control_port=70000;timing_port=-1"), Transport::default());
        assert_eq!(parse_transport(" Control_Port = 5 ;;;=;=="), Transport { control_port: Some(5), timing_port: None });
        assert_eq!(parse_transport(""), Transport::default());
    }

    #[test]
    fn rtp_info_cases() {
        assert_eq!(parse_rtp_info("seq=1234;rtptime=567890"), RtpInfo { seq: Some(1234), rtptime: Some(567890) });
        assert_eq!(parse_rtp_info("seq=65536;rtptime=4294967296"), RtpInfo::default());
        assert_eq!(parse_rtp_info("seq=65535; rtptime=4294967295"), RtpInfo { seq: Some(65535), rtptime: Some(4294967295) });
        assert_eq!(parse_rtp_info("nonsense;;=;seq"), RtpInfo::default());
    }

    #[test]
    fn parameters_cases() {
        let p = parse_parameters(b"volume: -20.5\r\nProgress: 1/2/3\r\nno colon\r\n: empty name\r\n");
        assert_eq!(p, vec![("volume".to_string(), "-20.5".to_string()), ("progress".to_string(), "1/2/3".to_string())]);
        let many: String = (0..40).map(|i| format!("k{}: v\n", i)).collect();
        assert_eq!(parse_parameters(many.as_bytes()).len(), 16);
        assert!(parse_parameters(b"").is_empty());
        assert!(parse_parameters(&[0xff, 0xfe, 0x00]).is_empty());
    }

    #[test]
    fn volume_cases() {
        assert_eq!(gain_of_volume(-144.0), 0.0);
        assert_eq!(gain_of_volume(-30.0), 0.0);
        assert_eq!(gain_of_volume(-100.0), 0.0);
        assert_eq!(gain_of_volume(0.0), 1.0);
        assert_eq!(gain_of_volume(12.0), 1.0);
        assert_eq!(gain_of_volume(f32::NAN), 0.0);
        assert_eq!(gain_of_volume(f32::NEG_INFINITY), 0.0);
        assert_eq!(gain_of_volume(f32::INFINITY), 1.0);
        assert!((gain_of_volume(-15.0) - 0.25).abs() < 1e-6);
    }
}
