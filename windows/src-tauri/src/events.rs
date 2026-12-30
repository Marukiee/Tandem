//! What the engine reports, turned into what the person sees: the lists the interface shows, Windows notifications
//! for what is worth one, and the clipboard when text arrives.

use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::{Value, json};
use tandem_core::ffi::{TandemEvent, TandemNotification, TandemShareItem, TandemShareOrigin};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

use crate::{clip, i18n, input, media, model, settings, state::AppState, state::Held};

/// A notification on the desktop.
pub fn toast(app: &AppHandle, title: &str, body: &str) {
    // A text message or a name from a stranger is shown as written, not read as markup by GNOME or KDE.
    #[cfg(target_os = "linux")]
    let body = &tandem_winsys::notify::as_body(body);
    let _ = app.notification().builder().title(title).body(body).show();
}

/// A short message in the window itself.
pub fn say(app: &AppHandle, text: &str) {
    let _ = app.emit("say", text);
}

pub fn refresh_devices(app: &AppHandle) {
    let state = app.state::<AppState>();
    let Ok(engine) = state.engine() else { return };
    let devices = engine.devices();
    #[cfg(target_os = "linux")]
    battery_shown::withdraw(&devices);
    let this_inactive = crate::inactive::this_computer(&engine);
    let list: Vec<Value> = devices.iter().map(|d| model::device(d, this_inactive)).collect();
    let refusing: Vec<String> = {
        let mut data = state.data.held();
        let refusing = data.devices.iter().filter(|d| d["online"].as_bool() == Some(true) && !takes_pointer(d)).filter_map(|d| d["id"].as_str().map(str::to_string)).collect();
        data.devices = list.clone();
        refusing
    };
    // A phone that was there and just turned on taking this computer's mouse (its switch or its tile) has its side measured now.
    for d in &list {
        if takes_pointer(d) && d["id"].as_str().is_some_and(|id| refusing.iter().any(|r| r == id)) {
            crate::side::moved(app, d["id"].as_str().unwrap_or_default().to_string());
        }
    }
    crate::arrange::forget_missing(app, &list);
    crate::inactive::follow(app, &list, this_inactive);
    let _ = app.emit("devices", list);
    crate::tray::rebuild(app);
    crate::sendwith::refresh(app);
    crate::contactsearch::refresh(app);
    crate::sidebar::refresh(app);
}

fn takes_pointer(device: &Value) -> bool {
    device["online"].as_bool() == Some(true)
        && device["features"].as_array().is_some_and(|f| f.iter().any(|f| f["id"] == "pointer" && f["ready"].as_bool() == Some(true)))
}

pub fn device(app: &AppHandle, id: &str) -> Option<Value> {
    app.state::<AppState>().data.held().devices.iter().find(|d| d["id"] == id).cloned()
}

pub fn device_name(app: &AppHandle, id: &str) -> String {
    device(app, id).and_then(|d| d["name"].as_str().map(str::to_string)).unwrap_or_else(|| "?".to_string())
}

/// What a device says it can do.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn device_caps(app: &AppHandle, id: &str) -> Vec<String> {
    device(app, id)
        .and_then(|d| d["caps"].as_array().map(|caps| caps.iter().filter_map(|c| c.as_str().map(str::to_string)).collect()))
        .unwrap_or_default()
}

/// The phones that are connected now.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn online_phones(app: &AppHandle) -> Vec<String> {
    let state = app.state::<AppState>();
    let data = state.data.held();
    data.devices.iter().filter(|d| d["online"].as_bool() == Some(true) && d["platform"] == "android").filter_map(|d| d["id"].as_str().map(str::to_string)).collect()
}

/// A device setting that is on unless the device says otherwise.
fn allowed(app: &AppHandle, id: &str, key: &str) -> bool {
    device(app, id).map(|d| d[key].as_bool().unwrap_or(true)).unwrap_or(true)
}

