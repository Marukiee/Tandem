//! When a computer checks by itself, with the quiet sweeps of `side.rs`, on which side of it a device stands. Each time it matters: an
//! extra screen starts, a device was moved, the shared mouse is turned on for it, a device the shared mouse goes to connects again or the
//! computer wakes, the pointer goes over to a device that was not checked for a while, and the pointer is pushed against the edge across
//! from where a device is placed (it may stand on that side now); and while an extra screen runs, every few minutes. Never on every
//! crossing of the pointer, and less and less often for a device that keeps not hearing it (its microphone is off, Tandem is in the
//! background there, the sound of the computer is down), so it is not asked again and again for nothing.
//!
//! Time is the wall clock in milliseconds, so a computer that slept for the night counts the night (a clock that only counts while it
//! is awake would say the last check was a moment ago). A clock that went back counts as a long time.

use std::collections::HashMap;

use crate::layout::{Neighbour, Placement, cross};
use crate::pointer_share::Edge;

/// What happened that makes a check worth it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// An extra screen for the device started.
    ScreenStarted,
    /// The device says it was picked up and put down again.
    Moved,
    /// The device connected (again).
    Connected,
    /// This computer woke from sleep.
    Woke,
    /// The pointer went over to the device.
    PointerOver,
    /// Now and then while its extra screen runs.
    InUse,
    /// The pointer was pushed against the edge of this screen across from where the device is placed, where it would be had it been put
    /// on that side (see `Schedule::pushed`).
    Pushed,
}

/// Two reasons that come together (a device that connects and gets its screen) give one check.
pub const TOGETHER_MS: u64 = 20_000;
/// After a connect or a wake: a device that drops off the network for a moment and comes back is not checked twice.
pub const AGAIN_MS: u64 = 2 * 60_000;
/// While it is in use: every couple of minutes. A check costs next to no power; what it does cost is the microphone light on the device
/// that listens, which the owner said does not bother him.
pub const IN_USE_MS: u64 = 2 * 60_000;
/// The longest wait after checks that did not hear anything.
pub const AT_MOST_MS: u64 = 40 * 60_000;
/// How far the pointer has to push against the edge, in the units it moves in, and for how long, before the push counts: a flick to a
/// menu or a corner hits the edge too, but only for a moment.
pub const PUSH_FAR: f64 = 80.0;
pub const PUSH_MS: u64 = 300;
/// A push that stops for longer than this starts again from nothing: the pointer left the edge.
pub const PUSH_GAP_MS: u64 = 400;

#[derive(Clone, Copy, Debug, Default)]
struct Entry {
    at_ms: u64,
    /// Checks in a row that found no side.
    misses: u32,
    /// Checks after a push in a row that found the device where it was: that person pushes against that edge for something else.
    stays: u32,
}

/// One push against an edge, from the first move into it until the pointer leaves it.
#[derive(Clone, Copy, Debug)]
struct Push {
    edge: Edge,
    since_ms: u64,
    last_ms: u64,
    far: f64,
    told: bool,
}

#[derive(Default, Debug)]
pub struct Schedule {
    devices: HashMap<String, Entry>,
    /// How often a device in use is checked, when the person chose that; `IN_USE_MS` otherwise.
    every_ms: Option<u64>,
    push: Option<Push>,
}

impl Schedule {
    /// How often a device in use is checked: the setting of the person, a minute at least, or 0 for never (then only what the
    /// person does, a screen that starts, the mouse turned on, a device that connects or wakes, starts a check).
    pub fn set_every(&mut self, ms: u64) {
        self.every_ms = Some(if ms == 0 { 0 } else { ms.max(60_000) });
    }

    fn every(&self) -> u64 {
        self.every_ms.unwrap_or(IN_USE_MS)
    }

    /// Whether to check `device` now for `reason`; when it says yes, the check counts as started, so a second reason a moment later does
    /// not start another one.
    pub fn start(&mut self, device: &str, reason: Reason, now_ms: u64) -> bool {
        if !self.due(device, reason, now_ms) {
            return false;
        }
        let entry = self.devices.entry(device.to_string()).or_default();
        entry.at_ms = now_ms;
        // Something changed around the device: the next push towards the other side is believed again.
        if matches!(reason, Reason::ScreenStarted | Reason::Moved | Reason::Connected | Reason::Woke) {
            entry.stays = 0;
        }
        true
    }

