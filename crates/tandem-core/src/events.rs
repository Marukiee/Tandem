//! What the core tells the app. The app subscribes once and reacts.

use crate::ids::DeviceId;
use crate::proto::{
    CallAction, CallMsg, CaptureKind, CaptureWhy, HotspotMsg, InputMsg, MediaAction, MediaPlayer, NotificationAction, NotificationMsg, ShareOffer,
};

#[derive(Clone, Debug)]
pub struct TransferProgress {
    pub offer: u64,
    pub index: u32,
    pub peer: DeviceId,
    pub incoming: bool,
    pub name: String,
    pub done: u64,
    pub total: u64,
}

#[derive(Clone, Debug)]
pub struct TransferDone {
    pub offer: u64,
    pub index: u32,
    pub peer: DeviceId,
    pub incoming: bool,
    pub name: String,
    pub size: u64,
    /// Where an incoming file ended up. `None` for outgoing files and failures.
    pub location: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Event {
    /// Devices, their online state or their status changed. Ask for the list again.
    DevicesChanged,
    /// The nights and workouts on this device changed (see `health`).
    HealthChanged,
    /// The queue (P3) moved an offer without a file event: it went out to a device that came back, or went back in the queue because
    /// the connection dropped before anything was pulled. Read `transfers()` again.
    TransfersChanged,
    Connected { id: DeviceId },
    Disconnected { id: DeviceId },
    /// A device cannot be reached on any address of the local network, it is known by a Tailscale address, and this device has no
    /// Tailscale address of its own: the app may turn Tailscale on (if the person allowed that) so the device can be reached from elsewhere.
    TailscaleNeeded { id: DeviceId },
    /// A device joined the circle through pairing on this device.
    Paired { id: DeviceId },
    CircleChanged,
    /// Another device removed this one. It can no longer connect until it starts over
    /// with a new identity.
    RemovedFromCircle,
    /// Another device of the circle gave this device a name (R-I33): it is its own now. The app keeps it where it keeps the name.
    SelfRenamed { name: String },

    Clipboard { from: DeviceId, text: String, is_url: bool },
    ShareOffered { from: DeviceId, offer: ShareOffer },
    ShareText { from: DeviceId, text: String, is_url: bool, open: bool },
    Progress(TransferProgress),
    Finished(TransferDone),

    Notification { from: DeviceId, notification: NotificationMsg },
    NotificationRemoved { from: DeviceId, key: String },
    NotificationAction { from: DeviceId, action: NotificationAction },
    AppIcon { from: DeviceId, app_id: String, png: Vec<u8> },
    Call { from: DeviceId, call: CallMsg },
    CallAction { from: DeviceId, action: CallAction },
    /// Audio routing of a call to this Mac or back to the phone.
    Dial { from: DeviceId, number: String },
    /// Another device is nearly empty (not charging, at or below `battery_alert::LOW`) or full on the charger.
    BatteryAlert { from: DeviceId, level: u8, full: bool },
    Ring { from: DeviceId, on: bool },
    /// Another device asks this phone to make its watch ring, or stop.
    RingWatch { from: DeviceId, on: bool },
    /// Another device asks this phone for the heart rate of its watch now, or no longer (see `Msg::WatchHeartLive`).
    WatchHeartLive { from: DeviceId, on: bool },
    /// The heart rate of the watch of the phone `from` now, which this device asked for. 0: none.
    WatchHeartNow { from: DeviceId, bpm: u8 },
    /// Another device asks this phone to call its watch this; empty is the plain name again.
    RenameWatch { from: DeviceId, name: String },
    /// Another device asks this phone to unpair its watch.
    UnpairWatch { from: DeviceId },
    /// Another device asks this phone to change what is set for its watch.
    SetWatchSettings { from: DeviceId, change: crate::proto::WatchSettingsChange },
    /// A computer asks this phone to open the mouse on its watch for it, on a table when `table`.
    StartWatchMouse { from: DeviceId, table: bool },
    /// A computer asks this phone to close the mouse on its watch.
    StopWatchMouse { from: DeviceId },
    /// Another device asks this computer to keep itself awake, or to let it sleep again.
    KeepAwake { from: DeviceId, on: bool },
    /// Another device asks this computer to unlock its screen; the app checks that it offers this and that the device may.
    Unlock { from: DeviceId },
    /// Another device asks this device to lock its screen.
    Lock { from: DeviceId },
    /// A device did not do what this one asked: it does not allow it (P6). `reason` is one of `trust::REASONS`.
    Refused { from: DeviceId, permission: crate::trust::Permission, reason: String },
    /// Another device asks this phone to switch how it sounds.
    SoundMode { from: DeviceId, mode: crate::proto::SoundMode },
    /// Another device is about to play tones to find out on which side of it this one stands: record and answer with `side_heard`.
    /// `quiet` when it checks by itself, without the person asking.
    SideListen { from: DeviceId, id: u64, quiet: bool },
    SideReady { from: DeviceId, id: u64 },
    SideHeard { from: DeviceId, id: u64, left: f32, right: f32, heard: bool },
    SideMoved { from: DeviceId },
    OpenSettings { from: DeviceId, page: String },
    BackupAsked { from: DeviceId, id: u64 },
    BackupPart { from: DeviceId, id: u64, settings: String },
    SoundRequested { from: DeviceId, on: bool },
    MicRequested { from: DeviceId, on: bool },
    BtSpeakerRequested { from: DeviceId, on: bool, name: String },
    BtSpeakerState { from: DeviceId, on: bool, error: String },
    Input { from: DeviceId, input: InputMsg },
    Hotspot { from: DeviceId, hotspot: HotspotMsg },
    /// The other device wants a picture. Open the camera, then answer with a file share whose origin is
    /// `ShareOrigin::Capture(id)`, or with `cancel_capture`.
    CaptureRequested { from: DeviceId, id: u64, kind: CaptureKind },
    CaptureCancelled { from: DeviceId, id: u64, why: CaptureWhy },
    MediaPlayers { from: DeviceId, players: Vec<MediaPlayer> },
    MediaArt { from: DeviceId, key: u64, jpeg: Vec<u8> },
    MediaCommand { from: DeviceId, player: String, action: MediaAction, position_ms: Option<u64> },
    AudioStart { from: DeviceId, stream: u8, sample_rate: u32, channels: u8 },
    AudioStop { from: DeviceId, stream: u8 },
    /// Universal Call: the sound of a call starts (see `Msg::CallAudioStart`).
    CallAudioStart { from: DeviceId, stream: u8, sample_rate: u32 },
    /// Universal Call: the sound of a call stops, with why when it ended early (see `Msg::CallAudioStop`).
    CallAudioStop { from: DeviceId, stream: u8, reason: Option<String> },
    /// Universal Call: 16 bit signed mono samples of a call.
    CallAudioData { from: DeviceId, stream: u8, seq: u32, data: Box<[u8]> },

    /// Another device asks for the screen or the camera of this one. Same news as `MediaHost::on_request`; the
    /// callback is the one to act on, this is for whatever else wants to know.
    MediaRequested { from: DeviceId, request: crate::live::MediaRequest, pre_approved: bool },
    MediaStarted { peer: DeviceId, session: u64, kind: crate::live::MediaKind, role: crate::live::MediaRole },
    MediaEnded {
        peer: DeviceId,
        session: u64,
        kind: crate::live::MediaKind,
        role: crate::live::MediaRole,
        reason: crate::live::MediaEnd,
    },
    /// The bitrate the encoder of a host session should move to.
    MediaBitrate { peer: DeviceId, session: u64, bits_per_second: u32 },
    /// The link of a session that this device looks at got poor (frames are lost, or a packet takes long), or is good again.
    MediaQuality { peer: DeviceId, session: u64, poor: bool },
    /// The other device is ready to show its screen or camera and asks this one to look (`Engine::media_offer`). Answer
    /// with `media_request` if the person wants to see it.
    MediaOffered { from: DeviceId, kind: crate::live::MediaKind, facing: crate::live::MediaFacing, extend: bool },
    /// The pointer goes over or comes back (see `pointer_share`).
    PointerShare { from: DeviceId, msg: crate::pointer_share::PointerShareMsg },
    /// The device that this one asked to ring plays its sound now, or stopped.
    Ringing { from: DeviceId, on: bool },
    /// About the Wi-Fi of the other device: which network it is on, a question for its password, or the answer (see `wifi`).
    Wifi { from: DeviceId, msg: crate::wifi::WifiMsg },
    /// Messages: on a phone a question of a computer to answer, on a computer an answer or a change (see `sms`).
    Sms { from: DeviceId, msg: crate::sms::SmsMsg },
    /// A Focus was turned on or off on `origin` and this device follows: turn its own on or off (see `focus`). `from` passed it on.
    Focus { from: DeviceId, origin: DeviceId, on: bool, name: String },
}
