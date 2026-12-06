//! The circle: the set of devices that trust each other.
//!
//! Membership is a set of signed statements ("A adds B", "A removes B") that
//! every device keeps and gossips. Pair a new device with any one member and
//! every other member learns about it the next time they talk. There is no
//! server and no account.
//!
//! Membership is a pure function of the statement set, so two devices holding
//! the same statements always agree on who is in, whatever order the statements
//! arrived in.
//!
//! Timing uses a Lamport counter (`seq`) rather than the wall clock. A device
//! that is removed at counter N can no longer author anything with a counter
//! above N, and an old statement it signed before N stays valid. A stolen
//! device that was removed cannot reach honest devices at all, because they
//! reject its connection; the counter only settles what happened in the window
//! before the removal had spread.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::identity::{Identity, verify_signature};
use crate::ids::{DeviceId, Platform, bytes_array, now_ms};

const CONTEXT: &[u8] = b"tandem-circle-statement-v1";
const MAX_STATEMENTS: usize = 1024;
/// How many statements of one message are looked at: a whole circle fits four times, and a device that sends more than that is not
/// worth the signatures it would cost to check them.
const MAX_INCOMING: usize = MAX_STATEMENTS * 4;
/// A new statement counts one further than the highest so far, so an honest circle counts in steps of one. A statement that jumps
/// further than this past the one before it is not kept: one with the highest number there is would leave no number for a removal
/// to come after it. A device that lies gains nothing by jumping less far: it has room for a thousand statements, not for 2^32.
const MAX_SEQ_STEP: u64 = 1 << 32;

/// The longest device name that is kept, in characters: room for "Mark’s MacBook Pro (Work)" in any language, short enough
/// for a menu.
pub const MAX_NAME_CHARS: usize = 64;

/// A device name as every app may show it and write it into a file: line breaks, tabs and runs of spaces become one space,
/// other control characters and the invisible marks that turn text around go, the ends are trimmed, and it is at most
/// [`MAX_NAME_CHARS`] long. Names come from other devices, in statements they signed and in their hello, so this runs
/// where a name comes in and an app never sees a raw one (a line break in a name gave a desktop entry a key of its own).
pub fn clean_device_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len().min(MAX_NAME_CHARS * 4));
    let mut count = 0;
    let mut gap = false;
    for c in name.chars() {
        if c.is_whitespace() {
            gap = true;
            continue;
        }
        if c.is_control() || invisible_mark(c) {
            continue;
        }
        if gap && count > 0 {
            if count + 1 >= MAX_NAME_CHARS {
                break;
            }
            out.push(' ');
            count += 1;
        }
        gap = false;
        if count >= MAX_NAME_CHARS {
            break;
        }
        out.push(c);
        count += 1;
    }
    out
}

/// Marks that show nothing but change how the text around them reads: the bidi controls (an override makes
/// "Mac\u{202E}gpj.exe" read as "Macexe.jpg"), a zero width space and a byte order mark. The joiners stay, emoji need them.
fn invisible_mark(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
}

pub type StatementId = [u8; 16];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    Add {
        #[serde(with = "bytes_array")]
        subject: [u8; 32],
        name: String,
        platform: Platform,
    },
    Remove {
        subject: DeviceId,
    },
    Rename {
        subject: DeviceId,
        name: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Statement {
    #[serde(with = "bytes_array")]
    pub author: [u8; 32],
    pub seq: u64,
    /// Wall clock, for display only. Validity never depends on it.
    pub ts: u64,
    pub action: Action,
    #[serde(with = "bytes_array")]
    pub sig: [u8; 64],
}

#[derive(Serialize)]
struct Unsigned<'a> {
    #[serde(with = "bytes_array")]
    author: &'a [u8; 32],
    seq: u64,
    ts: u64,
    action: &'a Action,
}

impl Statement {
    fn signing_bytes(&self) -> Vec<u8> {
        let mut out = CONTEXT.to_vec();
        ciborium::into_writer(
            &Unsigned {
                author: &self.author,
                seq: self.seq,
                ts: self.ts,
                action: &self.action,
            },
            &mut out,
        )
        .expect("writing to a Vec cannot fail");
        out
    }

    pub(crate) fn create(identity: &Identity, seq: u64, action: Action) -> Statement {
        let mut statement = Statement {
            author: identity.public_key(),
            seq,
            ts: now_ms(),
            action,
            sig: [0u8; 64],
        };
        statement.sig = identity.sign(&statement.signing_bytes());
        statement
    }

    pub fn is_signed_correctly(&self) -> bool {
        verify_signature(&self.author, &self.signing_bytes(), &self.sig)
    }

