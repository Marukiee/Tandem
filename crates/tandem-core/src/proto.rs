//! Everything two devices say to each other, and how it is framed on the wire.
//!
//! A message is a CBOR value inside a length-prefixed frame. Unknown fields are
//! ignored and unknown message kinds are skipped, so a newer app can talk to an
//! older one without either of them breaking.
//!
//! Avoid `SocketAddr`, `IpAddr` and friends inside messages: they serialise to a
//! compact form in CBOR but serde's buffered deserialiser expects text. Addresses
//! travel as strings.

use serde::{Deserialize, Serialize};
use serde_bytes::ByteBuf;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::circle::Statement;
use crate::error::{Error, Result};
use crate::ids::{DeviceId, Platform, bytes_array};

pub const PROTOCOL_VERSION: u16 = 1;

/// First byte of every stream a peer opens, so the other side knows what follows.
pub const STREAM_CONTROL: u8 = 1;
pub const STREAM_FILE: u8 = 2;
/// One request about the files of the device at the other end. See `files`.
pub const STREAM_FS: u8 = 3;
/// One frame of live video, on a unidirectional stream the host opens. See `live`.
pub const STREAM_MEDIA: u8 = 4;

pub const MAX_CONTROL_FRAME: usize = 8 * 1024 * 1024;
pub const MAX_SMALL_FRAME: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub proto: u16,
    pub app_version: String,
    pub name: String,
    pub platform: Platform,
    #[serde(default)]
    pub model: Option<String>,
    /// What this device can do, e.g. "clipboard", "share", "notify", "call".
    #[serde(default)]
    pub caps: Vec<String>,
    /// Addresses (`ip:port`) others can try, including the Tailscale one.
    #[serde(default)]
    pub candidates: Vec<String>,
    #[serde(with = "bytes_array")]
    pub circle_digest: [u8; 32],
    #[serde(default)]
    pub boot_id: u64,
}

