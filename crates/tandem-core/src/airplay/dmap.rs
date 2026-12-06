//! DMAP, the tagged binary format a sender uses for track title, artist and album.
//!
//! An item is 4 bytes of code, 4 bytes of big endian length, then the data. The `mlit` item holds more items. Parsing never fails: whatever
//! is broken or unknown is skipped, and the work is capped (depth, item count, text length) because the bytes come from the network.

const MAX_DEPTH: usize = 4;
const MAX_ITEMS: usize = 512;
const MAX_TEXT: usize = 256;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Track {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
}

fn text(data: &[u8]) -> Option<String> {
    let s: String = String::from_utf8_lossy(data).chars().filter(|c| !c.is_control()).take(MAX_TEXT).collect();
    (!s.is_empty()).then_some(s)
}

fn walk(mut data: &[u8], depth: usize, items: &mut usize, track: &mut Track) {
    while data.len() >= 8 && *items < MAX_ITEMS {
        *items += 1;
        let code = &data[..4];
        let len = u32::from_be_bytes([data[4], data[5], data[6], data[7]]) as usize;
        let rest = &data[8..];
        if len > rest.len() {
            return; // runs past the end: the rest of this level cannot be trusted
        }
        let (payload, next) = rest.split_at(len);
        match code {
            b"mlit" if depth < MAX_DEPTH => walk(payload, depth + 1, items, track),
            b"minm" => track.title = track.title.take().or_else(|| text(payload)),
            b"asar" => track.artist = track.artist.take().or_else(|| text(payload)),
            b"asal" => track.album = track.album.take().or_else(|| text(payload)),
            _ => {}
        }
        data = next;
    }
}

/// Never fails: what is broken or unknown is skipped. Text is cut to 256 characters, and control characters are dropped.
pub fn parse(body: &[u8]) -> Track {
    let mut track = Track::default();
    let mut items = 0;
    walk(body, 0, &mut items, &mut track);
    track
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(code: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut v = code.to_vec();
        v.extend_from_slice(&(data.len() as u32).to_be_bytes());
        v.extend_from_slice(data);
        v
    }

    fn cat(parts: &[Vec<u8>]) -> Vec<u8> {
        parts.concat()
    }

    #[test]
    fn normal_body_inside_mlit() {
        let inner = cat(&[item(b"mikd", &[2]), item(b"minm", b"Song"), item(b"asar", b"Artist"), item(b"asal", "Alb\u{fc}m".as_bytes())]);
        let t = parse(&item(b"mlit", &inner));
        assert_eq!(t, Track { title: Some("Song".into()), artist: Some("Artist".into()), album: Some("Alb\u{fc}m".into()) });
    }

    #[test]
    fn top_level_items() {
        let t = parse(&cat(&[item(b"minm", b"T"), item(b"zzzz", b"ignored")]));
        assert_eq!(t, Track { title: Some("T".into()), artist: None, album: None });
    }

    #[test]
    fn length_past_the_end() {
        let mut b = item(b"minm", b"Title");
        b.extend_from_slice(b"asar");
        b.extend_from_slice(&100u32.to_be_bytes());
        b.extend_from_slice(b"short");
        let t = parse(&b);
        assert_eq!(t.title.as_deref(), Some("Title"));
        assert_eq!(t.artist, None);
        // a broken inner level stops there, the outer level goes on
        let mut inner = item(b"minm", b"In");
        inner.extend_from_slice(b"asal\xff\xff\xff\xff");
        let outer = cat(&[item(b"mlit", &inner), item(b"asar", b"Out")]);
        let t = parse(&outer);
        assert_eq!((t.title.as_deref(), t.artist.as_deref(), t.album), (Some("In"), Some("Out"), None));
    }

    #[test]
    fn deep_nesting_stops_at_four() {
        let mut body = item(b"minm", b"Deep");
        for _ in 0..4 {
            body = item(b"mlit", &body);
        }
        // four containers: the title sits at depth 4 and is still read
        assert_eq!(parse(&body).title.as_deref(), Some("Deep"));
        let five = item(b"mlit", &body);
        assert_eq!(parse(&five).title, None);
        let mut very = item(b"minm", b"x");
        for _ in 0..5000 {
            very = item(b"mlit", &very);
        }
        assert_eq!(parse(&very), Track::default());
    }

    #[test]
    fn huge_length_field() {
        let mut b = b"minm".to_vec();
        b.extend_from_slice(&(2u32 * 1024 * 1024).to_be_bytes());
        b.extend_from_slice(b"abc");
        assert_eq!(parse(&b), Track::default());
        let mut c = b"minm".to_vec();
        c.extend_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(parse(&c), Track::default());
    }

    #[test]
    fn empty_and_tiny_input() {
        assert_eq!(parse(b""), Track::default());
        for n in 0..8 {
            assert_eq!(parse(&vec![b'm'; n]), Track::default());
        }
        assert_eq!(parse(&item(b"minm", b"")), Track::default());
    }

    #[test]
    fn long_and_odd_text() {
        let long = "a".repeat(1000);
        assert_eq!(parse(&item(b"minm", long.as_bytes())).title.map(|t| t.chars().count()), Some(256));
        let multi = "\u{e9}".repeat(300);
        assert_eq!(parse(&item(b"asar", multi.as_bytes())).artist.map(|t| t.chars().count()), Some(256));
        let t = parse(&item(b"asal", b"A\x00B\nC\x07D\x7f"));
        assert_eq!(t.album.as_deref(), Some("ABCD"));
        let bad = parse(&item(b"minm", &[b'a', 0xff, b'b']));
        assert_eq!(bad.title.as_deref(), Some("a\u{fffd}b"));
    }

    #[test]
    fn item_budget() {
        // 600 unknown items, then a title: the title is past the 512 item budget
        let mut b = Vec::new();
        for _ in 0..600 {
            b.extend_from_slice(&item(b"abcd", b""));
        }
        b.extend_from_slice(&item(b"minm", b"Late"));
        assert_eq!(parse(&b).title, None);
        let mut c = Vec::new();
        for _ in 0..511 {
            c.extend_from_slice(&item(b"abcd", b""));
        }
        c.extend_from_slice(&item(b"minm", b"Fits"));
        assert_eq!(parse(&c).title.as_deref(), Some("Fits"));
    }

    #[test]
    fn garbage_never_panics() {
        let mut x = 12345u32;
        for len in 0..300 {
            let buf: Vec<u8> = (0..len)
                .map(|_| {
                    x = x.wrapping_mul(1664525).wrapping_add(1013904223);
                    (x >> 24) as u8
                })
                .collect();
            let _ = parse(&buf);
        }
    }
}
