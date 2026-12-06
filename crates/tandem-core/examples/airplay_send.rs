//! Plays a 440 Hz tone to a receiver with the test sender: `cargo run -p tandem-core --example airplay_send -- <host:port> [seconds]`.
//!
//! A sync every second, a latency of 2 seconds, resend requests answered, then TEARDOWN.

#[path = "../tests/airplay_support/mod.rs"]
mod airplay_support;

use std::net::ToSocketAddrs;
use std::time::Duration;

use airplay_support::*;
use tokio::time::Instant;

fn tone(seq: u16) -> Vec<i16> {
    let mut out = Vec::with_capacity(FRAMES as usize * 2);
    for i in 0..FRAMES {
        let n = u64::from(ts_of(seq)) + u64::from(i);
        let v = ((n as f64 * 440.0 * std::f64::consts::TAU / 44100.0).sin() * 8000.0) as i16;
        out.push(v);
        out.push(v);
    }
    out
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(target) = args.first() else {
        eprintln!("usage: airplay_send <host:port> [seconds]");
        return Ok(());
    };
    let seconds: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(10);
    let addr = target.to_socket_addrs()?.next().ok_or_else(|| anyhow::anyhow!("no such address"))?;
    println!("connecting to {addr}");
    let mut sender = Sender::connect(addr).await?;
    sender.start("airplay_send example").await?;
    println!("started, playing {seconds} s of 440 Hz");

    let latency_ms = 2000;
    let count = (seconds * 44100 / u64::from(FRAMES)) as u16;
    let t0 = Instant::now();
    let mut next_sync = t0;
    sender.send_sync(Sender::now_playing(0, latency_ms, Duration::ZERO), true).await?;
    for seq in 0..count {
        tokio::time::sleep_until(t0 + Duration::from_secs_f64(f64::from(seq) * f64::from(FRAMES) / 44100.0)).await;
        if Instant::now() >= next_sync + Duration::from_secs(1) {
            next_sync = Instant::now();
            sender.send_sync(Sender::now_playing(0, latency_ms, t0.elapsed()), false).await?;
        }
        let d = datagram(seq, ts_of(seq), &alac_payload(&tone(seq)));
        sender.sent.lock().unwrap().insert(seq, d.clone());
        sender.send_sound(&d).await?;
    }
    println!("sent {count} packets, {} resend requests answered", sender.requests.lock().unwrap().len());
    tokio::time::sleep(Duration::from_millis(u64::from(latency_ms) + 500)).await;
    let reply = sender.teardown().await?;
    println!("TEARDOWN: {}", reply.status);
    Ok(())
}
