//! End-to-end tests: real engines, real QUIC, loopback.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tandem_core::events::Event;
use tandem_core::platform::DesktopFiles;
use tandem_core::proto::{Battery, ShareOrigin, Status};
use tandem_core::store::{DeviceSettings, FileSecretStore, Store};
use tandem_core::transfer::OutgoingFile;
use tandem_core::{DeviceId, Engine, EngineConfig, Platform};
use tokio::sync::broadcast::Receiver;

struct Node {
    engine: Engine,
    data: PathBuf,
    downloads: PathBuf,
    _dir: tempfile::TempDir,
}

async fn node(name: &str) -> Node {
    node_with_caps(name, &[]).await
}

async fn node_with_caps(name: &str, caps: &[&str]) -> Node {
    node_on(name, caps, Platform::current()).await
}

async fn node_on(name: &str, caps: &[&str], platform: Platform) -> Node {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let downloads = dir.path().join("downloads");
    let mut cfg = EngineConfig::new(&data, name);
    cfg.port = 0;
    cfg.enable_mdns = false;
    cfg.loopback = true;
    cfg.platform = platform;
    cfg.caps.extend(caps.iter().map(|c| c.to_string()));
    let secrets = Arc::new(FileSecretStore::new(Store::new(&data).unwrap()));
    let files = Arc::new(DesktopFiles { download_dir: downloads.clone() });
    let engine = Engine::start(cfg, secrets, files).await.unwrap();
    Node { engine, data, downloads, _dir: dir }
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

fn online(node: &Node, id: DeviceId) -> bool {
    node.engine.devices().iter().any(|d| d.id == id && d.online)
}

async fn pair(showing: &Node, scanning: &Node) {
    let offer = showing.engine.create_pairing_offer().unwrap();
    let joined = scanning.engine.pair_with_uri(&offer.uri).await.unwrap();
    assert_eq!(joined, showing.engine.id());
}

fn random_bytes(len: usize, seed: u8) -> Vec<u8> {
    // Cheap deterministic noise; compresses badly enough to be a fair test.
    let mut state = 0x9E37_79B9_7F4A_7C15u64 ^ seed as u64;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pairing_joins_the_circle_and_connects() {
    let phone = node("Phone").await;
    let mac = node("Mac").await;
    pair(&phone, &mac).await;

    wait_until("phone sees mac online", || online(&phone, mac.engine.id())).await;
    wait_until("mac sees phone online", || online(&mac, phone.engine.id())).await;

    let seen = phone.engine.devices();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].name, "Mac");
    assert!(mac.engine.is_member() && phone.engine.is_member());

    // What a computer compares with its gateway to find out that it is on this phone's hotspot.
    let address = mac.engine.device_address(&phone.engine.id()).expect("a connected device has an address");
    assert!(address.parse::<std::net::IpAddr>().is_ok_and(|ip| !ip.is_unspecified()), "{address}");
    assert_eq!(mac.engine.device_address(&mac.engine.id()), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_old_or_wrong_pairing_code_is_refused() {
    let phone = node("Phone").await;
    let mac = node("Mac").await;
    let stale = phone.engine.create_pairing_offer().unwrap();
    let _fresh = phone.engine.create_pairing_offer().unwrap();
    let err = mac.engine.pair_with_uri(&stale.uri).await.unwrap_err();
    assert!(err.to_string().contains("did not match"), "unexpected error: {err}");
    assert!(mac.engine.devices().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_code_works_only_once() {
    let phone = node("Phone").await;
    let mac = node("Mac").await;
    let other = node("Other").await;
    let offer = phone.engine.create_pairing_offer().unwrap();
    mac.engine.pair_with_uri(&offer.uri).await.unwrap();
    assert!(other.engine.pair_with_uri(&offer.uri).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn clipboard_syncs_and_does_not_echo() {
    let phone = node("Phone").await;
    let mac = node("Mac").await;
    pair(&phone, &mac).await;
    wait_until("connected", || online(&phone, mac.engine.id()) && online(&mac, phone.engine.id())).await;

    let mut mac_events = mac.engine.subscribe();
    let mut phone_events = phone.engine.subscribe();

    phone.engine.clipboard_changed("hello from the phone", false).await;
    let text = expect(&mut mac_events, "clipboard on the mac", |e| match e {
        Event::Clipboard { text, .. } => Some(text.clone()),
        _ => None,
    })
    .await;
    assert_eq!(text, "hello from the phone");

    // The mac writes it to its clipboard, which the app reports back as a change.
    // That must not travel back.
    mac.engine.clipboard_changed("hello from the phone", false).await;
    let echoed = tokio::time::timeout(Duration::from_millis(600), async {
        loop {
            if let Ok(Event::Clipboard { .. }) = phone_events.recv().await {
                return true;
            }
        }
    })
    .await
    .is_ok();
    assert!(!echoed, "the clipboard bounced back");

    // A real change afterwards does go through.
    mac.engine.clipboard_changed("second", true).await;
    let (text, is_url) = expect(&mut phone_events, "second clipboard", |e| match e {
        Event::Clipboard { text, is_url, .. } => Some((text.clone(), *is_url)),
        _ => None,
    })
    .await;
    assert_eq!((text.as_str(), is_url), ("second", true));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_clipboard_can_be_switched_off_per_device() {
    let phone = node("Phone").await;
    let mac = node("Mac").await;
    pair(&phone, &mac).await;
    wait_until("connected", || online(&phone, mac.engine.id()) && online(&mac, phone.engine.id())).await;

    mac.engine
        .set_device_settings(&phone.engine.id(), DeviceSettings { clipboard: false, ..Default::default() })
        .unwrap();
    let mut mac_events = mac.engine.subscribe();
    phone.engine.clipboard_changed("secret", false).await;
    let arrived = tokio::time::timeout(Duration::from_millis(700), async {
        loop {
            if let Ok(Event::Clipboard { .. }) = mac_events.recv().await {
                return;
            }
        }
    })
    .await
    .is_ok();
    assert!(!arrived);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn files_arrive_intact() {
    let phone = node("Phone").await;
    let mac = node("Mac").await;
    pair(&phone, &mac).await;
    wait_until("connected", || online(&phone, mac.engine.id()) && online(&mac, phone.engine.id())).await;

    let source_dir = tempfile::tempdir().unwrap();
    let big = random_bytes(6 * 1024 * 1024 + 123, 1);
    let small = b"tiny".to_vec();
    let empty: Vec<u8> = Vec::new();
    let mut files = Vec::new();
    for (name, data) in [("big.bin", &big), ("small.txt", &small), ("empty.dat", &empty)] {
        let path = source_dir.path().join(name);
        std::fs::write(&path, data).unwrap();
        files.push(OutgoingFile {
            source: path.to_string_lossy().into_owned(),
            name: name.to_string(),
            size: 0,
            mime: "application/octet-stream".into(),
        });
    }

    let mut mac_events = mac.engine.subscribe();
    let report = phone
        .engine
        .send_files(&[mac.engine.id()], files, ShareOrigin::Files)
        .await
        .unwrap();
    assert_eq!(report.sent_to, vec![mac.engine.id()]);

    let mut finished = std::collections::HashMap::new();
    while finished.len() < 3 {
        let done = expect(&mut mac_events, "incoming file finished", |e| match e {
            Event::Finished(done) if done.incoming => Some(done.clone()),
            _ => None,
        })
        .await;
        assert_eq!(done.error, None, "transfer of {} failed", done.name);
        finished.insert(done.name.clone(), done.location.unwrap());
    }

    assert_eq!(std::fs::read(&finished["big.bin"]).unwrap(), big);
    assert_eq!(std::fs::read(&finished["small.txt"]).unwrap(), small);
    assert_eq!(std::fs::read(&finished["empty.dat"]).unwrap(), empty);
    assert!(mac.downloads.join("big.bin").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_send_to_several_devices_reaches_all_of_them() {
    let phone = node("Phone").await;
    let mac = node("Mac").await;
    let laptop = node("Laptop").await;
    pair(&phone, &mac).await;
    pair(&phone, &laptop).await;
    wait_until("phone sees both", || online(&phone, mac.engine.id()) && online(&phone, laptop.engine.id())).await;

    let mut mac_events = mac.engine.subscribe();
    let mut laptop_events = laptop.engine.subscribe();
    let report = phone
        .engine
        .send_bytes(
            &[mac.engine.id(), laptop.engine.id()],
            "screenshot.png",
            "image/png",
            random_bytes(200_000, 4),
            ShareOrigin::Screenshot,
        )
        .await
        .unwrap();
    assert_eq!(report.sent_to.len(), 2);

    for events in [&mut mac_events, &mut laptop_events] {
        let done = expect(events, "screenshot delivered", |e| match e {
            Event::Finished(done) if done.incoming => Some(done.clone()),
            _ => None,
        })
        .await;
        assert_eq!(done.error, None);
        assert_eq!(std::fs::read(done.location.unwrap()).unwrap().len(), 200_000);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copied_picture_waits_for_the_clipboard_and_not_in_downloads() {
    let phone = node("Phone").await;
    let mac = node("Mac").await;
    pair(&phone, &mac).await;
    wait_until("connected", || online(&phone, mac.engine.id()) && online(&mac, phone.engine.id())).await;

    let picture = random_bytes(80_000, 9);
    let mut mac_events = mac.engine.subscribe();
    phone
        .engine
        .send_bytes(&[mac.engine.id()], "Screenshot_20261025.png", "image/png", picture.clone(), ShareOrigin::Clipboard)
        .await
        .unwrap();
    let done = expect(&mut mac_events, "picture for the clipboard", |e| match e {
        Event::Finished(done) if done.incoming => Some(done.clone()),
        _ => None,
    })
    .await;
    assert_eq!(done.error, None);
    let location = PathBuf::from(done.location.unwrap());
    assert_eq!(std::fs::read(&location).unwrap(), picture);
    assert!(location.starts_with(mac.data.join("clipboard")), "{location:?} is not in the clipboard folder");
    assert_eq!(location.file_name().unwrap(), "Screenshot_20261025.png");
    assert!(!mac.downloads.join("Screenshot_20261025.png").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn files_dragged_to_a_mac_wait_in_their_own_folder_and_not_in_downloads() {
    let pc = node_on("Pc", &[], Platform::Windows).await;
    let mac = node_on("Mac", &[], Platform::MacOs).await;
    pair(&pc, &mac).await;
    wait_until("connected", || online(&pc, mac.engine.id()) && online(&mac, pc.engine.id())).await;

    let first = random_bytes(5_000, 1);
    let second = random_bytes(6_000, 2);
    let source_dir = tempfile::tempdir().unwrap();
    let mut files = Vec::new();
    for (n, data) in [&first, &second].into_iter().enumerate() {
        // Two files of one drag with the same name, from different folders.
        let folder = source_dir.path().join(format!("folder{n}"));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("photo.bin");
        std::fs::write(&path, data).unwrap();
        files.push(OutgoingFile { source: path.to_string_lossy().into_owned(), name: "photo.bin".into(), size: 0, mime: "image/png".into() });
    }
    let mut mac_events = mac.engine.subscribe();
    pc.engine.send_files(&[mac.engine.id()], files, ShareOrigin::Drag).await.unwrap();
    let mut got = Vec::new();
    while got.len() < 2 {
        let done = expect(&mut mac_events, "a dragged file", |e| match e {
            Event::Finished(done) if done.incoming => Some(done.clone()),
            _ => None,
        })
        .await;
        assert_eq!(done.error, None);
        got.push(PathBuf::from(done.location.unwrap()));
    }
    for location in &got {
        assert!(location.starts_with(mac.data.join("drag")), "{location:?} is not in the drag folder");
    }
    assert_ne!(got[0], got[1], "the second file took the place of the first");
    let mut contents: Vec<Vec<u8>> = got.iter().map(|p| std::fs::read(p).unwrap()).collect();
    contents.sort();
    let mut want = vec![first, second];
    want.sort();
    assert_eq!(contents, want);
    assert!(!mac.downloads.join("photo.bin").exists(), "a copy stayed in Downloads");

    // Other systems put them down from the downloads, as before.
    let linux = node_on("Linux", &[], Platform::Linux).await;
    pair(&pc, &linux).await;
    wait_until("connected", || online(&pc, linux.engine.id()) && online(&linux, pc.engine.id())).await;
    let path = source_dir.path().join("folder0").join("photo.bin");
    let mut linux_events = linux.engine.subscribe();
    pc.engine
        .send_files(
            &[linux.engine.id()],
            vec![OutgoingFile { source: path.to_string_lossy().into_owned(), name: "photo.bin".into(), size: 0, mime: "image/png".into() }],
            ShareOrigin::Drag,
        )
        .await
        .unwrap();
    let done = expect(&mut linux_events, "a dragged file", |e| match e {
        Event::Finished(done) if done.incoming => Some(done.clone()),
        _ => None,
    })
    .await;
    assert!(PathBuf::from(done.location.unwrap()).starts_with(&linux.downloads));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_interrupted_download_resumes_from_where_it_stopped() {
    let phone = node("Phone").await;
    let mac = node("Mac").await;
    pair(&phone, &mac).await;
    wait_until("connected", || online(&phone, mac.engine.id()) && online(&mac, phone.engine.id())).await;

    // Ask before receiving, so the test can leave a half-finished file behind first.
    mac.engine
        .set_device_settings(&phone.engine.id(), DeviceSettings { auto_accept: false, ..Default::default() })
        .unwrap();

    let data = random_bytes(3 * 1024 * 1024 + 7, 9);
    let source_dir = tempfile::tempdir().unwrap();
    let path = source_dir.path().join("movie.bin");
    std::fs::write(&path, &data).unwrap();

    let mut mac_events = mac.engine.subscribe();
    phone
        .engine
        .send_files(
            &[mac.engine.id()],
            vec![OutgoingFile {
                source: path.to_string_lossy().into_owned(),
                name: "movie.bin".into(),
                size: 0,
                mime: "video/mp4".into(),
            }],
            ShareOrigin::Files,
        )
        .await
        .unwrap();
    let offer_id = expect(&mut mac_events, "offer", |e| match e {
        Event::ShareOffered { offer, .. } => Some(offer.id),
        _ => None,
    })
    .await;

    let partial_dir = mac.data.join("incoming");
    std::fs::create_dir_all(&partial_dir).unwrap();
    let partial = partial_dir.join(format!("{}-{:016x}-0.part", phone.engine.id(), offer_id));
    std::fs::write(&partial, &data[..1_500_000]).unwrap();

    mac.engine.accept_offer(phone.engine.id(), offer_id).unwrap();
    let mut first_progress = None;
    let done = expect(&mut mac_events, "resumed download", |e| match e {
        Event::Progress(p) if p.incoming && first_progress.is_none() => {
            first_progress = Some(p.done);
            None
        }
        Event::Finished(done) if done.incoming => Some(done.clone()),
        _ => None,
    })
    .await;
    assert_eq!(done.error, None);
    assert_eq!(first_progress, Some(1_500_000), "it should have started from the partial file");
    assert_eq!(std::fs::read(done.location.unwrap()).unwrap(), data);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_damaged_partial_file_is_detected_and_redone() {
    let phone = node("Phone").await;
    let mac = node("Mac").await;
    pair(&phone, &mac).await;
    wait_until("connected", || online(&phone, mac.engine.id()) && online(&mac, phone.engine.id())).await;
    mac.engine
        .set_device_settings(&phone.engine.id(), DeviceSettings { auto_accept: false, ..Default::default() })
        .unwrap();

    let data = random_bytes(1_000_000, 3);
    let source_dir = tempfile::tempdir().unwrap();
    let path = source_dir.path().join("doc.bin");
    std::fs::write(&path, &data).unwrap();

    let mut mac_events = mac.engine.subscribe();
    phone
        .engine
        .send_files(
            &[mac.engine.id()],
            vec![OutgoingFile { source: path.to_string_lossy().into_owned(), name: "doc.bin".into(), size: 0, mime: String::new() }],
            ShareOrigin::Files,
        )
        .await
        .unwrap();
    let offer_id = expect(&mut mac_events, "offer", |e| match e {
        Event::ShareOffered { offer, .. } => Some(offer.id),
        _ => None,
    })
    .await;

    // A partial file whose contents are not the start of the real file.
    let partial_dir = mac.data.join("incoming");
    std::fs::create_dir_all(&partial_dir).unwrap();
    let partial = partial_dir.join(format!("{}-{:016x}-0.part", phone.engine.id(), offer_id));
    std::fs::write(&partial, random_bytes(400_000, 77)).unwrap();

    mac.engine.accept_offer(phone.engine.id(), offer_id).unwrap();
    let done = expect(&mut mac_events, "redone download", |e| match e {
        Event::Finished(done) if done.incoming => Some(done.clone()),
        _ => None,
    })
    .await;
    assert_eq!(done.error, None, "it should recover on its own");
    assert_eq!(std::fs::read(done.location.unwrap()).unwrap(), data);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn status_reaches_the_other_device() {
    let phone = node("Phone").await;
    let mac = node("Mac").await;
    pair(&phone, &mac).await;
    wait_until("connected", || online(&phone, mac.engine.id()) && online(&mac, phone.engine.id())).await;

    phone
        .engine
        .update_status(Status { battery: Some(Battery { level: 64, charging: true, power_save: false }), ..Default::default() })
        .await;
    wait_until("battery arrives", || {
        mac.engine
            .devices()
            .iter()
            .any(|d| d.status.battery.is_some_and(|b| b.level == 64 && b.charging))
    })
    .await;

    // A device that connects later gets the current status without asking.
    let late = node("Late").await;
    pair(&phone, &late).await;
    wait_until("late device gets the battery", || {
        late.engine
            .devices()
            .iter()
            .any(|d| d.status.battery.is_some_and(|b| b.level == 64))
    })
    .await;
}

fn shares_hotspot(node: &Node, id: DeviceId) -> Option<bool> {
    node.engine.devices().iter().find(|d| d.id == id).and_then(|d| d.status.hotspot_share)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phone_says_over_bluetooth_whether_it_shares_its_hotspot() {
    let phone = node("Phone").await;
    let mac = node("Mac").await;
    pair(&phone, &mac).await;
    let (phone_id, mac_id) = (phone.engine.id(), mac.engine.id());
    wait_until("the Bluetooth key", || mac.engine.ble_ready(&phone_id) && phone.engine.ble_ready(&mac_id)).await;
    wait_until("connected", || online(&phone, mac_id) && online(&mac, phone_id)).await;
    phone.engine.update_status(Status { hotspot_share: Some(true), ..Default::default() }).await;
    wait_until("the switch over QUIC", || shares_hotspot(&mac, phone_id) == Some(true)).await;

    // The Mac opens the link and says hello first; it has nothing of its status for the air.
    for chunk in mac.engine.ble_hello(&phone_id, 180) {
        phone.engine.ble_receive("mac", &chunk).await;
    }
    assert!(mac.engine.ble_take_outbox(&phone_id, 180).is_empty());
    // The phone answers with its hello, and then the switch. That frame must come after the hello and open: one numbered below the
    // hello would be dropped as a replay.
    for chunk in phone.engine.ble_hello(&mac_id, 180) {
        mac.engine.ble_receive("phone", &chunk).await;
    }
    let after_hello = phone.engine.ble_take_outbox(&mac_id, 180);
    assert!(!after_hello.is_empty(), "the switch waits for the link after the hello");
    let mut opened = false;
    for chunk in after_hello {
        opened |= mac.engine.ble_receive("phone", &chunk).await == Some(phone_id);
    }
    assert!(opened, "the Mac takes the switch from the air");
    assert_eq!(shares_hotspot(&mac, phone_id), Some(true));

    // A change goes over the link too, also while the connection looks up: on the phone it can outlive the Mac's network for a while.
    // Other news does not: only the switch may cross.
    phone
        .engine
        .update_status(Status { battery: Some(Battery { level: 40, charging: false, power_save: false }), ..Default::default() })
        .await;
    assert!(phone.engine.ble_take_outbox(&mac_id, 180).is_empty());
    phone.engine.update_status(Status { hotspot_share: Some(false), ..Default::default() }).await;
    let change = phone.engine.ble_take_outbox(&mac_id, 180);
    assert!(!change.is_empty(), "the switch goes over the link as well");
    let mut opened = false;
    for chunk in change {
        opened |= mac.engine.ble_receive("phone", &chunk).await == Some(phone_id);
    }
    assert!(opened, "the Mac takes the change from the air");
    assert_eq!(shares_hotspot(&mac, phone_id), Some(false));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_third_device_finds_the_first_through_the_second() {
    let phone = node("Phone").await;
    let mac = node("Mac").await;
    let laptop = node("Laptop").await;

    // The phone and the laptop never pair with each other.
    pair(&phone, &mac).await;
    wait_until("phone and mac connect", || online(&phone, mac.engine.id())).await;
    pair(&mac, &laptop).await;

    wait_until("phone learns about the laptop", || {
        phone.engine.devices().iter().any(|d| d.id == laptop.engine.id())
    })
    .await;
    wait_until("laptop and phone connect directly", || {
        online(&phone, laptop.engine.id()) && online(&laptop, phone.engine.id())
    })
    .await;
    assert_eq!(laptop.engine.devices().len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_removed_device_is_disconnected_and_cannot_return() {
    let phone = node("Phone").await;
    let mac = node("Mac").await;
    let laptop = node("Laptop").await;
    pair(&phone, &mac).await;
    pair(&phone, &laptop).await;
    wait_until("all connected", || {
        online(&phone, mac.engine.id()) && online(&phone, laptop.engine.id()) && online(&mac, laptop.engine.id())
    })
    .await;

    let mut laptop_events = laptop.engine.subscribe();
    mac.engine.remove_device(laptop.engine.id()).await.unwrap();

    // The removal spreads to the phone, and the laptop learns it is out.
    wait_until("phone forgets the laptop", || {
        phone.engine.devices().iter().all(|d| d.id != laptop.engine.id())
    })
    .await;
    expect(&mut laptop_events, "laptop removed", |e| matches!(e, Event::RemovedFromCircle).then_some(())).await;
    assert!(!laptop.engine.is_member());
    wait_until("mac no longer online with laptop", || !online(&mac, laptop.engine.id())).await;

    // It keeps trying, and keeps being refused.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(!online(&mac, laptop.engine.id()));
    assert!(!online(&phone, laptop.engine.id()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stranger_is_dropped_before_anything_is_processed() {
    use tandem_core::identity::Identity;
    use tandem_core::net;
    use tandem_core::tls::{ALPN_MAIN, Tuning};

    let phone = node("Phone").await;
    // Who the phone is, as a scanner of its QR code would know.
    let offer = phone.engine.create_pairing_offer().unwrap();
    assert!(offer.uri.starts_with("tandem://pair/1?d="));

    let stranger = Identity::generate().unwrap();
    let endpoint = net::make_endpoint(&stranger, 0, Tuning::default()).unwrap();
    let addr: std::net::SocketAddr = format!("127.0.0.1:{}", phone.engine.port()).parse().unwrap();
    // The stranger does not know the phone's key, so it cannot pin it and connects blind.
    let connection = net::dial(&endpoint, &stranger, None, ALPN_MAIN, addr, Tuning::default(), Duration::from_secs(5))
        .await
        .unwrap();
    let reason = tokio::time::timeout(Duration::from_secs(5), connection.closed()).await.unwrap();
    match reason {
        quinn::ConnectionError::ApplicationClosed(close) => assert_eq!(u64::from(close.error_code), 1),
        other => panic!("expected the phone to close the connection, got {other:?}"),
    }
    assert!(phone.engine.devices().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_dialer_refuses_a_server_with_the_wrong_key() {
    use tandem_core::identity::Identity;
    use tandem_core::net;
    use tandem_core::tls::{ALPN_MAIN, Tuning};

    let phone = node("Phone").await;
    let me = Identity::generate().unwrap();
    let endpoint = net::make_endpoint(&me, 0, Tuning::default()).unwrap();
    let addr: std::net::SocketAddr = format!("127.0.0.1:{}", phone.engine.port()).parse().unwrap();
    let someone_else = Identity::generate().unwrap().public_key();
    let result = net::dial(&endpoint, &me, Some(someone_else), ALPN_MAIN, addr, Tuning::default(), Duration::from_secs(5)).await;
    assert!(result.is_err(), "the handshake must fail when the key is not the pinned one");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_circle_survives_a_restart() {
    let phone = node("Phone").await;
    let mac = node("Mac").await;
    pair(&phone, &mac).await;
    let mac_id = mac.engine.id();
    phone.engine.shutdown().await;

    // Start the phone again from the same folder.
    let mut cfg = EngineConfig::new(&phone.data, "Phone");
    cfg.port = 0;
    cfg.enable_mdns = false;
    cfg.loopback = true;
    let secrets = Arc::new(FileSecretStore::new(Store::new(&phone.data).unwrap()));
    let files = Arc::new(DesktopFiles { download_dir: phone.downloads.clone() });
    let again = Engine::start(cfg, secrets, files).await.unwrap();
    assert_eq!(again.devices().len(), 1);
    assert_eq!(again.devices()[0].id, mac_id);

    // It must also find its way back on its own, from the addresses it saved.
    wait_until("phone reconnects after a restart", || {
        again.devices().iter().any(|d| d.id == mac_id && d.online)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_that_was_chosen_survives_a_restart() {
    let laptop = node("linux-laptop").await;
    laptop.engine.rename_self("Linux Laptop").await.unwrap();
    laptop.engine.shutdown().await;

    // Started again with the name of the machine, as the apps do: the name that was chosen stays.
    let mut cfg = EngineConfig::new(&laptop.data, "linux-laptop");
    cfg.port = 0;
    cfg.enable_mdns = false;
    cfg.loopback = true;
    let secrets = Arc::new(FileSecretStore::new(Store::new(&laptop.data).unwrap()));
    let files = Arc::new(DesktopFiles { download_dir: laptop.downloads.clone() });
    let again = Engine::start(cfg, secrets, files).await.unwrap();
    assert_eq!(again.name(), "Linux Laptop");
}

/// A thread pool of its own for one device, so everything that device is doing can be dropped at once.
struct Lane(Option<tokio::runtime::Runtime>);

impl Lane {
    fn new() -> Lane {
        Lane(Some(tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap()))
    }

    fn spawn<F>(&self, future: F) -> tokio::task::JoinHandle<F::Output>
    where
        F: std::future::Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.0.as_ref().unwrap().spawn(future)
    }

    /// Like a process that is killed: nothing runs any more and nobody is told. Back when everything of it is gone, so a test
    /// does not have to guess with a pause how long that took.
    async fn kill(mut self) {
        let runtime = self.0.take().unwrap();
        tokio::task::spawn_blocking(move || runtime.shutdown_timeout(Duration::from_secs(10))).await.unwrap();
    }
}

impl Drop for Lane {
    fn drop(&mut self) {
        // A runtime cannot be dropped inside async code, which is where a test ends.
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

/// An app that is updated or killed says no goodbye, so the other end keeps a connection nobody answers on until
/// the idle timeout (45 seconds here, 70 on Android). The device that comes back must not have to wait for that.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_device_that_was_killed_gets_back_in_before_the_old_connection_times_out() {
    let (lane_a, lane_b) = (Lane::new(), Lane::new());
    let a = lane_a.spawn(node("A")).await.unwrap();
    let b = lane_b.spawn(node("B")).await.unwrap();
    let offer = a.engine.create_pairing_offer().unwrap();
    let scanning = b.engine.clone();
    lane_b.spawn(async move { scanning.pair_with_uri(&offer.uri).await.unwrap() }).await.unwrap();
    wait_until("connected", || online(&a, b.engine.id()) && online(&b, a.engine.id())).await;

    // The connection that survives two devices dialing each other is the one dialed by the lower id, so the
    // device with the higher id is the one that gets turned away when it comes back, and the one to kill.
    let (low, high, high_name, high_lane, _low_lane) =
        if a.engine.id() < b.engine.id() { (a, b, "B", lane_b, lane_a) } else { (b, a, "A", lane_a, lane_b) };
    let low_id = low.engine.id();
    let high_id = high.engine.id();
    high_lane.kill().await;
    assert!(online(&low, high_id), "nobody told it, so as far as it knows the connection is fine");

    let mut cfg = EngineConfig::new(&high.data, high_name);
    cfg.port = 0;
    cfg.enable_mdns = false;
    cfg.loopback = true;
    let secrets = Arc::new(FileSecretStore::new(Store::new(&high.data).unwrap()));
    let files = Arc::new(DesktopFiles { download_dir: high.downloads.clone() });
    let again = Engine::start(cfg, secrets, files).await.unwrap();
    assert_eq!(again.id(), high_id);
    again.add_address(&low_id, &format!("127.0.0.1:{}", low.engine.port())).unwrap();
    // Only a new connection can bring this: the old one is dead.
    again
        .update_status(Status { battery: Some(Battery { level: 77, charging: false, power_save: false }), ..Default::default() })
        .await;
    wait_until("the device that came back is heard again", || {
        low.engine.devices().iter().any(|d| d.id == high_id && d.status.battery.is_some_and(|b| b.level == 77))
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_circle_members_can_sign_for_the_hotspot() {
    use tandem_core::hotspot::{ACTION_ON, AUTH_PREFIX, auth_message};

    let phone = node("Phone").await;
    let mac = node("Mac").await;
    let stranger = node("Stranger").await;
    pair(&phone, &mac).await;

    let mac_id = mac.engine.id().to_string();
    let challenge = [9u8; 16];
    let message = auth_message(&challenge, &mac_id, ACTION_ON, 1_700_000_000_000);
    let signature = mac.engine.sign_message(&message);
    assert_eq!(signature.len(), 64);

    assert!(phone.engine.verify_member(&mac.engine.id(), &message, &signature));

    // A different challenge, action, time or device id makes it a different message.
    let other_challenge = auth_message(&[8u8; 16], &mac_id, ACTION_ON, 1_700_000_000_000);
    assert!(!phone.engine.verify_member(&mac.engine.id(), &other_challenge, &signature));
    let other_action = auth_message(&challenge, &mac_id, 2, 1_700_000_000_000);
    assert!(!phone.engine.verify_member(&mac.engine.id(), &other_action, &signature));
    let other_time = auth_message(&challenge, &mac_id, ACTION_ON, 1_700_000_000_001);
    assert!(!phone.engine.verify_member(&mac.engine.id(), &other_time, &signature));

    // A signature that was cut short or damaged.
    assert!(!phone.engine.verify_member(&mac.engine.id(), &message, &signature[..63]));
    assert!(!phone.engine.verify_member(&mac.engine.id(), &message, &[]));
    let mut flipped = signature.clone();
    flipped[10] ^= 1;
    assert!(!phone.engine.verify_member(&mac.engine.id(), &message, &flipped));

    // A valid signature from someone outside the circle, and one that claims to be the mac.
    let stranger_signature = stranger.engine.sign_message(&message);
    assert!(!phone.engine.verify_member(&stranger.engine.id(), &message, &stranger_signature));
    assert!(!phone.engine.verify_member(&mac.engine.id(), &message, &stranger_signature));

    // The same key signing other bytes (a circle statement, say) is not a request.
    let mut other_purpose = b"tandem-circle-statement-v1".to_vec();
    other_purpose.extend_from_slice(&message[AUTH_PREFIX.len()..]);
    let cross = mac.engine.sign_message(&other_purpose);
    assert!(!phone.engine.verify_member(&mac.engine.id(), &message, &cross));

    // Once the mac is removed its old signatures stop working.
    phone.engine.remove_device(mac.engine.id()).await.unwrap();
    assert!(!phone.engine.verify_member(&mac.engine.id(), &message, &signature));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_removed_device_vouches_for_nobody() {
    use tandem_core::hotspot::{ACTION_ON, auth_message};

    let phone = node("Phone").await;
    let mac = node("Mac").await;
    pair(&phone, &mac).await;
    wait_until("connected", || online(&phone, mac.engine.id()) && online(&mac, phone.engine.id())).await;

    let message = auth_message(&[1u8; 16], &mac.engine.id().to_string(), ACTION_ON, 5);
    let signature = mac.engine.sign_message(&message);
    assert!(phone.engine.verify_member(&mac.engine.id(), &message, &signature));

    phone.engine.remove_device(mac.engine.id()).await.unwrap();
    wait_until("mac learns it was removed", || !mac.engine.is_member()).await;

    // The mac no longer trusts anyone, not even the phone that removed it.
    let from_phone = phone.engine.sign_message(&message);
    assert!(!mac.engine.verify_member(&phone.engine.id(), &message, &from_phone));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn add_address_reconnects_without_waiting_for_the_backoff() {
    let phone = node("Phone").await;
    let mac = node("Mac").await;
    pair(&phone, &mac).await;
    wait_until("connected", || online(&phone, mac.engine.id()) && online(&mac, phone.engine.id())).await;
    let mac_id = mac.engine.id();

    mac.engine.shutdown().await;
    wait_until("phone notices the mac is gone", || !online(&phone, mac_id)).await;

    // The mac comes back on another port and has forgotten where the phone is, like a
    // Mac that just joined the phone's hotspot.
    let _ = std::fs::remove_file(mac.data.join("addresses.cbor"));
    let mut cfg = EngineConfig::new(&mac.data, "Mac");
    cfg.port = 0;
    cfg.enable_mdns = false;
    cfg.loopback = true;
    let secrets = Arc::new(FileSecretStore::new(Store::new(&mac.data).unwrap()));
    let files = Arc::new(DesktopFiles { download_dir: mac.downloads.clone() });
    let back = Engine::start(cfg, secrets, files).await.unwrap();
    assert_eq!(back.id(), mac_id);

    // Nothing to dial, so nothing happens yet.
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(!online(&phone, mac_id));

    let addr = format!("127.0.0.1:{}", back.port());
    phone.engine.add_address(&mac_id, &addr).unwrap();
    wait_until("phone reaches the mac at the new address", || online(&phone, mac_id)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn add_address_refuses_strangers_and_nonsense() {
    let phone = node("Phone").await;
    let stranger = node("Stranger").await;
    let err = phone.engine.add_address(&stranger.engine.id(), "127.0.0.1:47820").unwrap_err();
    assert!(matches!(err, tandem_core::Error::NotTrusted));

    let mac = node("Mac").await;
    pair(&phone, &mac).await;
    assert!(phone.engine.add_address(&mac.engine.id(), "not an address").is_err());
    assert!(phone.engine.add_address(&mac.engine.id(), "192.168.43.1").is_err());
    assert!(phone.engine.add_address(&mac.engine.id(), "192.168.43.1:47820").is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bluetooth_frames_carry_a_clipboard_and_refuse_a_replay() {
    use tandem_core::proto::{ClipboardMsg, Msg};

    let phone = node("Phone").await;
    let mac = node("Mac").await;
    pair(&phone, &mac).await;
    wait_until("connected", || online(&phone, mac.engine.id()) && online(&mac, phone.engine.id())).await;
    // The key is made when they first connect over the network.
    wait_until("both hold the Bluetooth key", || {
        phone.engine.ble_ready(&mac.engine.id()) && mac.engine.ble_ready(&phone.engine.id())
    })
    .await;

    // Each side says hello on the new link, which marks the link as that device's.
    let link = "aa:bb";
    for chunk in phone.engine.ble_hello(&mac.engine.id(), 40) {
        mac.engine.ble_receive(link, &chunk).await;
    }
    for chunk in mac.engine.ble_hello(&phone.engine.id(), 40) {
        phone.engine.ble_receive(link, &chunk).await;
    }

    let mut mac_events = mac.engine.subscribe();
    let text = "over the air ".repeat(40);
    let msg = Msg::Clipboard(ClipboardMsg { id: 1, ts: 1, text: text.clone(), is_url: false });
    assert!(phone.engine.ble_send(&mac.engine.id(), msg));
    let chunks = phone.engine.ble_take_outbox(&mac.engine.id(), 40);
    assert!(chunks.len() > 5, "a message this size needs several writes");
    let mut sender = None;
    for chunk in &chunks {
        sender = mac.engine.ble_receive(link, chunk).await.or(sender);
    }
    assert_eq!(sender, Some(phone.engine.id()));
    let got = expect(&mut mac_events, "clipboard over Bluetooth", |e| match e {
        Event::Clipboard { text, .. } => Some(text.clone()),
        _ => None,
    })
    .await;
    assert_eq!(got, text);

    // The same writes again are a replay and do nothing.
    let mut replayed = None;
    for chunk in &chunks {
        replayed = mac.engine.ble_receive(link, chunk).await.or(replayed);
    }
    assert_eq!(replayed, None);
    let again = tokio::time::timeout(Duration::from_millis(500), async {
        loop {
            if let Ok(Event::Clipboard { .. }) = mac_events.recv().await {
                return true;
            }
        }
    })
    .await
    .is_ok();
    assert!(!again, "a replayed frame was handled");

    // A message that is not allowed over the air is refused before it is sealed.
    assert!(!phone.engine.ble_send(&mac.engine.id(), Msg::Ring { on: true }));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn players_and_their_commands_travel_both_ways() {
    use tandem_core::proto::{MediaAction, MediaPlayer, Msg};

    let phone = node("Phone").await;
    let mac = node("Mac").await;
    pair(&phone, &mac).await;
    wait_until("connected", || online(&phone, mac.engine.id()) && online(&mac, phone.engine.id())).await;

    let mut mac_events = mac.engine.subscribe();
    let mut phone_events = phone.engine.subscribe();

    let player = MediaPlayer {
        id: "com.spotify.music".into(),
        app: "Spotify".into(),
        title: "Blinding Lights".into(),
        artist: "The Weeknd".into(),
        album: "After Hours".into(),
        playing: true,
        position_ms: Some(42_000),
        duration_ms: Some(200_000),
        can_prev: true,
        can_next: true,
        can_seek: true,
        art: 7,
    };
    let reached = phone.engine.send_msg(&[mac.engine.id()], Msg::MediaPlayers { players: vec![player.clone()] }).await;
    assert_eq!(reached, vec![mac.engine.id()]);
    let got = expect(&mut mac_events, "the phone's players", |e| match e {
        Event::MediaPlayers { players, .. } => Some(players.clone()),
        _ => None,
    })
    .await;
    assert_eq!(got, vec![player]);

    phone
        .engine
        .send_msg(&[mac.engine.id()], Msg::MediaArt { key: 7, jpeg: serde_bytes::ByteBuf::from(vec![0xFF, 0xD8, 1, 2, 3]) })
        .await;
    let (key, size) = expect(&mut mac_events, "the cover", |e| match e {
        Event::MediaArt { key, jpeg, .. } => Some((*key, jpeg.len())),
        _ => None,
    })
    .await;
    assert_eq!((key, size), (7, 5));

    // The Mac pauses it: the command reaches the phone with what it needs.
    mac.engine
        .send_msg(
            &[phone.engine.id()],
            Msg::MediaCommand { player: "com.spotify.music".into(), action: MediaAction::Seek, position_ms: Some(90_000) },
        )
        .await;
    let (who, action, at) = expect(&mut phone_events, "the command", |e| match e {
        Event::MediaCommand { player, action, position_ms, .. } => Some((player.clone(), *action, *position_ms)),
        _ => None,
    })
    .await;
    assert_eq!((who.as_str(), action, at), ("com.spotify.music", MediaAction::Seek, Some(90_000)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sound_travels_as_datagrams_and_arrives_in_order() {
    use std::sync::Mutex;
    use tandem_core::engine::AudioSink;
    use tandem_core::proto::Msg;

    struct Collect(Mutex<Vec<(u8, u32, Vec<u8>)>>);
    impl AudioSink for Collect {
        fn audio(&self, _from: DeviceId, stream: u8, seq: u32, pcm: &[u8]) {
            self.0.lock().unwrap().push((stream, seq, pcm.to_vec()));
        }
    }

    let mac = node("Mac").await;
    let phone = node("Phone").await;
    pair(&mac, &phone).await;
    wait_until("connected", || online(&mac, phone.engine.id()) && online(&phone, mac.engine.id())).await;

    let heard = Arc::new(Collect(Mutex::new(Vec::new())));
    phone.engine.set_audio_sink(heard.clone());
    let mut phone_events = phone.engine.subscribe();

    mac.engine.send_msg(&[phone.engine.id()], Msg::AudioStart { stream: 3, sample_rate: 48_000, channels: 2 }).await;
    let (stream, rate, channels) = expect(&mut phone_events, "the start", |e| match e {
        Event::AudioStart { stream, sample_rate, channels, .. } => Some((*stream, *sample_rate, *channels)),
        _ => None,
    })
    .await;
    assert_eq!((stream, rate, channels), (3, 48_000, 2));

    // Packets as large as the path allows, a whole number of 4 byte frames each.
    let limit = mac.engine.audio_payload_limit(&phone.engine.id()) / 4 * 4;
    assert!(limit >= 400, "a datagram should carry at least a few milliseconds of sound, got {limit}");
    assert!(limit <= tandem_core::session::AUDIO_PAYLOAD_MAX, "a packet must also fit a connection that just took over, got {limit}");
    let packet = |n: u32| -> Vec<u8> { (0..limit).map(|i| (i as u32 + n) as u8).collect() };
    // In small bursts, as a capture hands over a few packets at a time: a burst is waited for before the next goes, so a runner that
    // stalls does not drop datagrams this test has no say over. Within a burst they go back to back and must still arrive in order.
    for burst in 0..10u32 {
        for seq in burst * 4..burst * 4 + 4 {
            mac.engine.send_audio(&phone.engine.id(), 3, seq, &packet(seq)).unwrap();
        }
        wait_until("the burst", || heard.0.lock().unwrap().len() >= (burst as usize + 1) * 4).await;
    }
    wait_until("the packets arrive", || heard.0.lock().unwrap().len() >= 40).await;
    let got = heard.0.lock().unwrap().clone();
    // Loopback does not lose or reorder, so what went in is what comes out.
    assert_eq!(got.len(), 40);
    for (index, (stream, seq, pcm)) in got.iter().enumerate() {
        assert_eq!((*stream, *seq), (3, index as u32));
        assert_eq!(pcm, &packet(index as u32));
    }

    mac.engine.send_msg(&[phone.engine.id()], Msg::AudioStop { stream: 3 }).await;
    let stopped = expect(&mut phone_events, "the stop", |e| match e {
        Event::AudioStop { stream, .. } => Some(*stream),
        _ => None,
    })
    .await;
    assert_eq!(stopped, 3);

    // A start with a sample rate nobody has is a mistake and is dropped.
    mac.engine.send_msg(&[phone.engine.id()], Msg::AudioStart { stream: 4, sample_rate: 5, channels: 9 }).await;
    let junk = tokio::time::timeout(Duration::from_millis(500), async {
        loop {
            if let Ok(Event::AudioStart { .. }) = phone_events.recv().await {
                return true;
            }
        }
    })
    .await
    .is_ok();
    assert!(!junk, "an impossible format was passed on");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cancelled_transfer_ends_as_cancelled_and_leaves_no_file() {
    let phone = node("Phone").await;
    let mac = node("Mac").await;
    pair(&phone, &mac).await;
    wait_until("connected", || online(&phone, mac.engine.id()) && online(&mac, phone.engine.id())).await;
    mac.engine.set_device_settings(&phone.engine.id(), DeviceSettings { auto_accept: false, ..Default::default() }).unwrap();

    let source_dir = tempfile::tempdir().unwrap();
    let path = source_dir.path().join("photo.bin");
    std::fs::write(&path, random_bytes(2 * 1024 * 1024, 5)).unwrap();
    let mut mac_events = mac.engine.subscribe();
    phone
        .engine
        .send_files(
            &[mac.engine.id()],
            vec![OutgoingFile { source: path.to_string_lossy().into_owned(), name: "photo.bin".into(), size: 0, mime: "image/png".into() }],
            ShareOrigin::Files,
        )
        .await
        .unwrap();
    let offer_id = expect(&mut mac_events, "offer", |e| match e {
        Event::ShareOffered { offer, .. } => Some(offer.id),
        _ => None,
    })
    .await;

    // The person stops it on the receiving side, and then the files are not taken.
    mac.engine.cancel_transfer(phone.engine.id(), offer_id, true).await;
    mac.engine.accept_offer(phone.engine.id(), offer_id).unwrap();
    let done = expect(&mut mac_events, "finished as cancelled", |e| match e {
        Event::Finished(done) if done.incoming => Some(done.clone()),
        _ => None,
    })
    .await;
    assert_eq!(done.error.as_deref(), Some("cancelled"));
    assert!(!mac.downloads.join("photo.bin").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn focus_is_followed_without_an_echo_and_reaches_a_device_that_comes_later() {
    use tandem_core::focus::{CAP_FOLLOW, CAP_SHARE};
    let caps = [CAP_SHARE, CAP_FOLLOW];
    let phone = node_with_caps("Phone", &caps).await;
    let mac = node_with_caps("Mac", &caps).await;
    for node in [&phone, &mac] {
        node.engine.set_focus_sharing(true, true);
        node.engine.focus_local(false, "").await;
    }
    pair(&phone, &mac).await;
    wait_until("connected", || online(&phone, mac.engine.id()) && online(&mac, phone.engine.id())).await;

    let mut phone_events = phone.engine.subscribe();
    let mut mac_events = mac.engine.subscribe();
    mac.engine.focus_local(true, "Work").await;
    let (origin, on, name) = expect(&mut phone_events, "the focus of the mac", |e| match e {
        Event::Focus { origin, on, name, .. } => Some((*origin, *on, name.clone())),
        _ => None,
    })
    .await;
    assert_eq!((origin, on, name.as_str()), (mac.engine.id(), true, "Work"));

    // The phone turns its own mode on, which its app reads back as a change: that must not travel back.
    phone.engine.focus_local(true, "").await;
    let echoed = tokio::time::timeout(Duration::from_millis(600), async {
        loop {
            if let Ok(Event::Focus { .. }) = mac_events.recv().await {
                return;
            }
        }
    })
    .await;
    assert!(echoed.is_err(), "the phone sent the focus back");
    // Each one shows the other as in Do Not Disturb.
    wait_until("the mac sees the phone's do not disturb", || {
        mac.engine.devices().iter().any(|d| d.id == phone.engine.id() && d.status.dnd == Some(true))
    })
    .await;

    // A laptop that joins afterwards hears the newest change when it connects, and follows the Mac.
    let laptop = node_with_caps("Laptop", &caps).await;
    laptop.engine.set_focus_sharing(true, true);
    let mut laptop_events = laptop.engine.subscribe();
    pair(&phone, &laptop).await;
    let (origin, on) = expect(&mut laptop_events, "the focus on joining", |e| match e {
        Event::Focus { origin, on, .. } => Some((*origin, *on)),
        _ => None,
    })
    .await;
    assert_eq!((origin, on), (mac.engine.id(), true));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_was_copied_while_the_phone_was_away_is_there_when_it_comes_back() {
    let phone = node("Phone").await;
    let mac = node("Mac").await;
    pair(&phone, &mac).await;
    let (phone_id, mac_id) = (phone.engine.id(), mac.engine.id());
    wait_until("both online", || online(&mac, phone_id) && online(&phone, mac_id)).await;
    phone.engine.shutdown().await;
    wait_until("the mac sees the phone go", || !online(&mac, phone_id)).await;

    // Copied twice on the Mac while the phone sleeps: the last one is the one that counts.
    mac.engine.clipboard_changed("first, while away", false).await;
    mac.engine.clipboard_changed("copied while the phone slept", false).await;

    let mut cfg = EngineConfig::new(&phone.data, "Phone");
    cfg.port = 0;
    cfg.enable_mdns = false;
    cfg.loopback = true;
    let secrets = Arc::new(FileSecretStore::new(Store::new(&phone.data).unwrap()));
    let files = Arc::new(DesktopFiles { download_dir: phone.downloads.clone() });
    let again = Engine::start(cfg, secrets, files).await.unwrap();
    let mut events = again.subscribe();
    let text = expect(&mut events, "the clipboard the phone missed", |e| match e {
        Event::Clipboard { text, .. } => Some(text.clone()),
        _ => None,
    })
    .await;
    assert_eq!(text, "copied while the phone slept");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_on_the_phone_meanwhile_is_not_undone_by_the_one_it_missed() {
    let phone = node("Phone").await;
    let mac = node("Mac").await;
    pair(&phone, &mac).await;
    let phone_id = phone.engine.id();
    wait_until("online", || online(&mac, phone_id)).await;
    phone.engine.shutdown().await;
    wait_until("the mac sees the phone go", || !online(&mac, phone_id)).await;
    mac.engine.clipboard_changed("old, from the mac", false).await;
    tokio::time::sleep(Duration::from_millis(2_500)).await;

    let mut cfg = EngineConfig::new(&phone.data, "Phone");
    cfg.port = 0;
    cfg.enable_mdns = false;
    cfg.loopback = true;
    let secrets = Arc::new(FileSecretStore::new(Store::new(&phone.data).unwrap()));
    let files = Arc::new(DesktopFiles { download_dir: phone.downloads.clone() });
    let again = Engine::start(cfg, secrets, files).await.unwrap();
    // The person copied on the phone itself before it reached the Mac again.
    again.clipboard_changed("newer, on the phone", false).await;
    let mut events = again.subscribe();
    let arrived = tokio::time::timeout(Duration::from_secs(6), async {
        loop {
            if let Ok(Event::Clipboard { text, .. }) = events.recv().await {
                return text;
            }
        }
    })
    .await;
    assert!(arrived.is_err(), "the older clipboard of the mac replaced the newer one of the phone: {arrived:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn on_mobile_data_a_large_file_waits_for_the_person() {
    let phone = node("Phone").await;
    let mac = node("Mac").await;
    pair(&phone, &mac).await;
    wait_until("connected", || online(&phone, mac.engine.id()) && online(&mac, phone.engine.id())).await;
    phone.engine.set_metered(true);

    let source_dir = tempfile::tempdir().unwrap();
    let send = |name: &str, size: usize, seed: u8| {
        let path = source_dir.path().join(name);
        std::fs::write(&path, random_bytes(size, seed)).unwrap();
        vec![OutgoingFile { source: path.to_string_lossy().into_owned(), name: name.to_string(), size: 0, mime: "image/png".into() }]
    };
    let mut phone_events = phone.engine.subscribe();

    // A copy: taken as always.
    mac.engine.send_files(&[phone.engine.id()], send("small.png", 200_000, 2), ShareOrigin::Clipboard).await.unwrap();
    expect(&mut phone_events, "the small copy arrived", |e| match e {
        Event::Finished(done) if done.incoming && done.name == "small.png" => Some(()),
        _ => None,
    })
    .await;

    // Larger than anything copied: it waits, until the person says yes.
    let report = mac.engine.send_files(&[phone.engine.id()], send("large.mov", 51 * 1024 * 1024, 3), ShareOrigin::Files).await.unwrap();
    let mac_id = mac.engine.id();
    wait_until("the large copy was offered", || phone.engine.offer_held(mac_id, report.offer)).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    while let Ok(event) = phone_events.try_recv() {
        assert!(!matches!(event, Event::Progress(_) | Event::Finished(_)), "nothing of it may come before the person says yes: {event:?}");
    }
    phone.engine.accept_offer(mac_id, report.offer).unwrap();
    expect(&mut phone_events, "the large copy arrived after yes", |e| match e {
        Event::Finished(done) if done.incoming && done.name == "large.mov" => Some(()),
        _ => None,
    })
    .await;
}
