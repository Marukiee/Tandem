//! A device that is set to inactive for the whole circle: nothing goes to it and nothing comes from it, until a device of the circle
//! sets it active again (asked by Mark, 2026-12-04: a phone he does not use for a while). Asking it to ring still works, and so does
//! setting it active again from another device. Both need the connection, so the connection stays and only what goes over it stops.
//!
//! It travels as its own message (`Msg::Inactive`), not as a statement of the circle: an older core that meets an action it does not
//! know drops the whole `CircleSync`, and would never hear of a new device again. An older core skips `Msg::Inactive` and goes on
//! sending, which is why the gate is on both sides: what an inactive device sends is dropped where it comes in as well.
//!
//! Each mark carries a Lamport counter, never the clock. The highest counter wins, and between two with the same counter the one set
//! by the higher device id, so every device ends up with the same answer whatever order the marks come in.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tracing::info;

use crate::engine::Inner;
use crate::error::{Error, Result};
use crate::events::Event;
use crate::ids::DeviceId;
use crate::proto::Msg;
use crate::store::Store;

/// What a refused send says when the device on either end is inactive. Apps translate it; one that does not know it says a plain no.
pub const REASON_INACTIVE: &str = "inactive";

const FILE: &str = "inactive.cbor";

/// How far above what this device knows for a subject a mark may be. An honest device counts in steps of one, so a mark far above
/// is made up, and a mark with the highest number there is could never be undone.
const MAX_SEQ_JUMP: u64 = 1 << 32;

/// How many marks of one message are looked at. There is one per member, and a circle is far smaller.
const MAX_MARKS_PER_MESSAGE: usize = 256;

/// Whether `subject` is inactive, as `by` set it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InactiveMark {
    pub subject: DeviceId,
    pub inactive: bool,
    pub seq: u64,
    pub by: DeviceId,
}

impl InactiveMark {
    fn newer_than(&self, other: &InactiveMark) -> bool {
        (self.seq, self.by) > (other.seq, other.by)
    }
}

#[derive(Default)]
pub(crate) struct Inactive {
    marks: Mutex<HashMap<DeviceId, InactiveMark>>,
}

impl Inactive {
    pub(crate) fn load(store: &Store) -> Inactive {
        let saved = store.read_cbor::<Vec<InactiveMark>>(FILE).ok().flatten().unwrap_or_default();
        Inactive { marks: Mutex::new(saved.into_iter().map(|mark| (mark.subject, mark)).collect()) }
    }

    fn save(&self, store: &Store) {
        let all = self.all();
        if let Err(e) = store.write_cbor(FILE, &all) {
            tracing::warn!("could not keep which devices are inactive: {e}");
        }
    }

    pub(crate) fn is(&self, id: &DeviceId) -> bool {
        self.marks.lock().unwrap().get(id).is_some_and(|mark| mark.inactive)
    }

    pub(crate) fn all(&self) -> Vec<InactiveMark> {
        let mut all: Vec<InactiveMark> = self.marks.lock().unwrap().values().cloned().collect();
        all.sort_by_key(|mark| mark.subject);
        all
    }

    /// A new mark, newer than every one this device has seen.
    fn set(&self, subject: DeviceId, inactive: bool, by: DeviceId) -> InactiveMark {
        let mut marks = self.marks.lock().unwrap();
        let seq = marks.values().map(|mark| mark.seq).max().unwrap_or(0).saturating_add(1);
        let mark = InactiveMark { subject, inactive, seq, by };
        marks.insert(subject, mark.clone());
        mark
    }

    /// Takes the marks that are newer than what is known. Returns the ones that were taken.
    fn merge(&self, incoming: Vec<InactiveMark>) -> Vec<InactiveMark> {
        let mut marks = self.marks.lock().unwrap();
        let mut taken = Vec::new();
        for mark in incoming {
            let known_seq = marks.get(&mark.subject).map_or(0, |known| known.seq);
            if mark.seq.saturating_sub(known_seq) > MAX_SEQ_JUMP {
                continue;
            }
            if marks.get(&mark.subject).is_none_or(|known| mark.newer_than(known)) {
                marks.insert(mark.subject, mark.clone());
                taken.push(mark);
            }
        }
        taken
    }
}