/// The audio stream a phone sends its microphone on, apart from its own sound (9) and from what a computer sends it. The apps write
/// the number in themselves (it is not in the bindings); an `AudioStop` on it ends the microphone, from either side.
pub const MIC_STREAM: u8 = 10;
/// Universal Call: the other person's voice from the phone to a computer, and the computer's microphone back into the call.
pub const UNIVERSAL_CALL_VOICE_STREAM: u8 = 20;
pub const UNIVERSAL_CALL_MIC_STREAM: u8 = 21;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Msg {
    CircleSync { statements: Vec<Statement> },
    Status(Status),
    Clipboard(ClipboardMsg),
    ShareOffer(ShareOffer),
    ShareReply(ShareReply),
    /// The person on one side stopped a transfer: the other side stops too. Devices that do not know it skip it.
    ShareCancel { id: u64 },
    /// The receiver picks up a transfer that stopped halfway before a restart (P2) and asks whether the sender still has these files as
    /// they were. Only sent to a device whose caps say `transfer::RESUME_CAP`; the answer is `ShareResumed`.
    ShareResume(ShareResume),
    ShareResumed(ShareResumed),
    /// A asks B to send files of B to C (P9). Only sent to a device whose caps say `relay::RELAY_CAP`; answered with
    /// `ShareRelayReply`, after which B sends `ShareRelayUpdate`s. An older device skips it.
    ShareRelay(ShareRelay),
    ShareRelayReply(ShareRelayReply),
    /// From B to the A that asked: how far one file of the offer to C is, or that it ended.
    ShareRelayUpdate(ShareRelayUpdate),
    /// From A to B: stop the offer B made at A's request.
    ShareRelayCancel { id: u64 },
    ShareText(ShareText),
    Notification(NotificationMsg),
    NotificationRemoved { key: String },
    NotificationAction(NotificationAction),
    AppIcon { app_id: String, png: ByteBuf },
    Call(CallMsg),
    CallAction(CallAction),
    Dial { number: String },
    Ring { on: bool },
    /// Asks a phone to make the watch paired with it ring, or stop.
    RingWatch { on: bool },
    /// Asks a phone for the heart rate of its watch now (`WatchHeartNow`), or no longer. Asked again every half minute while it is
    /// shown: the phone stops by itself without that. Only to the device that asks, and only one that may have the health of the phone.
    /// An older phone does not know it.
    WatchHeartLive { on: bool },
    /// The heart rate of the watch now, from its phone to a device that asked with `WatchHeartLive`, every few seconds. 0: none (off the
    /// wrist, or it stopped).
    WatchHeartNow { bpm: u8 },
    /// Asks a phone to call its watch this. Empty gives the watch back its own name. An older phone does not know it and keeps the name.
    RenameWatch { name: String },
    /// Asks a phone to unpair its watch, from a computer that shows the watch as a device of its own.
    UnpairWatch {},
    /// Asks a phone to change what is set for its watch. The phone says the result in its status. An older phone does not know it.
    SetWatchSettings { change: WatchSettingsChange },
    /// Asks a phone to open the mouse on its watch for the computer that asks, so the watch need not be touched. `table`: as the table
    /// mouse, with the hand on the table. An older phone does not know the field and opens the mouse in the air.
    StartWatchMouse {
        #[serde(default)]
        table: bool,
    },
    /// Asks a phone to close the mouse on its watch: the computer that asked for it is done. An older phone does not know it.
    StopWatchMouse {},
    /// Asks the device to record for `side::LISTEN_MS`: this one is about to play the tones of `side::pattern` (see `side.rs`).
    /// `quiet`: the quiet sweeps of a check that nobody asked for. The device then does not ask for its microphone, and does not listen
    /// while it is in use. An older device does not know the field and listens as it always did.
    SideListen {
        id: u64,
        #[serde(default)]
        quiet: bool,
    },
    /// The device listens now (its microphone is on): the sound can be played.
    SideReady { id: u64 },
    /// What the device heard of those tones. `heard` is false when it could not listen (no microphone, not allowed) or heard nothing.
    SideHeard { id: u64, left: f32, right: f32, heard: bool },
    /// This device was moved (picked up and put down again): the computer it is a screen for or sits next to may find its side again.
    SideMoved,
    /// Opens a page of the settings of this device, one it named in its `Feature::page`, so the person can turn on what a feature needs.
    OpenSettings { page: String },
    /// Asks for this device's settings, for a backup of all devices that the asker writes to one file. The answer is a `BackupPart`
    /// with the same `id`. A device older than this ignores it, so the asker waits a short while and writes what came.
    BackupAsk { id: u64 },
    /// The settings of this device for a backup, as the JSON its app makes of them: what it is (name, platform, model) and its own
    /// preferences. Never its identity, pairings or passwords.
    BackupPart { id: u64, settings: String },
    /// The device that looks at this one's screen wants its sound too (`on`), or no longer. The sound goes as `AudioStart` and datagrams;
    /// the sender stops by itself when the screen session ends.
    SoundRequest { on: bool },
    /// A computer asks a phone that says `audio.mic` to be its microphone (`on`), or to stop. The phone answers with `AudioStart` on
    /// `MIC_STREAM` and datagrams of what it records, or with `AudioStop` on that stream when it will not. A message of its own, not a
    /// field on `SoundRequest`: an older phone would read that as a request for its playback and ask to capture the screen.
    MicRequest { on: bool },
    /// A phone asks a computer that says `audio.bt_sink` to be its Bluetooth speaker (A2DP sink), connecting from the computer's
    /// side so the phone needs no screen recording question, or to stop (`on` false). `name` is the phone's Bluetooth name: Android
    /// gives apps no Bluetooth address, so the computer finds the phone among its paired devices by that name. Answered with
    /// `BtSpeakerState`.
    BtSpeaker {
        on: bool,
        #[serde(default)]
        name: String,
    },
    /// Whether the computer plays the phone's sound over Bluetooth now. Sent as the answer to `BtSpeaker`, and again when the
    /// link ends by itself. `error` says why not, empty when it works.
    BtSpeakerState {
        on: bool,
        #[serde(default)]
        error: String,
    },
    Input(InputMsg),
    /// One mouse and keyboard over several computers: the pointer goes over, and comes back (see `pointer_share`).
    PointerShare(crate::pointer_share::PointerShareMsg),
    Hotspot(HotspotMsg),
    /// Asks this device to take a picture, scan a document or pick a photo and send it back as a
    /// file share whose origin is `ShareOrigin::Capture` with the same id.
    CaptureRequest(CaptureRequest),
    /// Ends a capture. The asker sends it to close the screen on the phone, the phone sends it
    /// when the person gave up or the camera could not be used.
    CaptureCancel(CaptureCancel),
    /// The players this device has right now, sent whenever they change. The whole list: a player
    /// that is missing from it has gone.
    MediaPlayers { players: Vec<MediaPlayer> },
    /// The cover of a player's current track. `key` is `MediaPlayer::art`. Sent once per cover,
    /// apart from the list so a progress update never carries a picture.
    MediaArt { key: u64, jpeg: ByteBuf },
    /// Asks the other device to do something with one of its players.
    MediaCommand {
        player: String,
        action: MediaAction,
        /// Where to jump to, for `Seek`.
        #[serde(default)]
        position_ms: Option<u64>,
    },
    /// This device is about to send its sound to the other one, as 16 bit signed samples,
    /// interleaved. The samples themselves go as datagrams (see `session::audio_datagram`).
    /// `stream` tells one start from the next, so a late packet of an old one is ignored.
    AudioStart { stream: u8, sample_rate: u32, channels: u8 },
    /// The sound stops. Either side says it: the sender when it is done, the receiver when it
    /// will not play it (switched off, or something else took the speaker).
    AudioStop { stream: u8 },
    /// Universal Call: the sound of a phone call starts. The phone sends it once it reads the call (`UNIVERSAL_CALL_VOICE_STREAM`);
    /// a computer waits for it before it opens its microphone.
    CallAudioStart { stream: u8, sample_rate: u32 },
    /// Universal Call: the sound of a call stops. `reason` says why it never started or ended early, so the computer can say it:
    /// "shizuku" (Shizuku does not run or does not allow Tandem) or "audio" (the phone could not open the sound of the call). On
    /// `UNIVERSAL_CALL_MIC_STREAM` with "listen": the call plays on the computer, but the phone cannot take its microphone.
    CallAudioStop {
        stream: u8,
        #[serde(default)]
        reason: Option<String>,
    },
    /// Universal Call: 16 bit signed mono samples of a call, the other person's voice from the phone or the computer's microphone back.
    CallAudioData {
        stream: u8,
        seq: u32,
        data: ByteBuf,
    },
    /// Live video (a screen or a camera, and the control of a screen). See docs/SCREEN.md. The frames themselves do
    /// not travel as messages but as streams of their own.
    MediaRequest(crate::live::MediaRequest),
    MediaAccept(crate::live::MediaAccept),
    MediaDeny {
        session: u64,
        reason: crate::live::MediaEnd,
        #[serde(default)]
        message: String,
    },
    MediaUpdate { session: u64, update: crate::live::MediaUpdate },
    MediaStop { session: u64, reason: crate::live::MediaEnd },
    MediaKeyframe { session: u64 },
    MediaReport(crate::live::MediaReport),
    MediaInput { session: u64, input: crate::live::MediaInput },
    /// The host asks the other device to look: its person started the sharing on the host's own screen. Not a session,
    /// the viewer answers with an ordinary `MediaRequest` if it wants to. Devices that do not know it skip it.
    MediaOffer {
        kind: crate::live::MediaKind,
        #[serde(default)]
        facing: crate::live::MediaFacing,
        /// The offer is for a second screen: the host makes a screen of its own for the viewer instead of showing the one it has.
        /// Only sent to devices that say `screen.extend.view`, because one that does not know it would show the main screen.
        #[serde(default)]
        extend: bool,
    },
    /// The key two devices seal Bluetooth frames with. Made by the one with the lower id and
    /// sent over the authenticated connection, never over the air.
    BleKey {
        #[serde(with = "bytes_array")]
        key: [u8; 32],
    },
    /// Addresses this device can now be reached at, sent when the network changes.
    Candidates { addrs: Vec<String> },
    /// Where other circle members were last reachable, so two devices that only ever
    /// paired through a third one can still find each other.
    Introduce { peers: Vec<PeerAddrs> },
    Ping { nonce: u64 },
    Pong { nonce: u64 },
    Bye { reason: String },
    /// What was asked is not allowed for the device that asked (P6, see `trust`). `action` is the code of a permission, `reason` one of
    /// `trust::REASONS`. Only sent to a device that has `trust::CAP`.
    Refused { action: String, reason: String },
    /// This device plays a sound now because another one asked with `Ring`, or it stopped (the person stopped it here, it ran out, or
    /// it was asked to stop). Sent to the devices that asked, so their button shows what really happens. Devices that do not know it skip it.
    Ringing { on: bool },
    /// Handing the Wi-Fi a computer is on to another device (see `wifi`). Devices that do not know it skip it.
    Wifi(crate::wifi::WifiMsg),
    /// The text messages of a phone, read and sent from a computer (see `sms`). Devices that do not know it skip it.
    Sms(crate::sms::SmsMsg),
    /// The newest change of Focus (or Do Not Disturb) this device knows of, its own or one it heard. Only sent to devices that
    /// say `focus.share` or `focus.follow`. See `focus`.
    Focus(FocusChange),
    /// The viewer of an extra screen was turned and wants the screen in its new shape (see `live::MediaResize`). Devices that do not
    /// know it skip it.
    MediaResize(crate::live::MediaResize),
    /// Asks a computer to keep itself awake (or to let it sleep again), from afar: its status says how it is now. Devices that do not
    /// know it skip it.
    KeepAwake { on: bool },
    /// The person at another device showed it is them (a fingerprint there): unlock this computer's screen, when its status offers
    /// it with `unlock`. Devices that do not know it skip it.
    Unlock {},
    /// Asks a phone to switch how it sounds (a number of `SoundMode`), from afar: its status says how it is now. Devices that do not
    /// know it skip it.
    SetSoundMode { mode: u8 },
    /// Asks a device to lock its screen, when its status offers that with `lock`. Devices that do not know it skip it.
    Lock {},
    /// How far this device got with the nights and workouts of the one it tells: the newest `added_ms` it has from it. Sent to a
    /// device that connects and says `health`. See `health`.
    HealthHave { newest: u64 },
    /// Nights and workouts, to a device the person chose. See `health`.
    HealthRecords { records: Vec<crate::health::HealthRecord> },
    /// The person no longer wants this device to have the nights and workouts of the one that says this. See `health`.
    HealthForget {},
    /// What the person chose on a phone for computers getting the nights and workouts, to another phone. See `health`.
    HealthChoices { choices: Vec<crate::health::HealthChoice> },
    /// Which devices are inactive for the whole circle, as marks with a counter (see `inactive`). Sent on connecting and on a change,
    /// and passed on. Devices that do not know it skip it.
    Inactive { marks: Vec<crate::inactive::InactiveMark> },
    /// Anything this version does not recognise. Never sent.
    #[serde(skip)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerAddrs {
    pub id: DeviceId,
    pub addrs: Vec<String>,
    /// The sender is connected to this device right now. The receiver that is not tries it at once: it is up, and was missed.
    #[serde(default)]
    pub connected: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetKind {
    None,
    Wifi,
    Cellular,
    Ethernet,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Battery {
    pub level: u8,
    pub charging: bool,
    #[serde(default)]
    pub power_save: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkStatus {
    pub kind: NetKind,
    #[serde(default)]
    pub ssid: Option<String>,
    #[serde(default)]
    pub metered: bool,
    #[serde(default)]
    pub roaming: bool,
    #[serde(default)]
    pub signal: Option<u8>,
}

/// A device's vitals. Every field is optional and a sender only fills in what
/// changed; receivers merge into what they already know.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    #[serde(default)]
    pub battery: Option<Battery>,
    #[serde(default)]
    pub network: Option<NetworkStatus>,
    #[serde(default)]
    pub hotspot: Option<bool>,
    #[serde(default)]
    pub dnd: Option<bool>,
    #[serde(default)]
    pub locked: Option<bool>,
    #[serde(default)]
    pub free_storage: Option<u64>,
    /// The device is about to sleep (or has just woken). Sent before it goes, so the others can
    /// show "asleep" instead of "offline" and know a wake-up may work.
    #[serde(default)]
    pub asleep: Option<bool>,
    /// The hardware address of a wired network port, for a Wake-on-LAN packet. Only a device
    /// that has one reports it, and it only wakes the device while it is on that cable.
    #[serde(default)]
    pub wake_mac: Option<String>,
    /// The sound of this device is off (muted, or the volume is at nothing). A phone that remote controls the player
    /// of a computer shows it on the mute button, and follows it when the computer is unmuted by other means.
    #[serde(default)]
    pub muted: Option<bool>,
    /// Keep awake is on (true) or off (false) on this computer, so another device can show it and switch it with `KeepAwake`. Nil on a
    /// device that has no such switch.
    #[serde(default)]
    pub awake: Option<bool>,
    /// This computer can be unlocked from afar with `Unlock` (its person switched that on), for devices that may always look and
    /// control. Whether it is locked now is `locked`.
    #[serde(default)]
    pub unlock: Option<bool>,
    /// How this phone sounds now, a number of `SoundMode`, so another device can show it and switch it with `SetSoundMode`. Nil on a
    /// device that has no such switch.
    #[serde(default)]
    pub sound: Option<u8>,
    /// Do Not Disturb of this phone can be switched from afar: Android gave Tandem access to it.
    #[serde(default)]
    pub sound_dnd: Option<bool>,
    /// This device can be locked from afar with `Lock` right now. Nil on a device that does not know that message.
    #[serde(default)]
    pub lock: Option<bool>,
    /// What this device can do for the others and whether it is ready for it: the whole list each time it changes.
    #[serde(default)]
    pub features: Option<Vec<Feature>>,
    /// The watch paired with this phone. It only talks to this phone, so this is how the others know about it: the whole of it each time
    /// it changes, with `paired` false once there is none any more. Nil on a device that cannot have one.
    #[serde(default)]
    pub watch: Option<WatchStatus>,
    /// The Bluetooth address of a computer, so a watch can be its mouse straight over Bluetooth (by way of the phone it learns it).
    #[serde(default)]
    pub bt_address: Option<String>,
    /// This phone lets computers use its hotspot: the switch for it is on and it has a SIM for mobile data. A computer leaves the
    /// hotspot out for a phone that says false (no button, not asked), so an old phone without a subscription is not asked and its
    /// failure does not sit in the panel (2026-11-25). Nil from a device that does not say, which is taken as yes.
    #[serde(default)]
    pub hotspot_share: Option<bool>,
    /// A phone with its screen off: the others check on it seldom, so it is not woken every half minute (see `Inner::heartbeat`).
    /// Set by the engine (`Engine::set_quiet`), not by the app.
    #[serde(default)]
    pub quiet: Option<bool>,
    /// What this device does not let each other device do (P6, see `trust`): the whole table each time it changes. Nil on a device
    /// of a version without permissions.
    #[serde(default)]
    pub trust: Option<Vec<crate::trust::TrustRow>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchStatus {
    #[serde(default)]
    pub paired: bool,
    #[serde(default)]
    pub online: bool,
    #[serde(default)]
    pub level: Option<u8>,
    #[serde(default)]
    pub charging: bool,
    #[serde(default)]
    pub ringing: bool,
    /// What the person called it on the phone. None is the plain name, said in the language of each device.
    #[serde(default)]
    pub name: Option<String>,
    /// The watch is recording a night now.
    #[serde(default)]
    pub sleeping: bool,
    /// What is set for the watch on its phone, which a computer shows and may change (`Msg::SetWatchSettings`). None from a phone that
    /// is older than these, so a computer says to update it instead of showing them as off.
    #[serde(default)]
    pub settings: Option<WatchSettings>,
    /// The mouse screen of the watch is open, steering the computer it names. None while it is closed, and from an older phone.
    #[serde(default)]
    pub mouse: Option<WatchMouse>,
    /// The Bluetooth of the phone is off, so the watch cannot reach it: a computer says that instead of only "away".
    #[serde(default)]
    pub bluetooth_off: bool,
}

/// Which computer the watch steers now, and how.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchMouse {
    /// The device id of the computer.
    #[serde(default)]
    pub target: String,
    /// With the hand on a table, instead of in the air.
    #[serde(default)]
    pub table: bool,
}

/// The choices for a watch that its phone keeps and passes on to it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchSettings {
    /// The watch may steer a computer while its mouse screen is open.
    #[serde(default)]
    pub mouse: bool,
    /// The phone goes quiet while the watch records a night.
    #[serde(default)]
    pub sleep_quiet: bool,
    /// The watch buzzes softly, then stronger, in the minutes before the alarm.
    #[serde(default)]
    pub smart_wake: bool,
    /// The watch measures the heart rate all day, not only at night.
    #[serde(default)]
    pub heart_all_day: bool,
    /// Steps a day.
    #[serde(default)]
    pub step_goal: u32,
    /// How strong waking gently gets at its top, in per cent of the watch's motor. 0 from a phone that does not know it yet.
    #[serde(default)]
    pub wake_strength: u8,
}

/// What to change of `WatchSettings`: what is None stays as it is, so two computers that each change one thing do not undo the other.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchSettingsChange {
    #[serde(default)]
    pub mouse: Option<bool>,
    #[serde(default)]
    pub sleep_quiet: Option<bool>,
    #[serde(default)]
    pub smart_wake: Option<bool>,
    #[serde(default)]
    pub heart_all_day: Option<bool>,
    #[serde(default)]
    pub step_goal: Option<u32>,
    #[serde(default)]
    pub wake_strength: Option<u8>,
}

