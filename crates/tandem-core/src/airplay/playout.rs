//! The buffer between the network and the speaker.
//!
//! Sound packets arrive about two seconds before they are heard, sometimes out of order, sometimes not at all. This keeps them in order,
//! says which gaps to ask the sender for again, and hands each packet out when its moment has come. It knows nothing about sockets or
//! decoding: it is given decoded samples and `Instant`s, so tests can use made-up times. The slots are a queue that starts at the next
//! packet to play, so memory is bounded by `MAX_PACKETS` slots and a packet's slot is just its distance from the front.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub const MAX_PACKETS: usize = 1024; // about eight seconds of sound; more is never waiting

const MAX_SAMPLES: usize = 16384;
const MOVE_BACK: i16 = 64; // how far before the first packet an early straggler may still move the start back
const PROVISIONAL_DELAY: Duration = Duration::from_secs(2);
const SYNC_JUMP: i128 = 100_000_000; // ns
const SKIP_AFTER: i128 = 250_000_000; // ns
const SETTLE: Duration = Duration::from_millis(15); // swapped packets fix themselves
const RETRY_AFTER: Duration = Duration::from_millis(80);
const MAX_ASKS: u8 = 3;
const TOO_NEAR: i128 = 50_000_000; // ns
const MAX_RANGES: usize = 16;
const MAX_ASKED_PER_CALL: usize = 128;
const LATE_RUN: u32 = 32; // this many late packets in a row and nothing else: the sender started its numbering over

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub seq: u16,
    pub timestamp: u32,
    /// Interleaved samples.
    pub pcm: Vec<i16>,
    /// True when the packet never came and this is silence in its place.
    pub concealed: bool,
}

struct Held {
    timestamp: u32,
    pcm: Vec<i16>,
}

struct Slot {
    held: Option<Held>,
    seen: Instant, // when this slot was first there while empty
    asked: u8,
    last_ask: Option<Instant>,
}

impl Slot {
    fn empty(now: Instant) -> Slot {
        Slot { held: None, seen: now, asked: 0, last_ask: None }
    }
}

#[derive(Clone, Copy)]
struct Anchor {
    ts: u32,
    at: Instant,
    provisional: bool,
}

pub struct Playout {
    rate: u32,
    channels: usize,
    fpp: u32,
    next: Option<(u16, u32)>,
    slots: VecDeque<Slot>,
    held: usize,
    anchor: Option<Anchor>,
    popped: bool,
    floor: Option<u16>,
    late_run: u32,
}

fn signed_ns(a: Instant, b: Instant) -> i128 {
    if a >= b { a.duration_since(b).as_nanos() as i128 } else { -(b.duration_since(a).as_nanos() as i128) }
}

impl Playout {
    pub fn new(rate: u32, channels: u8, frames_per_packet: u32) -> Playout {
        Playout {
            rate: rate.max(1),
            channels: channels.clamp(1, 2) as usize,
            fpp: frames_per_packet.max(1),
            next: None,
            slots: VecDeque::new(),
            held: 0,
            anchor: None,
            popped: false,
            floor: None,
            late_run: 0,
        }
    }

    fn due(&self, anchor: &Anchor, ts: u32) -> Option<Instant> {
        let diff = ts.wrapping_sub(anchor.ts) as i32 as i64;
        let nanos = (diff.unsigned_abs() as u128 * 1_000_000_000 / self.rate as u128) as u64;
        let d = Duration::from_nanos(nanos);
        if diff >= 0 { anchor.at.checked_add(d) } else { anchor.at.checked_sub(d) }
    }

    fn fill_to(&mut self, index: usize, now: Instant) {
        while self.slots.len() <= index {
            self.slots.push_back(Slot::empty(now));
        }
    }

