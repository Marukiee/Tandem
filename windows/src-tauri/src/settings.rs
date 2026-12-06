//! The few choices that belong to this PC. They live in a small file next to the identity of the device.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::state::AppState;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Where received files go. Empty is Downloads itself.
    pub download_dir: String,
    /// The close button hides the window and leaves Tandem in the tray.
    pub close_to_tray: bool,
    /// A code in a text message from the phone goes straight to the clipboard.
    pub copy_codes: bool,
    /// Show the phone's notifications as Windows notifications.
    pub phone_notifications: bool,
    /// A notification when another device is almost empty or fully charged.
    pub battery_alerts: bool,
    /// What plays here pauses while the phone rings or is in a call, and plays again after.
    pub pause_during_calls: bool,
    /// The camera of a phone looked at here goes to OBS too, as `udp://127.0.0.1:<port>` (see `tsout` in the core).
    pub camera_to_obs: bool,
    /// "auto" follows Windows, otherwise "en" or "nl".
    pub language: String,
    /// The phone's trackpad and keyboard move the pointer and type on this PC. Off until the person turns it on,
    /// because Windows has no permission to ask for: this is the only door.
    pub remote_input: bool,
    /// Which devices may use the mouse and keyboard of this PC when the switch above is on. Not set: all of them (every device of the
    /// circle is trusted); set: only these.
    pub pointer_allowed: Option<Vec<String>>,
    /// The computer whose screen sits next to this one for a shared mouse and keyboard, and on which side (left, right, top, bottom).
    /// Only read once, to make the first arrangement (`layout`) of an earlier version.
    pub share_device: String,
    pub share_edge: String,
    /// The screens that sit next to this one, and where (see `arrange.rs`).
    pub layout: Vec<crate::arrange::Spot>,
    /// The last size each other computer said its screen has, so the arrangement is right again after a restart and while that
    /// computer is away (see `arrange.rs`). A device that leaves the circle takes its entry with it.
    pub screen_sizes: std::collections::HashMap<String, (i32, i32)>,
    /// Quick Share: this PC can be found by other devices on the network and send and receive with them. Off until it is turned on.
    pub quick_share: bool,
    /// AirPlay: an iPhone, iPad or Mac plays its sound on this computer. Off until it is turned on. The name is what the sender shows;
    /// empty is the name this computer has in Tandem.
    pub air_play: bool,
    pub air_play_name: String,
    /// Look for a newer Tandem now and then, and say so when there is one.
    pub auto_update: bool,
    /// The version whose banner the person sent away with Later.
    pub dismissed_update: String,
    /// What the phone plays shows in the media controls of Windows (by the volume, on the lock screen), and the media
    /// keys of the keyboard control it.
    pub system_media: bool,
    /// What plays on this computer shows on the phones, and they can press its buttons and turn its volume.
    pub share_media: bool,
    /// Play the sound of a phone here when it sends it.
    pub phone_sound: bool,
    /// A laptop with its lid closed keeps being used from other computers. Off: a pointer that was sent here goes back the moment
    /// the lid closes, and does not come over while it is closed.
    pub keep_when_lid_closed: bool,
    /// Keep awake: this computer does not sleep, so it can still be reached from another device (see `keepawake.rs`).
    pub keep_awake: bool,
    /// With Keep awake on, closing the lid does not put it to sleep either.
    pub keep_awake_lid: bool,
    /// A device that may always look and control unlocks this computer after a fingerprint there (see `unlock.rs`).
    pub unlock_from_afar: bool,
    /// Turn Tailscale on by itself when a device cannot be reached on this network and Tailscale would reach it.
    pub auto_tailscale: bool,
    /// Messages over Bluetooth with devices that cannot be reached on the network (clipboard, notifications), where this computer can.
    pub ble_messages: bool,
    /// Keep a list of what was copied (see `history.rs`), how many texts, and for how many days.
    pub clip_history: bool,
    pub clip_limit: u32,
    pub clip_days: u32,
    /// A screenshot taken here goes to the clipboards of the devices that share the clipboard (see `screenshots.rs`).
    pub send_screenshots: bool,
    /// Other devices may look at the screen of this computer (when each of them is allowed, see `host.rs`). Off: they are all turned away.
    pub screen_host: bool,
    /// How much sound of a phone waits before it plays: "low", "normal" or "smooth".
    pub sound_delay: String,
    /// Where the sound of a screen that is looked at from here plays: "there" (on that device) or "here".
    pub screen_sound: String,
    /// With "there": ask, when headphones are in, whether it should come here this time.
    pub screen_sound_ask: bool,
    /// The answers given with "Don't ask again", per device: "here" or "there". They go before the choice for all devices.
    pub screen_sound_devices: std::collections::HashMap<String, String>,
    /// The shared mouse: the pointer goes over to the screens that are arranged next to this one. Off keeps the arrangement.
    pub pointer_share: bool,
    /// "Send with Tandem" in the menus of the file manager (see `sendwith.rs`).
    pub file_manager_send: bool,
    /// The contacts of the phones in the search of the desktop (see `contactsearch.rs`).
    pub contacts_search: bool,
    /// The rest of Tandem in that search, a switch per kind (see `desktopsearch.rs`). Messages and the clipboard hold what people write
    /// and copy, which the overview would show to anyone at the keyboard: those two are off until the person turns them on.
    pub search_devices: bool,
    pub search_actions: bool,
    pub search_messages: bool,
    pub search_clipboard: bool,
    pub search_files: bool,
    pub search_settings: bool,
    /// The sound of the system that plays when another device looks for this computer. Empty is the one `find.rs` picks.
    pub ring_sound: String,
    /// Focus the same on every device. Not chosen yet: on where the desktop has a Do Not Disturb (see `focus::on`).
    pub focus_share: Option<bool>,
    /// Only follow the other devices, and keep the Do Not Disturb of this computer to itself.
    pub focus_follow_only: bool,
    /// Check by itself, with sweeps too high to hear, on which side the devices next to this screen stand (see `side.rs`).
    pub side_check: bool,
    /// How often, in minutes, the side of a device next to this screen is checked while it is there.
    pub side_check_minutes: u32,
    /// Which sweeps "Find by sound" plays: `quiet` (too high to hear, first choice) or `audible` (for a device whose microphone does not
    /// pick up the quiet ones).
    pub side_sound: String,
    /// Downloads, Documents and Desktop were offered once (see `engine::offer_usual_folders`).
    pub usual_folders_offered: bool,
    /// The tour of what Tandem can do (tour.js): the version last shown, what waits for later, what is not for this person, and when to
    /// remind of what waits (milliseconds since 1970, 0 for no reminder).
    pub tour_seen: u32,
    pub tour_later: Vec<String>,
    pub tour_skip: Vec<String>,
    pub tour_remind_at: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            download_dir: String::new(),
            close_to_tray: true,
            copy_codes: true,
            phone_notifications: true,
            battery_alerts: true,
            pause_during_calls: true,
            camera_to_obs: false,
            language: "auto".into(),
            remote_input: false,
            pointer_allowed: None,
            share_device: String::new(),
            share_edge: String::new(),
            layout: Vec::new(),
            screen_sizes: std::collections::HashMap::new(),
            quick_share: false,
            air_play: false,
            air_play_name: String::new(),
            system_media: true,
            share_media: true,
            phone_sound: true,
            keep_when_lid_closed: false,
            keep_awake: false,
            keep_awake_lid: true,
            unlock_from_afar: false,
            auto_tailscale: true,
            ble_messages: true,
            clip_history: true,
            clip_limit: 250,
            clip_days: 30,
            send_screenshots: true,
            screen_host: true,
            sound_delay: "normal".into(),
            screen_sound: "there".into(),
            screen_sound_ask: true,
            screen_sound_devices: Default::default(),
            pointer_share: true,
            file_manager_send: true,
            contacts_search: true,
            search_devices: true,
            search_actions: true,
            search_messages: false,
            search_clipboard: false,
            search_files: true,
            search_settings: true,
            auto_update: true,
            dismissed_update: String::new(),
            ring_sound: String::new(),
            focus_share: None,
            focus_follow_only: false,
            side_check: true,
            side_check_minutes: 2,
            usual_folders_offered: false,
            tour_seen: 0,
            tour_later: Vec::new(),
            tour_skip: Vec::new(),
            tour_remind_at: 0,
            side_sound: "quiet".into(),
        }
    }
}