/// How a phone sounds. A number on the wire, so a kind that a newer app adds does not make its whole status unreadable here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundMode {
    Sound,
    Vibrate,
    Silent,
    DoNotDisturb,
}

impl SoundMode {
    pub fn wire(self) -> u8 {
        match self {
            SoundMode::Sound => 0,
            SoundMode::Vibrate => 1,
            SoundMode::Silent => 2,
            SoundMode::DoNotDisturb => 3,
        }
    }

    pub fn from_wire(mode: u8) -> Option<Self> {
        match mode {
            0 => Some(SoundMode::Sound),
            1 => Some(SoundMode::Vibrate),
            2 => Some(SoundMode::Silent),
            3 => Some(SoundMode::DoNotDisturb),
            _ => None,
        }
    }
}

/// Something a device does for the others, and whether it can right now. When it cannot, `why` says what is missing (a permission, a
/// setting) in the words of the device's own language, and `page` names a page of its settings that `Msg::OpenSettings` opens for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Feature {
    pub id: String,
    pub ready: bool,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub why: String,
    #[serde(default)]
    pub page: Option<String>,
}

/// The fields of a `Status` that `merge` and `changes` go through.
macro_rules! status_fields {
    ($m:ident!($($arg:tt)*)) => {
        $m!($($arg)* battery, network, hotspot, dnd, locked, free_storage, asleep, wake_mac, muted, awake, unlock, sound, sound_dnd, lock, features, watch, bt_address, hotspot_share, quiet, trust)
    };
}

/// What `free_storage` says when the disk that files land on cannot be read any more. A status only carries what changed, so "no
/// number" cannot take an old number away; this one, more than any disk holds, does. The device that says it keeps it as its own
/// number (it refuses nothing, and a new connection is told it again); the others take it as "no number" (see `session.rs`). An older
/// device that does not know it simply sees a disk with room for everything.
pub const FREE_STORAGE_UNKNOWN: u64 = u64::MAX;