/// Whether a shared text goes on the clipboard and into the history, given whether the clipboard may be touched by the device it came from.
fn share_text_effects(clipboard_allowed: bool) -> (bool, bool) {
    (clipboard_allowed, clipboard_allowed)
}

pub fn handle(app: &AppHandle, event: TandemEvent) {
    match event {
        TandemEvent::Connected { id } => {
            refresh_devices(app);
            // The other computer is told how big this screen is, so it can draw it and find its way back.
            crate::arrange::announce(app, &id);
            crate::halfway::refresh(app);
            crate::underway::refresh(app);
            crate::output::back(app, &id);
            crate::callcard::phone_reachable(app, &id, true);
            crate::side::connected(app, id);
        }
        TandemEvent::DevicesChanged | TandemEvent::CircleChanged => refresh_devices(app),
        TandemEvent::HealthChanged => {
            if let Ok(engine) = app.state::<AppState>().engine() {
                let list: Vec<Value> = engine.health_records().iter().map(model::health_record).collect();
                let _ = app.emit("health", list);
            }
        }
        TandemEvent::TailscaleNeeded { id } => crate::tailscale::needed(app, &id),
        TandemEvent::Disconnected { id } => {
            crate::callcard::phone_reachable(app, &id, false);
            input::release_all();
            crate::sound::stop(&id);
            crate::output::stop_for(app, &id, None);
            crate::virtual_audio::disconnected(app, &id);
            let had = app.state::<AppState>().data.held().players.remove(&id).is_some();
            refresh_devices(app);
            crate::underway::soon(app);
            if had {
                emit_players(app);
            }
        }
        TandemEvent::TransfersChanged => crate::underway::soon(app),
        // A phone that shows its screen or camera by itself ("Show my screen on this PC") asks this PC to look.
        TandemEvent::MediaQuality { session, poor, .. } => crate::live::quality(app, session, poor),
        TandemEvent::SideListen { from, id, quiet } => crate::side::listen(app, from, id, quiet),
        TandemEvent::SideMoved { from } => crate::side::moved(app, from),
        TandemEvent::SoundRequested { from, on } => crate::screen_sound::requested(app, from, on),
        TandemEvent::BtSpeakerRequested { from, on, name } => crate::btspeaker::requested(app, from, on, name),
        TandemEvent::MediaStarted { peer, kind: tandem_core::ffi::TandemMediaKind::Screen, role: tandem_core::ffi::TandemMediaRole::Viewer, .. } => crate::screen_sound::view_started(app, peer),
        TandemEvent::MediaEnded { peer, role: tandem_core::ffi::TandemMediaRole::Viewer, .. } => crate::screen_sound::view_ended(app, &peer),
        TandemEvent::MediaEnded { peer, role: tandem_core::ffi::TandemMediaRole::Host, .. } => crate::screen_sound::host_ended(app, &peer),
        // Another device shows what this computer is missing and was asked to open the place where it is turned on.
        TandemEvent::BackupAsked { from, id } => crate::backup::asked(app, from, id),
        TandemEvent::BackupPart { from, id, settings } => crate::backup::part(from, id, settings),
        TandemEvent::OpenSettings { from, page } => {
            let name = device_name(app, &from);
            if crate::features::turn_on(app, &page) {
                toast(app, &crate::i18n::t1(app, "settings_switched_title", &name), "");
                return;
            }
            crate::features::open(&page);
            toast(app, &crate::i18n::t1(app, "settings_opened_title", &name), &crate::i18n::t1(app, "settings_opened_body", &name));
        }
        TandemEvent::MediaOffered { from, kind, facing, extend } => {
            let name = device_name(app, &from);
            let camera = kind == tandem_core::ffi::TandemMediaKind::Camera;
            // A computer whose person pressed "Extend screen to this device": the screen it makes for this one fills it.
            let opened = if extend && !camera {
                let mac = device(app, &from).map(|d| d["platform"].as_str() == Some("macos")).unwrap_or(false);
                crate::live::display_open(app, from, name, mac).map(|_| ())
            } else {
                crate::live::start(app, from, camera, facing, name, false, false).map(|_| ())
            };
            if let Err(reason) = opened {
                log::warn!("could not open the window for the offered picture: {reason}");
            }
        }
        TandemEvent::Paired { id } => {
            refresh_devices(app);
            let name = device_name(app, &id);
            let _ = app.emit("paired", json!({ "id": id, "name": name }));
            toast(app, &i18n::t(app, "paired_title"), &i18n::t1(app, "paired_body", &name));
        }
        TandemEvent::RemovedFromCircle => {
            refresh_devices(app);
            say(app, &i18n::t(app, "removed_from_circle"));
        }
        TandemEvent::Clipboard { from, text, .. } => {
            if !allowed(app, &from, "clipboard") {
                return;
            }
            clip::apply(app, &text);
            crate::history::record(app, &text, &device_name(app, &from));
            say(app, &i18n::t1(app, "text_on_clipboard", &device_name(app, &from)));
        }
        TandemEvent::ShareOffered { from, offer, origin, items } => {
            offered(app, &from, offer, origin, &items);
            crate::underway::soon(app);
        }
        TandemEvent::ShareText { from, text, is_url, .. } => {
            let name = device_name(app, &from);
            // The notice stays, as the text is for the person to see; the clipboard is what a device that is switched off may not touch.
            let (apply, record) = share_text_effects(allowed(app, &from, "clipboard"));
            if apply {
                clip::apply(app, &text);
            }
            if record {
                crate::history::record(app, &text, &name);
            }
            let key = if is_url { "link_from" } else { "text_from" };
            toast(app, &i18n::t1(app, key, &name), &text.chars().take(200).collect::<String>());
            if apply {
                say(app, &i18n::t1(app, "text_on_clipboard", &name));
            }
        }
        TandemEvent::Progress { offer, index, peer, incoming, name, done, total } => {
            progress(app, offer, index, &peer, incoming, &name, done, total);
            crate::underway::soon(app);
        }
        TandemEvent::Finished { offer, index, peer, incoming, name, size, location, error } => {
            if incoming && (crate::halfway::swallows(&peer, offer, &error) || crate::drag::finished(app, &peer, offer, &name, &location, &error) || crate::insert::finished(app, &peer, offer, &location, &error)
                || crate::clipfiles::finished(app, &peer, offer, &location, &error)) {
                // Taken by a drop, an insert or the clipboard, which say it themselves: the row its progress made goes, or it stood at full
                // forever (seen 2026-11-02 with screenshots from the phone).
                let id = format!("{offer}-{index}-in");
                app.state::<AppState>().data.held().transfers.retain(|t| t["id"] != id.as_str());
                let _ = app.emit("transfer_gone", id);
            } else {
                finished(app, offer, index, &peer, incoming, &name, size, location, error)
            }
            // The end of a file is read at once, so a failed row is there when the person looks.
            crate::underway::refresh(app);
        }
        TandemEvent::CaptureCancelled { from, why, .. } => crate::insert::cancelled(app, &from, why),
        TandemEvent::AudioStart { from, stream, sample_rate, channels } => {
            if !crate::virtual_audio::started(app, &from, stream, sample_rate, channels) {
                crate::sound::start(app, from, stream, sample_rate, channels)
            }
        }
        // From the device this computer sends its sound to, a stop is a no to that; from any other, its own sound ends.
        TandemEvent::AudioStop { from, stream } => {
            if !crate::virtual_audio::stopped(app, &from, stream) && !crate::output::refused(app, &from, stream) {
                crate::sound::stopped(&from, stream)
            }
        }
        TandemEvent::Notification { from, notification } => phone_notification(app, &from, &notification),
        TandemEvent::BatteryAlert { from, level, full } => {
            if settings::get(app).battery_alerts {
                let name = device_name(app, &from);
                let (title, body) = if full {
                    (i18n::t1(app, "battery_full_title", &name), i18n::t(app, "battery_full_text"))
                } else {
                    (i18n::t1(app, "battery_low_title", &name), i18n::t1(app, "battery_low_text", &level.to_string()))
                };
                // On Linux a notification of its own, so it can go again once it is no longer true (see `battery_shown`).
                #[cfg(target_os = "linux")]
                if battery_shown::show(&from, full, &title, &body) {
                    return;
                }
                toast(app, &title, &body);
            }
        }
        TandemEvent::NotificationRemoved { from, key } => {
            app.state::<AppState>()
                .data
                .lock()
                .unwrap()
                .notifications
                .retain(|n| !(n["device"] == from && n["key"] == key));
            let _ = app.emit("notification-removed", json!({ "device": from, "key": key }));
        }
        TandemEvent::MediaPlayers { from, players } => {
            app.state::<AppState>().data.held().players.insert(from, players);
            emit_players(app);
        }
        TandemEvent::MediaArt { key, jpeg, .. } => {
            let uri = format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(jpeg));
            {
                let state = app.state::<AppState>();
                let mut data = state.data.held();
                // The newest few covers are all that is on screen.
                if data.art.len() >= 24 {
                    if let Some(old) = data.art.keys().copied().find(|k| *k != key) {
                        data.art.remove(&old);
                    }
                }
                data.art.insert(key, uri.clone());
            }
            let _ = app.emit("art", json!({ "key": key.to_string(), "uri": uri }));
            media::refresh(app);
        }
        TandemEvent::Call { from, call } => {
            pause_for_call(app, &from, call.state);
            crate::callcard::received(app, &from, &call)
        }
        TandemEvent::Input { from, input } => {
            // From the computer that has the pointer: it was allowed when the pointer came over.
            if input::shared_is(&from) {
                input::send_shared(input);
            } else {
                remote_input(app, &from, input);
            }
        }
        TandemEvent::Sms { from, msg } => crate::messages::event(app, &from, msg),
        TandemEvent::PointerShare { from, msg } => {
            use tandem_core::ffi::TandemPointerShare as Share;
            match msg {
                Share::Enter { edge, along } => {
                    // Taken only when it can really be played here: a pointer that comes over and does nothing leaves the person
                    // on the other computer stuck, so what cannot be done is handed straight back.
                    let taken = settings::pointer_allowed(app, &from)
                        && crate::commands::input_blocked().is_none()
                        && !crate::lid::blocked(app)
                        && input::ready();
                    log::info!("pointer: {} comes in ({}), {}", device_name(app, &from), if matches!(edge, tandem_core::ffi::TandemEdge::Left | tandem_core::ffi::TandemEdge::Right) { "side" } else { "top or bottom" }, if taken { "taken" } else { "handed back" });
                    if taken {
                        input::shared_enter(from, edge.into(), along);
                    } else if let Ok(engine) = app.state::<AppState>().engine() {
                        // The desktop was asked and the question is still open or was answered with no: the person is told what to do.
                        if settings::get(app).remote_input && crate::commands::input_blocked().is_none() && input::needs_permission() {
                            input::trouble();
                        }
                        // Not allowed: the pointer goes straight back.
                        tauri::async_runtime::spawn(async move { let _ = engine.send_pointer_share(from, Share::Leave { along }).await; });
                    }
                }
                Share::Leave { along } => {
                    input::shared_end(&from);
                    crate::capture::returned(&from, Some(along));
                }
                Share::Release => {
                    let used_by_it = input::shared_is(&from);
                    input::shared_end(&from);
                    crate::capture::returned(&from, None);
                    // From a computer that is not using this one it says that it cannot take a pointer now.
                    if !used_by_it {
                        crate::capture::readiness(&from, false);
                    }
                }
                // The computer that has the pointer asks whether this one is still there. Answered at once, which is also what keeps
                // the watchdog on this side quiet.
                Share::Ping => {
                    input::pinged(&from);
                    crate::capture::heard(&from, false);
                    if let Ok(engine) = app.state::<AppState>().engine() {
                        tauri::async_runtime::spawn(async move { let _ = engine.send_pointer_share(from, Share::Pong).await; });
                    }
                }
                Share::Pong => crate::capture::heard(&from, true),
                // Only the computers that take a pointer in say how big their screen is, and this one is not the main computer of those.
                Share::Size { width, height } => {
                    crate::arrange::learned(app, &from, width as i32, height as i32);
                    crate::capture::heard(&from, false);
                    crate::capture::readiness(&from, true);
                }
                Share::Carry { text } => {
                    if input::shared_is(&from) {
                        input::shared_carry(text);
                    }
                }
            }
        }
        TandemEvent::Ring { from, on } => crate::find::ring(app, from, on),
        TandemEvent::KeepAwake { from, on } => crate::keepawake::from_afar(app, &from, on),
        TandemEvent::Unlock { from } => crate::unlock::from_afar(app, &from),
        TandemEvent::Lock { .. } => crate::unlock::lock_now(),
        // What the other device does not allow, and where it is changed there.
        TandemEvent::Refused { from, .. } => {
            let name = device_name(app, &from);
            toast(app, &crate::i18n::t1(app, "refused_title", &name), &crate::i18n::t1(app, "refused_body", &name));
        }
        // A computer has no ringer: only a phone offers this in its status.
        TandemEvent::SoundMode { .. } => {}
        TandemEvent::Ringing { from, on } => {
            let _ = app.emit("ringing", json!({ "id": from, "on": on }));
        }
        TandemEvent::WatchHeartNow { from, bpm } => {
            let _ = app.emit("watch-heart", json!({ "id": from, "bpm": bpm }));
        }
        TandemEvent::Wifi { from, msg } => crate::wifi::handle(app, from, msg),
        TandemEvent::Focus { on, .. } => crate::focus::follow(on),
        TandemEvent::MediaCommand { player, action, position_ms, .. } => crate::players::command(app, player, action, position_ms),
        _ => {}
    }
}

