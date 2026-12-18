mod config;
mod history;
mod links;
mod media_watch;
mod service;
mod spotify;
mod state;
mod updates;
mod windows;

use config::{SaveTarget, ServiceId, Settings};
use serde::{Deserialize, Serialize};
use service::{Account, NowPlaying, PlaylistInfo};
use state::{emit_settings, save_current, AppState};
use std::sync::Arc;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tauri_plugin_opener::OpenerExt;
use history::SavedSong;
use windows::{show_settings, show_settings_tab, show_toast};

// ---------- commands ----------

#[derive(Serialize)]
struct ServiceInfo {
    id: ServiceId,
    name: &'static str,
    available: bool,
    signed_in: bool,
    account: Option<Account>,
}

#[derive(Serialize)]
struct Snapshot {
    /// Every service, connected or not; the fields below are the active one's.
    services: Vec<ServiceInfo>,
    signed_in: bool,
    account: Option<Account>,
    settings: Settings,
    now: NowPlaying,
    hotkey_ok: bool,
    os: &'static str,
    /// The shortcut the reset button goes back to.
    default_hotkey: &'static str,
    /// The window has the system's frosted background, so the page
    /// shouldn't paint its own.
    glass: bool,
}

#[tauri::command]
async fn get_state(app: AppHandle, state: State<'_, AppState>) -> Result<Snapshot, String> {
    let signed_in = state.service().is_signed_in();
    let account = if signed_in { state.service().account().await.ok() } else { None };
    let settings = state.settings.lock().unwrap().clone();
    let services = ServiceId::ALL
        .into_iter()
        .map(|id| {
            // Only Spotify can be connected so far.
            let is_spotify = id == ServiceId::Spotify;
            ServiceInfo {
                id,
                name: id.name(),
                available: id.available(),
                signed_in: is_spotify && signed_in,
                account: if is_spotify { account.clone() } else { None },
            }
        })
        .collect();
    Ok(Snapshot {
        services,
        signed_in,
        account,
        hotkey_ok: app.global_shortcut().is_registered(settings.hotkey.as_str()),
        settings,
        now: state.now.lock().unwrap().clone(),
        os: std::env::consts::OS,
        default_hotkey: config::DEFAULT_HOTKEY,
        glass: windows::has_glass(),
    })
}