    pub fn id(&self) -> StatementId {
        let mut bytes = Vec::new();
        ciborium::into_writer(self, &mut bytes).expect("writing to a Vec cannot fail");
        let hash = blake3::hash(&bytes);
        let mut id = [0u8; 16];
        id.copy_from_slice(&hash.as_bytes()[..16]);
        id
    }

    pub fn author_id(&self) -> DeviceId {
        DeviceId::from_public_key(&self.author)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub id: DeviceId,
    pub public_key: [u8; 32],
    pub name: String,
    pub platform: Platform,
    pub added_by: DeviceId,
    pub added_at: u64,
    /// True when the device that vouched for this one was later removed. The
    /// interface flags these so the owner can review them.
    pub vouched_by_removed: bool,
}

#[derive(Default, Clone)]
struct View {
    root: Option<[u8; 32]>,
    admitted: BTreeMap<DeviceId, Member>,
    removed_at: BTreeMap<DeviceId, u64>,
    name_seq: BTreeMap<DeviceId, u64>,
}

#[derive(Default, Clone)]
pub struct Circle {
    all: BTreeMap<StatementId, Statement>,
    view: View,
    /// The device whose self-vouching started this circle. Fixed the first time it is
    /// known, so a foreign circle merged in later can never take over as the root.
    root: Option<[u8; 32]>,
}

impl Circle {
    /// A circle of one: this device, vouching for itself.
    pub fn genesis(identity: &Identity, name: &str, platform: Platform) -> Circle {
        let mut circle = Circle::default();
        let statement = Statement::create(
            identity,
            1,
            Action::Add {
                subject: identity.public_key(),
                name: clean_device_name(name),
                platform,
            },
        );
        circle.all.insert(statement.id(), statement);
        circle.recompute();
        circle
    }

    /// Rebuilds a circle from statements received from elsewhere. Statements with a
    /// bad signature are dropped, and so is what can never count (see `settle`).
    pub fn from_statements(statements: impl IntoIterator<Item = Statement>) -> Circle {
        let mut circle = Circle::default();
        circle.take_in(statements);
        circle.settle();
        circle
    }

    /// Adds the statements that are signed correctly, without deciding yet which of them stay.
    fn take_in(&mut self, incoming: impl IntoIterator<Item = Statement>) {
        for statement in incoming.into_iter().take(MAX_INCOMING) {
            if statement.is_signed_correctly() {
                self.all.entry(statement.id()).or_insert(statement);
            }
        }
    }

    /// Merges statements from a peer. Returns true when the membership or the
    /// statement set changed. A statement that can never count is not kept, so it is not saved or passed on either.
    pub fn merge(&mut self, incoming: impl IntoIterator<Item = Statement>) -> bool {
        let before: BTreeSet<StatementId> = self.all.keys().copied().collect();
        self.take_in(incoming);
        if self.all.len() == before.len() {
            return false;
        }
        self.settle();
        self.all.len() != before.len() || self.all.keys().any(|id| !before.contains(id))
    }

    /// A statement this device wrote itself. An error when the circle cannot keep it: said, because a removal that silently
    /// did nothing looks like one that worked.
    fn add_own(&mut self, statement: Statement) -> Result<Statement> {
        let id = statement.id();
        self.all.insert(id, statement.clone());
        self.settle();
        if self.all.contains_key(&id) { Ok(statement) } else { Err(Error::invalid("the circle is full, this change could not be kept")) }
    }

    fn next_seq(&self) -> u64 {
        self.all.values().map(|s| s.seq).max().unwrap_or(0).saturating_add(1)
    }

    pub fn vouch_for(
        &mut self,
        identity: &Identity,
        subject: [u8; 32],
        name: &str,
        platform: Platform,
    ) -> Result<Statement> {
        self.require_member(identity)?;
        let statement = Statement::create(
            identity,
            self.next_seq(),
            Action::Add {
                subject,
                name: clean_device_name(name),
                platform,
            },
        );
        self.add_own(statement)
    }

    pub fn remove(&mut self, identity: &Identity, subject: DeviceId) -> Result<Statement> {
        self.require_member(identity)?;
        let statement = Statement::create(identity, self.next_seq(), Action::Remove { subject });
        self.add_own(statement)
    }

    pub fn rename_self(&mut self, identity: &Identity, name: &str) -> Result<Statement> {
        self.rename(identity, identity.id(), name)
    }