/// The trackpad and keyboard of a phone. Only when the person allowed it; otherwise they are told once in a while
/// why nothing happens, since nothing on the phone says so.
fn remote_input(app: &AppHandle, from: &str, event: tandem_core::ffi::TandemInput) {
    let blocked = crate::commands::input_blocked();
    if crate::lid::blocked(app) {
        return;
    }
    if settings::pointer_allowed(app, from) && blocked.is_none() {
        input::send(event);
        return;
    }
    static ASKED: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
    let mut asked = ASKED.held();
    if asked.map(|t| t.elapsed() > Duration::from_secs(120)).unwrap_or(true) {
        *asked = Some(Instant::now());
        // The system not allowing it is another thing than the person not having turned it on, and needs other words.
        let body = if blocked.is_some() { i18n::t(app, "remote_blocked_body") } else { i18n::t(app, "remote_off_body") };
        toast(app, &i18n::t1(app, "remote_off_title", &device_name(app, from)), &body);
    }
}

fn emit_players(app: &AppHandle) {
    let _ = app.emit("players", players_json(app));
    media::refresh(app);
}

pub fn players_json(app: &AppHandle) -> Value {
    let state = app.state::<AppState>();
    let data = state.data.held();
    let mut out = serde_json::Map::new();
    for (id, list) in &data.players {
        out.insert(id.clone(), Value::Array(list.iter().map(model::player).collect()));
    }
    Value::Object(out)
}

