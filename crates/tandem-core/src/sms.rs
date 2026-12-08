//! Messages: the SMS conversations of a phone, read and answered on a computer.
//!
//! The computer asks (`ListConversations`, `ListMessages`, `Send`, `FindContacts`, `Picture`) and the phone answers with
//! the same `req`. The phone also tells every computer that may read along about each message that is new or changed
//! (`Changed`), whoever wrote it. Lists come in pages, newest first, so a thread of years never travels at once.
//!
//! The phone decides who may: a request of a device whose `messages` setting is off is refused here, in the core, before
//! the app hears of it, and only devices that say `sms.view` and are allowed get the changes.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_bytes::ByteBuf;
use tokio::sync::broadcast::error::RecvError;

use crate::engine::{Engine, Inner};
use crate::error::{Error, Result};
use crate::events::Event;
use crate::ids::DeviceId;
use crate::proto::Msg;

/// What a phone that can do messages says it can do.
pub const CAP_PHONE: &str = "sms";
/// What a computer that shows them says, so the phone sends it the changes.
pub const CAP_VIEW: &str = "sms.view";
/// A phone that hands out its whole list of contacts in pages (`ListContacts`). An older one does not answer that question at all, so a
/// computer only asks a phone that says this.
pub const CAP_CONTACTS: &str = "sms.contacts";
/// A phone that hands out its recent calls in pages (`ListCalls`), so a computer can show them beside the messages.
pub const CAP_CALLS: &str = "sms.calls";
/// A page of recent calls is never longer than this.
pub const MAX_CALL_PAGE: u32 = 100;

/// A page is never longer than this, whatever is asked.
pub const MAX_PAGE: u32 = 100;
/// What a page is when the asker leaves the length open.
pub const DEFAULT_PAGE: u32 = 40;
/// The text of one message, in bytes. An MMS can carry a long text; past this it is cut.
pub const MAX_BODY: usize = 16 * 1024;
pub const MAX_SNIPPET: usize = 200;
/// What a computer may send in one go, in characters. The phone cuts it into as many SMS as it takes.
pub const MAX_SEND: usize = 5000;
pub const MAX_QUERY: usize = 100;
pub const MAX_CONTACTS: usize = 25;
/// People in one page of the whole list of contacts.
pub const MAX_CONTACT_PAGE: u32 = 200;
/// The numbers of one person. Past this it is a switchboard, not a person.
pub const MAX_NUMBERS: usize = 10;
/// The whole list a computer takes from a phone, in people: enough for any address book, and a bound on how long it keeps asking.
pub const MAX_ALL_CONTACTS: usize = 5000;
/// The people in one conversation. More is a broadcast list, not a conversation.
pub const MAX_ADDRESSES: usize = 20;
pub const MAX_PICTURES: usize = 10;
pub const MAX_PICTURE: usize = 512 * 1024;
/// How long a computer waits for the phone to answer.
pub const ANSWER_WAIT: Duration = Duration::from_secs(20);
/// How often a computer may ask the person on the phone to let it in.
pub const ASK_EVERY: Duration = Duration::from_secs(30);

/// A conversation as the list on the left shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsConversation {
    /// The thread of the conversation on the phone.
    pub thread: u64,
    /// The numbers of the others in it, more than one for a group.
    #[serde(default)]
    pub addresses: Vec<String>,
    /// What the contacts of the phone call them, joined. Empty when none of them is known.
    #[serde(default)]
    pub name: String,
    /// The start of the last message.
    #[serde(default)]
    pub snippet: String,
    /// When the last message was, in milliseconds since 1970.
    pub date: u64,
    #[serde(default)]
    pub unread: u32,
    /// The last message was sent by the phone.
    #[serde(default)]
    pub from_me: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmsStatus {
    /// It came in.
    #[default]
    Received,
    /// The phone is sending it.
    Sending,
    Sent,
    /// It could not be sent.
    Failed,
    #[serde(other)]
    Other,
}