    /// Gives `subject` a name for the whole circle (R-I33). Any member may name any member; the newest name wins. Versions before this
    /// only take a device's own rename, which is why a device that is named by another one says the same name again itself.
    pub fn rename(&mut self, identity: &Identity, subject: DeviceId, name: &str) -> Result<Statement> {
        self.require_member(identity)?;
        if self.member(&subject).is_none() {
            return Err(Error::invalid("that device is not in the circle"));
        }
        let statement = Statement::create(identity, self.next_seq(), Action::Rename { subject, name: clean_device_name(name) });
        self.add_own(statement)
    }

    fn require_member(&self, identity: &Identity) -> Result<()> {
        if self.is_member(&identity.public_key()) {
            Ok(())
        } else {
            Err(Error::NotTrusted)
        }
    }

    pub fn statements(&self) -> Vec<Statement> {
        let mut all: Vec<Statement> = self.all.values().cloned().collect();
        all.sort_by_key(|s| (s.seq, s.id()));
        all
    }

    /// A fingerprint of the statement set. Equal digests mean nothing needs syncing.
    pub fn digest(&self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        for id in self.all.keys() {
            hasher.update(id);
        }
        *hasher.finalize().as_bytes()
    }

    pub fn statement_count(&self) -> u32 {
        self.all.len() as u32
    }

    pub fn root(&self) -> Option<[u8; 32]> {
        self.view.root
    }

    pub fn is_member(&self, public_key: &[u8; 32]) -> bool {
        self.member(&DeviceId::from_public_key(public_key))
            .is_some_and(|m| &m.public_key == public_key)
    }

    pub fn member(&self, id: &DeviceId) -> Option<&Member> {
        if self.view.removed_at.contains_key(id) {
            return None;
        }
        self.view.admitted.get(id)
    }

    pub fn members(&self) -> Vec<Member> {
        self.view
            .admitted
            .values()
            .filter(|m| !self.view.removed_at.contains_key(&m.id))
            .cloned()
            .collect()
    }

    pub fn is_removed(&self, id: &DeviceId) -> bool {
        self.view.removed_at.contains_key(id)
    }

    /// Only this device is in the circle, so it is free to join another one.
    pub fn is_alone(&self, me: &DeviceId) -> bool {
        let members = self.members();
        members.len() == 1 && members[0].id == *me
    }

    /// Works out who is in, and drops every statement that can never count, until nothing more goes. What stays is a pure function
    /// of the statements that came in, so two devices that heard the same things, in any order and with any junk in between, keep the
    /// same set. Three kinds go:
    ///
    /// - a statement of a device that was never let in, and a device vouching for itself that is not the root. Kept, the first is a
    ///   way for a device that lies to fill the circle with the words of made-up keys, and the second becomes the root at the next
    ///   start when its counter is lower than the real one's;
    /// - a statement whose counter jumps further than `MAX_SEQ_STEP` past the one before it;
    /// - above `MAX_STATEMENTS`, the newest statements of whoever wrote the most. A device that floods the circle so makes room
    ///   itself for the statement that removes it.
    fn settle(&mut self) {
        loop {
            self.recompute();
            let size = self.all.len();
            let root = self.root;
            let admitted = &self.view.admitted;
            self.all.retain(|_, s| match &s.action {
                Action::Add { subject, .. } if *subject == s.author => root == Some(s.author),
                _ => admitted.contains_key(&s.author_id()),
            });

            let mut ordered: Vec<(u64, StatementId)> = self.all.iter().map(|(id, s)| (s.seq, *id)).collect();
            ordered.sort_unstable();
            let mut reach = MAX_SEQ_STEP;
            for (seq, id) in &ordered {
                if *seq > reach {
                    self.all.remove(id);
                } else {
                    reach = seq.saturating_add(MAX_SEQ_STEP);
                }
            }

            if self.all.len() > MAX_STATEMENTS {
                let mut by_author: BTreeMap<[u8; 32], Vec<(u64, StatementId)>> = BTreeMap::new();
                for (id, s) in &self.all {
                    by_author.entry(s.author).or_default().push((s.seq, *id));
                }
                by_author.values_mut().for_each(|written| written.sort_unstable());
                for _ in MAX_STATEMENTS..self.all.len() {
                    // The longest list, and of two that are as long the one with the higher key: the same choice on every device.
                    let Some(most) = by_author.values_mut().max_by_key(|written| written.len()) else { break };
                    if let Some((_, id)) = most.pop() {
                        self.all.remove(&id);
                    }
                }
            }
            if self.all.len() == size {
                break;
            }
        }
    }