pub fn art_json(app: &AppHandle) -> Value {
    let state = app.state::<AppState>();
    let data = state.data.held();
    Value::Object(data.art.iter().map(|(k, v)| (k.to_string(), Value::String(v.clone()))).collect())
}

fn offered(app: &AppHandle, from: &str, offer: u64, origin: TandemShareOrigin, items: &[TandemShareItem]) {
    // What a phone made because this computer asked for it is taken without asking, and goes on the clipboard.
    if crate::insert::offered(app, from, offer, origin) {
        return;
    }
    // Files dropped on the edge by the computer that shares its pointer with this one: taken at once, and put on the desktop.
    if crate::drag::offered(app, from, offer, origin, items.len()) {
        return;
    }
    // A picture or files copied on a device that shares the clipboard with this one: on the clipboard, without asking.
    if crate::clipfiles::offered(app, from, offer, origin, items, device(app, from).as_ref()) {
        return;
    }
    // A device that may send without asking has its files taken by the core. Only the others wait for an answer.
    if allowed(app, from, "autoAccept") {
        return;
    }
    let name = device_name(app, from);
    let value = json!({
        "from": from,
        "fromName": name,
        "offer": offer.to_string(),
        "origin": model::origin(origin),
        "items": model::items(items),
    });
    app.state::<AppState>().data.held().offers.push(value.clone());
    let _ = app.emit("offer", value);
    let names = items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>().join(", ");
    toast(app, &i18n::t2(app, "wants_to_send", &name, &items.len().to_string()), &names);
}

