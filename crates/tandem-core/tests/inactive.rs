//! A device set inactive for the whole circle: every device hears it, nothing goes to it or comes from it, ringing still does, any
//! device sets it active again, nothing it missed comes after, and it is kept over a restart. Real engines, real QUIC, loopback.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tandem_core::events::Event;
use tandem_core::platform::DesktopFiles;
use tandem_core::proto::Msg;
use tandem_core::proto::ShareOrigin;
use tandem_core::transfer::OutgoingFile;
use tandem_core::store::{FileSecretStore, Store};
use tandem_core::{DeviceId, Engine, EngineConfig};
use tokio::sync::broadcast::Receiver;

struct Node {
    engine: Engine,
    dir: tempfile::TempDir,
}

async fn start(dir: &Path, name: &str) -> Engine {
    let data = dir.join("data");
    let downloads: PathBuf = dir.join("downloads");
    let mut cfg = EngineConfig::new(&data, name);
    cfg.port = 0;
    cfg.enable_mdns = false;
    cfg.loopback = true;
    let secrets = Arc::new(FileSecretStore::new(Store::new(&data).unwrap()));
    let files = Arc::new(DesktopFiles { download_dir: downloads });
    Engine::start(cfg, secrets, files).await.unwrap()
}

async fn node(name: &str) -> Node {
    let dir = tempfile::tempdir().unwrap();
    let engine = start(dir.path(), name).await;
    Node { engine, dir }
}

async fn wait_until(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(45);
    while !condition() {
        assert!(std::time::Instant::now() < deadline, "timed out waiting for: {what}");
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
}

async fn expect<T>(rx: &mut Receiver<Event>, what: &str, mut pick: impl FnMut(&Event) -> Option<T>) -> T {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(45);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(remaining, rx.recv()).await {
            Ok(Ok(event)) => {
                if let Some(found) = pick(&event) {
                    return found;
                }
            }
            Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => {}
            other => panic!("timed out or closed while waiting for: {what} ({other:?})"),
        }
    }
}

/// Nothing that `pick` wants comes within a moment.
async fn nothing(rx: &mut Receiver<Event>, what: &str, mut pick: impl FnMut(&Event) -> bool) {
    let until = tokio::time::Instant::now() + Duration::from_millis(1200);
    while let Ok(Ok(event)) = tokio::time::timeout_at(until, rx.recv()).await {
        assert!(!pick(&event), "{what} came through: {event:?}");
    }
}

fn online(node: &Node, id: DeviceId) -> bool {
    node.engine.devices().iter().any(|d| d.id == id && d.online)
}

fn inactive_at(node: &Node, id: DeviceId) -> bool {
    node.engine.devices().iter().any(|d| d.id == id && d.inactive)
}

async fn pair(a: &Node, b: &Node) {
    let offer = a.engine.create_pairing_offer().unwrap();
    b.engine.pair_with_uri(&offer.uri).await.unwrap();
    let (a_id, b_id) = (a.engine.id(), b.engine.id());
    wait_until("connected", || online(a, b_id) && online(b, a_id)).await;
}