    /// A packet came in, for the first time or resent. False when it was not kept: late, double, or before the point of the last flush.
    pub fn push(&mut self, seq: u16, timestamp: u32, pcm: Vec<i16>, now: Instant) -> bool {
        if pcm.is_empty() || pcm.len() > MAX_SAMPLES {
            return false;
        }
        if let Some(n) = self.floor {
            if (seq.wrapping_sub(n) as i16) < 0 {
                return false;
            }
            self.floor = None;
        }
        let held = Held { timestamp, pcm };
        match self.next {
            None => {
                self.slots.clear();
                self.held = 0;
                self.next = Some((seq, timestamp));
                self.slots.push_back(Slot::empty(now));
                self.store(0, held);
            }
            Some((next_seq, _)) => {
                let d = seq.wrapping_sub(next_seq) as i16;
                if d < 0 {
                    let back = d.unsigned_abs() as usize;
                    if self.popped || d < -MOVE_BACK || self.slots.len() + back > MAX_PACKETS {
                        // A sender that starts over at a lower number without saying so would be refused for ever. One late packet is
                        // a straggler, a row of them with nothing else in between is the new start.
                        self.late_run += 1;
                        if self.late_run < LATE_RUN {
                            return false;
                        }
                        self.slots.clear();
                        self.held = 0;
                        self.popped = false;
                        self.slots.push_back(Slot::empty(now));
                    } else {
                        for _ in 0..back {
                            self.slots.push_front(Slot::empty(now));
                        }
                    }
                    self.next = Some((seq, timestamp));
                    self.store(0, held);
                } else if (d as usize) < MAX_PACKETS {
                    let i = d as usize;
                    self.fill_to(i, now);
                    if self.slots[i].held.is_some() {
                        return false;
                    }
                    self.store(i, held);
                } else {
                    // The stream jumped without saying so. The time mapping stays, it is about the clock and not the numbering.
                    self.slots.clear();
                    self.held = 0;
                    self.next = Some((seq, timestamp));
                    self.slots.push_back(Slot::empty(now));
                    self.store(0, held);
                }
            }
        }
        self.late_run = 0;
        if self.anchor.is_none() {
            self.anchor = Some(Anchor { ts: timestamp, at: now + PROVISIONAL_DELAY, provisional: true });
        }
        true
    }

    fn store(&mut self, index: usize, held: Held) {
        if let Some(slot) = self.slots.get_mut(index) {
            if slot.held.is_none() {
                self.held += 1;
            }
            slot.held = Some(held);
        }
    }

    /// The sender said which sample (`now_playing`) should be heard at this moment.
    pub fn sync(&mut self, now_playing: u32, now: Instant) {
        // The network only ever delays a sync, so a sample that says "earlier" is closer to the truth. A later one is mostly jitter, and
        // only a slow part of it (clock drift) is followed.
        let fresh = Anchor { ts: now_playing, at: now, provisional: false };
        let Some(current) = self.anchor else {
            self.anchor = Some(fresh);
            return;
        };
        if current.provisional {
            self.anchor = Some(fresh);
            return;
        }
        match self.due(&current, now_playing) {
            None => self.anchor = Some(fresh),
            Some(due) => {
                let delta = signed_ns(now, due);
                if delta < 0 || delta > SYNC_JUMP {
                    self.anchor = Some(fresh);
                } else {
                    let step = Duration::from_nanos((delta / 8) as u64);
                    let at = current.at.checked_add(step).unwrap_or(current.at);
                    self.anchor = Some(Anchor { at, ..current });
                }
            }
        }
    }

    /// Gaps to ask the sender for again, as (first seq, count).
    pub fn missing(&mut self, now: Instant) -> Vec<(u16, u16)> {
        let mut out: Vec<(u16, u16)> = Vec::new();
        let (Some((next_seq, next_ts)), Some(anchor)) = (self.next, self.anchor) else { return out };
        let Some(highest) = self.slots.iter().rposition(|s| s.held.is_some()) else { return out };
        let mut cur: Option<(u16, u16)> = None;
        let mut last: Option<usize> = None;
        let mut total = 0usize;
        for i in 0..highest {
            let ts = next_ts.wrapping_add((i as u32).wrapping_mul(self.fpp));
            let far_enough = self.due(&anchor, ts).is_some_and(|d| signed_ns(d, now) > TOO_NEAR);
            let slot = &mut self.slots[i];
            let wanted = far_enough
                && slot.held.is_none()
                && slot.asked < MAX_ASKS
                && now.saturating_duration_since(slot.seen) >= SETTLE
                && slot.last_ask.is_none_or(|l| now.saturating_duration_since(l) >= RETRY_AFTER);
            if !wanted {
                continue;
            }
            let joins = cur.is_some() && last.is_some_and(|l| l + 1 == i);
            if !joins {
                if let Some(c) = cur.take() {
                    out.push(c);
                }
                if out.len() >= MAX_RANGES {
                    break;
                }
            }
            if total >= MAX_ASKED_PER_CALL {
                break;
            }
            slot.asked += 1;
            slot.last_ask = Some(now);
            total += 1;
            last = Some(i);
            match cur.as_mut() {
                Some(c) if joins => c.1 += 1,
                _ => cur = Some((next_seq.wrapping_add(i as u16), 1)),
            }
        }
        if let Some(c) = cur {
            out.push(c);
        }
        out
    }