#[allow(clippy::too_many_arguments)]
fn progress(app: &AppHandle, offer: u64, index: u32, peer: &str, incoming: bool, name: &str, done: u64, total: u64) {
    let id = format!("{offer}-{index}-{}", if incoming { "in" } else { "out" });
    let state = app.state::<AppState>();
    let value = {
        let mut data = state.data.held();
        // A file that has started is no longer an offer.
        let offer_text = offer.to_string();
        data.offers.retain(|o| !(o["from"] == peer && o["offer"] == offer_text));
        let now = chrono_ms();
        let existing = data.transfers.iter().position(|t| t["id"] == id);
        // The last word of progress can come just after the end: it must not make a finished file look busy again forever.
        if existing.is_some_and(|at| data.transfers[at]["state"] != "active") {
            return;
        }
        let mut item = match existing {
            Some(at) => data.transfers.remove(at),
            None => json!({ "id": id, "peer": peer, "name": name, "incoming": incoming, "startedAt": now }),
        };
        let was = item["updatedAt"].as_u64().unwrap_or(0);
        item["done"] = json!(done);
        item["total"] = json!(total);
        item["state"] = json!("active");
        item["updatedAt"] = json!(now);
        item["speed"] = json!(speed(&item, done, was, now));
        data.transfers.insert(0, item.clone());
        data.transfers.truncate(60);
        item
    };
    // A file moves many times a second; the bar needs far fewer pictures than that.
    static LAST: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
    let mut last = LAST.held();
    if done >= total || last.map(|t| t.elapsed() > Duration::from_millis(120)).unwrap_or(true) {
        *last = Some(Instant::now());
        let _ = app.emit("transfer", value);
    }
}