    fn recompute(&mut self) {
        // The id is the key of the map: working it out again for every comparison means writing and hashing each statement each time.
        let mut keyed: Vec<(u64, &StatementId, &Statement)> = self.all.iter().map(|(id, s)| (s.seq, id, s)).collect();
        keyed.sort_unstable_by_key(|(seq, id, _)| (*seq, **id));
        let ordered: Vec<&Statement> = keyed.into_iter().map(|(_, _, s)| s).collect();

        if self.root.is_none() {
            self.root = ordered
                .iter()
                .find(|s| matches!(&s.action, Action::Add { subject, .. } if *subject == s.author))
                .map(|s| s.author);
        }
        let root = self.root;

        let mut view = View::default();
        // The statements depend on each other, so iterate until the answer stops
        // changing. The sets are tiny, so this costs nothing.
        for _ in 0..16 {
            let next = derive(&ordered, &view.removed_at, root);
            let stable = next.removed_at == view.removed_at && next.admitted == view.admitted;
            view = next;
            if stable {
                break;
            }
        }

        let removed: BTreeSet<DeviceId> = view.removed_at.keys().copied().collect();
        for member in view.admitted.values_mut() {
            member.vouched_by_removed = removed.contains(&member.added_by);
        }
        self.view = view;
    }
}

/// One pass over the statements, given the removals known so far.
fn derive(ordered: &[&Statement], known_removed: &BTreeMap<DeviceId, u64>, root: Option<[u8; 32]>) -> View {
    let mut view = View::default();

    // A device may only author while it is admitted and before its own removal.
    fn may_author(view: &View, known_removed: &BTreeMap<DeviceId, u64>, author: &DeviceId, seq: u64) -> bool {
        view.admitted.contains_key(author)
            && known_removed.get(author).is_none_or(|&removed| seq <= removed)
    }

    // Names are cleaned here and not only when signing: a statement of another device (an older version, or one that lies)
    // can carry any name, and the signature must stay valid, so the statement itself keeps what was signed.
    for statement in ordered {
        let author = statement.author_id();
        match &statement.action {
            Action::Add { subject, name, platform } => {
                let subject_id = DeviceId::from_public_key(subject);
                if *subject == statement.author {
                    // Only the root's own self-vouch counts. Any other device creating
                    // its own circle is a different circle.
                    if view.root.is_none() && root == Some(*subject) {
                        view.root = Some(*subject);
                        view.admitted.insert(
                            subject_id,
                            Member {
                                id: subject_id,
                                public_key: *subject,
                                name: clean_device_name(name),
                                platform: *platform,
                                added_by: subject_id,
                                added_at: statement.ts,
                                vouched_by_removed: false,
                            },
                        );
                        view.name_seq.insert(subject_id, statement.seq);
                    }
                } else if may_author(&view, known_removed, &author, statement.seq)
                    && !view.admitted.contains_key(&subject_id)
                {
                    view.admitted.insert(
                        subject_id,
                        Member {
                            id: subject_id,
                            public_key: *subject,
                            name: clean_device_name(name),
                            platform: *platform,
                            added_by: author,
                            added_at: statement.ts,
                            vouched_by_removed: false,
                        },
                    );
                    view.name_seq.insert(subject_id, statement.seq);
                }
            }
            Action::Remove { subject } => {
                if may_author(&view, known_removed, &author, statement.seq) {
                    let entry = view.removed_at.entry(*subject).or_insert(statement.seq);
                    *entry = (*entry).min(statement.seq);
                }
            }
            // Any member may name any member (R-I33), the newest name wins.
            Action::Rename { subject, name } => {
                if may_author(&view, known_removed, &author, statement.seq)
                    && view.name_seq.get(subject).is_none_or(|&seq| statement.seq > seq)
                {
                    if let Some(member) = view.admitted.get_mut(subject) {
                        member.name = clean_device_name(name);
                    }
                    view.name_seq.insert(*subject, statement.seq);
                }
            }
        }
    }
    view
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(name: &str) -> (Identity, String) {
        (Identity::generate().unwrap(), name.to_string())
    }

    #[test]
    fn genesis_is_a_circle_of_one() {
        let (a, _) = device("a");
        let circle = Circle::genesis(&a, "Phone", Platform::Android);
        assert!(circle.is_member(&a.public_key()));
        assert!(circle.is_alone(&a.id()));
        assert_eq!(circle.members().len(), 1);
    }

    #[test]
    fn any_member_names_any_member_and_the_newest_name_wins() {
        let (a, _) = device("a");
        let (b, _) = device("b");
        let mut circle = Circle::genesis(&a, "Phone", Platform::Android);
        circle.vouch_for(&a, b.public_key(), "Mac", Platform::MacOs).unwrap();
        // A names B, then B names itself: the later one holds, on every copy of the circle.
        let by_a = circle.rename(&a, b.id(), "Work Mac").unwrap();
        assert_eq!(circle.member(&b.id()).unwrap().name, "Work Mac");
        let by_b = circle.rename_self(&b, "Mac at home").unwrap();
        assert_eq!(circle.member(&b.id()).unwrap().name, "Mac at home");
        let mut other = Circle::from_statements(circle.statements().into_iter().filter(|s| s.id() != by_b.id()));
        assert_eq!(other.member(&b.id()).unwrap().name, "Work Mac");
        other.merge([by_b, by_a]);
        assert_eq!(other.member(&b.id()).unwrap().name, "Mac at home");
    }

    #[test]
    fn a_stranger_or_a_removed_device_cannot_name_anyone() {
        let (a, _) = device("a");
        let (b, _) = device("b");
        let (stranger, _) = device("s");
        let mut circle = Circle::genesis(&a, "Phone", Platform::Android);
        circle.vouch_for(&a, b.public_key(), "Mac", Platform::MacOs).unwrap();
        assert!(matches!(circle.rename(&stranger, a.id(), "x"), Err(Error::NotTrusted)));
        let forged = Statement::create(&stranger, 99, Action::Rename { subject: a.id(), name: "Evil".into() });
        circle.merge([forged]);
        assert_eq!(circle.member(&a.id()).unwrap().name, "Phone");

        // B is removed; a name it gives afterwards is ignored.
        circle.remove(&a, b.id()).unwrap();
        let late = Statement::create(&b, circle.next_seq(), Action::Rename { subject: a.id(), name: "Late".into() });
        circle.merge([late]);
        assert_eq!(circle.member(&a.id()).unwrap().name, "Phone");
        // Naming a device that is not in the circle is refused.
        assert!(circle.rename(&a, stranger.id(), "x").is_err());
    }

    #[test]
    fn a_member_can_vouch_for_a_new_device() {
        let (a, _) = device("a");
        let (b, _) = device("b");
        let mut circle = Circle::genesis(&a, "Phone", Platform::Android);
        circle.vouch_for(&a, b.public_key(), "Mac", Platform::MacOs).unwrap();
        assert!(circle.is_member(&b.public_key()));
        assert_eq!(circle.member(&b.id()).unwrap().name, "Mac");
    }

    #[test]
    fn a_stranger_cannot_vouch() {
        let (a, _) = device("a");
        let (stranger, _) = device("s");
        let (victim, _) = device("v");
        let mut circle = Circle::genesis(&a, "Phone", Platform::Android);
        assert!(matches!(
            circle.vouch_for(&stranger, victim.public_key(), "x", Platform::Linux),
            Err(Error::NotTrusted)
        ));

        // A hand-built statement from a stranger is ignored as well.
        let forged = Statement::create(
            &stranger,
            9,
            Action::Add { subject: victim.public_key(), name: "x".into(), platform: Platform::Linux },
        );
        let mut other = circle.clone();
        other.merge([forged]);
        assert!(!other.is_member(&victim.public_key()));
    }

    #[test]
    fn tampered_statements_are_dropped() {
        let (a, _) = device("a");
        let (b, _) = device("b");
        let mut circle = Circle::genesis(&a, "Phone", Platform::Android);
        let mut statement = circle.vouch_for(&a, b.public_key(), "Mac", Platform::MacOs).unwrap();
        if let Action::Add { name, .. } = &mut statement.action {
            *name = "Evil".into();
        }
        let rebuilt = Circle::from_statements(vec![circle.statements()[0].clone(), statement]);
        assert!(!rebuilt.is_member(&b.public_key()));
    }

    #[test]
    fn order_of_arrival_does_not_matter() {
        let (a, _) = device("a");
        let (b, _) = device("b");
        let (c, _) = device("c");
        let mut circle = Circle::genesis(&a, "Phone", Platform::Android);
        circle.vouch_for(&a, b.public_key(), "Mac", Platform::MacOs).unwrap();
        circle.vouch_for(&b, c.public_key(), "Laptop", Platform::Linux).unwrap();
        let mut statements = circle.statements();
        statements.reverse();
        let rebuilt = Circle::from_statements(statements);
        assert!(rebuilt.is_member(&c.public_key()));
        assert_eq!(rebuilt.digest(), circle.digest());
    }

    #[test]
    fn removal_is_permanent_and_blocks_later_statements() {
        let (a, _) = device("a");
        let (b, _) = device("b");
        let (c, _) = device("c");
        let mut circle = Circle::genesis(&a, "Phone", Platform::Android);
        circle.vouch_for(&a, b.public_key(), "Mac", Platform::MacOs).unwrap();
        circle.remove(&a, b.id()).unwrap();
        assert!(!circle.is_member(&b.public_key()));
        assert!(circle.is_removed(&b.id()));

        // B is gone, so anything it signs afterwards means nothing.
        let late = Statement::create(
            &b,
            circle.next_seq(),
            Action::Add { subject: c.public_key(), name: "c".into(), platform: Platform::Linux },
        );
        circle.merge([late]);
        assert!(!circle.is_member(&c.public_key()));
    }

    #[test]
    fn statements_from_before_the_removal_survive_it() {
        let (a, _) = device("a");
        let (b, _) = device("b");
        let (c, _) = device("c");
        let mut circle = Circle::genesis(&a, "Phone", Platform::Android);
        circle.vouch_for(&a, b.public_key(), "Mac", Platform::MacOs).unwrap();
        circle.vouch_for(&b, c.public_key(), "Laptop", Platform::Linux).unwrap();
        circle.remove(&a, b.id()).unwrap();
        assert!(circle.is_member(&c.public_key()));
        assert!(circle.member(&c.id()).unwrap().vouched_by_removed);
    }

    #[test]
    fn two_devices_converge_after_exchanging_statements() {
        let (a, _) = device("a");
        let (b, _) = device("b");
        let (c, _) = device("c");
        let (d, _) = device("d");
        let mut on_a = Circle::genesis(&a, "Phone", Platform::Android);
        on_a.vouch_for(&a, b.public_key(), "Mac", Platform::MacOs).unwrap();
        let mut on_b = Circle::from_statements(on_a.statements());

        // Both add a device while apart.
        on_a.vouch_for(&a, c.public_key(), "Laptop", Platform::Linux).unwrap();
        on_b.vouch_for(&b, d.public_key(), "Tablet", Platform::Android).unwrap();
        assert_ne!(on_a.digest(), on_b.digest());

        let from_a = on_a.statements();
        let from_b = on_b.statements();
        on_a.merge(from_b);
        on_b.merge(from_a);
        assert_eq!(on_a.digest(), on_b.digest());
        assert_eq!(on_a.members().len(), 4);
        assert_eq!(on_b.members().len(), 4);
    }

    #[test]
    fn a_second_self_signed_circle_is_not_accepted() {
        let (a, _) = device("a");
        let (x, _) = device("x");
        let mut circle = Circle::genesis(&a, "Phone", Platform::Android);
        let foreign = Circle::genesis(&x, "Other", Platform::Linux);
        circle.merge(foreign.statements());
        assert!(!circle.is_member(&x.public_key()));
    }

    fn add(by: &Identity, seq: u64, subject: [u8; 32]) -> Statement {
        Statement::create(by, seq, Action::Add { subject, name: "x".into(), platform: Platform::Linux })
    }

    #[test]
    fn a_self_vouch_of_someone_else_is_not_kept_and_never_becomes_the_root() {
        let (a, _) = device("a");
        let (b, _) = device("b");
        let (x, _) = device("x");
        let mut circle = Circle::genesis(&a, "Phone", Platform::Android);
        circle.vouch_for(&a, b.public_key(), "Mac", Platform::MacOs).unwrap();
        // A device in the circle passes on the start of another circle that claims to be older, in which the real root is taken in.
        assert!(!circle.merge([add(&x, 0, x.public_key()), add(&x, 1, a.public_key())]), "none of it counts, so nothing changed");
        // And a member vouches for itself with a counter before the real start.
        assert!(!circle.merge([add(&b, 0, b.public_key())]));
        assert_eq!(circle.statement_count(), 2);

        // What is saved is read back at the next start, and a device that joins builds its circle the same way.
        let again = Circle::from_statements(circle.statements());
        assert_eq!(again.root(), Some(a.public_key()));
        assert!(again.is_member(&a.public_key()) && again.is_member(&b.public_key()));
        assert!(!again.is_member(&x.public_key()));
        assert_eq!(again.members().len(), 2);
    }

    #[test]
    fn a_statement_with_the_highest_counter_does_not_stop_the_circle() {
        let (a, _) = device("a");
        let (b, _) = device("b");
        let (c, _) = device("c");
        let (stranger, _) = device("s");
        let mut circle = Circle::genesis(&a, "Phone", Platform::Android);
        circle.vouch_for(&a, b.public_key(), "Mac", Platform::MacOs).unwrap();
        // From a key that is in no circle, and from a member: after either there would be no counter left for a removal.
        circle.merge([Statement::create(&stranger, u64::MAX, Action::Rename { subject: a.id(), name: "x".into() })]);
        circle.merge([Statement::create(&b, u64::MAX, Action::Rename { subject: a.id(), name: "Evil".into() })]);
        assert_eq!(circle.member(&a.id()).unwrap().name, "Phone");
        assert_eq!(circle.statement_count(), 2);

        circle.remove(&a, b.id()).unwrap();
        assert!(circle.is_removed(&b.id()));
        circle.vouch_for(&a, c.public_key(), "Laptop", Platform::Linux).unwrap();
        assert!(circle.is_member(&c.public_key()));
    }

    #[test]
    fn statements_of_strangers_do_not_fill_the_circle() {
        let (a, _) = device("a");
        let (b, _) = device("b");
        let (stranger, _) = device("s");
        let mut circle = Circle::genesis(&a, "Phone", Platform::Android);
        circle.vouch_for(&a, b.public_key(), "Mac", Platform::MacOs).unwrap();
        let junk: Vec<Statement> =
            (0..MAX_STATEMENTS as u64 + 100).map(|i| Statement::create(&stranger, 3 + i, Action::Remove { subject: a.id() })).collect();
        assert!(!circle.merge(junk));
        assert_eq!(circle.statement_count(), 2);
        circle.remove(&a, b.id()).unwrap();
        assert!(circle.is_removed(&b.id()));
    }

    #[test]
    fn a_member_that_floods_the_circle_can_still_be_removed() {
        let (a, _) = device("a");
        let (b, _) = device("b");
        let mut circle = Circle::genesis(&a, "Phone", Platform::Android);
        circle.vouch_for(&a, b.public_key(), "Mac", Platform::MacOs).unwrap();
        // More devices than the circle holds, each really vouched for by a member.
        let flood: Vec<Statement> = (0..MAX_STATEMENTS as u64 + 100)
            .map(|i| {
                let mut made_up = [7u8; 32];
                made_up[..8].copy_from_slice(&i.to_be_bytes());
                add(&b, 3 + i, made_up)
            })
            .collect();
        circle.merge(flood);
        assert_eq!(circle.statement_count() as usize, MAX_STATEMENTS);
        // The one that wrote the most gives way, so the removal still fits, here and on every device it is passed on to.
        let removal = circle.remove(&a, b.id()).unwrap();
        assert!(circle.is_removed(&b.id()));
        assert!(circle.statement_count() as usize <= MAX_STATEMENTS);
        let mut elsewhere = Circle::from_statements(circle.statements().into_iter().filter(|s| s.id() != removal.id()));
        assert!(!elsewhere.is_removed(&b.id()));
        assert!(elsewhere.merge([removal]));
        assert!(elsewhere.is_removed(&b.id()));
        assert_eq!(elsewhere.digest(), circle.digest());
    }

    #[test]
    fn a_change_that_cannot_be_kept_is_an_error_and_not_a_silent_yes() {
        let (a, _) = device("a");
        // A circle that is full of what this device itself wrote.
        let mut statements = vec![add(&a, 1, a.public_key())];
        statements.extend((0..MAX_STATEMENTS as u64 - 1).map(|i| Statement::create(&a, 2 + i, Action::Rename { subject: a.id(), name: format!("n{i}") })));
        let mut circle = Circle::from_statements(statements);
        assert_eq!(circle.statement_count() as usize, MAX_STATEMENTS);
        assert!(circle.rename_self(&a, "one more").is_err());
        assert_eq!(circle.statement_count() as usize, MAX_STATEMENTS);
    }

    #[test]
    fn devices_that_heard_different_junk_end_up_with_the_same_circle() {
        let (a, _) = device("a");
        let (b, _) = device("b");
        let (stranger, _) = device("s");
        let mut on_a = Circle::genesis(&a, "Phone", Platform::Android);
        on_a.vouch_for(&a, b.public_key(), "Mac", Platform::MacOs).unwrap();
        let mut on_b = Circle::from_statements(on_a.statements());
        // One of them is told things by a stranger that step far enough to carry a member's jump with them, the other is not.
        let step = MAX_SEQ_STEP;
        on_a.merge([Statement::create(&stranger, step, Action::Remove { subject: b.id() })]);
        let jump = Statement::create(&b, 2 * step, Action::Rename { subject: a.id(), name: "Evil".into() });
        on_a.merge([jump.clone()]);
        on_b.merge([jump]);
        assert_eq!(on_a.digest(), on_b.digest());
        assert_eq!(on_a.member(&a.id()).unwrap().name, "Phone");
        assert_eq!(on_b.member(&a.id()).unwrap().name, "Phone");
    }

    #[test]
    fn an_older_name_does_not_undo_a_newer_one() {
        let (a, _) = device("a");
        let (b, _) = device("b");
        let mut circle = Circle::genesis(&a, "Phone", Platform::Android);
        circle.vouch_for(&a, b.public_key(), "Mac", Platform::MacOs).unwrap();
        let seq = circle.next_seq();
        circle.rename_self(&b, "Work Mac").unwrap();
        // A named B at the same moment, without having seen B's own rename: the older one stays behind (R-I33).
        let older = Statement::create(&a, seq - 1, Action::Rename { subject: b.id(), name: "Old".into() });
        circle.merge([older]);
        assert_eq!(circle.member(&b.id()).unwrap().name, "Work Mac");
    }

    #[test]
    fn a_name_is_one_trimmed_line_of_visible_text() {
        assert_eq!(clean_device_name("Mark’s MacBook Pro"), "Mark’s MacBook Pro");
        assert_eq!(clean_device_name("  Work\n\nExec=rm -rf ~ \t"), "Work Exec=rm -rf ~");
        assert_eq!(clean_device_name("a\u{2028}b\r\nc"), "a b c");
        assert_eq!(clean_device_name("bell\u{7}\u{0}er"), "beller");
        assert_eq!(clean_device_name("Mac\u{202E}gpj.exe"), "Macgpj.exe");
        assert_eq!(clean_device_name("\u{FEFF}\u{200B}Pixel"), "Pixel");
        // The joiner of an emoji stays.
        assert_eq!(clean_device_name("👩\u{200D}💻 laptop"), "👩\u{200D}💻 laptop");
        assert_eq!(clean_device_name(" \n\t "), "");
    }

    #[test]
    fn a_long_name_is_cut_on_a_character_and_never_ends_in_a_space() {
        let long = "é".repeat(200);
        let cleaned = clean_device_name(&long);
        assert_eq!(cleaned.chars().count(), MAX_NAME_CHARS);
        assert!(cleaned.chars().all(|c| c == 'é'));
        // A space that would be the last character is left out.
        let edge = format!("{} b", "a".repeat(MAX_NAME_CHARS - 1));
        assert_eq!(clean_device_name(&edge), "a".repeat(MAX_NAME_CHARS - 1));
    }

    #[test]
    fn names_are_cleaned_when_signing_and_renaming() {
        let (a, _) = device("a");
        let (b, _) = device("b");
        let mut circle = Circle::genesis(&a, " Phone\n", Platform::Android);
        assert_eq!(circle.member(&a.id()).unwrap().name, "Phone");
        let statement = circle.vouch_for(&a, b.public_key(), "Mac\nBook", Platform::MacOs).unwrap();
        assert!(matches!(&statement.action, Action::Add { name, .. } if name == "Mac Book"));
        circle.rename_self(&b, &format!("Work\t{}", "x".repeat(100))).unwrap();
        let name = circle.member(&b.id()).unwrap().name.clone();
        assert!(name.starts_with("Work x") && name.chars().count() == MAX_NAME_CHARS);
    }

    #[test]
    fn a_raw_name_signed_elsewhere_is_cleaned_in_the_view_and_keeps_its_signature() {
        let (a, _) = device("a");
        let (b, _) = device("b");
        let mut circle = Circle::genesis(&a, "Phone", Platform::Android);
        // An older version or a device that lies signs a name with a line break; the statement must still count.
        let raw = Statement::create(
            &a,
            circle.next_seq(),
            Action::Add { subject: b.public_key(), name: "Mac\nExec=evil".into(), platform: Platform::Linux },
        );
        let mut other = circle.clone();
        assert!(other.merge([raw.clone()]));
        assert!(other.is_member(&b.public_key()));
        assert_eq!(other.member(&b.id()).unwrap().name, "Mac Exec=evil");
        let rename = Statement::create(&b, other.next_seq(), Action::Rename { subject: b.id(), name: "\u{202E}Linux\r\n".into() });
        other.merge([rename]);
        assert_eq!(other.member(&b.id()).unwrap().name, "Linux");
        // The statement itself still holds what was signed, so it verifies on every other device too.
        let rebuilt = Circle::from_statements(other.statements());
        assert!(rebuilt.statements().into_iter().any(|s| s.id() == raw.id()));
        circle.merge(other.statements());
        assert_eq!(circle.member(&b.id()).unwrap().name, "Linux");
    }
}