/// One message of a conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsMessage {
    /// The row of the message on the phone. SMS and MMS are counted apart, so `mms` is part of the id.
    pub id: u64,
    #[serde(default)]
    pub mms: bool,
    pub thread: u64,
    /// Who sent it, for one that came in. Empty for what the phone sent.
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub body: String,
    pub date: u64,
    #[serde(default)]
    pub status: SmsStatus,
    #[serde(default)]
    pub read: bool,
    /// The pictures of an MMS, by the part that holds each. Ask for one with `Picture`.
    #[serde(default)]
    pub pictures: Vec<u64>,
}

impl SmsMessage {
    /// The phone sent it (or tried to), as opposed to receiving it.
    pub fn from_me(&self) -> bool {
        self.status != SmsStatus::Received
    }
}

/// Someone in the contacts of the phone, for a new message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsContact {
    pub name: String,
    pub number: String,
    /// What kind of number it is ("Mobile", "Work"), in the language of the phone.
    #[serde(default)]
    pub label: String,
}

/// One number of a person in the whole list of contacts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneNumber {
    pub number: String,
    /// What kind of number it is ("Mobile", "Work"), in the language of the phone, so only for showing.
    #[serde(default)]
    pub label: String,
    /// The one to call without asking: the default number of the person, or else their only mobile number. At most one per person.
    #[serde(default)]
    pub preferred: bool,
}

/// A person in the contacts of the phone, with all their numbers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneContact {
    /// The contact on the phone. It stays the same while the person is in the contacts, so a computer can keep it as a key.
    pub id: u64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub numbers: Vec<PhoneNumber>,
}

/// One call in the call history of the phone.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneCall {
    #[serde(default)]
    pub number: String,
    /// The name the phone knows for the number, empty when none.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub kind: CallKind,
    /// When it started, in milliseconds.
    #[serde(default)]
    pub date: u64,
    /// How long it lasted, in seconds; 0 for one that was not answered.
    #[serde(default)]
    pub duration: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallKind {
    Incoming,
    Outgoing,
    Missed,
    Rejected,
    #[default]
    #[serde(other)]
    Other,
}

/// Why the phone will not do what was asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmsRefusal {
    /// Messages is switched off for the asking device on the phone.
    Off,
    /// The phone has not let Tandem read or send its messages.
    NoPermission,
    /// This device has no messages to give (not a phone, or no SIM).
    Unavailable,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SmsMsg {
    // A computer asks the phone.
    /// The conversations at or before `before` (milliseconds, 0 for the newest), newest first.
    ListConversations {
        req: u64,
        #[serde(default)]
        before: u64,
        #[serde(default)]
        limit: u32,
    },
    /// The messages of one conversation at or before `before`, newest first. "At" so that nothing with the same time as the
    /// last one of the page before is lost; the asker leaves out what it has.
    ListMessages {
        req: u64,
        thread: u64,
        #[serde(default)]
        before: u64,
        #[serde(default)]
        limit: u32,
    },
    /// Sends `text` as SMS to the numbers in `to`.
    Send { req: u64, to: Vec<String>, text: String },
    /// Contacts whose name or number contains `query`.
    FindContacts { req: u64, query: String },
    /// One picture of an MMS, made small.
    Picture { req: u64, part: u64 },
    /// Asks the person on the phone to let this device in: the switch for it, or the permission of Android. The only request a
    /// device that is switched off may make, and one without an answer.
    AskAccess,

    // The phone answers, with the `req` of the question.
    Conversations {
        req: u64,
        items: Vec<SmsConversation>,
        #[serde(default)]
        more: bool,
    },
    Messages {
        req: u64,
        thread: u64,
        items: Vec<SmsMessage>,
        #[serde(default)]
        more: bool,
    },
    /// The phone took the text. Whether it really went out shows in the message itself, which comes as `Changed`. `thread` is the
    /// conversation it went to, when the phone knows it.
    Sent {
        req: u64,
        #[serde(default)]
        thread: Option<u64>,
        #[serde(default)]
        error: Option<String>,
    },
    Contacts { req: u64, items: Vec<SmsContact> },
    PictureData { req: u64, jpeg: ByteBuf },
    Refused { req: u64, why: SmsRefusal },

    // The phone, by itself.
    /// Messages that are new or changed, and the conversations they are in as they are now.
    Changed {
        #[serde(default)]
        conversations: Vec<SmsConversation>,
        #[serde(default)]
        messages: Vec<SmsMessage>,
    },

    // Added later, at the end so the older ones keep their place.
    /// The people with a number in the contacts of the phone whose contact id is above `after`, by that id, at most `limit` of them.
    /// A cursor and not a count, so a contact added or removed between two pages does not shift the rest. Only asked of a phone that
    /// says `CAP_CONTACTS`.
    ListContacts {
        req: u64,
        #[serde(default)]
        after: u64,
        #[serde(default)]
        limit: u32,
    },
    /// A page of the whole list. `more` when there is a page after it, which starts after the id of the last person here.
    ContactPage {
        req: u64,
        #[serde(default)]
        items: Vec<PhoneContact>,
        #[serde(default)]
        more: bool,
    },
    /// The calls at or before `before` (milliseconds, 0 for the newest), newest first. Only asked of a phone that says `CAP_CALLS`.
    ListCalls {
        req: u64,
        #[serde(default)]
        before: u64,
        #[serde(default)]
        limit: u32,
    },
    CallPage {
        req: u64,
        #[serde(default)]
        items: Vec<PhoneCall>,
        #[serde(default)]
        more: bool,
    },
}