/// Bytes per second, smoothed so the figure does not jump.
fn speed(item: &Value, done: u64, was: u64, now: u64) -> f64 {
    let before = item["done"].as_u64().unwrap_or(0);
    let old = item["speed"].as_f64().unwrap_or(0.0);
    if was == 0 || now <= was || done < before {
        return old;
    }
    let instant = (done - before) as f64 * 1000.0 / (now - was) as f64;
    if old == 0.0 { instant } else { old * 0.7 + instant * 0.3 }
}

#[allow(clippy::too_many_arguments)]
fn finished(
    app: &AppHandle,
    offer: u64,
    index: u32,
    peer: &str,
    incoming: bool,
    name: &str,
    size: u64,
    location: Option<String>,
    error: Option<String>,
) {
    let id = format!("{offer}-{index}-{}", if incoming { "in" } else { "out" });
    let state = app.state::<AppState>();
    let value = {
        let mut data = state.data.held();
        let existing = data.transfers.iter().position(|t| t["id"] == id);
        let now = chrono_ms();
        let mut item = match existing {
            Some(at) => data.transfers.remove(at),
            None => json!({ "id": id, "peer": peer, "name": name, "incoming": incoming, "startedAt": now, "total": size }),
        };
        item["state"] = json!(if error.is_none() { "done" } else { "failed" });
        item["error"] = json!(error);
        item["location"] = json!(location);
        item["updatedAt"] = json!(now);
        if error.is_none() {
            item["done"] = json!(size.max(item["total"].as_u64().unwrap_or(0)));
            item["total"] = json!(size.max(item["total"].as_u64().unwrap_or(0)));
        }
        data.transfers.insert(0, item.clone());
        data.transfers.truncate(60);
        item
    };
    let _ = app.emit("transfer", value);
    if incoming && error.is_none() {
        toast(app, &i18n::t1(app, "received", name), &i18n::t1(app, "received_from", &device_name(app, peer)));
    } else if let Some(reason) = error {
        toast(app, &i18n::t1(app, "failed", name), &reason_text(app, &reason, incoming, peer));
    }
}

