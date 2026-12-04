//! A device set inactive for the whole circle, or this computer itself (see `tandem_core::inactive`). The core already lets nothing but
//! ringing through. What is left for the app: switching it, showing it, and stopping what was running with that device when it went
//! quiet, so no window, sound or pointer hangs on a link that carries nothing. Nothing starts again by itself when it is active again.

use std::collections::HashSet;
use std::sync::Mutex;

use serde_json::Value;
use tandem_core::ffi::{TandemDevice, TandemEngine};
use tauri::{AppHandle, Emitter, State};

use crate::state::{AppState, Held};

/// The devices that were quiet at the last look, and whether this computer was inactive then. None before the first look.
static SEEN: Mutex<Option<(HashSet<String>, bool)>> = Mutex::new(None);

/// Sets a device inactive for the whole circle, or active again; `id` may be this computer. The core says so with a new list of devices.
#[tauri::command]
pub async fn set_inactive(state: State<'_, AppState>, id: String, inactive: bool) -> Result<(), String> {
    state.engine()?.set_inactive(id, inactive).await.map_err(|e| e.to_string())
}

pub fn this_computer(engine: &TandemEngine) -> bool {
    engine.is_inactive(engine.id())
}

/// Whether nothing but ringing goes between this computer and `device`, for the code that reads the core's list itself.
pub fn quiet(engine: &TandemEngine, device: &TandemDevice) -> bool {
    device.inactive || this_computer(engine)
}

/// A new list of devices: what went quiet since the last one is stopped, and the windows hear when this computer itself changed. Called
/// with no lock held, since stopping things looks up names in the same list.
pub fn follow(app: &AppHandle, list: &[Value], this_inactive: bool) {
    let quiet: HashSet<String> =
        list.iter().filter(|d| d["quiet"].as_bool() == Some(true)).filter_map(|d| d["id"].as_str().map(str::to_string)).collect();
    let before = SEEN.held().replace((quiet.clone(), this_inactive));
    // At the start nothing runs yet, and the windows read this computer's state with the rest.
    let Some((was_quiet, was_inactive)) = before else { return };
    if was_inactive != this_inactive {
        let _ = app.emit("self-inactive", this_inactive);
    }
    for id in quiet.difference(&was_quiet) {
        stop(app, id);
    }
}

fn stop(app: &AppHandle, id: &str) {
    log::info!("{id} is quiet now: what ran with it stops");
    crate::output::stop_quiet(app, id);
    crate::sound::stop(id);
    crate::btspeaker::stop_from(id);
    if crate::virtual_audio::mic_state().as_deref() == Some(id) {
        crate::virtual_audio::mic_stop(app.clone());
    }
    crate::live::end_peer(app, id);
    #[cfg(feature = "screen-host")]
    crate::host::stop_peer(app, id);
    crate::capture::returned(id, None);
    crate::input::shared_end(id);
    crate::callcard::phone_quiet(app, id);
}

/// The devices of `ids` that may be sent to. A quiet one would only keep what is sent and bring it as a backlog once it is active again.
/// When every one of them is quiet, the refusal in the words of the person.
pub fn sendable(state: &AppState, ids: Vec<String>) -> Result<Vec<String>, String> {
    let (kept, refused) = {
        let data = state.data.held();
        let quiet = |id: &str| data.devices.iter().any(|d| d["id"] == id && d["quiet"].as_bool() == Some(true));
        let (kept, left): (Vec<String>, Vec<String>) = ids.into_iter().partition(|id| !quiet(id));
        let name = left.first().map(|first| {
            data.devices.iter().find(|d| d["id"] == first.as_str()).and_then(|d| d["name"].as_str()).unwrap_or("?").to_string()
        });
        (kept, name)
    };
    match refused {
        Some(name) if kept.is_empty() => Err(crate::i18n::t1_in(&state.settings.held(), "inactive_refused", &name)),
        _ => Ok(kept),
    }
}
