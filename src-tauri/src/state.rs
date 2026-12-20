//! Shared app state and the core actions: following what's playing and
//! saving the current song.

use crate::config::{SaveTarget, Settings, TINI_PLAYLIST_DESCRIPTION, TINI_PLAYLIST_NAME};
use crate::service::{MusicService, NowPlaying, ServiceError, Track};
use crate::spotify::Spotify;
use crate::history::History;
use crate::windows::{hide_toast_now, show_hud, show_toast, HudKind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::menu::CheckMenuItem;
use tauri::{AppHandle, Emitter, Manager, Wry};

pub struct AppState {
    pub spotify: Arc<Spotify>,
    pub settings: Mutex<Settings>,
    pub settings_path: PathBuf,
    pub now: Mutex<NowPlaying>,
    pub toast_gen: AtomicU64,
    pub toast_held: AtomicBool,
    pub saving: tokio::sync::Mutex<()>,
    /// Wakes the poller early, e.g. right after a skip.
    pub poke: tokio::sync::Notify,
    /// Until when the poller checks every few hundred ms, waiting for a change.
    pub fast_until: Mutex<Option<Instant>>,
    /// The last song seen, kept for previews while nothing is playing.
    pub last_track: Mutex<Option<Track>>,
    pub tray_items: Mutex<Option<(CheckMenuItem<Wry>, CheckMenuItem<Wry>)>>,
    /// When a playback button in Tini was last pressed.
    pub last_control: Mutex<Option<Instant>>,
    /// Songs saved with Tini, for the History tab.
    pub history: History,
}

/// How long to keep checking quickly after a change signal.
const FAST_WINDOW: Duration = Duration::from_secs(4);
const FAST_INTERVAL: Duration = Duration::from_millis(400);

impl AppState {
    /// Something probably changed (a player said so, or a Tini button was
    /// pressed): check now, then keep checking quickly for a few seconds,
    /// since the service can take a moment to report the new song.
    pub fn nudge(&self) {
        *self.fast_until.lock().unwrap() = Some(Instant::now() + FAST_WINDOW);
        self.poke.notify_one();
    }

    /// The active music service. Only Spotify can be connected so far, and
    /// settings never make another one active.
    pub fn service(&self) -> &dyn MusicService {
        self.spotify.as_ref()
    }

    pub fn save_settings(&self) {
        self.settings.lock().unwrap().save(&self.settings_path);
    }
}

pub fn emit_settings(app: &AppHandle) {
    let state = app.state::<AppState>();
    let settings = state.settings.lock().unwrap().clone();
    if let Some((toast_item, mini_item)) = state.tray_items.lock().unwrap().as_ref() {
        let _ = toast_item.set_checked(settings.show_toast);
        let _ = mini_item.set_checked(settings.show_mini);
    }
    let _ = app.emit("settings-changed", settings);
}

// ---------- following playback ----------

pub fn start_poller(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut last_id: Option<String> = None;
        // The last successful reading and when it was taken.
        let mut prev: Option<(NowPlaying, Instant)> = None;
        let mut first = true;
        let mut was_signed_in = false;
        loop {
            let state = app.state::<AppState>();
            let mut delay = Duration::from_secs(5);
            let signed_in = state.service().is_signed_in();
            if signed_in != was_signed_in {
                was_signed_in = signed_in;
                let _ = app.emit("auth-changed", signed_in);
            }
            if signed_in {
                match state.service().now_playing().await {
                    Ok(np) => {
                        let id = np.track.as_ref().map(|t| t.id.clone());
                        if id != last_id {
                            // Found the new song: no need to keep checking quickly.
                            *state.fast_until.lock().unwrap() = None;
                            if let (Some(track), false, true) = (&np.track, first, np.is_playing) {
                                // Only songs that start by themselves get the card.
                                if !changed_by_user(&state, prev.as_ref()) {
                                    show_toast(&app, Some(track.clone()));
                                }
                            }
                            last_id = id;
                        }
                        first = false;
                        prev = Some((np.clone(), Instant::now()));
                        delay = match (&np.track, np.is_playing) {
                            // Check again just after the song should end, or in 3s.
                            (Some(t), true) => {
                                let left = t.duration_ms.saturating_sub(np.progress_ms) + 500;
                                Duration::from_millis(left.clamp(800, 3000))
                            }
                            _ => Duration::from_secs(4),
                        };
                        if np.track.is_some() {
                            *state.last_track.lock().unwrap() = np.track.clone();
                        }
                        *state.now.lock().unwrap() = np.clone();
                        let _ = app.emit("now-playing", np);
                    }
                    Err(ServiceError::NotSignedIn) => {}
                    Err(e) => {
                        delay = match e {
                            ServiceError::RateLimited(s) => Duration::from_secs(s.max(5)),
                            _ => Duration::from_secs(6),
                        };
                        eprintln!("Couldn't read what's playing: {e:?}");
                        let np = NowPlaying { error: Some(e.to_string()), ..Default::default() };
                        *state.now.lock().unwrap() = np.clone();
                        let _ = app.emit("now-playing", np);
                    }
                }
            } else {
                first = true;
                last_id = None;
                prev = None;
            }
            let fast = state.fast_until.lock().unwrap().is_some_and(|t| Instant::now() < t);
            if fast {
                delay = delay.min(FAST_INTERVAL);
            }
            tokio::select! {
                _ = tokio::time::sleep(delay) => {}
                // A change signal: check (almost) right away.
                _ = state.poke.notified() => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        }
    });
}