    /// Takes the front slot and moves `next` on by one packet.
    fn advance(&mut self) -> Option<Held> {
        let (seq, ts) = self.next?;
        let held = self.slots.pop_front().and_then(|s| s.held);
        // A packet that came knows its own timestamp; for one that did not, the count is the best guess.
        let (base, frames) = match &held {
            Some(h) => (h.timestamp, (h.pcm.len() / self.channels).max(1) as u32),
            None => (ts, self.fpp),
        };
        if held.is_some() {
            self.held -= 1;
        }
        self.next = Some((seq.wrapping_add(1), base.wrapping_add(frames)));
        held
    }

    /// The next packet once its moment (minus `lead`, the delay of the speaker behind this buffer) has come. Silence in its place when it
    /// never arrived. None when nothing is due.
    pub fn pop(&mut self, now: Instant, lead: Duration) -> Option<Frame> {
        let lead_ns = lead.as_nanos() as i128;
        loop {
            let (seq, counted) = self.next?;
            let anchor = self.anchor?;
            // The moment of a packet that is here comes from its own timestamp, so a sender that skips ahead in time is followed.
            let ts = self.slots.front().and_then(|s| s.held.as_ref()).map_or(counted, |h| h.timestamp);
            let due = self.due(&anchor, ts)?;
            // The packet is due `lead` early, so the speaker behind this buffer has it in time.
            let lateness = signed_ns(now, due) + lead_ns;
            if lateness < 0 {
                return None;
            }
            let present = self.slots.front().is_some_and(|s| s.held.is_some());
            let later = self.held > usize::from(present);
            if lateness > SKIP_AFTER && later {
                // After a stall the past is dropped, not played in a burst.
                self.advance();
                continue;
            }
            if present {
                let h = self.advance()?;
                self.popped = true;
                return Some(Frame { seq, timestamp: h.timestamp, pcm: h.pcm, concealed: false });
            }
            if !later {
                return None; // the sender simply stopped: no silence forever
            }
            self.advance();
            self.popped = true;
            return Some(Frame { seq, timestamp: ts, pcm: vec![0; self.fpp as usize * self.channels], concealed: true });
        }
    }

    /// Pause or jump: forget what waits. With `until`, packets numbered before it that still arrive are refused.
    pub fn flush(&mut self, until: Option<u16>) {
        self.slots.clear();
        self.held = 0;
        self.next = None;
        self.anchor = None;
        self.popped = false;
        self.floor = until;
        self.late_run = 0;
    }