/// What still goes to and from an inactive device: what keeps the connection and the circle right, asking it to ring, and the marks
/// themselves, so it can be set active again.
pub(crate) fn passes(msg: &Msg) -> bool {
    matches!(
        msg,
        Msg::CircleSync { .. }
            | Msg::Inactive { .. }
            | Msg::Ring { .. }
            | Msg::RingWatch { .. }
            | Msg::Ringing { .. }
            | Msg::Ping { .. }
            | Msg::Pong { .. }
            | Msg::Bye { .. }
            | Msg::Introduce { .. }
            | Msg::Candidates { .. }
            | Msg::Unknown
    )
}

impl Inner {
    /// Nothing but what [`passes`] goes between this device and `peer`: one of the two is inactive.
    pub(crate) fn link_inactive(&self, peer: &DeviceId) -> bool {
        self.inactive.is(peer) || self.inactive.is(&self.my_id)
    }

    pub(crate) fn inactive_marks(&self) -> Vec<InactiveMark> {
        self.inactive.all()
    }

    /// Sets `subject` inactive or active again, for the whole circle. Any member may do it for any member, this device too.
    pub(crate) async fn set_inactive(self: &Arc<Self>, subject: DeviceId, inactive: bool) -> Result<()> {
        if self.circle.read().unwrap().member(&subject).is_none() {
            return Err(Error::invalid("that device is not in the circle"));
        }
        if self.inactive.is(&subject) == inactive {
            return Ok(());
        }
        let was_quiet = self.quiet_peers();
        let mark = self.inactive.set(subject, inactive, self.my_id);
        info!(device = %subject, inactive, "set {}", if inactive { "inactive" } else { "active" });
        self.inactive.save(&self.store);
        self.broadcast(Msg::Inactive { marks: vec![mark] }).await;
        self.inactive_changed(was_quiet).await;
        Ok(())
    }

    /// Marks from another device: the newer ones are taken and passed on, so a device that only reaches this one hears them too. Only
    /// marks for a member of the circle are kept, and a bounded number: a mark for a made-up device was kept for ever, was sent first on
    /// every connection and could grow past the frame limit. Marks are sent again on every new connection, so one for a device that joins
    /// a moment later arrives again by itself.
    pub(crate) async fn on_inactive(self: &Arc<Self>, from: DeviceId, marks: Vec<InactiveMark>) {
        let marks: Vec<InactiveMark> = {
            let circle = self.circle.read().unwrap();
            marks.into_iter().filter(|mark| circle.member(&mark.subject).is_some()).take(MAX_MARKS_PER_MESSAGE).collect()
        };
        let was_quiet = self.quiet_peers();
        let taken = self.inactive.merge(marks);
        if taken.is_empty() {
            return;
        }
        self.inactive.save(&self.store);
        let passed = Msg::Inactive { marks: taken };
        for other in self.connected_ids() {
            if other != from {
                let _ = self.send_to(&other, passed.clone()).await;
            }
        }
        self.inactive_changed(was_quiet).await;
    }

    fn quiet_peers(&self) -> HashSet<DeviceId> {
        self.circle.read().unwrap().members().into_iter().map(|m| m.id).filter(|id| *id != self.my_id && self.link_inactive(id)).collect()
    }

