//! RTP datagrams of AirPlay 1: sound packets, the sync and resend packets on the control port, and the two packets this receiver sends.
//!
//! Everything is read by fixed offsets after a length check, and anything that is not exactly what it should be gives `None`, since any
//! device on the network can send UDP to these ports.

pub const MAX_DATAGRAM: usize = 2048; // a sound packet is under 1500 bytes; the read buffer needs no more

const HEADER: usize = 12;
const PT_AUDIO: u8 = 96;
const PT_SYNC: u8 = 84;
const PT_RESEND: u8 = 86;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioPacket<'a> {
    pub seq: u16,
    pub timestamp: u32,
    pub marker: bool,
    pub payload: &'a [u8],
}

/// A sound packet: 12 bytes of header and the payload (may not be empty).
pub fn parse_audio(datagram: &[u8]) -> Option<AudioPacket<'_>> {
    if datagram.len() <= HEADER || datagram.len() > MAX_DATAGRAM {
        return None;
    }
    if datagram[0] >> 6 != 2 || datagram[1] & 0x7f != PT_AUDIO {
        return None;
    }
    Some(AudioPacket {
        seq: u16::from_be_bytes([datagram[2], datagram[3]]),
        timestamp: u32::from_be_bytes([datagram[4], datagram[5], datagram[6], datagram[7]]),
        marker: datagram[1] & 0x80 != 0,
        payload: &datagram[HEADER..],
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sync {
    /// Set on the first one after a start or a jump.
    pub first: bool,
    /// The sample that should be heard at the moment this was sent.
    pub now_playing: u32,
    pub ntp: u64,
    /// The timestamp of the next sound packet.
    pub next: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control<'a> {
    Sync(Sync),
    Resent(AudioPacket<'a>),
}

/// On the control port. A sync is 20 bytes of type 84; a resent packet is type 86 with the whole original sound packet after 4 bytes.
pub fn parse_control(datagram: &[u8]) -> Option<Control<'_>> {
    if datagram.len() < 2 || datagram.len() > MAX_DATAGRAM {
        return None;
    }
    match datagram[1] & 0x7f {
        PT_SYNC => {
            if datagram.len() < 20 || (datagram[0] != 0x80 && datagram[0] != 0x90) {
                return None;
            }
            let d = datagram;
            Some(Control::Sync(Sync {
                first: d[0] == 0x90,
                now_playing: u32::from_be_bytes([d[4], d[5], d[6], d[7]]),
                ntp: u64::from_be_bytes([d[8], d[9], d[10], d[11], d[12], d[13], d[14], d[15]]),
                next: u32::from_be_bytes([d[16], d[17], d[18], d[19]]),
            }))
        }
        PT_RESEND => {
            if datagram[0] >> 6 != 2 || datagram.len() <= 4 {
                return None;
            }
            parse_audio(&datagram[4..]).map(Control::Resent)
        }
        _ => None,
    }
}

/// Asks for `count` packets again from `first`.
pub fn resend_request(own_seq: u16, first: u16, count: u16) -> [u8; 8] {
    let (a, b, c) = (own_seq.to_be_bytes(), first.to_be_bytes(), count.to_be_bytes());
    [0x80, 0xD5, a[0], a[1], b[0], b[1], c[0], c[1]]
}

/// A timing request, 32 bytes, with our clock in the last 8.
pub fn timing_request(ntp: u64) -> [u8; 32] {
    let mut out = [0u8; 32];
    out[0] = 0x80;
    out[1] = 0xD2;
    out[3] = 0x07;
    out[24..32].copy_from_slice(&ntp.to_be_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audio(marker: bool, seq: u16, ts: u32, payload: &[u8]) -> Vec<u8> {
        let mut v = vec![0x80, if marker { 0xE0 } else { 0x60 }];
        v.extend_from_slice(&seq.to_be_bytes());
        v.extend_from_slice(&ts.to_be_bytes());
        v.extend_from_slice(&[1, 2, 3, 4]);
        v.extend_from_slice(payload);
        v
    }

    fn sync(first: bool) -> Vec<u8> {
        let mut v = vec![if first { 0x90 } else { 0x80 }, 0xD4, 0, 7];
        v.extend_from_slice(&1000u32.to_be_bytes());
        v.extend_from_slice(&0x0102030405060708u64.to_be_bytes());
        v.extend_from_slice(&2000u32.to_be_bytes());
        v
    }

    #[test]
    fn audio_ok() {
        let d = audio(true, 65535, 0xFFFF_FF00, b"xyz");
        let p = parse_audio(&d).unwrap();
        assert_eq!((p.seq, p.timestamp, p.marker, p.payload), (65535, 0xFFFF_FF00, true, &b"xyz"[..]));
        assert!(!parse_audio(&audio(false, 1, 2, b"a")).unwrap().marker);
    }

    #[test]
    fn audio_rejects() {
        let good = audio(false, 1, 2, b"abc");
        for n in 0..=12 {
            assert_eq!(parse_audio(&good[..n]), None, "len {}", n);
        }
        assert!(parse_audio(&good[..13]).is_some());
        let mut v = good.clone();
        v[0] = 0x40;
        assert_eq!(parse_audio(&v), None);
        v[0] = 0xC0;
        assert_eq!(parse_audio(&v), None);
        let mut t = good.clone();
        t[1] = 0x61;
        assert_eq!(parse_audio(&t), None);
        let big = audio(false, 1, 2, &vec![0u8; MAX_DATAGRAM - 12]);
        assert_eq!(big.len(), MAX_DATAGRAM);
        assert!(parse_audio(&big).is_some());
        let bigger = audio(false, 1, 2, &vec![0u8; MAX_DATAGRAM - 11]);
        assert_eq!(parse_audio(&bigger), None);
        // extension and csrc bits do not matter to this receiver, version does
        assert_eq!(parse_audio(&[]), None);
    }

    #[test]
    fn sync_ok_and_truncations() {
        let d = sync(false);
        assert_eq!(parse_control(&d), Some(Control::Sync(Sync { first: false, now_playing: 1000, ntp: 0x0102030405060708, next: 2000 })));
        match parse_control(&sync(true)) {
            Some(Control::Sync(s)) => assert!(s.first),
            other => panic!("{:?}", other),
        }
        for n in 0..20 {
            assert_eq!(parse_control(&d[..n]), None, "len {}", n);
        }
        let mut bad = d.clone();
        bad[0] = 0xA0;
        assert_eq!(parse_control(&bad), None);
        bad[0] = 0x81;
        assert_eq!(parse_control(&bad), None);
        let mut other = d.clone();
        other[1] = 0xD3;
        assert_eq!(parse_control(&other), None);
        let mut long = d.clone();
        long.resize(MAX_DATAGRAM + 1, 0);
        assert_eq!(parse_control(&long), None);
    }

    #[test]
    fn resent_ok_and_truncations() {
        let inner = audio(false, 77, 5000, b"pcm!");
        let mut d = vec![0x80, 0xD6, 0, 1];
        d.extend_from_slice(&inner);
        match parse_control(&d) {
            Some(Control::Resent(p)) => assert_eq!((p.seq, p.timestamp, p.payload), (77, 5000, &b"pcm!"[..])),
            other => panic!("{:?}", other),
        }
        for n in 0..16 {
            assert_eq!(parse_control(&d[..n]), None, "len {}", n);
        }
        assert!(parse_control(&d[..17]).is_some());
        // the inner packet must itself be a sound packet
        let mut wrong = d.clone();
        wrong[5] = 0x61;
        assert_eq!(parse_control(&wrong), None);
        let mut v = d.clone();
        v[0] = 0x00;
        assert_eq!(parse_control(&v), None);
        let mut long = d.clone();
        long.resize(MAX_DATAGRAM + 1, 0);
        assert_eq!(parse_control(&long), None);
    }

    #[test]
    fn requests() {
        assert_eq!(resend_request(0x0102, 0x0304, 0x0506), [0x80, 0xD5, 1, 2, 3, 4, 5, 6]);
        let t = timing_request(0x1122334455667788);
        assert_eq!(t.len(), 32);
        assert_eq!(&t[..8], &[0x80, 0xD2, 0, 7, 0, 0, 0, 0]);
        assert!(t[8..24].iter().all(|b| *b == 0));
        assert_eq!(&t[24..], &[0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88]);
    }

    #[test]
    fn no_panic_on_any_short_input() {
        for n in 0..40 {
            for fill in [0u8, 0x80, 0xD4, 0xD6, 0xFF] {
                let d = vec![fill; n];
                let _ = parse_audio(&d);
                let _ = parse_control(&d);
            }
        }
    }
}