/// The words for a reason that has them; any other reason is shown as the core wrote it.
fn reason_text(app: &AppHandle, reason: &str, incoming: bool, peer: &str) -> String {
    let key = match reason {
        "gone" => "reason_gone",
        "changed" => "reason_changed",
        "no space" => "reason_no_space",
        _ => return reason.to_string(),
    };
    i18n::t1(app, &format!("{key}_{}", if incoming { "in" } else { "out" }), &device_name(app, peer))
}

pub fn now_ms() -> u64 {
    chrono_ms()
}

fn chrono_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn phone_notification(app: &AppHandle, from: &str, n: &TandemNotification) {
    // Ongoing ones (music, navigation, downloads) come and go; they do not belong on a list.
    if n.ongoing {
        return;
    }
    let name = device_name(app, from);
    let settings = settings::get(app);
    // A code is copied also when the notifications of that device are not shown here: copying codes has its own switch.
    let again = n.otp.as_ref().is_some_and(|code| !first_time(code));
    if settings.copy_codes && !again {
        if let Some(code) = &n.otp {
            clip::apply(app, code);
            toast(app, &i18n::t1(app, "code_copied", code), &name);
        }
    }
    // Sent for its code only: the notifications of that app are off on the phone.
    if n.code_only || !allowed(app, from, "notifications") {
        return;
    }
    // The phone sends a code a few times, because it cannot tell a dead link from a live one. The first one counts.
    if again && app.state::<AppState>().data.held().notifications.iter().any(|old| old["device"] == from && old["key"] == n.key) {
        return;
    }
    let value = model::notification(from, &name, n);
    {
        let state = app.state::<AppState>();
        let mut data = state.data.held();
        data.notifications.retain(|old| !(old["device"] == from && old["key"] == n.key));
        data.notifications.insert(0, value.clone());
        data.notifications.truncate(200);
    }
    let _ = app.emit("notification", value);
    if settings.phone_notifications && !n.silent {
        let body = if n.title.is_empty() { n.text.clone() } else { format!("{}\n{}", n.title, n.text) };
        let title = format!("{} · {}", n.app_name, name);
        if !with_buttons(app, from, n, &title, &body) {
            toast(app, &title, &body);
        }
    }
}

/// The notice with the buttons the notification has on the phone (Mark as read, Archive), which press them there. Not Reply: the
/// notices of the desktop have no field to type in. Only on Linux, whose notification service tells which button was pressed. False
/// when there is no button to add or no service, and the plain notice is shown.
#[cfg(target_os = "linux")]
fn with_buttons(app: &AppHandle, from: &str, n: &TandemNotification, title: &str, body: &str) -> bool {
    let buttons: Vec<(String, String)> =
        n.buttons.iter().filter(|b| !b.is_reply).take(3).map(|b| (b.id.clone(), b.title.clone())).collect();
    if buttons.is_empty() {
        return false;
    }
    let pairs: Vec<(&str, &str)> = buttons.iter().map(|(id, label)| (id.as_str(), label.as_str())).collect();
    let (handle, device, key) = (app.clone(), from.to_string(), n.key.clone());
    tandem_winsys::notify::tell(title, body, &pairs, move |button, _| {
        let Ok(engine) = handle.state::<AppState>().engine() else { return };
        let (device, key, button) = (device.clone(), key.clone(), button.to_string());
        tauri::async_runtime::spawn(async move {
            let _ = engine.notification_action(device, key, button, None, false).await;
        });
    })
    .is_some()
}