fn clipboard_from(from: DeviceId) -> impl FnMut(&Event) -> bool {
    move |e| matches!(e, Event::Clipboard { from: f, .. } if *f == from)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_inactive_device_gets_and_sends_nothing_but_still_rings_and_any_device_brings_it_back() {
    let mac = node("Mac").await;
    let phone = node("Phone").await;
    let laptop = node("Laptop").await;
    pair(&mac, &phone).await;
    pair(&mac, &laptop).await;
    let (mac_id, phone_id, laptop_id) = (mac.engine.id(), phone.engine.id(), laptop.engine.id());
    wait_until("the phone and the laptop found each other", || online(&phone, laptop_id) && online(&laptop, phone_id)).await;
    let mut mac_events = mac.engine.subscribe();
    let mut phone_events = phone.engine.subscribe();

    // Before: the clipboard goes as always.
    mac.engine.send_clipboard(&[phone_id], "before", false).await;
    expect(&mut phone_events, "the clipboard before", |e| clipboard_from(mac_id)(e).then_some(())).await;

    // The Mac sets the phone inactive: every device hears it, also the laptop, and the phone itself.
    mac.engine.set_inactive(&phone_id, true).await.unwrap();
    wait_until("everyone knows the phone is inactive", || {
        inactive_at(&mac, phone_id) && inactive_at(&laptop, phone_id) && phone.engine.is_inactive(&phone_id)
    })
    .await;
    // The connection stays: that is what ringing and setting it active again go over.
    assert!(online(&mac, phone_id) && online(&phone, mac_id));

    // Nothing goes, in either direction, and it is not kept for later either.
    assert!(mac.engine.send_clipboard(&[phone_id], "while away", false).await.is_empty());
    mac.engine.clipboard_changed("copied while inactive", false).await;
    nothing(&mut phone_events, "a clipboard to an inactive phone", clipboard_from(mac_id)).await;
    assert!(phone.engine.send_clipboard(&[mac_id], "from the phone", false).await.is_empty());
    phone.engine.send_msg(&[mac_id], Msg::Lock {}).await;
    nothing(&mut mac_events, "anything from an inactive phone", |e| clipboard_from(phone_id)(e) || matches!(e, Event::Lock { .. })).await;

    // Asking it to ring still works.
    mac.engine.send_msg(&[phone_id], Msg::Ring { on: true }).await;
    expect(&mut phone_events, "the ring", |e| matches!(e, Event::Ring { from, on: true } if *from == mac_id).then_some(())).await;

    // The laptop sets it active again: everyone hears it, and what was copied while it was inactive does not come after.
    laptop.engine.set_inactive(&phone_id, false).await.unwrap();
    wait_until("everyone knows the phone is back", || {
        !inactive_at(&mac, phone_id) && !inactive_at(&laptop, phone_id) && !phone.engine.is_inactive(&phone_id)
    })
    .await;
    nothing(&mut phone_events, "a clipboard it missed while inactive", clipboard_from(mac_id)).await;
    mac.engine.send_clipboard(&[phone_id], "after", false).await;
    let text = expect(&mut phone_events, "the clipboard after", |e| match e {
        Event::Clipboard { from, text, .. } if *from == mac_id => Some(text.clone()),
        _ => None,
    })
    .await;
    assert_eq!(text, "after");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_device_that_was_away_hears_it_when_it_connects_and_it_is_kept_over_a_restart() {
    let mac = node("Mac").await;
    let phone = node("Phone").await;
    let laptop = node("Laptop").await;
    pair(&mac, &phone).await;
    pair(&mac, &laptop).await;
    let phone_id = phone.engine.id();

    // The laptop is away while the phone is set inactive.
    let laptop_dir = laptop.dir;
    laptop.engine.shutdown().await;
    mac.engine.set_inactive(&phone_id, true).await.unwrap();
    wait_until("the phone knows", || phone.engine.is_inactive(&phone_id)).await;

    let laptop = Node { engine: start(laptop_dir.path(), "Laptop").await, dir: laptop_dir };
    wait_until("the laptop heard it on connecting", || inactive_at(&laptop, phone_id)).await;

    // And over a restart of the Mac.
    let mac_dir = mac.dir;
    mac.engine.shutdown().await;
    let again = start(mac_dir.path(), "Mac").await;
    assert!(again.is_inactive(&phone_id));
    again.shutdown().await;
    laptop.engine.shutdown().await;
}

fn outgoing(dir: &Path, name: &str, data: &[u8]) -> OutgoingFile {
    let path = dir.join(name);
    std::fs::write(&path, data).unwrap();
    OutgoingFile { source: path.to_string_lossy().into_owned(), name: name.to_string(), size: data.len() as u64, mime: "application/octet-stream".into() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_waits_for_an_inactive_device_so_setting_it_active_again_brings_no_backlog() {
    let mac = node("Mac").await;
    let phone = node("Phone").await;
    let laptop = node("Laptop").await;
    pair(&mac, &phone).await;
    pair(&mac, &laptop).await;
    let (phone_id, laptop_id) = (phone.engine.id(), laptop.engine.id());
    mac.engine.set_queue_offline(true);
    let source = tempfile::tempdir().unwrap();

    // A file waits for the laptop while it is away, and goes when the laptop is set inactive.
    let laptop_dir = laptop.dir;
    laptop.engine.shutdown().await;
    wait_until("the laptop is away", || !online(&mac, laptop_id)).await;
    let waiting = mac.engine.send_files(&[laptop_id], vec![outgoing(source.path(), "waits.bin", b"waits")], ShareOrigin::Files).await.unwrap();
    assert_eq!(waiting.queued, [laptop_id]);
    mac.engine.set_inactive(&laptop_id, true).await.unwrap();
    assert!(mac.engine.transfers().iter().all(|t| t.offer != waiting.offer), "the queue for an inactive device is emptied");

    // Sent while inactive: not sent, not queued, whether it is away (the laptop) or connected (the phone).
    let away = mac.engine.send_files(&[laptop_id], vec![outgoing(source.path(), "away.bin", b"away")], ShareOrigin::Files).await.unwrap();
    assert!(away.sent_to.is_empty() && away.queued.is_empty() && away.offline == [laptop_id]);
    mac.engine.set_inactive(&phone_id, true).await.unwrap();
    wait_until("the phone knows", || phone.engine.is_inactive(&phone_id)).await;
    let near = mac.engine.send_files(&[phone_id], vec![outgoing(source.path(), "near.bin", b"near")], ShareOrigin::Files).await.unwrap();
    assert!(near.sent_to.is_empty() && near.queued.is_empty());

    // Back and active again: nothing comes after.
    let laptop = Node { engine: start(laptop_dir.path(), "Laptop").await, dir: laptop_dir };
    let mut laptop_events = laptop.engine.subscribe();
    wait_until("the laptop is back", || online(&mac, laptop_id)).await;
    mac.engine.set_inactive(&laptop_id, false).await.unwrap();
    wait_until("the laptop is active again", || !laptop.engine.is_inactive(&laptop_id)).await;
    nothing(&mut laptop_events, "a file it missed while inactive", |e| matches!(e, Event::ShareOffered { .. })).await;
    laptop.engine.shutdown().await;
}