#[tauri::command]
async fn sign_in(app: AppHandle, state: State<'_, AppState>) -> Result<Account, String> {
    let opener = app.clone();
    let account = state
        .spotify
        .sign_in(move |url| opener.opener().open_url(url, None::<&str>).map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?;
    state.nudge();
    let _ = app.emit("auth-changed", true);
    show_settings(&app);
    Ok(account)
}

#[tauri::command]
async fn sign_out(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    state.spotify.sign_out().await;
    *state.now.lock().unwrap() = NowPlaying::default();
    let _ = app.emit("now-playing", NowPlaying::default());
    let _ = app.emit("auth-changed", false);
    Ok(())
}

/// Shows Tini Picks on the user's profile, or hides it. Also used when Tini
/// makes the playlist later.
#[tauri::command]
async fn set_tini_playlist_public(app: AppHandle, state: State<'_, AppState>, public: bool) -> Result<Settings, String> {
    state.settings.lock().unwrap().tini_playlist_public = public;
    state.save_settings();
    emit_settings(&app);
    let existing = state.settings.lock().unwrap().tini_playlist.clone();
    if let Some((_, id)) = existing {
        state.service().set_playlist_public(&id, public).await.map_err(|e| e.to_string())?;
    }
    Ok(state.settings.lock().unwrap().clone())
}

#[tauri::command]
fn update_status(updates: State<'_, updates::Updates>) -> updates::Status {
    updates.status()
}

#[tauri::command]
async fn check_for_updates(app: AppHandle) {
    updates::check(&app, true).await;
}

#[tauri::command]
fn install_update(app: AppHandle) -> Result<(), String> {
    updates::install(&app)
}

#[tauri::command]
fn cancel_sign_in(state: State<'_, AppState>) {
    state.spotify.cancel_sign_in();
}

/// Saves the Client ID of the user's own Spotify app. A different one means
/// a different app, so the current sign-in ends.
#[tauri::command]
async fn set_client_id(app: AppHandle, state: State<'_, AppState>, id: String) -> Result<Settings, String> {
    let id = id.trim().to_ascii_lowercase();
    let id = if id.is_empty() { None } else { Some(id) };
    if let Some(id) = &id {
        if !spotify::is_valid_client_id(id) {
            return Err("That doesn't look like a Client ID. It's 32 letters and numbers, shown under your app's name on the Spotify Developer Dashboard.".into());
        }
    }
    if state.spotify.signed_in_client_id().await.is_some_and(|old| Some(old) != id) {
        sign_out(app.clone(), state.clone()).await?;
    }
    state.spotify.set_client_id(id.clone());
    let settings = {
        let mut s = state.settings.lock().unwrap();
        s.spotify_client_id = id;
        s.clone()
    };
    state.save_settings();
    emit_settings(&app);
    Ok(settings)
}

#[tauri::command]
async fn list_playlists(state: State<'_, AppState>) -> Result<Vec<PlaylistInfo>, String> {
    let mut list = state.service().writable_playlists().await.map_err(|e| e.to_string())?;
    // Tini's own playlist is offered separately.
    list.retain(|p| p.name != config::TINI_PLAYLIST_NAME);
    Ok(list)
}

#[derive(Deserialize)]
struct TargetPatch {
    service: ServiceId,
    target: SaveTarget,
}

#[derive(Deserialize, Default)]
struct SettingsPatch {
    target: Option<TargetPatch>,
    active_service: Option<ServiceId>,
    show_toast: Option<bool>,
    show_mini: Option<bool>,
    toast_seconds: Option<u32>,
    toast_corner: Option<config::Corner>,
}

#[tauri::command]
fn update_settings(app: AppHandle, state: State<'_, AppState>, patch: SettingsPatch) -> Settings {
    apply_patch(&app, &state, patch)
}

fn apply_patch(app: &AppHandle, state: &AppState, patch: SettingsPatch) -> Settings {
    let settings = {
        let mut s = state.settings.lock().unwrap();
        if let Some(t) = patch.target {
            s.targets.insert(t.service, t.target);
        }
        if let Some(id) = patch.active_service.filter(|id| id.available()) {
            s.active_service = id;
        }
        if let Some(v) = patch.show_toast {
            s.show_toast = v;
        }
        if let Some(v) = patch.show_mini {
            s.show_mini = v;
            windows::set_mini_visible(app, v);
        }
        if let Some(v) = patch.toast_seconds {
            s.toast_seconds = v.clamp(2, 20);
        }
        if let Some(v) = patch.toast_corner {
            s.toast_corner = v;
        }
        s.clone()
    };
    state.save_settings();
    emit_settings(app);
    settings
}

#[tauri::command]
fn set_hotkey(app: AppHandle, state: State<'_, AppState>, hotkey: String) -> Result<Settings, String> {
    let old = state.settings.lock().unwrap().hotkey.clone();
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    if let Err(e) = gs.register(hotkey.as_str()) {
        let _ = gs.register(old.as_str());
        return Err(format!("Couldn't use that shortcut ({e}). It may be taken by another app."));
    }
    state.settings.lock().unwrap().hotkey = hotkey;
    state.save_settings();
    emit_settings(&app);
    Ok(state.settings.lock().unwrap().clone())
}

/// Pauses the shortcut while the user records a new one.
#[tauri::command]
fn suspend_hotkey(app: AppHandle, state: State<'_, AppState>, suspended: bool) {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    if !suspended {
        let hotkey = state.settings.lock().unwrap().hotkey.clone();
        let _ = gs.register(hotkey.as_str());
    }
}

#[tauri::command]
async fn save_now(app: AppHandle) {
    save_current(&app).await;
}

#[tauri::command]
async fn player(state: State<'_, AppState>, action: String) -> Result<(), String> {
    let playing = state.now.lock().unwrap().is_playing;
    let service = state.service();
    *state.last_control.lock().unwrap() = Some(std::time::Instant::now());
    let result = match action.as_str() {
        "toggle" => service.play_pause(playing).await,
        "next" => service.next().await,
        "previous" => service.previous().await,
        _ => return Err("Unknown action".into()),
    };
    state.nudge();
    result.map_err(|e| e.to_string())
}