impl SmsMsg {
    /// The id of a question to the phone, or `None` for anything else.
    pub fn request(&self) -> Option<u64> {
        match self {
            SmsMsg::ListConversations { req, .. }
            | SmsMsg::ListMessages { req, .. }
            | SmsMsg::Send { req, .. }
            | SmsMsg::FindContacts { req, .. }
            | SmsMsg::Picture { req, .. }
            | SmsMsg::ListContacts { req, .. }
            | SmsMsg::ListCalls { req, .. } => Some(*req),
            _ => None,
        }
    }

    /// Whether this is the phone's answer to the question `id`.
    pub fn answers(&self, id: u64) -> bool {
        match self {
            SmsMsg::Conversations { req, .. }
            | SmsMsg::Messages { req, .. }
            | SmsMsg::Sent { req, .. }
            | SmsMsg::Contacts { req, .. }
            | SmsMsg::PictureData { req, .. }
            | SmsMsg::ContactPage { req, .. }
            | SmsMsg::CallPage { req, .. }
            | SmsMsg::Refused { req, .. } => *req == id,
            _ => false,
        }
    }

    /// Holds everything to the limits above, on the way out and on the way in, so a page stays a page and a bug on one side
    /// never floods the other.
    pub fn tidy(self) -> SmsMsg {
        match self {
            SmsMsg::ListConversations { req, before, limit } => SmsMsg::ListConversations { req, before, limit: page(limit) },
            SmsMsg::ListMessages { req, thread, before, limit } => SmsMsg::ListMessages { req, thread, before, limit: page(limit) },
            SmsMsg::Send { req, mut to, text } => {
                to.truncate(MAX_ADDRESSES);
                to.iter_mut().for_each(|n| cut(n, 64));
                SmsMsg::Send { req, to, text }
            }
            SmsMsg::FindContacts { req, mut query } => {
                cut(&mut query, MAX_QUERY);
                SmsMsg::FindContacts { req, query }
            }
            SmsMsg::Conversations { req, mut items, more } => {
                items.truncate(MAX_PAGE as usize);
                items.iter_mut().for_each(tidy_conversation);
                SmsMsg::Conversations { req, items, more }
            }
            SmsMsg::Messages { req, thread, mut items, more } => {
                items.truncate(MAX_PAGE as usize);
                items.iter_mut().for_each(tidy_message);
                SmsMsg::Messages { req, thread, items, more }
            }
            SmsMsg::Contacts { req, mut items } => {
                items.truncate(MAX_CONTACTS);
                for contact in &mut items {
                    cut(&mut contact.name, 200);
                    cut(&mut contact.number, 64);
                    cut(&mut contact.label, 64);
                }
                SmsMsg::Contacts { req, items }
            }
            SmsMsg::ListContacts { req, after, limit } => {
                let limit = if limit == 0 { MAX_CONTACT_PAGE } else { limit.min(MAX_CONTACT_PAGE) };
                SmsMsg::ListContacts { req, after, limit }
            }
            SmsMsg::ListCalls { req, before, limit } => {
                let limit = if limit == 0 { DEFAULT_PAGE } else { limit.min(MAX_CALL_PAGE) };
                SmsMsg::ListCalls { req, before, limit }
            }
            SmsMsg::CallPage { req, mut items, more } => {
                items.truncate(MAX_CALL_PAGE as usize);
                for call in &mut items {
                    cut(&mut call.number, 64);
                    cut(&mut call.name, 200);
                }
                SmsMsg::CallPage { req, items, more }
            }
            SmsMsg::ContactPage { req, mut items, more } => {
                items.truncate(MAX_CONTACT_PAGE as usize);
                items.iter_mut().for_each(tidy_person);
                items.retain(|p| !p.numbers.is_empty());
                SmsMsg::ContactPage { req, items, more }
            }
            SmsMsg::Sent { req, thread, mut error } => {
                if let Some(text) = error.as_mut() {
                    cut(text, 500);
                }
                SmsMsg::Sent { req, thread, error }
            }
            SmsMsg::Changed { mut conversations, mut messages } => {
                conversations.truncate(MAX_PAGE as usize);
                conversations.iter_mut().for_each(tidy_conversation);
                messages.truncate(MAX_PAGE as usize);
                messages.iter_mut().for_each(tidy_message);
                SmsMsg::Changed { conversations, messages }
            }
            other => other,
        }
    }
}

