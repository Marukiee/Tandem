//! The AirPlay speaker for the apps (Kotlin, and Swift although the Mac has one of its own), through UniFFI. One object that is
//! started when the person turns it on and stopped when they turn it off.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::service::{AirPlay, Options, Sink, Track};
use crate::ffi::{OwnedRuntime, TandemError};

/// What the app hears. Every call comes from a thread of the service and must not wait.
#[uniffi::export(with_foreign)]
pub trait TandemAirPlaySink: Send + Sync {
    /// A device started to play here. `sender` is what it calls itself.
    fn started(&self, session: u64, sender: String);
    /// Sound to play: 16 bit, 44100 Hz, left and right in turn, little endian. It comes in order and at the pace it should be heard,
    /// so the app only has to queue it; `seq` goes up by one with every call of a session.
    fn audio(&self, session: u64, seq: u32, pcm: Vec<u8>);
    /// The sender paused or jumped: drop what is still waiting to be played.
    fn flushed(&self, session: u64);
    /// What is playing. Empty where the sender did not say.
    fn track(&self, session: u64, title: String, artist: String, album: String);
    fn ended(&self, session: u64);
}

struct Adapter(Arc<dyn TandemAirPlaySink>);

impl Sink for Adapter {
    fn started(&self, session: u64, sender: String) {
        self.0.started(session, sender);
    }
    fn audio(&self, session: u64, seq: u32, pcm: Vec<u8>) {
        self.0.audio(session, seq, pcm);
    }
    fn flushed(&self, session: u64) {
        self.0.flushed(session);
    }
    fn track(&self, session: u64, track: Track) {
        self.0.track(session, track.title, track.artist, track.album);
    }
    fn ended(&self, session: u64) {
        self.0.ended(session);
    }
}

#[derive(uniffi::Object)]
pub struct TandemAirPlay {
    // Kept for its tasks: they stop when this object goes.
    _runtime: OwnedRuntime,
    service: Mutex<Option<AirPlay>>,
}

#[uniffi::export]
impl TandemAirPlay {
    /// Starts listening and being found under `name`. `device_id` only has to stay the same for this device. `lead_ms` is how long
    /// the app's own speaker takes: the sound is handed over that much ahead of its moment, so it is heard on time.
    #[uniffi::constructor]
    pub fn start(name: String, device_id: String, lead_ms: u32, sink: Arc<dyn TandemAirPlaySink>) -> Result<Arc<TandemAirPlay>, TandemError> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("tandem-airplay")
            .enable_all()
            .build()
            .map_err(|e| TandemError::Failed { reason: e.to_string() })?;
        let options = Options { name, id: device_id, lead: Duration::from_millis(u64::from(lead_ms.min(1000))) };
        let service = runtime.block_on(AirPlay::start(options, Arc::new(Adapter(sink)))).map_err(TandemError::from)?;
        Ok(Arc::new(TandemAirPlay { _runtime: OwnedRuntime(Some(runtime)), service: Mutex::new(Some(service)) }))
    }

    /// Ends what a sender is playing, for the Stop button.
    pub fn stop_session(&self, session: u64) {
        if let Some(service) = self.service.lock().unwrap().as_ref() {
            service.stop_session(session);
        }
    }

    /// Stops listening and being found, and ends what plays.
    pub fn stop(&self) {
        if let Some(mut service) = self.service.lock().unwrap().take() {
            service.stop();
        }
    }
}