#[tauri::command]
fn preview_toast(app: AppHandle, state: State<'_, AppState>) {
    // The song playing, else the last one seen, else a sample.
    let track = state
        .now
        .lock()
        .unwrap()
        .track
        .clone()
        .or_else(|| state.last_track.lock().unwrap().clone())
        .unwrap_or_else(|| service::Track {
            id: "preview".into(),
            uri: String::new(),
            title: "Song title".into(),
            artists: vec!["Artist".into()],
            album: String::new(),
            cover_url: None,
            duration_ms: 0,
            url: None,
            source: "preview",
        });
    // Show it even if the card is switched off: the user asked to see it.
    let was = std::mem::replace(&mut state.settings.lock().unwrap().show_toast, true);
    show_toast(&app, Some(track));
    state.settings.lock().unwrap().show_toast = was;
}

#[tauri::command]
fn toast_hold(state: State<'_, AppState>) {
    state.toast_held.store(true, std::sync::atomic::Ordering::SeqCst);
}

#[tauri::command]
fn toast_release(app: AppHandle, state: State<'_, AppState>) {
    state.toast_held.store(false, std::sync::atomic::Ordering::SeqCst);
    windows::schedule_toast_hide(&app, std::time::Duration::from_millis(1500));
}

#[tauri::command]
fn toast_dismiss(app: AppHandle) {
    windows::hide_toast_now(&app);
}

#[tauri::command]
fn open_settings(app: AppHandle, tab: Option<String>) {
    match tab {
        Some(tab) => show_settings_tab(&app, &tab),
        None => show_settings(&app),
    }
}