fn page(limit: u32) -> u32 {
    if limit == 0 { DEFAULT_PAGE } else { limit.min(MAX_PAGE) }
}

fn tidy_conversation(c: &mut SmsConversation) {
    c.addresses.truncate(MAX_ADDRESSES);
    c.addresses.iter_mut().for_each(|a| cut(a, 64));
    cut(&mut c.name, 500);
    cut(&mut c.snippet, MAX_SNIPPET);
}

fn tidy_message(m: &mut SmsMessage) {
    cut(&mut m.address, 64);
    cut(&mut m.body, MAX_BODY);
    m.pictures.truncate(MAX_PICTURES);
}

fn tidy_person(p: &mut PhoneContact) {
    cut(&mut p.name, 200);
    p.numbers.retain(|n| !n.number.trim().is_empty());
    p.numbers.truncate(MAX_NUMBERS);
    // "Call without asking" has to mean one number, so only the first that says so keeps it.
    let mut seen = false;
    for n in &mut p.numbers {
        cut(&mut n.number, 64);
        cut(&mut n.label, 64);
        if n.preferred && seen {
            n.preferred = false;
        }
        seen |= n.preferred;
    }
}

/// Cuts `text` to at most `max` bytes, at the edge of a character.
fn cut(text: &mut String, max: usize) {
    if text.len() <= max {
        return;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
}

/// Why a text cannot be sent as it is, or `None` when it can.
pub fn send_problem(to: &[String], text: &str) -> Option<&'static str> {
    if to.iter().all(|n| n.trim().is_empty()) {
        Some("no number to send to")
    } else if text.trim().is_empty() {
        Some("nothing to send")
    } else if text.chars().count() > MAX_SEND {
        Some("the text is too long")
    } else {
        None
    }
}

