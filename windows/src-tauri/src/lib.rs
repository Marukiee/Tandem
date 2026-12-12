//! Tandem for Windows. A thin shell around the same core the phone and the Mac use: this crate starts the engine, turns
//! its events into notifications and the lists the interface shows, and hosts the interface in two windows, the main
//! one and the small panel above the tray icon.

mod arrange;
mod ask;
mod bluetooth;
mod btspeaker;
mod browse;
mod debugshot;
mod callcard;
mod calls;
mod contactsearch;
mod desktopsearch;
mod capture;
mod quickshare;
mod airplay;
mod clip;
mod clipfiles;
mod screenshots;
mod sendwith;
mod sidebar;
mod commands;
mod drag;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod dragcard;
mod edge;
mod engine;
mod events;
mod files_host;
mod find;
mod halfway;
mod underway;
mod history;
#[cfg(feature = "screen-host")]
mod host;
#[cfg(feature = "screen-host")]
use host::host_stop;
#[cfg(not(feature = "screen-host"))]
#[tauri::command]
fn host_stop() {}
mod i18n;
mod inactive;
mod hands;
mod input;
mod keepawake;
mod trust;
mod unlock;
mod lid;
mod insert;
mod live;
mod backup;
mod logfile;
mod media;
mod players;
mod messages;
mod model;
mod names;
mod zone;
mod output;
mod pointer_ready;
mod power;
mod storage;
mod settings;
mod side;
#[cfg(all(target_os = "linux", feature = "screen-host"))]
mod decoder_probe;
mod screen_sound;
mod features;
mod focus;
mod sound;
mod ssh;
mod state;
mod tailscale;
mod tray;
mod update;
mod private;
mod wifi;
#[cfg(feature = "native-video")]
mod video;
mod virtual_audio;

use tauri::{Manager, RunEvent, WindowEvent};

/// `Tandem notify "Render done"`: a command for scripts, which asks the Tandem that already runs and ends with its answer. It does not go
/// through the single-instance plugin, because a script has to hear whether it worked. `None` when this start is an ordinary one.
pub fn command() -> Option<i32> {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some("notify") {
        return None;
    }
    let text = args.collect::<Vec<_>>().join(" ");
    // Where Tauri puts `app_data_dir`. There is no app yet to ask.
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA").map(std::path::PathBuf::from);
    #[cfg(not(windows))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .filter(|d| !d.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".local/share")));
    let answer = match base {
        Some(base) => tandem_core::nudge::ask(&base.join("nl.markmaaktmedia.tandem"), &text),
        None => Err("no folder for the data of this user".to_string()),
    };
    Some(match answer {
        Ok(()) => 0,
        Err(why) => {
            eprintln!("{why}");
            1
        }
    })
}

