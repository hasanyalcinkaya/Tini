//! The music-service abstraction.
//!
//! Everything outside this module and the service implementations (the
//! poller, the shortcut, the windows) talks to a `MusicService`, so another
//! service such as Apple Music or YouTube Music can be added as a new module
//! without touching the rest of the app.

use async_trait::async_trait;
use serde::Serialize;
use std::fmt;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Track {
    pub id: String,
    /// Service-specific URI used for adding, e.g. `spotify:track:...`.
    pub uri: String,
    pub title: String,
    pub artists: Vec<String>,
    pub album: String,
    pub cover_url: Option<String>,
    pub duration_ms: u64,
    /// Link that opens the song in the service.
    pub url: Option<String>,
    /// Which service this came from, e.g. "spotify".
    pub source: &'static str,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct NowPlaying {
    pub track: Option<Track>,
    pub is_playing: bool,
    pub progress_ms: u64,
    /// Something is playing, but it can't be saved (a podcast or an ad).
    pub unsupported: bool,
    /// Why the last check failed, if it did.
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlaylistInfo {
    pub id: String,
    pub name: String,
    pub image: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Account {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub enum ServiceError {
    NotSignedIn,
    RateLimited(u64),
    Http(u16, String),
    Network(String),
    Other(String),
}

impl fmt::Display for ServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ServiceError::NotSignedIn => write!(f, "Not connected. Open Tini settings to connect."),
            ServiceError::RateLimited(s) => write!(f, "Too many requests. Try again in {s}s."),
            ServiceError::Http(403, m) if m.to_lowercase().contains("premium") => {
                write!(f, "This needs Spotify Premium.")
            }
            ServiceError::Http(code, m) if m.is_empty() => write!(f, "Request failed ({code})."),
            ServiceError::Http(_, m) => write!(f, "{m}"),
            ServiceError::Network(m) => write!(f, "Network error: {m}"),
            ServiceError::Other(m) => write!(f, "{m}"),
        }
    }
}

pub type Result<T> = std::result::Result<T, ServiceError>;

#[async_trait]
pub trait MusicService: Send + Sync {
    fn is_signed_in(&self) -> bool;
    async fn account(&self) -> Result<Account>;
    async fn now_playing(&self) -> Result<NowPlaying>;

    /// Playlists the user is allowed to add songs to.
    async fn writable_playlists(&self) -> Result<Vec<PlaylistInfo>>;
    /// The user's playlist with this name, made if there's none. `true` when
    /// it was just made.
    async fn find_or_create_playlist(&self, name: &str, description: &str, public: bool) -> Result<(PlaylistInfo, bool)>;
    /// Shows the playlist on the user's profile, or hides it.
    async fn set_playlist_public(&self, _playlist_id: &str, _public: bool) -> Result<()> {
        Err(ServiceError::Other("This service can't change that.".into()))
    }
    /// Sets the playlist's picture from a JPEG.
    async fn set_playlist_cover(&self, _playlist_id: &str, _jpeg: &[u8]) -> Result<()> {
        Err(ServiceError::Other("This service can't change that.".into()))
    }
    async fn playlist_contains(&self, playlist_id: &str, track: &Track) -> Result<bool>;
    async fn add_to_playlist(&self, playlist_id: &str, track: &Track) -> Result<()>;
    async fn liked_contains(&self, track: &Track) -> Result<bool>;
    async fn add_to_liked(&self, track: &Track) -> Result<()>;

    async fn play_pause(&self, currently_playing: bool) -> Result<()>;
    async fn next(&self) -> Result<()>;
    async fn previous(&self) -> Result<()>;
}