    /// Whether `start` would say yes now, without starting anything.
    pub fn due(&self, device: &str, reason: Reason, now_ms: u64) -> bool {
        if self.every() == 0 && matches!(reason, Reason::PointerOver | Reason::InUse) {
            return false;
        }
        let Some(entry) = self.devices.get(device) else { return true };
        let Some(since) = now_ms.checked_sub(entry.at_ms) else { return true };
        let wait = match reason {
            // The person just did something with that device: it is worth a check even when the last ones heard nothing.
            Reason::ScreenStarted | Reason::Moved => TOGETHER_MS,
            Reason::Connected | Reason::Woke => AGAIN_MS.max(backoff(self.every(), entry.misses)),
            Reason::PointerOver | Reason::InUse => self.every().max(backoff(self.every(), entry.misses)),
            // The person is waiting at the edge, so soon; but a device that does not hear will not hear because of a push either, and one
            // that was where it was after the last pushes is pushed towards for some other reason.
            Reason::Pushed => TOGETHER_MS.max(backoff(self.every(), entry.misses)).max(stay_wait(entry.stays)),
        };
        since >= wait
    }

    /// How the check that `start` let go ended: `found` when it gave a clear side.
    pub fn done(&mut self, device: &str, found: bool, now_ms: u64) {
        let entry = self.devices.entry(device.to_string()).or_insert(Entry { at_ms: now_ms, ..Entry::default() });
        entry.at_ms = entry.at_ms.max(now_ms);
        entry.misses = if found { 0 } else { entry.misses.saturating_add(1) };
    }

    /// How a check for `Reason::Pushed` ended: the side it found, if any, and the edge that was pushed against.
    pub fn done_pushed(&mut self, device: &str, found: Option<Edge>, toward: Edge, now_ms: u64) {
        self.done(device, found.is_some(), now_ms);
        if let (Some(found), Some(entry)) = (found, self.devices.get_mut(device)) {
            entry.stays = if found == toward { 0 } else { entry.stays.saturating_add(1) };
        }
    }

    /// The pointer pushes `amount` into `edge` at `position` along it, where no screen is (the push that crosses goes over and never
    /// comes here). Once that push went on far and long enough, and only once for each push: the devices placed on the other side, left
    /// or right, that would be right there had they been put on this side. Those are worth a `Reason::Pushed` check.
    pub fn pushed(&mut self, edge: Edge, position: i32, amount: f64, list: &[Neighbour], now_ms: u64) -> Vec<String> {
        let devices = across(edge, position, list);
        if devices.is_empty() {
            self.push = None;
            return Vec::new();
        }
        let push = match self.push {
            Some(p) if p.edge == edge && now_ms.checked_sub(p.last_ms).is_some_and(|gap| gap <= PUSH_GAP_MS) => p,
            _ => Push { edge, since_ms: now_ms, last_ms: now_ms, far: 0.0, told: false },
        };
        let mut push = Push { last_ms: now_ms, far: push.far + amount.abs(), ..push };
        let counts = !push.told && push.far >= PUSH_FAR && now_ms.saturating_sub(push.since_ms) >= PUSH_MS;
        push.told |= counts;
        self.push = Some(push);
        if counts { devices } else { Vec::new() }
    }
}

/// The devices placed on the opposite side of `edge` (left for right, right for left) whose screen would touch `position` had it been put
/// on `edge` at the same height. Above and below were put there by hand and stay.
pub fn across(edge: Edge, position: i32, list: &[Neighbour]) -> Vec<String> {
    if !matches!(edge, Edge::Left | Edge::Right) {
        return Vec::new();
    }
    list.iter()
        .filter(|n| n.placement.edge == edge.opposite())
        .filter(|n| {
            let there = Neighbour { placement: Placement { edge, offset: n.placement.offset }, ..(*n).clone() };
            cross(edge, position, std::slice::from_ref(&there)).is_some()
        })
        .map(|n| n.id.clone())
        .collect()
}

