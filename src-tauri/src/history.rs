//! The songs saved with Tini, newest first, shown in the History tab.
//! Kept in a small JSON file in the app's data folder.

use crate::service::Track;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_ENTRIES: usize = 50;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SavedSong {
    pub id: String,
    pub title: String,
    pub artists: Vec<String>,
    pub cover_url: Option<String>,
    pub url: Option<String>,
    /// The service's own link, which opens its app (e.g. "spotify:track:…").
    /// Empty for songs saved by older versions.
    #[serde(default)]
    pub uri: String,
    /// The service it was saved to, e.g. "spotify".
    pub source: String,
    /// The playlist (or "Liked Songs") it went into.
    pub saved_to: String,
    /// Seconds since the Unix epoch.
    pub saved_at: u64,
}

pub struct History {
    path: PathBuf,
    items: Mutex<Vec<SavedSong>>,
}

impl History {
    pub fn load(path: PathBuf) -> Self {
        let items = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Self { path, items: Mutex::new(items) }
    }

    pub fn list(&self) -> Vec<SavedSong> {
        self.items.lock().unwrap().clone()
    }

    /// Puts the song at the top; a song saved again moves up instead of
    /// appearing twice.
    pub fn record(&self, track: &Track, saved_to: &str) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let entry = SavedSong {
            id: track.id.clone(),
            title: track.title.clone(),
            artists: track.artists.clone(),
            cover_url: track.cover_url.clone(),
            url: track.url.clone(),
            uri: track.uri.clone(),
            source: track.source.to_string(),
            saved_to: saved_to.to_string(),
            saved_at: now,
        };
        let items = {
            let mut items = self.items.lock().unwrap();
            push(&mut items, entry);
            items.clone()
        };
        write(&self.path, &items);
    }

    pub fn clear(&self) {
        self.items.lock().unwrap().clear();
        write(&self.path, &[]);
    }
}

fn push(items: &mut Vec<SavedSong>, entry: SavedSong) {
    items.retain(|s| !(s.id == entry.id && s.source == entry.source));
    items.insert(0, entry);
    items.truncate(MAX_ENTRIES);
}

fn write(path: &Path, items: &[SavedSong]) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_string(items) {
        let _ = std::fs::write(path, json);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: &str) -> SavedSong {
        SavedSong {
            id: id.into(),
            title: id.into(),
            artists: vec![],
            cover_url: None,
            url: None,
            uri: String::new(),
            source: "spotify".into(),
            saved_to: "Tini Picks".into(),
            saved_at: 0,
        }
    }

    #[test]
    fn newest_first_without_duplicates() {
        let mut items = vec![];
        push(&mut items, song("a"));
        push(&mut items, song("b"));
        push(&mut items, song("a"));
        let ids: Vec<_> = items.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
    }

    #[test]
    fn keeps_at_most_fifty() {
        let mut items = vec![];
        for i in 0..60 {
            push(&mut items, song(&i.to_string()));
        }
        assert_eq!(items.len(), MAX_ENTRIES);
        assert_eq!(items[0].id, "59");
    }
}
