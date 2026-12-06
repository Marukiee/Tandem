//! The AirPlay speaker as a service of the app: being found on the local network, taking the sender's connection, and handing the
//! sound to the app at the moment it should be heard.

use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use crate::Result;

/// The sound the app gets: 16 bit samples, left and right in turn, little endian.
pub const SAMPLE_RATE: u32 = 44100;
pub const CHANNELS: u8 = 2;

/// What is playing, as far as the sender tells.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: String,
}

/// What the app hears. Called from tasks of the service, so a call must not block.
pub trait Sink: Send + Sync {
    /// A device started to play here. `sender` is what it calls itself.
    fn started(&self, session: u64, sender: String);
    /// Sound, in order and at the pace it should be heard. `seq` goes up by one with every call of a session.
    fn audio(&self, session: u64, seq: u32, pcm: Vec<u8>);
    /// The sender paused or jumped: what the app still holds is out of date.
    fn flushed(&self, session: u64);
    fn track(&self, session: u64, track: Track);
    fn ended(&self, session: u64);
}

pub struct Options {
    /// The name in the AirPlay menu of the sender.
    pub name: String,
    /// Something that stays the same for this device, so a sender knows it again after a restart.
    pub id: String,
    /// How long the app's own speaker takes: the sound is handed over this much ahead of its moment.
    pub lead: Duration,
}

pub struct AirPlay {
    port: u16,
    tasks: Vec<JoinHandle<()>>,
}

impl AirPlay {
    /// Starts listening and being found.
    pub async fn start(_options: Options, _sink: Arc<dyn Sink>) -> Result<AirPlay> {
        let listener = TcpListener::bind(("0.0.0.0", 0)).await?;
        let port = listener.local_addr()?.port();
        Ok(AirPlay { port, tasks: Vec::new() })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Ends what a sender is playing, as the Stop button of the app does.
    pub fn stop_session(&self, _session: u64) {}

    pub fn stop(&mut self) {
        for task in self.tasks.drain(..) {
            task.abort();
        }
    }
}