#[cfg(not(target_os = "linux"))]
fn with_buttons(_app: &AppHandle, _from: &str, _n: &TandemNotification, _title: &str, _body: &str) -> bool {
    false
}

/// What plays here pauses once when a phone rings or goes into a call, and plays again when every call is over: only what was
/// paused for it and is still paused, so music the person starts during the call keeps playing and nothing starts that they stopped.
pub fn pause_for_call(app: &AppHandle, from: &str, state: tandem_core::ffi::TandemCallState) {
    use tandem_core::ffi::TandemCallState as State;
    static CALLS: std::sync::Mutex<(Vec<String>, Option<Vec<String>>)> = std::sync::Mutex::new((Vec::new(), None));
    let mut guard = CALLS.held();
    let (calls, paused) = &mut *guard;
    match state {
        State::Ringing | State::Dialing | State::Active => {
            if !calls.iter().any(|c| c == from) {
                calls.push(from.to_string());
            }
            if paused.is_none() && settings::get(app).pause_during_calls {
                *paused = Some(tandem_winsys::pausemedia::pause_playing());
            }
        }
        State::Ended | State::Missed => {
            calls.retain(|c| c != from);
            if calls.is_empty() {
                if let Some(names) = paused.take() {
                    std::thread::spawn(move || tandem_winsys::pausemedia::play(&names));
                }
            }
        }
    }
}

/// The same code can come twice: from the notification of the messages app and from the message itself (the phone sends both where
/// Android still shows the code in the notification). It is copied and announced once.
fn first_time(code: &str) -> bool {
    static LAST: std::sync::Mutex<Option<(String, std::time::Instant)>> = std::sync::Mutex::new(None);
    let mut last = LAST.held();
    let again = last.as_ref().is_some_and(|(seen, at)| seen == code && at.elapsed() < std::time::Duration::from_secs(120));
    *last = Some((code.to_string(), std::time::Instant::now()));
    !again
}

#[cfg(test)]
mod tests {
    use super::share_text_effects;

    #[test]
    fn a_shared_text_reaches_the_clipboard_only_from_a_device_that_may() {
        assert_eq!(share_text_effects(true), (true, true));
        assert_eq!(share_text_effects(false), (false, false));
    }
}

/// The battery notifications that are up, per device: their number on the desktop and whether they said full. Almost empty and now on
/// the charger, or full and unplugged, they say something that is no longer so, and go. Windows has no way to take a notice back here.
#[cfg(target_os = "linux")]
mod battery_shown {
    use std::collections::HashMap;
    use std::sync::Mutex;
    use tandem_core::ffi::TandemDevice;

    static SHOWN: Mutex<Option<HashMap<String, (u32, bool)>>> = Mutex::new(None);

    /// False when the desktop has no notification service: the caller then shows it the plain way.
    pub fn show(device: &str, full: bool, title: &str, body: &str) -> bool {
        let Some(id) = tandem_winsys::notify::tell(title, body, &[], |_, _| {}) else { return false };
        let old = SHOWN.lock().unwrap().get_or_insert_with(HashMap::new).insert(device.to_string(), (id, full));
        if let Some((old, _)) = old {
            tandem_winsys::notify::close(old);
        }
        true
    }

    pub fn withdraw(devices: &[TandemDevice]) {
        let mut shown = SHOWN.lock().unwrap();
        let Some(shown) = shown.as_mut() else { return };
        for device in devices {
            let Some(&(id, full)) = shown.get(&device.id) else { continue };
            let Some(battery) = device.status.battery.as_ref() else { continue };
            if battery.charging != full {
                tandem_winsys::notify::close(id);
                shown.remove(&device.id);
            }
        }
    }
}