impl Engine {
    /// Asks the phone `peer` something and waits for its answer, which may be a `Refused`. `ask` gets the id the answer will carry.
    pub async fn sms_ask(&self, peer: DeviceId, ask: impl FnOnce(u64) -> SmsMsg) -> Result<SmsMsg> {
        let id = crate::engine::rand_u64();
        let question = ask(id).tidy();
        if let SmsMsg::Send { to, text, .. } = &question
            && let Some(problem) = send_problem(to, text) {
                return Err(Error::invalid(problem));
            }
        // Listening before asking, so an answer that is quick is not missed.
        let mut events = self.subscribe();
        self.inner.send_to(&peer, Msg::Sms(question)).await?;
        let wait = async {
            loop {
                match events.recv().await {
                    Ok(Event::Sms { from, msg }) if from == peer && msg.answers(id) => return Ok(msg),
                    Ok(Event::Disconnected { id: gone }) if gone == peer => return Err(Error::NotConnected),
                    Ok(_) | Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return Err(Error::Cancelled),
                }
            }
        };
        tokio::time::timeout(ANSWER_WAIT, wait).await.map_err(|_| Error::connection("the phone did not answer"))?
    }

    /// The whole list of contacts of the phone `peer`, page after page. The answer may be a `Refused`, which is handed back as it is.
    /// Only for a phone that says `CAP_CONTACTS`: an older one never answers, and this ends in the error of a phone that did not.
    pub async fn sms_all_contacts(&self, peer: DeviceId) -> Result<std::result::Result<Vec<PhoneContact>, SmsRefusal>> {
        let mut all: Vec<PhoneContact> = Vec::new();
        let mut after = 0;
        loop {
            match self.sms_ask(peer, |req| SmsMsg::ListContacts { req, after, limit: MAX_CONTACT_PAGE }).await? {
                SmsMsg::ContactPage { items, more, .. } => {
                    let last = items.iter().map(|p| p.id).max();
                    all.extend(items);
                    // A page that does not move the cursor on would be asked for again and again.
                    match last {
                        Some(last) if more && last > after && all.len() < MAX_ALL_CONTACTS => after = last,
                        _ => break,
                    }
                }
                SmsMsg::Refused { why, .. } => return Ok(Err(why)),
                other => return Err(Error::invalid(format!("the phone gave an answer to another question: {other:?}"))),
            }
        }
        all.truncate(MAX_ALL_CONTACTS);
        Ok(Ok(all))
    }

    /// The phone's answer to a question of `peer`.
    pub async fn sms_answer(&self, peer: DeviceId, answer: SmsMsg) -> Result<()> {
        self.inner.send_to(&peer, Msg::Sms(answer.tidy())).await
    }

    /// Asks the person on the phone `peer` to let this device read and send its messages.
    pub async fn sms_ask_access(&self, peer: DeviceId) -> Result<()> {
        self.inner.send_to(&peer, Msg::Sms(SmsMsg::AskAccess)).await
    }

    /// The devices that hear about every change: connected, showing messages, and allowed to.
    pub fn sms_readers(&self) -> Vec<DeviceId> {
        self.devices()
            .into_iter()
            .filter(|d| d.online && d.settings.messages && d.caps.iter().any(|c| c == CAP_VIEW))
            .map(|d| d.id)
            .collect()
    }

    /// Tells the readers about messages that are new or changed on this phone. Returns who got it.
    pub async fn sms_changed(&self, conversations: Vec<SmsConversation>, messages: Vec<SmsMessage>) -> Vec<DeviceId> {
        let readers = self.sms_readers();
        if readers.is_empty() || (conversations.is_empty() && messages.is_empty()) {
            return Vec::new();
        }
        let change = SmsMsg::Changed { conversations, messages }.tidy();
        self.inner.send_many(&readers, Msg::Sms(change)).await
    }
}