/// Spotify crossfade can start the next song up to 12s early.
const NATURAL_END_WINDOW_MS: u64 = 12_500;
/// A song change this soon after a Tini control was pressed came from it.
const CONTROL_WINDOW: Duration = Duration::from_secs(8);

/// Guesses whether the user changed the song (skip, pick, start playback)
/// rather than the previous one ending by itself. The service doesn't say,
/// so it is inferred from how much of the previous song was left.
fn changed_by_user(state: &AppState, prev: Option<&(NowPlaying, Instant)>) -> bool {
    let recent_control = state.last_control.lock().unwrap().is_some_and(|t| t.elapsed() < CONTROL_WINDOW);
    is_user_change(recent_control, prev.map(|(np, at)| (np, at.elapsed())))
}

/// `prev` is the last reading before the change and how long ago it was taken.
fn is_user_change(recent_control: bool, prev: Option<(&NowPlaying, Duration)>) -> bool {
    if recent_control {
        return true;
    }
    let Some((prev, since)) = prev else { return true };
    let Some(track) = &prev.track else { return true };
    if !prev.is_playing {
        // Playback was paused or stopped and a different song started.
        return true;
    }
    let played = prev.progress_ms + since.as_millis() as u64;
    let left = track.duration_ms.saturating_sub(played);
    left > NATURAL_END_WINDOW_MS
}


// ---------- saving ----------

enum Saved {
    Added(Track, String),
    AlreadyThere(String),
}

pub async fn save_current(app: &AppHandle) {
    let state = app.state::<AppState>();
    // Ignore repeated presses while a save is running.
    let Ok(_guard) = state.saving.try_lock() else { return };
    let result = save_inner(app).await;
    // The confirmation replaces the now-playing card, if it's up.
    hide_toast_now(app);
    match result {
        Ok(Saved::Added(track, name)) => {
            state.history.record(&track, &name);
            let _ = app.emit("history-changed", state.history.list());
            show_hud(app, HudKind::Added, format!("Saved to {name}"));
        }
        Ok(Saved::AlreadyThere(name)) => show_hud(app, HudKind::Exists, format!("Already in {name}")),
        Err(msg) => show_hud(app, HudKind::Error, msg),
    }
}

async fn save_inner(app: &AppHandle) -> Result<Saved, String> {
    let state = app.state::<AppState>();
    let service = state.service();
    if !service.is_signed_in() {
        return Err(ServiceError::NotSignedIn.to_string());
    }
    let np = service.now_playing().await.map_err(|e| e.to_string())?;
    let Some(track) = np.track else {
        return Err(if np.unsupported {
            "Only songs can be saved.".into()
        } else {
            "Nothing is playing right now.".into()
        });
    };
    let target = {
        let s = state.settings.lock().unwrap();
        s.target_for(s.active_service)
    };
    match target {
        SaveTarget::Liked => {
            let name = "Liked Songs".to_string();
            if service.liked_contains(&track).await.map_err(|e| e.to_string())? {
                return Ok(Saved::AlreadyThere(name));
            }
            service.add_to_liked(&track).await.map_err(|e| e.to_string())?;
            Ok(Saved::Added(track, name))
        }
        SaveTarget::Playlist { id, name } => add_to(service, &id, &name, track).await.map_err(|e| e.to_string()),
        SaveTarget::TiniPlaylist => {
            let id = tini_playlist_id(app).await?;
            match add_to(service, &id, TINI_PLAYLIST_NAME, track.clone()).await {
                // The user deleted the playlist: make a new one and retry.
                Err(ServiceError::Http(404, _)) => {
                    state.settings.lock().unwrap().tini_playlist = None;
                    let id = tini_playlist_id(app).await?;
                    add_to(service, &id, TINI_PLAYLIST_NAME, track).await.map_err(|e| e.to_string())
                }
                other => other.map_err(|e| e.to_string()),
            }
        }
    }
}

