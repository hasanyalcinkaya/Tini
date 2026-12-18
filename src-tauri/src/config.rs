//! User settings, persisted as JSON in the app's config folder.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Ctrl + Alt + S on Windows. On macOS ⌘⌥S is taken by Finder and many apps,
/// so it's ⌃⌥S there.
#[cfg(not(target_os = "macos"))]
pub const DEFAULT_HOTKEY: &str = "CommandOrControl+Alt+S";
#[cfg(target_os = "macos")]
pub const DEFAULT_HOTKEY: &str = "Control+Alt+S";
pub const TINI_PLAYLIST_NAME: &str = "Tini Picks";
pub const TINI_PLAYLIST_DESCRIPTION: &str = "Songs saved with Tini.";

/// The music services Tini knows about. Only one is used at a time.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Default)]
#[serde(rename_all = "snake_case")]
pub enum ServiceId {
    #[default]
    Spotify,
    YoutubeMusic,
    AppleMusic,
}

impl ServiceId {
    pub const ALL: [ServiceId; 3] = [ServiceId::Spotify, ServiceId::YoutubeMusic, ServiceId::AppleMusic];

    pub fn name(self) -> &'static str {
        match self {
            ServiceId::Spotify => "Spotify",
            ServiceId::YoutubeMusic => "YouTube Music",
            ServiceId::AppleMusic => "Apple Music",
        }
    }

    /// Whether Tini can connect to it yet.
    pub fn available(self) -> bool {
        matches!(self, ServiceId::Spotify)
    }
}

/// Where the shortcut saves the current song.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SaveTarget {
    /// A playlist Tini creates and manages for the user.
    TiniPlaylist,
    /// The service's "Liked Songs" collection.
    Liked,
    /// One of the user's own playlists.
    Playlist { id: String, name: String },
}

/// The screen corner the now-playing card shows in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Default for Corner {
    /// Where the system's own notifications appear.
    fn default() -> Self {
        if cfg!(target_os = "macos") {
            Corner::TopRight
        } else {
            Corner::BottomRight
        }
    }
}

impl Corner {
    pub fn is_left(self) -> bool {
        matches!(self, Corner::TopLeft | Corner::BottomLeft)
    }
    pub fn is_top(self) -> bool {
        matches!(self, Corner::TopLeft | Corner::TopRight)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub hotkey: String,
    /// The service the shortcut, card and mini player work with.
    pub active_service: ServiceId,
    /// Where songs are saved, per service.
    pub targets: BTreeMap<ServiceId, SaveTarget>,
    /// Older settings files had one target, for Spotify. Read once, then moved
    /// into `targets`.
    #[serde(rename = "target", skip_serializing)]
    pub legacy_target: Option<SaveTarget>,
    pub show_toast: bool,
    pub show_mini: bool,
    pub toast_seconds: u32,
    pub toast_corner: Corner,
    /// Id of the playlist Tini created, per signed-in user id.
    pub tini_playlist: Option<(String, String)>,
    /// The Client ID of the user's own Spotify app.
    pub spotify_client_id: Option<String>,
    /// Whether Tini Picks shows on the user's profile.
    pub tini_playlist_public: bool,
    /// Tini Picks playlist that already got Tini's cover, so a cover the
    /// user picks later in Spotify is left alone.
    pub tini_cover_set: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hotkey: DEFAULT_HOTKEY.into(),
            active_service: ServiceId::default(),
            targets: BTreeMap::new(),
            legacy_target: None,
            show_toast: true,
            show_mini: false,
            toast_seconds: 4,
            toast_corner: Corner::default(),
            tini_playlist: None,
            spotify_client_id: None,
            tini_playlist_public: false,
            tini_cover_set: None,
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .map(|mut s: Settings| {
                s.toast_seconds = s.toast_seconds.clamp(2, 20);
                if let Some(t) = s.legacy_target.take() {
                    s.targets.entry(ServiceId::Spotify).or_insert(t);
                }
                if !s.active_service.available() {
                    s.active_service = ServiceId::default();
                }
                s
            })
            .unwrap_or_default()
    }

    /// Where songs from this service go; Tini's own playlist unless the
    /// user picked something else.
    pub fn target_for(&self, service: ServiceId) -> SaveTarget {
        self.targets.get(&service).cloned().unwrap_or(SaveTarget::TiniPlaylist)
    }

    pub fn save(&self, path: &Path) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }
}

pub fn settings_path(dir: PathBuf) -> PathBuf {
    dir.join("settings.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_the_old_single_target_to_spotify() {
        let dir = std::env::temp_dir().join(format!("tini-test-{}", std::process::id()));
        let path = settings_path(dir.clone());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, r#"{"target":{"kind":"liked"}}"#).unwrap();
        let s = Settings::load(&path);
        assert_eq!(s.target_for(ServiceId::Spotify), SaveTarget::Liked);
        assert_eq!(s.target_for(ServiceId::YoutubeMusic), SaveTarget::TiniPlaylist);
        assert!(serde_json::to_string(&s).unwrap().contains(r#""targets":{"spotify":{"kind":"liked"}}"#));
        let _ = std::fs::remove_dir_all(dir);
    }
}
