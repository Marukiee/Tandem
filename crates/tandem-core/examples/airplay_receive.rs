//! A speaker on the network for testing with a real device: `cargo run -p tandem-core --example airplay_receive -- "<name>" [file.wav]`.
//!
//! Prints every call of the sink on one line (for sound a running total once a second) and writes the sound to the WAV file when given.
//! It runs until a line comes in on stdin or stdin ends (press Enter), since `tokio::signal` is not enabled in this crate.

use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tandem_core::airplay::service::{AirPlay, Options, Sink, Track, CHANNELS, SAMPLE_RATE};

struct Printer {
    bytes: AtomicU64,
    wav: Mutex<Option<BufWriter<File>>>,
}

impl Sink for Printer {
    fn started(&self, session: u64, sender: String) {
        println!("started session {session} from {sender:?}");
    }
    fn audio(&self, _session: u64, _seq: u32, pcm: Vec<u8>) {
        self.bytes.fetch_add(pcm.len() as u64, Ordering::Relaxed);
        if let Some(w) = self.wav.lock().unwrap().as_mut() {
            let _ = w.write_all(&pcm);
        }
    }
    fn flushed(&self, session: u64) {
        println!("flushed session {session}");
    }
    fn track(&self, session: u64, track: Track) {
        println!("track session {session}: {} / {} / {}", track.title, track.artist, track.album);
    }
    fn ended(&self, session: u64) {
        println!("ended session {session}");
    }
}

/// The 44 bytes of a WAV header for `data` bytes of 16 bit stereo sound.
fn wav_header(data: u32) -> Vec<u8> {
    let (channels, rate, block) = (u16::from(CHANNELS), SAMPLE_RATE, u16::from(CHANNELS) * 2);
    let mut h = b"RIFF".to_vec();
    h.extend_from_slice(&(36 + data).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes());
    h.extend_from_slice(&channels.to_le_bytes());
    h.extend_from_slice(&rate.to_le_bytes());
    h.extend_from_slice(&(rate * u32::from(block)).to_le_bytes());
    h.extend_from_slice(&block.to_le_bytes());
    h.extend_from_slice(&16u16.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&data.to_le_bytes());
    h
}

#[tokio::main]
async fn main() {
    // What the service says about each request goes to the screen too: with a real sender that is what shows where it stops.
    let _ = tracing_subscriber::fmt().with_max_level(tracing::Level::DEBUG).with_target(false).try_init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(name) = args.first() else {
        eprintln!("usage: airplay_receive \"<name>\" [file.wav]\nRuns until you press Enter (or stdin ends).");
        return;
    };
    let wav = match args.get(1) {
        Some(path) => {
            let mut w = BufWriter::new(File::create(path).expect("cannot create the WAV file"));
            w.write_all(&wav_header(0)).expect("cannot write the WAV file");
            Some(w)
        }
        None => None,
    };
    let printer = Arc::new(Printer { bytes: AtomicU64::new(0), wav: Mutex::new(wav) });
    let options = Options { name: name.clone(), id: format!("example-{name}"), lead: Duration::from_millis(20) };
    let mut air = AirPlay::start(options, printer.clone()).await.expect("cannot start");
    println!("listening on port {}, press Enter to stop", air.port());

    let (tx, mut rx) = tokio::sync::oneshot::channel::<()>();
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = std::io::stdin().read_line(&mut line);
        let _ = tx.send(());
    });
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    let mut last = 0;
    loop {
        tokio::select! {
            _ = &mut rx => break,
            _ = tick.tick() => {
                let total = printer.bytes.load(Ordering::Relaxed);
                if total != last {
                    println!("audio: {total} bytes ({:.1} s)", total as f64 / f64::from(SAMPLE_RATE * 4));
                    last = total;
                }
            }
        }
    }
    air.stop();
    let total = printer.bytes.load(Ordering::Relaxed);
    if let Some(mut w) = printer.wav.lock().unwrap().take() {
        let finish = w.flush().and_then(|_| {
            let file = w.get_mut();
            file.seek(SeekFrom::Start(0))?;
            file.write_all(&wav_header(total.min(u64::from(u32::MAX - 36)) as u32))
        });
        if let Err(e) = finish {
            eprintln!("could not finish the WAV file: {e}");
        }
    }
    println!("stopped");
}