impl Status {
    /// The part of this status that may go over a Bluetooth link (see `ble::allowed`): what a computer without a network needs to
    /// know, and small enough for the air. Now only whether this phone shares its hotspot, so a switch turned on the phone shows on
    /// the computer while it waits for that very hotspot (2026-11-27). None when there is nothing of it to say.
    pub fn for_the_air(&self) -> Option<Status> {
        self.hotspot_share.map(|share| Status { hotspot_share: Some(share), ..Status::default() })
    }

    pub fn merge(&mut self, other: &Status) {
        macro_rules! take {
            ($other:ident, $this:ident, $($field:ident),*) => {
                $(if $other.$field.is_some() { $this.$field = $other.$field.clone(); })*
            };
        }
        status_fields!(take!(other, self,));
    }

    /// What of `said` is news to someone who knows `self`: the fields that are there in `said` and differ. Nothing in it when `said`
    /// repeats what is known.
    pub fn changes(&self, said: &Status) -> Status {
        let mut news = Status::default();
        macro_rules! differ {
            ($said:ident, $known:ident, $news:ident, $($field:ident),*) => {
                $(if $said.$field.is_some() && $said.$field != $known.$field { $news.$field = $said.$field.clone(); })*
            };
        }
        status_fields!(differ!(said, self, news,));
        news
    }

