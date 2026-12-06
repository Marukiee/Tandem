//! Starts the Tandem engine and hands it what only the app can give: where the identity is kept, where files go, and
//! somewhere to send the events. The engine is the same one the phone and the Mac use.

use std::path::Path;
use std::sync::Arc;

use tandem_core::ffi::{
    TandemConfig, TandemEngine, TandemError, TandemEvent, TandemEventSink, TandemFiles, TandemPlatform, TandemVault,
    tandem_init_logging,
};
use tandem_core::platform::{sanitize_name, unique_path};
use tandem_core::store::{FileSecretStore, SecretStore, Store};
use tauri::{AppHandle, Emitter, Manager};

use crate::{events, names, settings, state::AppState};

/// The identity key lives in a file in the profile of the person, as it does for the command line daemon.
struct Vault(FileSecretStore);

impl TandemVault for Vault {
    fn load(&self) -> Result<Option<Vec<u8>>, TandemError> {
        self.0.load().map_err(|e| TandemError::Failed { reason: e.to_string() })
    }

    fn save(&self, secret: Vec<u8>) -> Result<(), TandemError> {
        self.0.save(&secret).map_err(|e| TandemError::Failed { reason: e.to_string() })
    }
}

/// The first time: Downloads, Documents and Desktop are offered to the other devices, as a phone offers its storage, so "Browse files"
/// is not empty. The core starts a computer with nothing offered (a machine without a screen should share nothing unseen); this app shows
/// what is offered in its settings, where it is changed. Only once, and only when nothing was chosen.
fn offer_usual_folders(app: &AppHandle, engine: &tandem_core::ffi::TandemEngine) {
    if settings::get(app).usual_folders_offered {
        return;
    }
    let mut policy = engine.file_default_policy();
    if policy.shares.is_empty() {
        policy.shares = tandem_core::ffi::tandem_default_shares();
        if let Err(error) = engine.set_file_default_policy(policy) {
            log::warn!("the usual folders could not be offered: {error}");
            return;
        }
    }
    settings::update(app, |s| s.usual_folders_offered = true);
}

struct Files {
    app: AppHandle,
}

fn io_failure(e: std::io::Error) -> TandemError {
    TandemError::Failed { reason: e.to_string() }
}

impl TandemFiles for Files {
    /// The file to send, as a descriptor the core takes over (Linux). On Windows the core opens the path itself and never asks.
    fn open_read(&self, source: String) -> Result<i32, TandemError> {
        #[cfg(unix)]
        {
            use std::os::fd::IntoRawFd;
            std::fs::File::open(&source).map(IntoRawFd::into_raw_fd).map_err(io_failure)
        }
        #[cfg(not(unix))]
        Err(TandemError::Failed { reason: format!("{source} is opened by path on Windows") })
    }

    fn store_download(&self, temp_path: String, name: String, _mime: String) -> Result<String, TandemError> {
        let dir = settings::download_dir(&self.app);
        std::fs::create_dir_all(&dir).map_err(io_failure)?;
        let target = unique_path(&dir, &names::windows_safe(&sanitize_name(&name)));
        let temp = Path::new(&temp_path);
        if std::fs::rename(temp, &target).is_err() {
            // Another drive: copy, then drop the temporary file.
            std::fs::copy(temp, &target).map_err(io_failure)?;
            let _ = std::fs::remove_file(temp);
        }
        crate::zone::mark_from_elsewhere(&target);
        Ok(target.to_string_lossy().into_owned())
    }
}

struct Sink {
    app: AppHandle,
}

impl TandemEventSink for Sink {
    fn on_event(&self, event: TandemEvent) {
        events::handle(&self.app, event);
    }
}

pub fn start(app: AppHandle) {
    // The engine opens its socket and announces itself on the network, so it starts off the main thread.
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        log::info!("the engine is starting");
        let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| build(&app)))
            .unwrap_or_else(|panic| Err(format!("the engine panicked while starting: {}", panic_text(&*panic))));
        match built {
            Ok(engine) => {
                engine.set_media_viewer(Arc::new(crate::live::Viewer { app: app.clone() }));
                engine.set_camera_stream(if crate::settings::get(&app).camera_to_obs { tandem_core::ffi::tandem_camera_stream_port() } else { 0 });
                engine.set_audio_sink(Arc::new(crate::sound::Sink));
                #[cfg(feature = "screen-host")]
                engine.set_media_host(Arc::new(crate::host::Host::new(app.clone())));
                log::info!("the engine runs as {} on port {}", engine.name(), engine.port());
                // A file for a device that is away waits in the journal and goes when it is back (P3), the same on every system.
                engine.set_queue_offline(true);
                offer_usual_folders(&app, &engine);
                *state.engine.write().unwrap() = Some(engine);
                crate::bluetooth::start(&app);
                crate::features::start(&app);
                crate::wifi::start(&app);
                crate::focus::start(&app);
                events::refresh_devices(&app);
                crate::halfway::refresh(&app);
                crate::underway::refresh(&app);
                let _ = app.emit("engine-ready", ());
            }
            Err(reason) => {
                log::error!("the engine did not start: {reason}");
                *state.error.lock().unwrap() = Some(reason.clone());
                let _ = app.emit("engine-error", reason);
            }
        }
    });
}