/// After pushes that found the device where it was: a minute, and twice as long after each next one, up to `AT_MOST_MS`.
fn stay_wait(stays: u32) -> u64 {
    if stays == 0 {
        return 0;
    }
    60_000u64.saturating_mul(1 << (stays - 1).min(8)).min(AT_MOST_MS)
}

/// Twice as long after each miss, from the time while in use, up to `AT_MOST_MS`.
fn backoff(every: u64, misses: u32) -> u64 {
    if misses == 0 {
        return 0;
    }
    every.saturating_mul(1 << (misses - 1).min(8)).min(AT_MOST_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: u64 = 60_000;
    const T0: u64 = 1_800_000_000_000;

    #[test]
    fn a_device_never_checked_is_checked_for_any_reason() {
        for reason in [Reason::ScreenStarted, Reason::Moved, Reason::Connected, Reason::Woke, Reason::PointerOver, Reason::InUse, Reason::Pushed] {
            assert!(Schedule::default().start("phone", reason, T0), "{reason:?}");
        }
    }

    #[test]
    fn two_reasons_at_once_give_one_check() {
        let mut s = Schedule::default();
        assert!(s.start("phone", Reason::Connected, T0));
        assert!(!s.start("phone", Reason::ScreenStarted, T0 + 3_000));
        // Still running (no `done` yet) counts too.
        assert!(!s.start("phone", Reason::PointerOver, T0 + 5_000));
        // Another device is on its own.
        assert!(s.start("laptop", Reason::PointerOver, T0 + 5_000));
    }

    #[test]
    fn never_leaves_only_what_the_person_does() {
        let mut s = Schedule::default();
        s.set_every(0);
        assert!(!s.start("laptop", Reason::InUse, T0));
        assert!(!s.start("laptop", Reason::PointerOver, T0));
        assert!(s.start("laptop", Reason::Moved, T0));
    }

    #[test]
    fn the_person_chooses_how_often() {
        let mut s = Schedule::default();
        s.set_every(5 * MIN);
        assert!(s.start("laptop", Reason::InUse, T0));
        s.done("laptop", true, T0);
        assert!(!s.start("laptop", Reason::InUse, T0 + 4 * MIN));
        assert!(s.start("laptop", Reason::InUse, T0 + 5 * MIN));
        // Not more often than once a minute.
        s.set_every(1_000);
        s.done("laptop", true, T0 + 5 * MIN);
        assert!(!s.start("laptop", Reason::InUse, T0 + 5 * MIN + 30_000));
        assert!(s.start("laptop", Reason::InUse, T0 + 6 * MIN));
    }

    #[test]
    fn the_pointer_going_over_checks_only_after_a_while() {
        let mut s = Schedule::default();
        assert!(s.start("laptop", Reason::PointerOver, T0));
        s.done("laptop", true, T0 + 2_000);
        for at in [10_000, MIN, IN_USE_MS] {
            assert!(!s.start("laptop", Reason::PointerOver, T0 + at), "{at}");
        }
        assert!(s.start("laptop", Reason::PointerOver, T0 + 2_000 + IN_USE_MS));
    }

    #[test]
    fn an_extra_screen_that_starts_or_a_move_checks_again_soon() {
        let mut s = Schedule::default();
        assert!(s.start("phone", Reason::InUse, T0));
        s.done("phone", true, T0 + 1_500);
        assert!(!s.start("phone", Reason::ScreenStarted, T0 + 10_000));
        assert!(s.start("phone", Reason::ScreenStarted, T0 + 1_500 + TOGETHER_MS));
        s.done("phone", true, T0 + 30_000);
        assert!(s.start("phone", Reason::Moved, T0 + 30_000 + TOGETHER_MS));
    }

    #[test]
    fn a_connect_or_a_wake_checks_after_two_minutes() {
        let mut s = Schedule::default();
        assert!(s.start("laptop", Reason::Connected, T0));
        s.done("laptop", true, T0);
        assert!(!s.start("laptop", Reason::Connected, T0 + MIN));
        assert!(!s.start("laptop", Reason::Woke, T0 + MIN));
        assert!(s.start("laptop", Reason::Woke, T0 + AGAIN_MS));
    }

    #[test]
    fn a_night_asleep_counts_and_a_clock_that_went_back_counts_as_long_ago() {
        let mut s = Schedule::default();
        assert!(s.start("laptop", Reason::InUse, T0));
        s.done("laptop", true, T0);
        assert!(s.start("laptop", Reason::Woke, T0 + 8 * 60 * MIN));
        s.done("laptop", true, T0 + 8 * 60 * MIN);
        assert!(s.start("laptop", Reason::PointerOver, T0 - MIN));
    }

    #[test]
    fn a_device_that_keeps_not_hearing_is_asked_less_and_less_often() {
        let mut s = Schedule::default();
        let mut now = T0;
        let mut waits = Vec::new();
        assert!(s.start("phone", Reason::InUse, now));
        for _ in 0..7 {
            s.done("phone", false, now);
            let from = now;
            while !s.start("phone", Reason::InUse, now) {
                now += MIN;
            }
            waits.push((now - from) / MIN);
        }
        assert_eq!(waits, vec![2, 4, 8, 16, 32, 40, 40]);
        // A connect after misses waits as long as the pointer does.
        s.done("phone", false, now);
        assert!(!s.start("phone", Reason::Connected, now + AGAIN_MS));
        // But the person starting a screen is checked anyway, and a side found brings it back to normal.
        assert!(s.start("phone", Reason::ScreenStarted, now + TOGETHER_MS));
        s.done("phone", true, now + TOGETHER_MS);
        assert!(s.start("phone", Reason::InUse, now + TOGETHER_MS + IN_USE_MS));
    }

    fn placed(id: &str, edge: Edge, offset: i32, height: i32) -> Neighbour {
        Neighbour { id: id.into(), placement: Placement { edge, offset }, width: 400, height }
    }

    /// Pushes of `step` every 16 ms for `ms`, from `from`: what came out of them.
    fn push_for(s: &mut Schedule, edge: Edge, position: i32, step: f64, ms: u64, from: u64, list: &[Neighbour]) -> Vec<String> {
        let mut told = Vec::new();
        let mut at = from;
        while at <= from + ms {
            told.extend(s.pushed(edge, position, step, list, at));
            at += 16;
        }
        told
    }

    #[test]
    fn only_a_device_across_at_that_height_counts() {
        // A phone on the right, 300 to 1100 along the height, and a laptop above.
        let list = [placed("phone", Edge::Right, 300, 800), placed("laptop", Edge::Top, 0, 900)];
        assert_eq!(across(Edge::Left, 500, &list), vec!["phone".to_string()]);
        assert_eq!(across(Edge::Left, 299, &list), Vec::<String>::new());
        assert_eq!(across(Edge::Left, 1100, &list), Vec::<String>::new());
        // Pushing on its own side is a wall where it is not, not a sign it moved; nor is above or below.
        assert!(across(Edge::Right, 50, &list).is_empty());
        assert!(across(Edge::Bottom, 500, &list).is_empty());
        assert!(across(Edge::Top, 500, &list).is_empty());
    }

    #[test]
    fn a_flick_against_the_edge_is_no_push() {
        let list = [placed("phone", Edge::Right, 0, 1000)];
        let mut s = Schedule::default();
        // Far, but over in a moment: a flick to a menu.
        assert!(push_for(&mut s, Edge::Left, 500, 60.0, 100, T0, &list).is_empty());
        // Long, but hardly into the edge.
        assert!(push_for(&mut s, Edge::Left, 500, 0.1, 2_000, T0 + 5_000, &list).is_empty());
        // Where no device would be, however long.
        let mut s = Schedule::default();
        assert!(push_for(&mut s, Edge::Left, 1500, 5.0, 2_000, T0, &list).is_empty());
    }

    #[test]
    fn a_push_that_goes_on_counts_once() {
        let list = [placed("phone", Edge::Right, 0, 1000)];
        let mut s = Schedule::default();
        assert_eq!(push_for(&mut s, Edge::Left, 500, 5.0, 2_000, T0, &list), vec!["phone".to_string()]);
        // The pointer leaves the edge and pushes again: a new push.
        assert_eq!(push_for(&mut s, Edge::Left, 500, 5.0, 1_000, T0 + 3_000, &list), vec!["phone".to_string()]);
        // Another edge is another push, even straight after.
        let list = [placed("phone", Edge::Right, 0, 1000), placed("laptop", Edge::Left, 0, 1000)];
        let mut s = Schedule::default();
        assert_eq!(push_for(&mut s, Edge::Left, 500, 5.0, 400, T0, &list), vec!["phone".to_string()]);
        assert_eq!(push_for(&mut s, Edge::Right, 500, 5.0, 400, T0 + 416, &list), vec!["laptop".to_string()]);
    }

    #[test]
    fn a_push_checks_soon_but_not_a_device_that_does_not_hear() {
        let mut s = Schedule::default();
        assert!(s.start("phone", Reason::InUse, T0));
        s.done("phone", true, T0);
        assert!(!s.start("phone", Reason::Pushed, T0 + 10_000));
        assert!(s.start("phone", Reason::Pushed, T0 + TOGETHER_MS));
        // Also when the person chose never.
        let mut s = Schedule::default();
        s.set_every(0);
        assert!(s.start("phone", Reason::Pushed, T0));
        // Not heard twice: four minutes.
        let mut s = Schedule::default();
        assert!(s.start("phone", Reason::InUse, T0));
        s.done("phone", false, T0);
        assert!(s.start("phone", Reason::InUse, T0 + IN_USE_MS));
        s.done("phone", false, T0 + IN_USE_MS);
        let now = T0 + IN_USE_MS;
        assert!(!s.due("phone", Reason::Pushed, now + 3 * MIN));
        assert!(s.due("phone", Reason::Pushed, now + 4 * MIN));
    }

    #[test]
    fn pushes_that_keep_finding_it_where_it_was_wait_longer() {
        let mut s = Schedule::default();
        let mut now = T0;
        let mut waits = Vec::new();
        assert!(s.start("phone", Reason::Pushed, now));
        for _ in 0..4 {
            s.done_pushed("phone", Some(Edge::Right), Edge::Left, now);
            let from = now;
            while !s.start("phone", Reason::Pushed, now) {
                now += 10_000;
            }
            waits.push((now - from) / 1_000);
        }
        assert_eq!(waits, vec![60, 120, 240, 480]);
        // Found on the side pushed towards: it was moved, and the next push is believed at once again.
        s.done_pushed("phone", Some(Edge::Left), Edge::Left, now);
        assert!(s.start("phone", Reason::Pushed, now + TOGETHER_MS));
        // A move, a screen, a connect or a wake does the same.
        s.done_pushed("phone", Some(Edge::Right), Edge::Left, now + TOGETHER_MS);
        s.done_pushed("phone", Some(Edge::Right), Edge::Left, now + TOGETHER_MS);
        assert!(!s.due("phone", Reason::Pushed, now + 2 * TOGETHER_MS));
        assert!(s.start("phone", Reason::Moved, now + 2 * TOGETHER_MS));
        s.done("phone", true, now + 2 * TOGETHER_MS);
        assert!(s.start("phone", Reason::Pushed, now + 3 * TOGETHER_MS));
        // Not heard leaves the count alone and counts as a miss.
        s.done_pushed("phone", None, Edge::Left, now + 3 * TOGETHER_MS);
        assert!(!s.due("phone", Reason::Pushed, now + 3 * TOGETHER_MS + IN_USE_MS - 1));
        assert!(s.due("phone", Reason::Pushed, now + 3 * TOGETHER_MS + IN_USE_MS));
    }

    #[test]
    fn the_mouse_turned_on_checks_at_once_even_after_misses() {
        let mut s = Schedule::default();
        let mut now = T0;
        assert!(s.start("phone", Reason::InUse, now));
        for _ in 0..5 {
            s.done("phone", false, now);
            now += AT_MOST_MS;
            assert!(s.start("phone", Reason::InUse, now));
        }
        s.done("phone", false, now);
        assert!(!s.due("phone", Reason::Connected, now + AGAIN_MS));
        assert!(s.start("phone", Reason::Moved, now + TOGETHER_MS));
    }
}