fn file(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_data_dir().ok().map(|dir| dir.join("settings.json"))
}

pub fn load(app: &AppHandle) {
    let Some(path) = file(app) else { return };
    let Ok(text) = std::fs::read_to_string(path) else { return };
    if let Ok(mut settings) = serde_json::from_str::<Settings>(&text) {
        // An earlier version had one computer and one side; that is the arrangement it made.
        if settings.layout.is_empty() && !settings.share_device.is_empty() && !settings.share_edge.is_empty() {
            settings.layout.push(crate::arrange::Spot { device: settings.share_device.clone(), edge: settings.share_edge.clone(), offset: None });
        }
        *app.state::<AppState>().settings.lock().unwrap() = settings;
    }
}

pub fn save(app: &AppHandle) {
    let Some(path) = file(app) else { return };
    let settings = app.state::<AppState>().settings.lock().unwrap().clone();
    if let Some(dir) = path.parent() {
        let _ = tandem_winsys::ownonly::dir(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(&settings) {
        let _ = tandem_winsys::ownonly::write(&path, text.as_bytes());
    }
}

/// Changes the settings from inside the app (not from the window) and keeps them.
pub fn update(app: &AppHandle, change: impl FnOnce(&mut Settings)) {
    change(&mut app.state::<AppState>().settings.lock().unwrap());
    save(app);
}

/// Like [`update`], but only keeps the file when `change` says it changed something: for things that are checked often.
pub fn update_if(app: &AppHandle, change: impl FnOnce(&mut Settings) -> bool) {
    let changed = change(&mut app.state::<AppState>().settings.lock().unwrap());
    if changed {
        save(app);
    }
}

pub fn set_dismissed_update(app: &AppHandle, version: &str) {
    app.state::<AppState>().settings.lock().unwrap().dismissed_update = version.to_string();
    save(app);
}

/// Whether this device may use the mouse and keyboard of this PC: the switch is on and it was not left out of the list.
pub fn pointer_allowed(app: &AppHandle, device: &str) -> bool {
    let settings = get(app);
    settings.remote_input && settings.pointer_allowed.as_ref().is_none_or(|list| list.iter().any(|d| d == device))
}

pub fn get(app: &AppHandle) -> Settings {
    app.state::<AppState>().settings.lock().unwrap().clone()
}

/// Where a file that arrives is put: Downloads itself unless the person chose a folder, where people look for a download, not in a
/// folder of Tandem's own.
pub fn download_dir(app: &AppHandle) -> PathBuf {
    let downloads = app.path().download_dir().unwrap_or_else(|_| PathBuf::from("."));
    let chosen = get(app).download_dir;
    // The folder of Tandem's own that earlier versions used, kept in the settings by a few: that was no choice of the person.
    if !chosen.trim().is_empty() && PathBuf::from(&chosen) != downloads.join("Tandem") {
        return PathBuf::from(chosen);
    }
    downloads
}