fn panic_text(panic: &(dyn std::any::Any + Send)) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|text| text.to_string())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "no message".to_string())
}

fn build(app: &AppHandle) -> Result<Arc<TandemEngine>, String> {
    let data_dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    tandem_winsys::ownonly::dir(&data_dir).map_err(|e| e.to_string())?;
    // Files that an older version made with the mode of the day.
    for name in ["clip_history.json", "settings.json", "sidebar.json"] {
        tandem_winsys::ownonly::tighten_file(&data_dir.join(name));
    }
    let store = Store::new(&data_dir).map_err(|e| e.to_string())?;
    let name = hostname::get().ok().and_then(|h| h.into_string().ok()).unwrap_or_else(|| if cfg!(windows) { "Windows PC".to_string() } else { "Linux PC".to_string() });
    tandem_init_logging(false);
    // What this computer can show of itself: its screen where it can be photographed, and the mouse and keyboard where they can be played.
    let mut caps: Vec<String> = vec![
        "clipboard".into(),
        "share".into(),
        "notify".into(),
        "input".into(),
        "battery".into(),
        "media".into(),
        "screen.view".into(),
        // Can show a screen that another computer makes for this one (a request of its person, see `MediaOffered`).
        "screen.extend.view".into(),
        "camera.view".into(),
        // Answers the pings of a computer that has its pointer (see `pointer_share`), so it can tell a link that went quiet.
        "pointer.ping".into(),
        // Says by itself whether it can take a pointer right now (see `pointer_ready`), so the main computer does not send one that
        // would be handed straight back.
        "pointer.ready".into(),
        // Plays a sound when another device looks for it, and says when it rings and stops (see `find.rs`).
        "ring".into(),
        // Shows the text messages of a phone (see `messages`), so the phone tells this computer what changes.
        "sms.view".into(),
        // Plays the sound another device sends it (see `sound`), and sends its own to one it is told to (see `output`).
        "audio.play".into(),
        "audio.send".into(),
    ];
    // Becomes the Bluetooth speaker of a paired phone when the phone asks (see `btspeaker`), so the phone needs no question.
    if crate::btspeaker::available() {
        caps.push("audio.bt_sink".into());
    }
    // Listens to the sound of another computer that wants to know on which side this one stands (see `side.rs`).
    if crate::side::can_listen() {
        caps.push("side.listen".into());
    }
    // Takes messages over Bluetooth from a computer that has no network to this one (the Linux app, where BlueZ is).
    if settings::get(app).ble_messages && crate::bluetooth::available() {
        caps.push("ble.link".into());
    }
    // Says which Wi-Fi it is on and hands over its password when its person says yes, and joins one another computer hands over.
    if crate::wifi::available() {
        caps.push("wifi.share".into());
        caps.push("wifi.join".into());
    }
    #[cfg(feature = "screen-host")]
    if settings::get(app).screen_host && crate::host::available() {
        caps.push("screen.host".into());
        // A second screen made for another computer, where the desktop can make one.
        if crate::host::extend_available() {
            caps.push("screen.extend".into());
            // Made again in the other shape when the device is turned (see `host::capture_loop`).
            caps.push("screen.extend.turn".into());
        }
        if crate::host::control_available() {
            caps.push("screen.control".into());
        }
    }
    caps.extend(crate::focus::caps());
    let config = TandemConfig {
        data_dir: data_dir.to_string_lossy().into_owned(),
        device_name: name,
        platform: if cfg!(windows) { TandemPlatform::Windows } else { TandemPlatform::Linux },
        model: None,
        app_version: app.package_info().version.to_string(),
        port: 47820,
        enable_mdns: true,
        caps,
    };
    let engine = TandemEngine::start(
        config,
        Arc::new(Vault(FileSecretStore::new(store))),
        Arc::new(Files { app: app.clone() }),
        Arc::new(Sink { app: app.clone() }),
    )
    .map_err(|e| e.to_string())?;
    engine.serve_notify(data_dir.to_string_lossy().into_owned());
    Ok(engine)
}