impl Inner {
    pub(crate) async fn on_sms(self: &Arc<Self>, from: DeviceId, msg: SmsMsg) {
        let msg = msg.tidy();
        if matches!(msg, SmsMsg::AskAccess) {
            if self.cfg.caps.iter().any(|c| c == CAP_PHONE) && self.sms_ask_allowed(from) {
                self.emit(Event::Sms { from, msg });
            }
            return;
        }
        if let Some(req) = msg.request() {
            let refusal = if !self.cfg.caps.iter().any(|c| c == CAP_PHONE) {
                Some(SmsRefusal::Unavailable)
            } else if !self.settings.read().unwrap().for_device(&from).messages {
                Some(SmsRefusal::Off)
            } else {
                None
            };
            if let Some(why) = refusal {
                let _ = self.send_to(&from, Msg::Sms(SmsMsg::Refused { req, why })).await;
                return;
            }
            if let SmsMsg::Send { to, text, .. } = &msg
                && let Some(problem) = send_problem(to, text) {
                    let answer = SmsMsg::Sent { req, thread: None, error: Some(problem.into()) };
                    let _ = self.send_to(&from, Msg::Sms(answer)).await;
                    return;
                }
        }
        self.emit(Event::Sms { from, msg });
    }

    /// A device that keeps asking is not put in front of the person every time.
    fn sms_ask_allowed(&self, from: DeviceId) -> bool {
        // Kept by the pair of devices, so two engines in one process (the tests) do not share it.
        static ASKED: std::sync::Mutex<Vec<(DeviceId, DeviceId, Instant)>> = std::sync::Mutex::new(Vec::new());
        let mut asked = ASKED.lock().unwrap();
        asked.retain(|(_, _, at)| at.elapsed() < ASK_EVERY);
        if asked.iter().any(|(me, id, _)| *me == self.my_id && *id == from) {
            return false;
        }
        asked.push((self.my_id, from, Instant::now()));
        true
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_page_of_calls_reads_and_stays_a_page() {
        let ask = Msg::Sms(SmsMsg::ListCalls { req: 5, before: 0, limit: 0 }.tidy());
        let back = match crate::proto::decode_msg(&crate::proto::encode(&ask).unwrap()).unwrap() {
            Msg::Sms(m) => m,
            other => panic!("expected a message of Messages, got {other:?}"),
        };
        assert_eq!(back, SmsMsg::ListCalls { req: 5, before: 0, limit: DEFAULT_PAGE });
        assert!(back.request() == Some(5));
        let many = vec![PhoneCall { number: "0612345678".into(), kind: CallKind::Missed, date: 1, ..Default::default() }; 300];
        let SmsMsg::CallPage { items, .. } = (SmsMsg::CallPage { req: 5, items: many, more: true }).tidy() else { panic!() };
        assert_eq!(items.len(), MAX_CALL_PAGE as usize);
        assert!(SmsMsg::CallPage { req: 5, items: vec![], more: false }.answers(5));
    }

    #[test]
    fn a_kind_of_call_from_the_future_is_other() {
        let value = ciborium::Value::Map(vec![
            (ciborium::Value::Text("number".into()), ciborium::Value::Text("112".into())),
            (ciborium::Value::Text("kind".into()), ciborium::Value::Text("voicemail".into())),
        ]);
        let mut bytes = Vec::new();
        ciborium::into_writer(&value, &mut bytes).unwrap();
        let call: PhoneCall = crate::proto::decode(&bytes).unwrap();
        assert_eq!(call.kind, CallKind::Other);
        assert_eq!(call.number, "112");
    }

    use super::*;
    use crate::proto::{decode_msg, encode};

    fn message(id: u64, body: &str) -> SmsMessage {
        SmsMessage {
            id,
            mms: false,
            thread: 3,
            address: "+31600000000".into(),
            body: body.into(),
            date: 1_700_000_000_000 + id,
            status: SmsStatus::Received,
            read: false,
            pictures: vec![],
        }
    }

    #[test]
    fn questions_and_answers_round_trip() {
        let ask = Msg::Sms(SmsMsg::ListMessages { req: 9, thread: 3, before: 0, limit: 20 });
        let Msg::Sms(back) = decode_msg(&encode(&ask).unwrap()).unwrap() else { panic!("not sms") };
        assert_eq!(back.request(), Some(9));
        assert!(!back.answers(9));

        let answer = Msg::Sms(SmsMsg::Messages { req: 9, thread: 3, items: vec![message(1, "hoi")], more: true });
        let Msg::Sms(back) = decode_msg(&encode(&answer).unwrap()).unwrap() else { panic!("not sms") };
        assert!(back.answers(9) && !back.answers(10));
        assert_eq!(back.request(), None);
        match back {
            SmsMsg::Messages { items, more, .. } => assert_eq!((items[0].body.as_str(), more), ("hoi", true)),
            other => panic!("wrong answer: {other:?}"),
        }
    }

    #[test]
    fn a_kind_from_the_future_is_skipped_and_a_status_from_the_future_reads_as_other() {
        // A request a newer computer might send: the whole message is skipped, not the connection.
        let future = ciborium::Value::Map(vec![(
            ciborium::Value::Text("Sms".into()),
            ciborium::Value::Map(vec![(
                ciborium::Value::Text("Teleport".into()),
                ciborium::Value::Map(vec![(ciborium::Value::Text("req".into()), ciborium::Value::Integer(1.into()))]),
            )]),
        )]);
        let mut bytes = Vec::new();
        ciborium::into_writer(&future, &mut bytes).unwrap();
        assert!(matches!(decode_msg(&bytes).unwrap(), Msg::Unknown));

        let status = ciborium::Value::Text("delivered".into());
        let mut bytes = Vec::new();
        ciborium::into_writer(&status, &mut bytes).unwrap();
        let read: SmsStatus = crate::proto::decode(&bytes).unwrap();
        assert_eq!(read, SmsStatus::Other);
    }

    #[test]
    fn a_message_without_the_later_fields_still_reads() {
        // How a first version of the phone might have written it: no mms, read or pictures.
        let old = ciborium::Value::Map(vec![
            (ciborium::Value::Text("id".into()), ciborium::Value::Integer(5.into())),
            (ciborium::Value::Text("thread".into()), ciborium::Value::Integer(2.into())),
            (ciborium::Value::Text("date".into()), ciborium::Value::Integer(7.into())),
        ]);
        let mut bytes = Vec::new();
        ciborium::into_writer(&old, &mut bytes).unwrap();
        let m: SmsMessage = crate::proto::decode(&bytes).unwrap();
        assert_eq!((m.id, m.mms, m.status, m.pictures.len()), (5, false, SmsStatus::Received, 0));
        assert!(!m.from_me());
    }

    #[test]
    fn pages_are_held_to_their_limits() {
        let SmsMsg::ListConversations { limit, .. } = (SmsMsg::ListConversations { req: 1, before: 0, limit: 0 }).tidy() else { panic!() };
        assert_eq!(limit, DEFAULT_PAGE);
        let SmsMsg::ListMessages { limit, .. } = (SmsMsg::ListMessages { req: 1, thread: 1, before: 0, limit: 5000 }).tidy() else { panic!() };
        assert_eq!(limit, MAX_PAGE);

        let long = "é".repeat(MAX_BODY);
        let items: Vec<SmsMessage> = (0..150).map(|i| message(i, &long)).collect();
        let SmsMsg::Messages { items, .. } = (SmsMsg::Messages { req: 1, thread: 3, items, more: true }).tidy() else { panic!() };
        assert_eq!(items.len(), MAX_PAGE as usize);
        // Cut at the edge of a character, never in the middle of one.
        assert!(items[0].body.len() <= MAX_BODY && items[0].body.chars().all(|c| c == 'é'));
    }

    fn person(id: u64, numbers: &[(&str, bool)]) -> PhoneContact {
        PhoneContact {
            id,
            name: format!("Person {id}"),
            numbers: numbers.iter().map(|(n, p)| PhoneNumber { number: n.to_string(), label: "Mobile".into(), preferred: *p }).collect(),
        }
    }

    #[test]
    fn the_whole_list_goes_in_pages_and_is_a_question_with_an_answer() {
        let ask = Msg::Sms(SmsMsg::ListContacts { req: 4, after: 17, limit: 0 }.tidy());
        let Msg::Sms(back) = decode_msg(&encode(&ask).unwrap()).unwrap() else { panic!("not sms") };
        // A question like the others, so a device whose messages are off is refused by the core.
        assert_eq!(back.request(), Some(4));
        assert_eq!(back, SmsMsg::ListContacts { req: 4, after: 17, limit: MAX_CONTACT_PAGE });
        let SmsMsg::ListContacts { limit, .. } = (SmsMsg::ListContacts { req: 1, after: 0, limit: 100_000 }).tidy() else { panic!() };
        assert_eq!(limit, MAX_CONTACT_PAGE);

        let page = SmsMsg::ContactPage { req: 4, items: vec![person(18, &[("+31600000001", true)])], more: true };
        let Msg::Sms(back) = decode_msg(&encode(&Msg::Sms(page.clone())).unwrap()).unwrap() else { panic!("not sms") };
        assert!(back.answers(4) && !back.answers(5));
        assert_eq!(back.request(), None);
        assert_eq!(back, page);
    }

    #[test]
    fn a_page_of_contacts_is_held_to_its_limits() {
        let mut crowded = person(1, &[("1", true), ("2", true), (" ", false)]);
        crowded.numbers.extend((0..20).map(|i| PhoneNumber { number: format!("+316{i:08}"), ..Default::default() }));
        let mut items = vec![crowded, person(2, &[(" ", false)])];
        items.extend((10..400).map(|id| person(id, &[("+31611111111", false)])));
        let SmsMsg::ContactPage { items, .. } = (SmsMsg::ContactPage { req: 1, items, more: true }).tidy() else { panic!() };
        assert_eq!(items[0].numbers.len(), MAX_NUMBERS);
        // One number to call without asking, and a person without a number to call is no result.
        assert_eq!(items[0].numbers.iter().filter(|n| n.preferred).count(), 1);
        assert!(items.iter().all(|p| p.id != 2));
        assert!(items.len() <= MAX_CONTACT_PAGE as usize);
    }

    #[test]
    fn a_person_without_the_later_fields_still_reads() {
        let old = ciborium::Value::Map(vec![
            (ciborium::Value::Text("id".into()), ciborium::Value::Integer(5.into())),
            (
                ciborium::Value::Text("numbers".into()),
                ciborium::Value::Array(vec![ciborium::Value::Map(vec![(
                    ciborium::Value::Text("number".into()),
                    ciborium::Value::Text("+31612345678".into()),
                )])]),
            ),
        ]);
        let mut bytes = Vec::new();
        ciborium::into_writer(&old, &mut bytes).unwrap();
        let p: PhoneContact = crate::proto::decode(&bytes).unwrap();
        assert_eq!((p.id, p.name.as_str(), p.numbers[0].preferred, p.numbers[0].label.as_str()), (5, "", false, ""));
    }

    #[test]
    fn what_cannot_be_sent_is_said_before_it_goes() {
        let to = vec!["+31612345678".to_string()];
        assert_eq!(send_problem(&to, "hoi"), None);
        assert!(send_problem(&[], "hoi").is_some());
        assert!(send_problem(&[" ".into()], "hoi").is_some());
        assert!(send_problem(&to, "  ").is_some());
        assert!(send_problem(&to, &"a".repeat(MAX_SEND + 1)).is_some());
        assert_eq!(send_problem(&to, &"ä".repeat(MAX_SEND)), None);
    }
}