    /// Whether no field is filled in.
    pub fn is_empty(&self) -> bool {
        *self == Status::default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardMsg {
    pub id: u64,
    pub ts: u64,
    pub text: String,
    #[serde(default)]
    pub is_url: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShareOrigin {
    Files,
    Screenshot,
    Photo,
    Clipboard,
    /// The answer to a `CaptureRequest`, with the id of that request.
    Capture(u64),
    /// Files that were dropped on the edge of the screen where the other computer sits (see `pointer_share`). They were handed over
    /// on purpose, at that moment, so the other side may take them without asking and put them where the drop was.
    Drag,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureKind {
    /// One photo from the camera.
    Photo,
    /// A scanned page, cropped and flattened.
    Document,
    /// A picture that is already on the phone.
    Picture,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureRequest {
    pub id: u64,
    pub kind: CaptureKind,
}

/// Why a capture ended without a file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureWhy {
    /// Somebody closed it, on either device.
    #[default]
    Cancelled,
    /// The phone is not allowed to use the camera.
    Refused,
    /// The phone cannot do this at all, or does not know the kind asked for.
    Unavailable,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureCancel {
    pub id: u64,
    #[serde(default)]
    pub why: CaptureWhy,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareItem {
    pub name: String,
    pub size: u64,
    #[serde(default)]
    pub mime: String,
    #[serde(default)]
    pub modified: Option<u64>,
    /// The folder inside the offer this file belongs in, parts joined by `/` (P4). Only sent to a device with the cap
    /// `share.folders`; empty for a loose file, and then not written, so the offer is the same as before.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareOffer {
    pub id: u64,
    pub origin: ShareOrigin,
    pub items: Vec<ShareItem>,
    /// Folders inside the offer that hold no file, so they arrive too (P4). Parts joined by `/`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<String>,
    /// The device on whose request the sender made this offer (P9), so the receiver can say so. An older receiver does not read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_by: Option<DeviceId>,
}

/// A asks B to send `paths` (as B shows them to A in its files, `/Share/sub/name`) to `to`. `id` becomes the number of B's offer, so
/// A and B speak of it by the same number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareRelay {
    pub id: u64,
    pub to: DeviceId,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareRelayReply {
    pub id: u64,
    pub ok: bool,
    /// Why not, a fixed code (`relay::REASONS`).
    #[serde(default)]
    pub reason: Option<String>,
    /// `to` was away and it waits in B's queue (P3).
    #[serde(default)]
    pub queued: bool,
    /// What B offered, in order: the place of a file in an update is its place here.
    #[serde(default)]
    pub items: Vec<ShareItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareRelayUpdate {
    pub id: u64,
    pub index: u32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub done: u64,
    #[serde(default)]
    pub size: u64,
    /// The file ended: arrived when `error` is empty, otherwise with that code (`TransferDone::error`).
    #[serde(default)]
    pub ended: bool,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareReply {
    pub id: u64,
    pub accepted: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareResume {
    pub id: u64,
    /// The files the receiver still wants, by their place in the offer.
    #[serde(default)]
    pub items: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareResumed {
    pub id: u64,
    /// False: the sender no longer has this offer for this receiver (it expired there, was stopped, or is from before its journal).
    #[serde(default)]
    pub ok: bool,
    /// Files that changed since they were offered: the part the receiver has no longer fits them.
    #[serde(default)]
    pub changed: Vec<u32>,
    /// Files the sender can no longer open.
    #[serde(default)]
    pub gone: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareText {
    pub id: u64,
    pub text: String,
    #[serde(default)]
    pub is_url: bool,
    /// Ask the receiver to open it (a link in the browser) instead of just showing it.
    #[serde(default)]
    pub open: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotifButton {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub is_reply: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationMsg {
    pub key: String,
    pub app_id: String,
    pub app_name: String,
    pub title: String,
    pub text: String,
    #[serde(default)]
    pub sub_text: Option<String>,
    pub ts: u64,
    #[serde(default)]
    pub ongoing: bool,
    #[serde(default)]
    pub silent: bool,
    #[serde(default)]
    pub buttons: Vec<NotifButton>,
    /// A one-time code found in the text, so the receiver can offer to copy it.
    #[serde(default)]
    pub otp: Option<String>,
    #[serde(default)]
    pub progress: Option<(u32, u32)>,
    /// Sent for its code only: the receiver copies the code and does not show the notification, because the person turned the
    /// notifications of that app (or of all apps) off but not the copying of codes.
    #[serde(default)]
    pub code_only: bool,
}

/// Something that can play on a device: an app's media session on the phone, a music app on the Mac.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaPlayer {
    /// Stable for as long as the player exists on its device: the package name or the bundle id.
    pub id: String,
    /// What people call it, such as "Spotify".
    pub app: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub playing: bool,
    /// How far in the track was when this was sent. The receiver counts on from there while it plays.
    #[serde(default)]
    pub position_ms: Option<u64>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub can_prev: bool,
    #[serde(default)]
    pub can_next: bool,
    #[serde(default)]
    pub can_seek: bool,
    /// Which cover belongs to this track, 0 for none. The picture comes in a `MediaArt` message.
    #[serde(default)]
    pub art: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaAction {
    Play,
    Pause,
    /// Pause if it plays, play if it does not, so a button needs no state of its own.
    Toggle,
    Next,
    Previous,
    Seek,
    /// The volume of the device, whichever player is meant. An older device reads this as `Other` and does nothing.
    VolumeUp,
    VolumeDown,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationAction {
    pub key: String,
    /// Empty means "open" or "dismiss", depending on `dismiss`.
    pub button: String,
    #[serde(default)]
    pub reply: Option<String>,
    #[serde(default)]
    pub dismiss: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallState {
    Ringing,
    Dialing,
    Active,
    Ended,
    Missed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallMsg {
    pub id: String,
    pub state: CallState,
    pub incoming: bool,
    #[serde(default)]
    pub number: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    pub ts: u64,
    /// Whether the microphone of the phone is off. The phone says it, so a card on a computer shows what is really so.
    #[serde(default)]
    pub muted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CallActionKind {
    Answer,
    Reject,
    Silence,
    Hangup,
    RejectWithMessage(String),
    /// Turns the microphone off, or on again: the phone's own, or during Universal Call the computer's that goes into the call.
    MuteMic,
    /// Universal Call: the sound of the call moves to the computer that sends this (docs/PARITY.md says what it needs).
    UniversalCallStart,
    /// Universal Call ends: the sound goes back to the phone.
    UniversalCallStop,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallAction {
    pub id: String,
    pub action: CallActionKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKey {
    PlayPause,
    Next,
    Previous,
    VolumeUp,
    VolumeDown,
    Mute,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputMsg {
    Pointer { dx: i16, dy: i16 },
    Scroll { dx: i16, dy: i16 },
    Button { button: u8, down: bool },
    Click { button: u8, count: u8 },
    Key { code: u16, down: bool, mods: u8 },
    Text(String),
    Media(MediaKey),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HotspotMsg {
    /// The Mac has no connection and asks the phone to share its own.
    Request { reason: String },
    /// The phone reporting what the hotspot is doing.
    State {
        on: bool,
        #[serde(default)]
        ssid: Option<String>,
        #[serde(default)]
        clients: u8,
        #[serde(default)]
        data_used: Option<u64>,
        #[serde(default)]
        error: Option<String>,
    },
    Stop,
    /// The Mac went on to another network: the phone turns the hotspot off, unless other devices are still on it. An older phone
    /// skips it, as it skips anything it does not know.
    Leave,
    /// What the phone's own hotspot is called, said unasked to a Mac that is connected, so a new phone or a renamed hotspot is
    /// noticed while the Mac still has a network. Only a phone that can read its own hotspot says it (Shizuku). A separate message
    /// and not a `State`: a `State` is an answer, and one that arrives while the Mac waits for the answer to its request would be
    /// taken for it. An older Mac skips it.
    Name { ssid: String },
}

/// A Focus was turned on or off by the person on the device `origin`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusChange {
    pub on: bool,
    /// What the Focus is called on that device, such as "Work". Empty when its system does not tell.
    #[serde(default)]
    pub name: String,
    /// A Lamport counter: of two changes, the one with the higher number is the newer.
    #[serde(default)]
    pub seq: u64,
    /// Missing means the device that sent it.
    #[serde(default)]
    pub origin: Option<DeviceId>,
}

// Frames for the file stream. The receiver asks, the sender answers.

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRequest {
    pub offer: u64,
    pub index: u32,
    /// Resume from here. Zero for a fresh start.
    pub offset: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileResponse {
    pub ok: bool,
    #[serde(default)]
    pub error: Option<String>,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileTrailer {
    /// BLAKE3 of the whole file, not just the part that was sent.
    #[serde(with = "bytes_array")]
    pub blake3: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileAck {
    pub ok: bool,
}

// Pairing frames. These travel on the pairing ALPN only.

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairRequest {
    pub name: String,
    pub platform: Platform,
    /// HMAC over the channel binding with the secret from the QR code.
    #[serde(with = "bytes_array")]
    pub proof: [u8; 32],
    /// When the scanner is in a circle already and the device that shows the code is alone: the circle of the
    /// scanner, with the device that shows the code vouched for in it.
    #[serde(default)]
    pub invite: Option<Vec<Statement>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairAccept {
    pub name: String,
    pub platform: Platform,
    pub statements: Vec<Statement>,
    /// The device that showed the code took the circle of the invite. An older version leaves this out.
    #[serde(default)]
    pub adopted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairReject {
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum PairReply {
    Accept(PairAccept),
    Reject(PairReject),
}

// Pairing with a short code. First the two sides agree on a key from the code (SPAKE2), then each proves it got the same key.

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeHello {
    pub name: String,
    pub platform: Platform,
    #[serde(with = "serde_bytes")]
    pub spake: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeServerHello {
    pub name: String,
    pub platform: Platform,
    /// Only this device is in its circle, so it can take the circle of the scanner.
    pub alone: bool,
    #[serde(with = "serde_bytes")]
    pub spake: Vec<u8>,
    #[serde(with = "bytes_array")]
    pub confirm: [u8; 32],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum CodeReply {
    Hello(CodeServerHello),
    Reject(PairReject),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeFinish {
    #[serde(with = "bytes_array")]
    pub confirm: [u8; 32],
    #[serde(default)]
    pub invite: Option<Vec<Statement>>,
}

pub fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(128);
    ciborium::into_writer(value, &mut out).map_err(|e| Error::protocol(format!("encode: {e}")))?;
    Ok(out)
}

pub fn decode<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T> {
    ciborium::from_reader(bytes).map_err(|e| Error::protocol(format!("decode: {e}")))
}

/// Decodes a control message, tolerating kinds this version has never heard of.
/// Well-formed CBOR that is not a known message becomes `Msg::Unknown`.
pub fn decode_msg(bytes: &[u8]) -> Result<Msg> {
    match ciborium::from_reader::<Msg, _>(bytes) {
        Ok(msg) => Ok(msg),
        Err(err) => match ciborium::from_reader::<ciborium::Value, _>(bytes) {
            Ok(_) => {
                tracing::debug!("skipping unknown message: {err}");
                Ok(Msg::Unknown)
            }
            Err(_) => Err(Error::protocol(format!("malformed frame: {err}"))),
        },
    }
}

pub async fn write_frame<W: AsyncWrite + Unpin>(writer: &mut W, payload: &[u8]) -> Result<()> {
    let len = u32::try_from(payload.len()).map_err(|_| Error::protocol("frame too large"))?;
    // One write, so a frame is never split across two packets for no reason.
    let mut buf = Vec::with_capacity(4 + payload.len());
    buf.extend_from_slice(&len.to_be_bytes());
    buf.extend_from_slice(payload);
    writer.write_all(&buf).await?;
    Ok(())
}

/// Reads one frame. `Ok(None)` means the peer closed the stream cleanly between frames.
pub async fn read_frame<R: AsyncRead + Unpin>(reader: &mut R, max: usize) -> Result<Option<Vec<u8>>> {
    let mut len_bytes = [0u8; 4];
    match reader.read_exact(&mut len_bytes).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let len = u32::from_be_bytes(len_bytes) as usize;
    if len > max {
        return Err(Error::protocol(format!("frame of {len} bytes exceeds the limit of {max}")));
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload).await?;
    Ok(Some(payload))
}

pub async fn send<W: AsyncWrite + Unpin, T: Serialize>(writer: &mut W, value: &T) -> Result<()> {
    write_frame(writer, &encode(value)?).await
}

pub async fn recv<R: AsyncRead + Unpin, T: for<'de> Deserialize<'de>>(
    reader: &mut R,
    max: usize,
) -> Result<T> {
    let frame = read_frame(reader, max)
        .await?
        .ok_or_else(|| Error::protocol("stream closed before a message arrived"))?;
    decode(&frame)
}

/// Convenience so callers do not need to know about `serde_bytes`.
pub fn bytes(data: Vec<u8>) -> ByteBuf {
    ByteBuf::from(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_introduction_from_a_device_that_does_not_say_who_is_connected_still_reads() {
        #[derive(Serialize)]
        struct Old {
            id: DeviceId,
            addrs: Vec<String>,
        }
        let id = DeviceId::from_public_key(&[7; 32]);
        let bytes = encode(&Old { id, addrs: vec!["192.168.1.2:47820".into()] }).unwrap();
        let read: PeerAddrs = decode(&bytes).unwrap();
        assert_eq!(read.id, id);
        assert!(!read.connected);
    }

    #[test]
    fn only_what_differs_from_what_is_known_is_news() {
        let known = Status { dnd: Some(true), free_storage: Some(7), ..Default::default() };
        // The same said again is nothing, and a field that is not mentioned is not touched.
        assert!(known.changes(&Status { dnd: Some(true), ..Default::default() }).is_empty());
        assert!(known.changes(&Status::default()).is_empty());
        let news = known.changes(&Status { dnd: Some(true), free_storage: Some(8), muted: Some(false), ..Default::default() });
        assert_eq!(news, Status { free_storage: Some(8), muted: Some(false), ..Default::default() });
    }

    #[test]
    fn a_disk_that_cannot_be_read_stays_unknown_in_the_status_of_the_device_itself() {
        // The device keeps "unknown" as it is, so the status it tells a new connection says it too.
        let mut mine = Status::default();
        mine.merge(&Status { free_storage: Some(5_000_000_000), ..Default::default() });
        mine.merge(&Status { free_storage: Some(FREE_STORAGE_UNKNOWN), ..Default::default() });
        assert_eq!(mine.free_storage, Some(FREE_STORAGE_UNKNOWN));
        mine.merge(&Status { free_storage: Some(7), ..Default::default() });
        assert_eq!(mine.free_storage, Some(7));
    }

    #[test]
    fn the_watch_of_a_phone_stays_known_until_the_phone_says_otherwise() {
        let mut known = Status::default();
        let paired = WatchStatus { paired: true, online: true, level: Some(80), ..Default::default() };
        known.merge(&Status { watch: Some(paired), ..Default::default() });
        known.merge(&Status { dnd: Some(true), ..Default::default() });
        assert_eq!(known.watch.as_ref().and_then(|w| w.level), Some(80));
        known.merge(&Status { watch: Some(WatchStatus::default()), ..Default::default() });
        assert_eq!(known.watch.as_ref().map(|w| w.paired), Some(false));
    }

    #[test]
    fn the_mouse_of_a_watch_can_be_asked_for_on_a_table_and_stopped_and_an_older_phone_still_understands() {
        assert!(matches!(
            decode_msg(&encode(&Msg::StartWatchMouse { table: true }).unwrap()).unwrap(),
            Msg::StartWatchMouse { table: true }
        ));
        assert!(matches!(decode_msg(&encode(&Msg::StopWatchMouse {}).unwrap()).unwrap(), Msg::StopWatchMouse {}));
        // What a computer of 0.3.3 sent: no table, which is the mouse in the air.
        #[derive(Serialize)]
        enum Before {
            StartWatchMouse {},
        }
        let old = decode_msg(&encode(&Before::StartWatchMouse {}).unwrap()).unwrap();
        assert!(matches!(old, Msg::StartWatchMouse { table: false }));
        let status = WatchStatus { paired: true, mouse: Some(WatchMouse { target: "mac".into(), table: true }), ..Default::default() };
        let back: WatchStatus = ciborium::from_reader(encode(&status).unwrap().as_slice()).unwrap();
        assert_eq!(back.mouse, status.mouse);
    }

    #[test]
    fn a_backup_part_keeps_its_settings_whole() {
        let settings = r#"{"name":"Xperia","platform":"android","settings":{"theme_mode":"DARK"}}"#.to_string();
        let back = decode_msg(&encode(&Msg::BackupPart { id: 7, settings: settings.clone() }).unwrap()).unwrap();
        assert!(matches!(back, Msg::BackupPart { id: 7, settings: s } if s == settings));
        assert!(matches!(decode_msg(&encode(&Msg::BackupAsk { id: 7 }).unwrap()).unwrap(), Msg::BackupAsk { id: 7 }));
    }

    #[test]
    fn a_phone_older_than_the_watch_settings_reads_as_unknown_and_a_change_keeps_what_it_leaves_out() {
        // What a 0.3.0 phone sends: no settings, which a computer must not show as all off.
        #[derive(Serialize)]
        struct Before {
            paired: bool,
            online: bool,
            level: Option<u8>,
        }
        let bytes = encode(&Before { paired: true, online: true, level: Some(70) }).unwrap();
        let old: WatchStatus = ciborium::from_reader(bytes.as_slice()).unwrap();
        assert_eq!(old.settings, None);
        assert!(!old.sleeping);
        let msg = Msg::SetWatchSettings { change: WatchSettingsChange { heart_all_day: Some(false), ..Default::default() } };
        match decode_msg(&encode(&msg).unwrap()).unwrap() {
            Msg::SetWatchSettings { change } => {
                assert_eq!(change.heart_all_day, Some(false));
                assert_eq!(change.mouse, None);
                assert_eq!(change.step_goal, None);
            }
            other => panic!("wrong message: {other:?}"),
        }
    }

    #[test]
    fn messages_round_trip() {
        let msg = Msg::Clipboard(ClipboardMsg { id: 7, ts: 99, text: "hi".into(), is_url: false });
        let bytes = encode(&msg).unwrap();
        match decode_msg(&bytes).unwrap() {
            Msg::Clipboard(c) => assert_eq!(c.text, "hi"),
            other => panic!("wrong message: {other:?}"),
        }
    }

    #[test]
    fn microphone_requests_round_trip() {
        for on in [true, false] {
            let ask = encode(&Msg::MicRequest { on }).unwrap();
            match decode_msg(&ask).unwrap() {
                Msg::MicRequest { on: read } => assert_eq!(read, on),
                other => panic!("wrong message: {other:?}"),
            }
        }
        assert_eq!(MIC_STREAM, 10, "the apps have this number written in, and a phone's own sound is 9");
    }

    #[test]
    fn bluetooth_speaker_messages_round_trip() {
        let ask = encode(&Msg::BtSpeaker { on: true, name: "Pixel".into() }).unwrap();
        match decode_msg(&ask).unwrap() {
            Msg::BtSpeaker { on, name } => assert_eq!((on, name.as_str()), (true, "Pixel")),
            other => panic!("wrong message: {other:?}"),
        }
        let answer = encode(&Msg::BtSpeakerState { on: false, error: "not paired".into() }).unwrap();
        match decode_msg(&answer).unwrap() {
            Msg::BtSpeakerState { on, error } => assert_eq!((on, error.as_str()), (false, "not paired")),
            other => panic!("wrong message: {other:?}"),
        }
    }

    #[test]
    fn a_status_from_before_muted_existed_still_reads() {
        // The map an older device sends: no `muted` in it at all.
        let old = ciborium::Value::Map(vec![(ciborium::Value::Text("hotspot".into()), ciborium::Value::Bool(true))]);
        let mut bytes = Vec::new();
        ciborium::into_writer(&old, &mut bytes).unwrap();
        let status: Status = decode(&bytes).unwrap();
        assert_eq!(status.hotspot, Some(true));
        assert_eq!(status.muted, None);
    }

    #[test]
    fn capture_messages_round_trip() {
        let ask = encode(&Msg::CaptureRequest(CaptureRequest { id: 9, kind: CaptureKind::Document })).unwrap();
        match decode_msg(&ask).unwrap() {
            Msg::CaptureRequest(r) => assert_eq!((r.id, r.kind), (9, CaptureKind::Document)),
            other => panic!("wrong message: {other:?}"),
        }
        let stop = encode(&Msg::CaptureCancel(CaptureCancel { id: 9, why: CaptureWhy::Refused })).unwrap();
        match decode_msg(&stop).unwrap() {
            Msg::CaptureCancel(c) => assert_eq!((c.id, c.why), (9, CaptureWhy::Refused)),
            other => panic!("wrong message: {other:?}"),
        }
    }

    #[test]
    fn a_capture_kind_from_the_future_is_other_and_a_cancel_without_a_reason_is_a_plain_cancel() {
        let ask = ciborium::Value::Map(vec![(
            ciborium::Value::Text("CaptureRequest".into()),
            ciborium::Value::Map(vec![
                (ciborium::Value::Text("id".into()), ciborium::Value::Integer(4.into())),
                (ciborium::Value::Text("kind".into()), ciborium::Value::Text("hologram".into())),
            ]),
        )]);
        let mut bytes = Vec::new();
        ciborium::into_writer(&ask, &mut bytes).unwrap();
        match decode_msg(&bytes).unwrap() {
            Msg::CaptureRequest(r) => assert_eq!((r.id, r.kind), (4, CaptureKind::Other)),
            other => panic!("wrong message: {other:?}"),
        }

        let stop = ciborium::Value::Map(vec![(
            ciborium::Value::Text("CaptureCancel".into()),
            ciborium::Value::Map(vec![(ciborium::Value::Text("id".into()), ciborium::Value::Integer(4.into()))]),
        )]);
        let mut bytes = Vec::new();
        ciborium::into_writer(&stop, &mut bytes).unwrap();
        match decode_msg(&bytes).unwrap() {
            Msg::CaptureCancel(c) => assert_eq!((c.id, c.why), (4, CaptureWhy::Cancelled)),
            other => panic!("wrong message: {other:?}"),
        }
    }

    #[test]
    fn the_answer_to_a_capture_keeps_its_request_id_and_old_origins_still_read() {
        // Files dropped on the edge survive the trip, and an older version reads the origin as Other.
        let dropped = ShareOffer { id: 2, origin: ShareOrigin::Drag, items: vec![], folders: vec![], requested_by: None };
        assert_eq!(decode::<ShareOffer>(&encode(&dropped).unwrap()).unwrap().origin, ShareOrigin::Drag);
        let offer = ShareOffer { id: 1, origin: ShareOrigin::Capture(77), items: vec![], folders: vec![], requested_by: None };
        let back: ShareOffer = decode(&encode(&offer).unwrap()).unwrap();
        assert_eq!(back.origin, ShareOrigin::Capture(77));

        // An origin a newer version invented as a plain name is read as `Other`.
        let future = ciborium::Value::Text("hologram".into());
        let mut bytes = Vec::new();
        ciborium::into_writer(&future, &mut bytes).unwrap();
        assert_eq!(decode::<ShareOrigin>(&bytes).unwrap(), ShareOrigin::Other);
        let old = ciborium::Value::Text("photo".into());
        let mut bytes = Vec::new();
        ciborium::into_writer(&old, &mut bytes).unwrap();
        assert_eq!(decode::<ShareOrigin>(&bytes).unwrap(), ShareOrigin::Photo);
    }

    #[test]
    fn a_version_without_capture_origins_skips_the_offer_instead_of_breaking() {
        // How `ShareOrigin` looked before `Capture` existed.
        #[derive(Debug, Deserialize)]
        #[serde(rename_all = "snake_case")]
        #[allow(dead_code)]
        enum OldOrigin {
            Files,
            #[serde(other)]
            Other,
        }
        #[derive(Debug, Deserialize)]
        #[allow(dead_code)]
        enum OldMsg {
            ShareOffer { id: u64, origin: OldOrigin },
            Ping { nonce: u64 },
        }
        let bytes = encode(&Msg::ShareOffer(ShareOffer { id: 1, origin: ShareOrigin::Capture(5), items: vec![], folders: vec![], requested_by: None })).unwrap();
        // The old reader cannot make sense of it, and that is fine: `decode_msg` falls back to
        // `Msg::Unknown` when the bytes are well formed CBOR, so the offer is skipped and the
        // connection carries on.
        assert!(ciborium::from_reader::<OldMsg, _>(bytes.as_slice()).is_err());
        assert!(ciborium::from_reader::<ciborium::Value, _>(bytes.as_slice()).is_ok());
    }

    #[test]
    fn muted_is_taken_over_and_the_rest_is_kept() {
        let mut mine = Status { hotspot: Some(true), ..Default::default() };
        mine.merge(&Status { muted: Some(true), ..Default::default() });
        assert_eq!((mine.hotspot, mine.muted), (Some(true), Some(true)));
        // Unmuting is news too: a `false` replaces the `true`.
        mine.merge(&Status { muted: Some(false), ..Default::default() });
        assert_eq!(mine.muted, Some(false));
        // A change about something else leaves it alone.
        mine.merge(&Status { dnd: Some(true), ..Default::default() });
        assert_eq!(mine.muted, Some(false));
    }

    #[test]
    fn the_name_of_a_hotspot_survives_the_trip_and_an_old_app_skips_it() {
        let name = Msg::Hotspot(HotspotMsg::Name { ssid: "Pixel van Mark".into() });
        match decode_msg(&encode(&name).unwrap()).unwrap() {
            Msg::Hotspot(HotspotMsg::Name { ssid }) => assert_eq!(ssid, "Pixel van Mark"),
            other => panic!("wrong message: {other:?}"),
        }
        // An app from before this message has no such variant: the same bytes with a name it does not know are skipped, not fatal.
        let future = ciborium::Value::Map(vec![(
            ciborium::Value::Text("Hotspot".into()),
            ciborium::Value::Map(vec![(
                ciborium::Value::Text("Teleport".into()),
                ciborium::Value::Map(vec![(ciborium::Value::Text("ssid".into()), ciborium::Value::Text("x".into()))]),
            )]),
        )]);
        let mut bytes = Vec::new();
        ciborium::into_writer(&future, &mut bytes).unwrap();
        assert!(matches!(decode_msg(&bytes).unwrap(), Msg::Unknown));
    }

    #[test]
    fn unknown_message_kinds_are_skipped_not_fatal() {
        // A future message this version knows nothing about.
        let future = ciborium::Value::Map(vec![(
            ciborium::Value::Text("teleport".into()),
            ciborium::Value::Map(vec![(ciborium::Value::Text("x".into()), ciborium::Value::Integer(1.into()))]),
        )]);
        let mut bytes = Vec::new();
        ciborium::into_writer(&future, &mut bytes).unwrap();
        assert!(matches!(decode_msg(&bytes).unwrap(), Msg::Unknown));
    }

    #[test]
    fn a_call_from_an_old_phone_is_not_muted_and_a_new_one_says_so() {
        #[derive(Serialize)]
        struct OldCall {
            id: String,
            state: CallState,
            incoming: bool,
            ts: u64,
        }
        let old = OldCall { id: "1".into(), state: CallState::Active, incoming: true, ts: 5 };
        let mut bytes = Vec::new();
        ciborium::into_writer(&old, &mut bytes).unwrap();
        assert!(!decode::<CallMsg>(&bytes).unwrap().muted);

        let new = CallMsg { id: "1".into(), state: CallState::Active, incoming: true, number: None, name: None, ts: 5, muted: true };
        let mut bytes = Vec::new();
        ciborium::into_writer(&new, &mut bytes).unwrap();
        assert!(decode::<CallMsg>(&bytes).unwrap().muted);
    }

    #[test]
    fn moving_the_sound_of_a_call_from_an_older_mac_is_skipped() {
        // 0.2.76 to 0.2.83 and 0.2.90 to 0.2.93 had buttons like these, which never sent a microphone. A phone that has been updated
        // before the Mac still hears them, and Universal Call must not start from them.
        for sent in ["MoveToThisDevice", "MoveBack", "MoveToMac"] {
            let value = ciborium::Value::Map(vec![(
                ciborium::Value::Text("CallAction".into()),
                ciborium::Value::Map(vec![
                    (ciborium::Value::Text("id".into()), ciborium::Value::Text("1".into())),
                    (ciborium::Value::Text("action".into()), ciborium::Value::Text(sent.into())),
                ]),
            )]);
            let mut bytes = Vec::new();
            ciborium::into_writer(&value, &mut bytes).unwrap();
            assert!(matches!(decode_msg(&bytes).unwrap(), Msg::Unknown), "{sent}");
        }
    }

    #[test]
    fn universal_call_is_understood() {
        assert_eq!((UNIVERSAL_CALL_VOICE_STREAM, UNIVERSAL_CALL_MIC_STREAM), (20, 21), "the apps have these numbers written in");
        for action in [CallActionKind::UniversalCallStart, CallActionKind::UniversalCallStop] {
            let sent = Msg::CallAction(CallAction { id: "1".into(), action: action.clone() });
            match decode_msg(&encode(&sent).unwrap()).unwrap() {
                Msg::CallAction(a) => assert_eq!(a, CallAction { id: "1".into(), action }),
                other => panic!("expected a call action, got {other:?}"),
            }
        }
    }

    #[test]
    fn a_stop_of_call_sound_without_a_reason_still_reads() {
        // Phones before Universal Call send the stop without a reason.
        let value = ciborium::Value::Map(vec![(
            ciborium::Value::Text("CallAudioStop".into()),
            ciborium::Value::Map(vec![(ciborium::Value::Text("stream".into()), ciborium::Value::Integer(20.into()))]),
        )]);
        let mut bytes = Vec::new();
        ciborium::into_writer(&value, &mut bytes).unwrap();
        assert!(matches!(decode_msg(&bytes).unwrap(), Msg::CallAudioStop { stream: 20, reason: None }));
        let sent = Msg::CallAudioStop { stream: 20, reason: Some("shizuku".into()) };
        assert!(matches!(decode_msg(&encode(&sent).unwrap()).unwrap(), Msg::CallAudioStop { stream: 20, reason: Some(r) } if r == "shizuku"));
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let value = ciborium::Value::Map(vec![(
            ciborium::Value::Text("Ping".into()),
            ciborium::Value::Map(vec![
                (ciborium::Value::Text("nonce".into()), ciborium::Value::Integer(5.into())),
                (ciborium::Value::Text("added_later".into()), ciborium::Value::Bool(true)),
            ]),
        )]);
        let mut bytes = Vec::new();
        ciborium::into_writer(&value, &mut bytes).unwrap();
        assert!(matches!(decode_msg(&bytes).unwrap(), Msg::Ping { nonce: 5 }));
    }

    #[test]
    fn status_merges_only_what_changed() {
        let mut known = Status {
            battery: Some(Battery { level: 80, charging: false, power_save: false }),
            hotspot: Some(false),
            ..Default::default()
        };
        known.merge(&Status { hotspot: Some(true), ..Default::default() });
        assert_eq!(known.battery.unwrap().level, 80);
        assert_eq!(known.hotspot, Some(true));
    }

    #[test]
    fn features_travel_in_the_status_and_stay_when_something_else_changes() {
        let feature = Feature { id: "control".into(), ready: false, name: "Control".into(), why: "Accessibility is off".into(), page: Some("accessibility".into()) };
        let sent = Msg::Status(Status { features: Some(vec![feature.clone()]), ..Default::default() });
        let mut bytes = Vec::new();
        ciborium::into_writer(&sent, &mut bytes).unwrap();
        let Msg::Status(got) = decode_msg(&bytes).unwrap() else { panic!("not a status") };
        let mut known = Status::default();
        known.merge(&got);
        known.merge(&Status { muted: Some(true), ..Default::default() });
        assert_eq!(known.features, Some(vec![feature]));
    }

    #[test]
    fn a_focus_change_round_trips_and_a_bare_one_from_a_newer_app_still_reads() {
        let change = FocusChange { on: true, name: "Work".into(), seq: 4, origin: Some(DeviceId::from_bytes([7; 16])) };
        match decode_msg(&encode(&Msg::Focus(change.clone())).unwrap()).unwrap() {
            Msg::Focus(got) => assert_eq!(got, change),
            other => panic!("wrong message: {other:?}"),
        }
        // Only `on`, and a field this version does not know: the rest takes its default.
        let bare = ciborium::Value::Map(vec![(
            ciborium::Value::Text("Focus".into()),
            ciborium::Value::Map(vec![
                (ciborium::Value::Text("on".into()), ciborium::Value::Bool(false)),
                (ciborium::Value::Text("until".into()), ciborium::Value::Integer(9.into())),
            ]),
        )]);
        let mut bytes = Vec::new();
        ciborium::into_writer(&bare, &mut bytes).unwrap();
        match decode_msg(&bytes).unwrap() {
            Msg::Focus(got) => assert_eq!(got, FocusChange { on: false, name: String::new(), seq: 0, origin: None }),
            other => panic!("wrong message: {other:?}"),
        }
    }

    #[test]
    fn a_quiet_side_check_reads_on_old_and_new_devices() {
        match decode_msg(&encode(&Msg::SideListen { id: 5, quiet: true }).unwrap()).unwrap() {
            Msg::SideListen { id: 5, quiet: true } => {}
            other => panic!("wrong message: {other:?}"),
        }
        // From an older device, without the field: the audible one, as before.
        let old = ciborium::Value::Map(vec![(
            ciborium::Value::Text("SideListen".into()),
            ciborium::Value::Map(vec![(ciborium::Value::Text("id".into()), ciborium::Value::Integer(9.into()))]),
        )]);
        let mut bytes = Vec::new();
        ciborium::into_writer(&old, &mut bytes).unwrap();
        assert!(matches!(decode_msg(&bytes).unwrap(), Msg::SideListen { id: 9, quiet: false }));
        // And what an older device makes of the new one: the same message with a field it does not know, which it skips.
        #[derive(serde::Deserialize)]
        enum Old {
            SideListen { id: u64 },
        }
        let new = encode(&Msg::SideListen { id: 7, quiet: true }).unwrap();
        let Old::SideListen { id } = ciborium::from_reader(&new[..]).unwrap();
        assert_eq!(id, 7);
    }

    #[tokio::test]
    async fn frames_round_trip_over_a_pipe() {
        let (mut a, mut b) = tokio::io::duplex(1024);
        send(&mut a, &Msg::Ping { nonce: 3 }).await.unwrap();
        drop(a);
        let frame = read_frame(&mut b, MAX_SMALL_FRAME).await.unwrap().unwrap();
        assert!(matches!(decode_msg(&frame).unwrap(), Msg::Ping { nonce: 3 }));
        assert!(read_frame(&mut b, MAX_SMALL_FRAME).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn oversized_frames_are_refused() {
        let (mut a, mut b) = tokio::io::duplex(1024);
        write_frame(&mut a, &[0u8; 200]).await.unwrap();
        assert!(read_frame(&mut b, 100).await.is_err());
    }

    #[test]
    fn unlock_travels_and_its_offer_is_merged() {
        let bytes = encode(&Msg::Unlock {}).unwrap();
        assert!(matches!(decode_msg(&bytes).unwrap(), Msg::Unlock {}));
        let mut mine = Status { unlock: Some(false), locked: Some(true), ..Default::default() };
        mine.merge(&Status { unlock: Some(true), ..Default::default() });
        assert_eq!((mine.unlock, mine.locked), (Some(true), Some(true)));
    }

    #[test]
    fn lock_and_sound_mode_travel_and_their_state_is_merged() {
        assert!(matches!(decode_msg(&encode(&Msg::Lock {}).unwrap()).unwrap(), Msg::Lock {}));
        let bytes = encode(&Msg::SetSoundMode { mode: SoundMode::DoNotDisturb.wire() }).unwrap();
        assert!(matches!(decode_msg(&bytes).unwrap(), Msg::SetSoundMode { mode: 3 }));
        let mut mine = Status { sound: Some(0), lock: Some(false), sound_dnd: Some(true), ..Default::default() };
        mine.merge(&Status { sound: Some(1), lock: Some(true), ..Default::default() });
        assert_eq!((mine.sound, mine.lock, mine.sound_dnd), (Some(1), Some(true), Some(true)));
        // A kind from a newer app is not one of ours, and the status around it still reads.
        assert_eq!(SoundMode::from_wire(9), None);
        let newer = Status { sound: Some(9), ..Default::default() };
        let bytes = encode(&Msg::Status(newer.clone())).unwrap();
        assert!(matches!(decode_msg(&bytes).unwrap(), Msg::Status(got) if got == newer));
    }

    #[test]
    fn keep_awake_travels_and_its_state_is_merged() {
        let bytes = encode(&Msg::KeepAwake { on: true }).unwrap();
        assert!(matches!(decode_msg(&bytes).unwrap(), Msg::KeepAwake { on: true }));
        let mut mine = Status { awake: Some(false), muted: Some(true), ..Default::default() };
        mine.merge(&Status { awake: Some(true), ..Default::default() });
        assert_eq!((mine.awake, mine.muted), (Some(true), Some(true)));
    }

    #[test]
    fn a_ringing_report_travels_and_an_old_app_skips_it_without_stopping_its_own_ring() {
        let bytes = encode(&Msg::Ringing { on: true }).unwrap();
        assert!(matches!(decode_msg(&bytes).unwrap(), Msg::Ringing { on: true }));
        // How `Msg` looked before the report existed: the report must not read as a `Ring`, which would stop or start a sound.
        #[derive(Debug, Deserialize)]
        #[allow(dead_code)]
        enum OldMsg {
            Ring { on: bool },
            Ping { nonce: u64 },
        }
        assert!(ciborium::from_reader::<OldMsg, _>(bytes.as_slice()).is_err());
        assert!(ciborium::from_reader::<ciborium::Value, _>(bytes.as_slice()).is_ok());
    }
}
