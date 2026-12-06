//! This computer as an AirPlay speaker: an iPhone, iPad or Mac plays its sound here. Off until the person turns it on in Settings,
//! because while it is on this computer shows up in the AirPlay menu of everyone on the same network.
//!
//! The protocol is in the core. This is the part that plays the sound and shows it: one speaker for the sender that plays now, what
//! it plays, and the Stop button.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tandem_core::airplay::service::{AirPlay, Options, Sink, Track, SAMPLE_RATE};
use tauri::{AppHandle, Emitter, Manager};

use crate::sound::{Delay, Speaker};
use crate::{settings, state::AppState};

/// Steady and close to live: the sound is paced by the core already, so there is little to smooth out here.
const DELAY: Delay = Delay::LOW;
const NAME_LENGTH: usize = 60;

/// The service, and the name it was started with.
static SERVICE: Mutex<Option<AirPlay>> = Mutex::new(None);
/// What the last start was asked for: the name, or nothing when it is off. Equal to what is wanted: nothing to do.
static WANTED: Mutex<Option<String>> = Mutex::new(None);
/// Goes up with every start, so a start that finishes after it was replaced or switched off stops itself.
static GENERATION: AtomicU64 = AtomicU64::new(0);
static NOW: Mutex<Now> = Mutex::new(Now::new());
static PROBLEM: Mutex<Option<String>> = Mutex::new(None);
static SPEAKER: Mutex<Option<Speaker>> = Mutex::new(None);

/// What plays now, as far as the sender says.
#[derive(Debug, PartialEq, Eq)]
struct Now {
    session: Option<u64>,
    sender: String,
    track: Track,
    /// A track that arrived before its session started.
    early: Option<(u64, Track)>,
}

impl Now {
    const fn new() -> Now {
        Now { session: None, sender: String::new(), track: Track { title: String::new(), artist: String::new(), album: String::new() }, early: None }
    }

    /// A new sender replaces the one before it: the core allows one, so this only happens when it ended without saying so.
    fn started(&mut self, session: u64, sender: String) {
        self.track = match self.early.take() {
            Some((early, track)) if early == session => track,
            _ => Track::default(),
        };
        self.session = Some(session);
        self.sender = sender;
    }

    fn track(&mut self, session: u64, track: Track) {
        if self.session == Some(session) {
            self.track = track;
        } else {
            self.early = Some((session, track));
        }
    }

    /// Whether this was the session that plays: the speaker stops only then.
    fn ended(&mut self, session: u64) -> bool {
        if self.early.as_ref().is_some_and(|(early, _)| *early == session) {
            self.early = None;
        }
        if self.session != Some(session) {
            return false;
        }
        *self = Now::new();
        true
    }

    fn view(&self) -> Value {
        match self.session {
            Some(session) => json!({ "session": session, "sender": self.sender, "title": self.track.title, "artist": self.track.artist }),
            None => Value::Null,
        }
    }
}

/// What the person typed, as a name: no control characters, no spaces round it, at most 60 characters. Empty means this computer's
/// name in Tandem.
pub fn clean_name(raw: &str) -> String {
    let clean: String = raw.chars().filter(|c| !c.is_control()).take(NAME_LENGTH).collect();
    clean.trim().to_string()
}

fn chosen_name(setting: &str, own: &str) -> String {
    let name = clean_name(setting);
    if name.is_empty() { clean_name(own) } else { name }
}

fn snapshot(app: &AppHandle) -> Value {
    let s = settings::get(app);
    json!({
        "enabled": s.air_play,
        "playing": NOW.lock().unwrap().view(),
        "problem": *PROBLEM.lock().unwrap(),
    })
}

fn refresh(app: &AppHandle) {
    let _ = app.emit("airplay", snapshot(app));
}

// ---- What the service says ----------------------------------------------------------------------------------------------------

struct Hears {
    app: AppHandle,
}

impl Sink for Hears {
    fn started(&self, session: u64, sender: String) {
        // The old speaker goes first, so its stream is closed before the new one opens.
        *SPEAKER.lock().unwrap() = None;
        NOW.lock().unwrap().started(session, sender);
        *SPEAKER.lock().unwrap() = Some(Speaker::open(SAMPLE_RATE, DELAY));
        refresh(&self.app);
    }

    fn audio(&self, session: u64, _seq: u32, pcm: Vec<u8>) {
        if NOW.lock().unwrap().session != Some(session) {
            return;
        }
        if let Some(speaker) = SPEAKER.lock().unwrap().as_ref() {
            speaker.push(&pcm);
        }
    }

    fn flushed(&self, session: u64) {
        if NOW.lock().unwrap().session != Some(session) {
            return;
        }
        if let Some(speaker) = SPEAKER.lock().unwrap().as_ref() {
            speaker.clear();
        }
    }

    fn track(&self, session: u64, track: Track) {
        NOW.lock().unwrap().track(session, track);
        refresh(&self.app);
    }

    fn ended(&self, session: u64) {
        if NOW.lock().unwrap().ended(session) {
            *SPEAKER.lock().unwrap() = None;
        }
        refresh(&self.app);
    }
}

// ---- Starting and stopping -------------------------------------------------------------------------------------------------------

fn own(app: &AppHandle) -> (String, String) {
    match app.state::<AppState>().engine() {
        Ok(engine) => (engine.name(), engine.id()),
        Err(_) => ("Tandem".to_string(), "tandem".to_string()),
    }
}