async fn add_to(service: &dyn MusicService, id: &str, name: &str, track: Track) -> Result<Saved, ServiceError> {
    if service.playlist_contains(id, &track).await? {
        return Ok(Saved::AlreadyThere(name.to_string()));
    }
    service.add_to_playlist(id, &track).await?;
    Ok(Saved::Added(track, name.to_string()))
}

/// The picture Tini gives its playlist: the Tini mark on purple.
pub const TINI_PICKS_COVER: &[u8] = include_bytes!("../assets/tini-picks-cover.jpg");

/// The id of the "Tini Picks" playlist. Checked on every save, so a Tini
/// Picks the user deleted is made again (private) instead of filling up out
/// of sight.
pub async fn tini_playlist_id(app: &AppHandle) -> Result<String, String> {
    let state = app.state::<AppState>();
    let service = state.service();
    let account = service.account().await.map_err(|e| e.to_string())?;
    let known = state
        .settings
        .lock()
        .unwrap()
        .tini_playlist
        .clone()
        .filter(|(user, _)| *user == account.id)
        .map(|(_, id)| id);
    let (playlist, _) = service
        .find_or_create_playlist(TINI_PLAYLIST_NAME, TINI_PLAYLIST_DESCRIPTION, known.as_deref())
        .await
        .map_err(|e| e.to_string())?;
    if known.as_deref() != Some(playlist.id.as_str()) {
        state.settings.lock().unwrap().tini_playlist = Some((account.id, playlist.id.clone()));
        state.save_settings();
    }
    set_cover_once(&state, &playlist.id).await;
    Ok(playlist.id)
}

/// Gives Tini Picks Tini's cover, once per playlist. A failure, such as a
/// sign-in from before the cover permission, is tried again on the next save
/// and never fails the save itself.
async fn set_cover_once(state: &AppState, id: &str) {
    if state.settings.lock().unwrap().tini_cover_set.as_deref() == Some(id) {
        return;
    }
    if state.service().set_playlist_cover(id, TINI_PICKS_COVER).await.is_ok() {
        state.settings.lock().unwrap().tini_cover_set = Some(id.to_string());
        state.save_settings();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(progress_ms: u64, is_playing: bool) -> NowPlaying {
        NowPlaying {
            track: Some(Track {
                id: "a".into(),
                uri: "spotify:track:a".into(),
                title: "A".into(),
                artists: vec![],
                album: String::new(),
                cover_url: None,
                duration_ms: 200_000,
                url: None,
                source: "spotify",
            }),
            is_playing,
            progress_ms,
            ..Default::default()
        }
    }

    const S: fn(u64) -> Duration = Duration::from_secs;

    #[test]
    fn song_ending_by_itself_is_not_the_user() {
        // 2s left at the last check, checked again 2.5s later.
        assert!(!is_user_change(false, Some((&reading(198_000, true), Duration::from_millis(2500)))));
        // Last check was 3s before the end; the next one came late.
        assert!(!is_user_change(false, Some((&reading(197_000, true), S(8)))));
    }

    #[test]
    fn crossfade_counts_as_by_itself() {
        // Next song started with 10s of the previous one left.
        assert!(!is_user_change(false, Some((&reading(187_000, true), S(3)))));
    }

    #[test]
    fn skipping_mid_song_is_the_user() {
        assert!(is_user_change(false, Some((&reading(60_000, true), S(2)))));
    }

    #[test]
    fn starting_after_pause_or_nothing_is_the_user() {
        assert!(is_user_change(false, Some((&reading(199_000, false), S(2)))));
        assert!(is_user_change(false, Some((&NowPlaying::default(), S(2)))));
        assert!(is_user_change(false, None));
    }

    #[test]
    fn tini_buttons_are_the_user() {
        assert!(is_user_change(true, Some((&reading(199_000, true), S(1)))));
    }
}