pub fn run() {
    tauri::Builder::default()
        // A second start only brings the first one forward.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            // Files sent from the menu of the file manager: sent, without the window coming up (only the card that asks which device).
            if sendwith::handle_args(app, &args) {
                return;
            }
            if args.iter().any(|a| a == "--panel") {
                tray::show_panel_in_corner(app);
            } else {
                tray::show_main(app);
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .manage(state::AppState::default())
        .setup(|app| {
            let handle = app.handle().clone();
            logfile::init(&handle);
            settings::load(&handle);
            arrange::restore(&handle);
            // A Wayland desktop remembers what the person allowed through a token, which is kept here.
            #[cfg(target_os = "linux")]
            if let Ok(dir) = handle.path().app_data_dir() {
                tandem_winsys::portal::set_data_dir(dir);
            }
            if settings::get(&handle).remote_input && commands::input_blocked().is_none() {
                // The question of the desktop (Wayland) comes now, once, and not in the middle of the first time the mouse is used.
                input::warm_up();
            }
            tray::build(&handle)?;
            media::start(&handle);
            players::start(&handle);
            power::start(handle.clone());
            storage::start(handle.clone());
            find::start_whereabouts(&handle);
            lid::start(handle.clone());
            keepawake::start(handle.clone());
            unlock::start(handle.clone());
            pointer_ready::start(handle.clone());
            debugshot::start();
            #[cfg(feature = "screen-host")]
            host::bench();
            update::start(handle.clone());
            // When the pointer of another computer runs into the edge it came in by, that computer is told.
            let leave_app = handle.clone();
            input::on_say(move |device, msg| {
                if let Ok(engine) = leave_app.state::<state::AppState>().engine() {
                    tauri::async_runtime::spawn(async move {
                        let _ = engine.send_pointer_share(device, msg).await;
                    });
                }
            });
            // When the desktop does not let this app play the input of another computer, the person is told what to allow.
            let trouble_app = handle.clone();
            input::on_trouble(move || {
                let text = i18n::t(&trouble_app, "input_stuck");
                events::say(&trouble_app, &text);
                events::toast(&trouble_app, "Tandem", &text);
            });
            // While another computer has its pointer here, a drop zone shows at the edge where that computer sits.
            let zone_app = handle.clone();
            input::on_shared_change(move |now| {
                capture::guest_pointer(now.is_some());
                if now.is_none() {
                    drag::shared_ended(&zone_app);
                }
                edge::changed(&zone_app, now)
            });
            // Files that came over with a drag are put down when the button of the shared mouse comes up.
            let landing_app = handle.clone();
            input::on_left_up(move || {
                edge::left_up();
                drag::flush(&landing_app)
            });
            let catching_app = handle.clone();
            input::on_left_down(move || edge::left_down(&catching_app));
            engine::start(handle.clone());
            capture::configure(&handle);
            side::watch(&handle);
            // Which decoder shows a second screen best here, found once in the background.
            #[cfg(all(target_os = "linux", feature = "screen-host"))]
            decoder_probe::warm_up();
            quickshare::configure(&handle);
            airplay::configure(&handle);
            clip::start(handle.clone());
            contactsearch::start(handle.clone());
            screenshots::start(&handle);
            // Started with Windows it waits in the tray; started by hand it shows its window.
            let args: Vec<String> = std::env::args().collect();
            if sendwith::handle_args(&handle, &args) {
                // Started by the file manager to send: it stays in the tray.
            } else if args.iter().any(|a| a == "--panel") {
                tray::show_panel_in_corner(&handle);
            } else if !args.iter().any(|a| a == "--minimized") {
                tray::show_main(&handle);
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } if window.label() == "main" => {
                let app = window.app_handle();
                // Closing the window to the tray really closes it, which gives back what its web view held; the next
                // time it is wanted a new one is made. Tandem itself runs on.
                if !settings::get(app).close_to_tray {
                    api.prevent_close();
                    tray::quit_app(app);
                }
            }
            WindowEvent::Focused(false) if window.label() == "panel" => tray::panel_lost_focus(window.app_handle()),
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::notification_action,
            commands::keep_awake_remote,
            commands::capture_start,
            commands::lock_remote,
            commands::set_sound_mode,
            ask::ask_state,
            ask::ask_answer,
            sendwith::send_pick_state,
            sendwith::send_pick,
            quickshare::qs_state,
            quickshare::qs_respond,
            quickshare::qs_dismiss,
            quickshare::qs_open_link,
            quickshare::qs_pick_and_send,
            quickshare::qs_send_paths,
            quickshare::qs_send_clipboard,
            airplay::airplay_state,
            airplay::airplay_stop,
            insert::capture_request,
            calls::dial,
            contactsearch::call_ask_pending,
            contactsearch::call_ask_taken,
            desktopsearch::search_open_pending,
            callcard::call_cards,
            callcard::call_action,
            commands::get_players,
            commands::create_pairing,
            commands::cancel_pairing,
            commands::pair,
            commands::remove_device,
            inactive::set_inactive,
            commands::rename_self,
            commands::set_device_settings,
            trust::trust_list,
            trust::trust_set,
            trust::trust_set_level,
            commands::health_records,
            commands::health_insights,
            commands::health_range,
            commands::health_export,
            commands::ring,
            commands::ring_watch,
            commands::watch_heart_live,
            commands::rename_watch,
            commands::unpair_watch,
            commands::set_watch_settings,
            commands::start_watch_mouse,
            commands::stop_watch_mouse,
            commands::send_paths,
            commands::pick_and_send,
            halfway::halfway_list,
            halfway::halfway_go_on,
            halfway::halfway_throw_away,
            underway::underway_list,
            underway::underway_stop,
            underway::underway_hide,
            underway::underway_send_again,
            commands::send_clipboard,
            commands::accept_offer,
            commands::decline_offer,
            commands::media_command,
            commands::clear_notifications,
            commands::set_settings,
            commands::set_autostart,
            commands::choose_download_dir,
            commands::open_path,
            commands::reveal_path,
            commands::open_downloads,
            commands::transfers_remove,
            commands::transfers_trash,
            commands::show_main,
            commands::resize_panel,
            commands::open_logs,
            commands::open_traffic,
            backup::settings_export,
            backup::settings_import,
            backup::settings_restore,
            commands::whats_new,
            commands::access_status,
            commands::portal_forget,
            history::clip_history_info,
            arrange::arrange_state,
            arrange::arrange_place,
            arrange::arrange_snap,
            arrange::arrange_remove,
            arrange::arrange_side,
            commands::check_update,
            commands::open_url,
            commands::install_update,
            commands::dismiss_update,
            browse::fs_roots,
            browse::fs_list,
            browse::fs_get,
            browse::fs_open,
            browse::fs_put,
            browse::fs_put_pick,
            sidebar::files_sidebar,
            history::clip_history,
            history::clip_history_search,
            history::clip_history_pin,
            history::clip_history_remove,
            history::clip_history_clear,
            history::clip_history_copy,
            live::live_start,
            live::display_start,
            live::display_offer,
            live::display_offer_stop,
            commands::transfer_cancel,
            side::side_find,
            features::features_local,
            features::tour_pending,
            features::features_open_here,
            features::features_open_on,
            side::side_preview,
            live::display_stop,
            live::webcam_start,
            live::webcam_stop,
            live::display_state,
            live::live_attach,
            live::live_fit,
            live::live_keyframe,
            live::live_input,
            live::live_stop,
            live::live_pin,
            live::live_sound,
            live::media_policy,
            live::media_policy_set,
            files_host::files_policy,
            files_host::files_update,
            files_host::files_add_folder,
            host_stop,
            edge::edge_send,
            ssh::ssh_probe,
            ssh::ssh_open,
            ssh::ssh_start,
            ssh::ssh_write,
            ssh::ssh_resize,
            ssh::ssh_close,
            ssh::ssh_info,
            find::find_card,
            find::find_stop,
            find::find_sounds,
            find::find_choose,
            find::find_preview,
            wifi::wifi_share,
            wifi::wifi_here,
            messages::sms_conversations,
            messages::sms_messages,
            messages::sms_send,
            messages::sms_contacts,
            messages::sms_all_contacts,
            messages::sms_picture,
            messages::sms_ask_access,
            focus::focus_info,
            output::output_start,
            output::output_stop,
            output::output_state,
            virtual_audio::mic_start,
            virtual_audio::mic_stop,
            virtual_audio::mic_state,
        ])
        .build(tauri::generate_context!())
        .expect("Tandem could not start")
        .run(|app, event| {
            // The last window going away is not a reason to stop: Tandem lives in the tray. Quitting is its own thing.
            match event {
                RunEvent::ExitRequested { api, code: None, .. } => api.prevent_exit(),
                // The sound devices Tandem made on Linux go with it, and the lid and the sleep of this computer are given back.
                RunEvent::Exit => {
                    virtual_audio::unload();
                    keepawake::quit(app);
                }
                _ => {}
            }
        });
}