    /// What follows from a change. A device that just went quiet gets nothing it missed later on, so setting it active again brings no
    /// backlog. One that is back hears how this device is now, as it would after connecting.
    async fn inactive_changed(self: &Arc<Self>, was_quiet: HashSet<DeviceId>) {
        let now_quiet = self.quiet_peers();
        {
            let mut missed = self.missed_clip.lock().unwrap();
            for id in &now_quiet {
                missed.remove(id);
            }
        }
        // Files that waited for it (P3) wait no more: they would all come at once when it is active again.
        for id in now_quiet.difference(&was_quiet) {
            for key in self.journal.queued_for(id) {
                let empty = self.journal.change(key, |record| {
                    record.peers.retain(|p| p.device != *id);
                    record.peers.is_empty()
                });
                if empty == Some(true) {
                    self.journal.remove(key);
                }
            }
        }
        let status = self.my_status.lock().unwrap().clone();
        for id in was_quiet.difference(&now_quiet) {
            let _ = self.send_to(id, Msg::Status(status.clone())).await;
        }
        self.emit(Event::DevicesChanged);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u8) -> DeviceId {
        DeviceId::from_public_key(&[n; 32])
    }

    #[test]
    fn the_newest_mark_wins_in_whatever_order_they_come() {
        let (a, b, phone) = (id(1), id(2), id(3));
        let off = InactiveMark { subject: phone, inactive: true, seq: 4, by: a };
        let on = InactiveMark { subject: phone, inactive: false, seq: 5, by: b };
        for order in [vec![off.clone(), on.clone()], vec![on.clone(), off.clone()]] {
            let book = Inactive::default();
            for mark in order {
                book.merge(vec![mark]);
            }
            assert!(!book.is(&phone));
        }
    }

    #[test]
    fn two_marks_with_the_same_counter_end_the_same_everywhere() {
        let (low, high) = if id(1) < id(2) { (id(1), id(2)) } else { (id(2), id(1)) };
        let phone = id(3);
        let by_low = InactiveMark { subject: phone, inactive: true, seq: 7, by: low };
        let by_high = InactiveMark { subject: phone, inactive: false, seq: 7, by: high };
        let one = Inactive::default();
        one.merge(vec![by_low.clone(), by_high.clone()]);
        let other = Inactive::default();
        other.merge(vec![by_high, by_low]);
        assert_eq!(one.is(&phone), other.is(&phone));
        assert!(!one.is(&phone));
    }

    #[test]
    fn a_new_mark_is_newer_than_all_that_were_seen() {
        let book = Inactive::default();
        book.merge(vec![InactiveMark { subject: id(3), inactive: true, seq: 40, by: id(1) }]);
        let mark = book.set(id(4), true, id(2));
        assert_eq!(mark.seq, 41);
        assert!(book.is(&id(4)));
    }

    #[test]
    fn a_mark_with_the_highest_number_can_still_be_undone() {
        let book = Inactive::default();
        let phone = id(3);
        book.merge(vec![InactiveMark { subject: phone, inactive: true, seq: u64::MAX, by: id(9) }]);
        // Taken or not, a later set must not panic and must leave the device active.
        book.set(phone, false, id(1));
        assert!(!book.is(&phone));
    }

    #[test]
    fn a_mark_that_jumps_too_far_is_not_taken_but_one_step_higher_is() {
        let book = Inactive::default();
        let phone = id(3);
        book.merge(vec![InactiveMark { subject: phone, inactive: true, seq: 5, by: id(1) }]);
        let far = InactiveMark { subject: phone, inactive: false, seq: 5 + MAX_SEQ_JUMP + 1, by: id(2) };
        assert!(book.merge(vec![far]).is_empty());
        assert!(book.is(&phone));
        let next = InactiveMark { subject: phone, inactive: false, seq: 6, by: id(2) };
        assert_eq!(book.merge(vec![next]).len(), 1);
        assert!(!book.is(&phone));
    }

    #[test]
    fn it_is_kept_over_a_restart() {
        let dir = std::env::temp_dir().join(format!("tandem-inactive-{}", crate::engine::rand_u64()));
        let store = Store::new(&dir).unwrap();
        let book = Inactive::default();
        book.set(id(3), true, id(1));
        book.save(&store);
        assert!(Inactive::load(&store).is(&id(3)));
        let _ = std::fs::remove_dir_all(dir);
    }
}