    pub fn waiting(&self) -> usize {
        self.held
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FPP: u32 = 352;

    fn pl() -> Playout {
        Playout::new(44100, 2, FPP)
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn pcm(seq: u16) -> Vec<i16> {
        vec![seq as i16; 2 * FPP as usize]
    }

    fn ts(seq: u16) -> u32 {
        (seq as u32).wrapping_mul(FPP)
    }

    fn push(p: &mut Playout, seq: u16, now: Instant) -> bool {
        p.push(seq, ts(seq), pcm(seq), now)
    }

    fn seqs(p: &mut Playout, now: Instant) -> Vec<u16> {
        let mut v = Vec::new();
        while let Some(f) = p.pop(now, Duration::ZERO) {
            v.push(f.seq);
        }
        v
    }

    #[test]
    fn in_order_at_the_right_moments() {
        let t0 = Instant::now();
        let mut p = pl();
        for s in 0..5 {
            assert!(push(&mut p, s, t0));
        }
        p.sync(0, t0 + ms(2000));
        assert_eq!(p.waiting(), 5);
        assert!(p.pop(t0 + ms(1999), Duration::ZERO).is_none());
        let f = p.pop(t0 + ms(2000), Duration::ZERO).unwrap();
        assert_eq!((f.seq, f.timestamp, f.concealed, f.pcm.len()), (0, 0, false, 704));
        assert!(p.pop(t0 + ms(2000), Duration::ZERO).is_none());
        assert!(p.pop(t0 + ms(2007), Duration::ZERO).is_none());
        assert_eq!(p.pop(t0 + ms(2008), Duration::ZERO).unwrap().seq, 1);
        assert_eq!(p.pop(t0 + ms(2016), Duration::ZERO).unwrap().seq, 2);
        assert_eq!(p.pop(t0 + ms(2024), Duration::ZERO).unwrap().seq, 3);
        assert_eq!(p.pop(t0 + ms(2024), Duration::ZERO), None);
        assert_eq!(p.waiting(), 1);
    }

    #[test]
    fn lead_is_honoured() {
        let t0 = Instant::now();
        let mut p = pl();
        push(&mut p, 0, t0);
        p.sync(0, t0 + ms(2000));
        assert!(p.pop(t0 + ms(1899), ms(100)).is_none());
        assert_eq!(p.pop(t0 + ms(1900), ms(100)).unwrap().seq, 0);
    }

    #[test]
    fn reordered_packets_come_out_in_order() {
        let t0 = Instant::now();
        let mut p = pl();
        for s in [2, 0, 1, 3] {
            assert!(push(&mut p, s, t0), "{}", s);
        }
        p.sync(0, t0 + ms(2000));
        assert_eq!(seqs(&mut p, t0 + ms(2100)), vec![0, 1, 2, 3]);
    }

    #[test]
    fn early_straggler_limit() {
        let t0 = Instant::now();
        let mut p = pl();
        assert!(push(&mut p, 100, t0));
        assert!(!push(&mut p, 30, t0)); // 70 before: too far
        assert!(push(&mut p, 36, t0)); // 64 before: still fine
        assert_eq!(p.waiting(), 2);
    }

    #[test]
    fn missing_is_reported_in_time_and_at_most_three_times() {
        let t0 = Instant::now();
        let mut p = pl();
        push(&mut p, 0, t0);
        push(&mut p, 2, t0);
        p.sync(0, t0 + ms(2000));
        assert!(p.missing(t0 + ms(10)).is_empty());
        assert_eq!(p.missing(t0 + ms(15)), vec![(1, 1)]);
        assert!(p.missing(t0 + ms(50)).is_empty());
        assert!(p.missing(t0 + ms(94)).is_empty());
        assert_eq!(p.missing(t0 + ms(95)), vec![(1, 1)]);
        assert_eq!(p.missing(t0 + ms(200)), vec![(1, 1)]);
        assert!(p.missing(t0 + ms(400)).is_empty());
        assert!(p.missing(t0 + ms(900)).is_empty());
    }

    #[test]
    fn missing_not_when_the_moment_is_near() {
        let t0 = Instant::now();
        let mut p = pl();
        push(&mut p, 0, t0);
        push(&mut p, 2, t0);
        p.sync(0, t0 + ms(2000));
        // packet 1 is due at 2007.98 ms
        assert!(p.missing(t0 + ms(1960)).is_empty());
        assert_eq!(p.missing(t0 + ms(1957)), vec![(1, 1)]);
    }

    #[test]
    fn missing_joins_neighbours_and_wraps() {
        let t0 = Instant::now();
        let mut p = pl();
        for s in [65533u16, 65534, 3, 5] {
            push(&mut p, s, t0);
        }
        // 65535, 0, 1, 2 are one range across the wrap, 4 is another
        assert_eq!(p.missing(t0 + ms(20)), vec![(65535, 4), (4, 1)]);
    }

    #[test]
    fn missing_limits() {
        let t0 = Instant::now();
        let mut p = pl();
        push(&mut p, 0, t0);
        push(&mut p, 1000, t0);
        let first = p.missing(t0 + ms(20));
        assert_eq!(first.iter().map(|r| r.1 as usize).sum::<usize>(), 128);
        let mut q = pl();
        for s in (0..100).step_by(2) {
            push(&mut q, s, t0);
        }
        let r = q.missing(t0 + ms(20));
        assert_eq!(r.len(), 16);
        assert!(r.iter().all(|x| x.1 == 1));
    }

    #[test]
    fn resent_packet_fills_the_gap() {
        let t0 = Instant::now();
        let mut p = pl();
        push(&mut p, 0, t0);
        push(&mut p, 2, t0);
        p.sync(0, t0 + ms(2000));
        assert_eq!(p.missing(t0 + ms(20)), vec![(1, 1)]);
        assert!(push(&mut p, 1, t0 + ms(30)));
        assert!(p.missing(t0 + ms(200)).is_empty());
        let mut got = Vec::new();
        for k in 0..3u64 {
            let f = p.pop(t0 + ms(2000 + 8 * k), Duration::ZERO).unwrap();
            assert!(!f.concealed);
            got.push(f.seq);
        }
        assert_eq!(got, vec![0, 1, 2]);
    }

    #[test]
    fn lost_packet_is_concealed() {
        let t0 = Instant::now();
        let mut p = pl();
        push(&mut p, 0, t0);
        push(&mut p, 2, t0);
        p.sync(0, t0 + ms(2000));
        assert_eq!(p.pop(t0 + ms(2000), Duration::ZERO).unwrap().seq, 0);
        assert!(p.pop(t0 + ms(2007), Duration::ZERO).is_none());
        let c = p.pop(t0 + ms(2008), Duration::ZERO).unwrap();
        assert!(c.concealed);
        assert_eq!((c.seq, c.timestamp, c.pcm.len()), (1, 352, 704));
        assert!(c.pcm.iter().all(|s| *s == 0));
        let f = p.pop(t0 + ms(2016), Duration::ZERO).unwrap();
        assert_eq!((f.seq, f.timestamp, f.concealed), (2, 704, false));
    }

    #[test]
    fn sequence_and_timestamp_wrap() {
        let t0 = Instant::now();
        let mut p = pl();
        let base = u32::MAX - 600;
        for (k, s) in [65534u16, 65535, 0, 1].into_iter().enumerate() {
            assert!(p.push(s, base.wrapping_add(k as u32 * FPP), pcm(s), t0));
        }
        p.sync(base, t0 + ms(2000));
        let mut out = Vec::new();
        for k in 0..4u64 {
            let f = p.pop(t0 + ms(2000 + 8 * k), Duration::ZERO).unwrap();
            out.push((f.seq, f.timestamp));
        }
        assert_eq!(out, vec![(65534, base), (65535, base.wrapping_add(352)), (0, base.wrapping_add(704)), (1, base.wrapping_add(1056))]);
        assert!(out[3].1 < out[0].1);
    }

    #[test]
    fn double_and_late_are_refused() {
        let t0 = Instant::now();
        let mut p = pl();
        assert!(push(&mut p, 5, t0));
        assert!(!push(&mut p, 5, t0));
        assert_eq!(p.waiting(), 1);
        p.sync(ts(5), t0 + ms(2000));
        assert_eq!(p.pop(t0 + ms(2000), Duration::ZERO).unwrap().seq, 5);
        assert!(!push(&mut p, 5, t0 + ms(2001)));
        assert!(!push(&mut p, 4, t0 + ms(2001)));
        assert!(!push(&mut p, 3, t0 + ms(2001)));
        assert_eq!(p.waiting(), 0);
        assert!(push(&mut p, 6, t0 + ms(2001)));
    }

    #[test]
    fn empty_and_huge_payloads_are_refused() {
        let t0 = Instant::now();
        let mut p = pl();
        assert!(!p.push(0, 0, Vec::new(), t0));
        assert!(!p.push(0, 0, vec![0; 16385], t0));
        assert!(p.push(0, 0, vec![0; 16384], t0));
    }

    #[test]
    fn stream_jump_resets() {
        let t0 = Instant::now();
        let mut p = pl();
        push(&mut p, 0, t0);
        push(&mut p, 1, t0);
        assert!(p.push(5000, 704, pcm(5000), t0 + ms(10)));
        assert_eq!(p.waiting(), 1);
        let f = p.pop(t0 + ms(2100), Duration::ZERO).unwrap();
        assert_eq!(f.seq, 5000);
        // 1023 ahead is a slot, 1024 ahead is a jump
        let mut q = pl();
        push(&mut q, 0, t0);
        assert!(push(&mut q, 1023, t0));
        assert_eq!(q.waiting(), 2);
        assert!(push(&mut q, 1024 + 1023, t0));
        assert_eq!(q.waiting(), 1);
    }

    #[test]
    fn flush_without_and_with_floor() {
        let t0 = Instant::now();
        let mut p = pl();
        for s in 0..4 {
            push(&mut p, s, t0);
        }
        p.flush(None);
        assert_eq!(p.waiting(), 0);
        assert!(p.pop(t0 + ms(5000), Duration::ZERO).is_none());
        assert!(push(&mut p, 1, t0));
        p.flush(Some(10));
        assert!(!push(&mut p, 8, t0));
        assert!(!push(&mut p, 9, t0));
        assert!(push(&mut p, 10, t0));
        assert!(push(&mut p, 12, t0)); // the floor is gone
        p.flush(Some(2));
        assert!(!push(&mut p, 65535, t0)); // before 2 across the wrap
        assert!(push(&mut p, 2, t0));
    }

    #[test]
    fn old_packets_are_skipped_after_a_stall() {
        let t0 = Instant::now();
        let mut p = pl();
        for s in 0..100 {
            push(&mut p, s, t0);
        }
        p.sync(0, t0 + ms(2000));
        let first = p.pop(t0 + ms(3000), Duration::ZERO).unwrap();
        assert!((90..100).contains(&first.seq), "{}", first.seq);
        // the rest come at their own pace
        assert!(p.waiting() <= 9);
        assert!(p.pop(t0 + ms(3000), Duration::ZERO).is_none() || p.waiting() < 9);
    }

    #[test]
    fn sync_earlier_sample_is_taken() {
        let t0 = Instant::now();
        let mut p = pl();
        push(&mut p, 0, t0);
        p.sync(0, t0 + ms(2000));
        p.sync(0, t0 + ms(1990));
        assert!(p.pop(t0 + ms(1989), Duration::ZERO).is_none());
        assert!(p.pop(t0 + ms(1990), Duration::ZERO).is_some());
    }

    #[test]
    fn sync_small_later_sample_moves_an_eighth() {
        let t0 = Instant::now();
        let mut p = pl();
        push(&mut p, 0, t0);
        p.sync(0, t0 + ms(2000));
        p.sync(0, t0 + ms(2040));
        assert!(p.pop(t0 + ms(2004), Duration::ZERO).is_none());
        assert!(p.pop(t0 + ms(2005), Duration::ZERO).is_some());
    }

    #[test]
    fn sync_big_jump_is_taken() {
        let t0 = Instant::now();
        let mut p = pl();
        push(&mut p, 0, t0);
        p.sync(0, t0 + ms(2000));
        p.sync(0, t0 + ms(2500));
        assert!(p.pop(t0 + ms(2499), Duration::ZERO).is_none());
        assert!(p.pop(t0 + ms(2500), Duration::ZERO).is_some());
    }

    #[test]
    fn sync_replaces_the_provisional_anchor() {
        let t0 = Instant::now();
        let mut p = pl();
        push(&mut p, 0, t0); // provisional: due at 2 s
        p.sync(0, t0 + ms(3000));
        assert!(p.pop(t0 + ms(2999), Duration::ZERO).is_none());
        assert!(p.pop(t0 + ms(3000), Duration::ZERO).is_some());
    }

    #[test]
    fn provisional_anchor_plays_without_any_sync() {
        let t0 = Instant::now();
        let mut p = pl();
        push(&mut p, 0, t0);
        assert!(p.pop(t0 + ms(1999), Duration::ZERO).is_none());
        assert!(p.pop(t0 + ms(2000), Duration::ZERO).is_some());
    }

    #[test]
    fn no_endless_silence() {
        let t0 = Instant::now();
        let mut p = pl();
        push(&mut p, 0, t0);
        push(&mut p, 2, t0);
        p.sync(0, t0 + ms(2000));
        assert_eq!(seqs(&mut p, t0 + ms(2100)), vec![0, 1, 2]);
        assert_eq!(seqs(&mut p, t0 + ms(60_000)), Vec::<u16>::new());
        assert!(p.pop(t0 + ms(120_000), Duration::ZERO).is_none());
    }

    #[test]
    fn nothing_set_means_nothing() {
        let t0 = Instant::now();
        let mut p = pl();
        assert!(p.pop(t0, Duration::ZERO).is_none());
        assert!(p.missing(t0).is_empty());
        p.sync(5, t0);
        assert!(p.pop(t0 + ms(10_000), Duration::ZERO).is_none());
    }

    #[test]
    fn random_operations_never_panic() {
        let mut x: u64 = 0x2545F4914F6CDD1D;
        let mut rnd = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        let t0 = Instant::now();
        let mut now = t0;
        let mut p = pl();
        let mut base: u16 = 0;
        for _ in 0..100_000 {
            now += Duration::from_micros(rnd() % 20_000);
            match rnd() % 20 {
                0..=9 => {
                    let seq = match rnd() % 10 {
                        0 => rnd() as u16,
                        1 => base.wrapping_add((rnd() % 1200) as u16),
                        _ => base.wrapping_add((rnd() % 150) as u16).wrapping_sub(20),
                    };
                    let len = match rnd() % 12 {
                        0 => 0,
                        1 => 16385,
                        2 => 1,
                        _ => 704,
                    };
                    let t = if rnd() % 8 == 0 { rnd() as u32 } else { ts(seq) };
                    p.push(seq, t, vec![1; len], now);
                    if rnd() % 3 == 0 {
                        base = base.wrapping_add(1);
                    }
                }
                10..=11 => p.sync(rnd() as u32 % 3_000_000, now),
                12..=15 => {
                    let lead = Duration::from_millis(rnd() % 300);
                    let _ = p.pop(now, lead);
                }
                16..=18 => {
                    let m = p.missing(now);
                    assert!(m.len() <= 16);
                    assert!(m.iter().map(|r| r.1 as usize).sum::<usize>() <= 128);
                }
                _ => {
                    if rnd() % 10 == 0 {
                        p.flush(if rnd() % 2 == 0 { Some(rnd() as u16) } else { None });
                    }
                }
            }
            assert!(p.waiting() <= MAX_PACKETS);
            assert!(p.slots.len() <= MAX_PACKETS);
            assert_eq!(p.waiting(), p.slots.iter().filter(|s| s.held.is_some()).count());
        }
    }

    #[test]
    fn a_packet_plays_at_the_moment_of_its_own_timestamp() {
        let t0 = Instant::now();
        let mut p = Playout::new(44100, 2, 352);
        p.sync(0, t0);
        assert!(p.push(0, 0, vec![1; 704], t0));
        // The sender skips half a second of time but not a number.
        assert!(p.push(1, 22050, vec![2; 704], t0));
        assert_eq!(p.pop(t0, Duration::ZERO).map(|f| f.seq), Some(0));
        assert!(p.pop(t0 + Duration::from_millis(100), Duration::ZERO).is_none());
        let frame = p.pop(t0 + Duration::from_millis(501), Duration::ZERO).expect("due now");
        assert_eq!((frame.seq, frame.timestamp, frame.concealed), (1, 22050, false));
    }

    #[test]
    fn a_sender_that_starts_its_numbering_over_is_followed_after_a_row_of_late_packets() {
        let t0 = Instant::now();
        let mut p = Playout::new(44100, 2, 352);
        p.sync(0, t0);
        assert!(p.push(5000, 0, vec![1; 704], t0));
        assert!(p.pop(t0, Duration::ZERO).is_some());
        let mut kept = 0;
        for i in 0..40u16 {
            if p.push(100 + i, 352 * (1 + u32::from(i)), vec![3; 704], t0) {
                kept += 1;
            }
        }
        assert_eq!(kept, 40 - (LATE_RUN as usize - 1));
        assert!(p.waiting() >= 1);
    }
}