/// Opens a song in its service's app if that's installed, else the web link.
#[tauri::command]
async fn open_track(app: AppHandle, uri: String, url: Option<String>) -> Result<(), String> {
    let probe = uri.clone();
    let in_app = !uri.is_empty()
        && tauri::async_runtime::spawn_blocking(move || links::can_open(&probe)).await.unwrap_or(false);
    let target = if in_app { Some(uri) } else { url };
    match target {
        Some(link) => app.opener().open_url(link, None::<&str>).map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

#[tauri::command]
fn get_history(state: State<'_, AppState>) -> Vec<SavedSong> {
    state.history.list()
}

#[tauri::command]
fn clear_history(app: AppHandle, state: State<'_, AppState>) {
    state.history.clear();
    let _ = app.emit("history-changed", state.history.list());
}


// ---------- tray ----------

/// Windows: Tini's purple tile, readable on light and dark taskbars.
/// macOS: the black mark, which the menu bar recolours.
fn tray_icon() -> tauri::Result<tauri::image::Image<'static>> {
    #[cfg(target_os = "macos")]
    let bytes = include_bytes!("../icons/tray-template.png");
    #[cfg(not(target_os = "macos"))]
    let bytes = include_bytes!("../icons/tray.png");
    tauri::image::Image::from_bytes(bytes)
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let state = app.state::<AppState>();
    let s = state.settings.lock().unwrap().clone();
    let save = MenuItem::with_id(app, "save", "Save current song", true, None::<&str>)?;
    let toast = CheckMenuItem::with_id(app, "toast", "Now playing card", true, s.show_toast, None::<&str>)?;
    let mini = CheckMenuItem::with_id(app, "mini", "Mini player", true, s.show_mini, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "Settings…", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Tini", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&save, &sep1, &toast, &mini, &sep2, &settings, &quit])?;
    *state.tray_items.lock().unwrap() = Some((toast, mini));

    let builder = TrayIconBuilder::with_id("tini");
    // On macOS the icon is a black template the menu bar tints to match.
    #[cfg(target_os = "macos")]
    let builder = builder.icon_templated(tray_icon()?);
    #[cfg(not(target_os = "macos"))]
    let builder = builder.icon(tray_icon()?);
    builder
        .tooltip("Tini")
        .menu(&menu)
        .show_menu_on_left_click(cfg!(target_os = "macos"))
        .on_menu_event(|app, event| {
            let state = app.state::<AppState>();
            match event.id.as_ref() {
                "save" => {
                    let app = app.clone();
                    tauri::async_runtime::spawn(async move { save_current(&app).await });
                }
                "toast" => {
                    let v = !state.settings.lock().unwrap().show_toast;
                    apply_patch(app, &state, SettingsPatch { show_toast: Some(v), ..Default::default() });
                }
                "mini" => {
                    let v = !state.settings.lock().unwrap().show_mini;
                    apply_patch(app, &state, SettingsPatch { show_mini: Some(v), ..Default::default() });
                }
                "settings" => show_settings(app),
                "quit" => app.exit(0),
                _ => {}
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                // History, unless there's no account yet: then connecting comes first.
                let app = tray.app_handle();
                let tab = if app.state::<AppState>().service().is_signed_in() { "history" } else { "general" };
                show_settings_tab(app, tab);
            }
        })
        .build(app)?;
    Ok(())
}

// ---------- app ----------

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_settings(app)))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Updates::default())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--hidden"]),
        ))
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(tauri_plugin_window_state::StateFlags::POSITION)
                .with_denylist(&["toast", "main", "hud"])
                .build(),
        )
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        let app = app.clone();
                        tauri::async_runtime::spawn(async move { save_current(&app).await });
                    }
                })
                .build(),
        )
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let config_dir = app.path().app_config_dir()?;
            let data_dir = app.path().app_data_dir()?;
            let settings_path = config::settings_path(config_dir);
            let mut settings = Settings::load(&settings_path);
            let spotify = Arc::new(spotify::Spotify::new(data_dir.join("auth.json")));
            // A sign-in saved without a Client ID keeps the app it was made with.
            if settings.spotify_client_id.is_none() {
                if let Some(id) = tauri::async_runtime::block_on(spotify.signed_in_client_id()) {
                    settings.spotify_client_id = Some(id);
                    settings.save(&settings_path);
                }
            }
            spotify.set_client_id(settings.spotify_client_id.clone());
            let show_mini = settings.show_mini;
            let hotkey = settings.hotkey.clone();

            app.manage(AppState {
                spotify,
                settings: std::sync::Mutex::new(settings),
                settings_path,
                now: Default::default(),
                toast_gen: Default::default(),
                toast_held: Default::default(),
                saving: Default::default(),
                poke: Default::default(),
                fast_until: Default::default(),
                last_track: Default::default(),
                tray_items: Default::default(),
                last_control: Default::default(),
                history: history::History::load(data_dir.join("history.json")),
            });

            let handle = app.handle().clone();
            // Opened by hand: show the window. Started at login: stay in the tray.
            let started_hidden = std::env::args().any(|a| a == "--hidden");
            windows::create_windows(&handle, !started_hidden, show_mini)?;
            build_tray(&handle)?;
            if let Err(e) = handle.global_shortcut().register(hotkey.as_str()) {
                eprintln!("Couldn't register shortcut {hotkey}: {e}");
            }
            let watcher = handle.clone();
            media_watch::start(move || watcher.state::<AppState>().nudge());
            updates::start(&handle);
            state::start_poller(handle);
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing a window only hides it: Tini keeps running in the tray.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
                if window.label() == "mini" {
                    let app = window.app_handle();
                    let state = app.state::<AppState>();
                    apply_patch(app, &state, SettingsPatch { show_mini: Some(false), ..Default::default() });
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            update_status,
            check_for_updates,
            install_update,
            get_state,
            sign_in,
            sign_out,
            cancel_sign_in,
            set_client_id,
            set_tini_playlist_public,
            list_playlists,
            update_settings,
            set_hotkey,
            suspend_hotkey,
            save_now,
            player,
            preview_toast,
            toast_hold,
            toast_release,
            toast_dismiss,
            open_settings,
            get_history,
            clear_history,
            open_track,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Tini")
        .run(|_app, event| match event {
            // Keep running in the tray when every window is hidden.
            tauri::RunEvent::ExitRequested { api, code, .. } if code.is_none() => api.prevent_exit(),
            // Opening Tini again from the Dock, Finder or Launchpad while it runs.
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => show_settings(_app),
            _ => {}
        });
}