/// Everything that plays or shows is put away, as when the service stops.
fn clear() {
    *SPEAKER.lock().unwrap() = None;
    *NOW.lock().unwrap() = Now::new();
}

/// Makes what is running match the setting. Called when the setting changes and when the engine is ready.
pub fn configure(app: &AppHandle) {
    let current = settings::get(app);
    let (own_name, id) = own(app);
    let wanted = current.air_play.then(|| chosen_name(&current.air_play_name, &own_name));
    {
        let mut asked = WANTED.lock().unwrap();
        if *asked == wanted {
            drop(asked);
            refresh(app);
            return;
        }
        *asked = wanted.clone();
    }
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    if let Some(mut service) = SERVICE.lock().unwrap().take() {
        service.stop();
    }
    clear();
    *PROBLEM.lock().unwrap() = None;
    if let Some(name) = wanted {
        let sink = Arc::new(Hears { app: app.clone() });
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            let options = Options { name, id, lead: DELAY.lead() };
            match AirPlay::start(options, sink).await {
                Ok(mut service) => {
                    let mut slot = SERVICE.lock().unwrap();
                    // Switched off or renamed while this was starting.
                    if GENERATION.load(Ordering::SeqCst) == generation {
                        *slot = Some(service);
                    } else {
                        service.stop();
                    }
                }
                Err(e) => {
                    if GENERATION.load(Ordering::SeqCst) == generation {
                        log::warn!("AirPlay did not start: {e}");
                        *PROBLEM.lock().unwrap() = Some(e.to_string());
                    }
                }
            }
            refresh(&handle);
        });
    }
    refresh(app);
}

// ---- Commands -------------------------------------------------------------------------------------------------------------------

#[tauri::command]
pub fn airplay_state(app: AppHandle) -> Value {
    snapshot(&app)
}

/// The Stop button: the core ends the session and says so, which stops the speaker.
#[tauri::command]
pub fn airplay_stop() {
    let Some(session) = NOW.lock().unwrap().session else { return };
    if let Some(service) = SERVICE.lock().unwrap().as_ref() {
        service.stop_session(session);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(title: &str, artist: &str) -> Track {
        Track { title: title.into(), artist: artist.into(), album: String::new() }
    }

    #[test]
    fn the_settings_reach_the_window_under_the_names_it_reads() {
        // The window reads `airPlay` and `airPlayName`; a field spelled differently here would leave its switch off for ever.
        let seen = serde_json::to_value(settings::Settings::default()).unwrap();
        assert_eq!(seen["airPlay"], false);
        assert_eq!(seen["airPlayName"], "");
    }

    #[test]
    fn a_name_is_trimmed_cut_and_cleaned() {
        assert_eq!(clean_name("  Kitchen \t"), "Kitchen");
        assert_eq!(clean_name("Liv\ning\u{7}room"), "Livingroom");
        assert_eq!(clean_name(&"a".repeat(100)).chars().count(), 60);
        assert_eq!(clean_name(&format!("{} b", "a".repeat(59))), "a".repeat(59), "no space left at the end after the cut");
        assert_eq!(clean_name(&"\u{e9}".repeat(70)).chars().count(), 60, "cut by characters, not bytes");
    }

    #[test]
    fn an_empty_name_is_the_name_of_this_computer() {
        assert_eq!(chosen_name("", "Mark's PC"), "Mark's PC");
        assert_eq!(chosen_name("  \n ", "Mark's PC"), "Mark's PC");
        assert_eq!(chosen_name(" Desk ", "Mark's PC"), "Desk");
    }

    #[test]
    fn the_view_follows_started_track_and_ended() {
        let mut now = Now::new();
        assert_eq!(now.view(), Value::Null);
        now.started(7, "Mark's iPhone".into());
        now.track(7, track("Song", "Band"));
        let view = now.view();
        assert_eq!(view["sender"], "Mark's iPhone");
        assert_eq!(view["title"], "Song");
        assert_eq!(view["artist"], "Band");
        assert!(now.ended(7));
        assert_eq!(now.view(), Value::Null);
    }

    #[test]
    fn a_track_before_its_start_is_kept_for_that_session_only() {
        let mut now = Now::new();
        now.track(3, track("Early", "Band"));
        now.started(3, "iPad".into());
        assert_eq!(now.view()["title"], "Early");
        let mut other = Now::new();
        other.track(3, track("Early", "Band"));
        other.started(4, "iPad".into());
        assert_eq!(other.view()["title"], "");
    }

    #[test]
    fn an_end_of_an_unknown_session_changes_nothing() {
        let mut now = Now::new();
        assert!(!now.ended(9));
        now.started(1, "Mac".into());
        now.track(1, track("Song", "Band"));
        assert!(!now.ended(2));
        assert_eq!(now.view()["sender"], "Mac");
        assert_eq!(now.view()["title"], "Song");
    }

    #[test]
    fn a_track_of_another_session_does_not_replace_what_plays() {
        let mut now = Now::new();
        now.started(1, "Mac".into());
        now.track(1, track("Song", "Band"));
        now.track(2, track("Other", "Someone"));
        assert_eq!(now.view()["title"], "Song");
        assert!(now.ended(1));
        assert_eq!(now.view(), Value::Null);
    }

    #[test]
    fn a_new_session_starts_without_the_track_of_the_one_before() {
        let mut now = Now::new();
        now.started(1, "Mac".into());
        now.track(1, track("Song", "Band"));
        now.started(2, "iPhone".into());
        assert_eq!(now.view()["title"], "");
        assert_eq!(now.view()["sender"], "iPhone");
    }
}
