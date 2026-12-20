//! Spotify: sign-in (OAuth with PKCE, no client secret) and the Web API.
//!
//! Uses the endpoints Spotify introduced for Development Mode apps in
//! February 2026: `/playlists/{id}/items`, `POST /me/playlists` and
//! `/me/library`.

use crate::service::*;
use async_trait::async_trait;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::{distributions::Alphanumeric, Rng};
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Tokens saved by older versions carry no Client ID; they were issued to
/// this app.
const LEGACY_CLIENT_ID: &str = "789ed98510754bed80a823721755e5df";
pub const REDIRECT_PORT: u16 = 43821;
const API: &str = "https://api.spotify.com/v1";
const TOKEN_URL: &str = "https://accounts.spotify.com/api/token";
const AUTHORIZE_URL: &str = "https://accounts.spotify.com/authorize";
const SCOPES: &str = "user-read-currently-playing user-read-playback-state \
user-modify-playback-state playlist-read-private playlist-read-collaborative \
playlist-modify-private playlist-modify-public user-library-read user-library-modify ugc-image-upload";
/// Needed to set a playlist's picture; sign-ins from before Tini asked for it
/// don't have it.
const COVER_SCOPE: &str = "ugc-image-upload";
/// How long a playlist's song list is trusted before it is read again.
const PLAYLIST_CACHE_TTL: Duration = Duration::from_secs(600);

pub fn redirect_uri() -> String {
    format!("http://127.0.0.1:{REDIRECT_PORT}/callback")
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn legacy_client_id() -> String {
    LEGACY_CLIENT_ID.into()
}

/// A Spotify Client ID is 32 hexadecimal characters.
pub fn is_valid_client_id(id: &str) -> bool {
    id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Tokens {
    /// The app that issued these tokens; refreshing must use the same one.
    #[serde(default = "legacy_client_id")]
    client_id: String,
    access_token: String,
    refresh_token: String,
    /// Unix seconds.
    expires_at: u64,
    /// What the user allowed, space-separated. Empty if not known.
    #[serde(default)]
    scope: String,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: u64,
    #[serde(default)]
    scope: String,
}

pub struct Spotify {
    http: reqwest::Client,
    token_path: PathBuf,
    tokens: tokio::sync::Mutex<Option<Tokens>>,
    signed_in: std::sync::atomic::AtomicBool,
    account: Mutex<Option<Account>>,
    playlist_cache: Mutex<HashMap<String, (Instant, HashSet<String>)>>,
    /// The user's own Spotify app, which every new sign-in goes through.
    client_id: Mutex<Option<String>>,
    /// Set to stop a sign-in that is waiting for the browser.
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Spotify {
    pub fn new(token_path: PathBuf) -> Self {
        let tokens: Option<Tokens> = std::fs::read_to_string(&token_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok());
        Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(15))
                .build()
                .expect("http client"),
            token_path,
            signed_in: std::sync::atomic::AtomicBool::new(tokens.is_some()),
            tokens: tokio::sync::Mutex::new(tokens),
            account: Mutex::new(None),
            playlist_cache: Mutex::new(HashMap::new()),
            client_id: Mutex::new(None),
            cancel: Default::default(),
        }
    }

    pub fn set_client_id(&self, id: Option<String>) {
        *self.client_id.lock().unwrap() = id;
    }

    /// The Client ID behind the saved sign-in, if there is one.
    pub async fn signed_in_client_id(&self) -> Option<String> {
        self.tokens.lock().await.as_ref().map(|t| t.client_id.clone())
    }

    /// Stops a sign-in that is waiting for the browser.
    pub fn cancel_sign_in(&self) {
        self.cancel.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    // ---------- sign-in ----------

    /// Runs the whole browser sign-in. `open_url` opens the authorize page.
    pub async fn sign_in(&self, open_url: impl FnOnce(String) -> std::result::Result<(), String>) -> Result<Account> {
        let client_id = self
            .client_id
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| ServiceError::Other("Paste your Spotify Client ID first.".into()))?;
        self.cancel.store(false, std::sync::atomic::Ordering::SeqCst);
        let verifier: String = rand::thread_rng()
            .sample_iter(&Alphanumeric)
            .take(64)
            .map(char::from)
            .collect();
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let state: String = rand::thread_rng()
            .sample_iter(&Alphanumeric)
            .take(16)
            .map(char::from)
            .collect();

        let listener = TcpListener::bind(("127.0.0.1", REDIRECT_PORT)).map_err(|e| {
            ServiceError::Other(format!(
                "Couldn't listen on port {REDIRECT_PORT} for the sign-in ({e}). Is another sign-in still open?"
            ))
        })?;

        let mut url = url::Url::parse(AUTHORIZE_URL).unwrap();
        url.query_pairs_mut()
            .append_pair("client_id", &client_id)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", &redirect_uri())
            .append_pair("code_challenge_method", "S256")
            .append_pair("code_challenge", &challenge)
            .append_pair("state", &state)
            .append_pair("scope", SCOPES);
        open_url(url.to_string()).map_err(ServiceError::Other)?;

        let cancel = self.cancel.clone();
        let code = tauri::async_runtime::spawn_blocking(move || wait_for_code(listener, &state, &cancel))
            .await
            .map_err(|e| ServiceError::Other(e.to_string()))??;

        let resp = self
            .http
            .post(TOKEN_URL)
            .form(&[
                ("grant_type", "authorization_code"),
                ("code", code.as_str()),
                ("redirect_uri", redirect_uri().as_str()),
                ("client_id", client_id.as_str()),
                ("code_verifier", verifier.as_str()),
            ])
            .send()
            .await
            .map_err(|e| ServiceError::Network(e.to_string()))?;
        let tokens = self.read_token_response(resp, None, &client_id).await?;
        self.store_tokens(Some(tokens.clone()));
        *self.tokens.lock().await = Some(tokens);
        self.signed_in.store(true, std::sync::atomic::Ordering::SeqCst);
        *self.account.lock().unwrap() = None;
        self.playlist_cache.lock().unwrap().clear();
        match self.account().await {
            // Development-mode apps only let in accounts on their allowlist.
            Err(ServiceError::Http(403, _)) => {
                self.sign_out().await;
                Err(ServiceError::Other(
                    "Spotify didn't let this account use your app. On the Spotify Developer Dashboard, open your app, \
                     go to User Management and add the e-mail of the Spotify account you signed in with."
                        .into(),
                ))
            }
            other => other,
        }
    }

    pub async fn sign_out(&self) {
        *self.tokens.lock().await = None;
        self.signed_in.store(false, std::sync::atomic::Ordering::SeqCst);
        *self.account.lock().unwrap() = None;
        self.playlist_cache.lock().unwrap().clear();
        self.store_tokens(None);
    }

    fn store_tokens(&self, tokens: Option<Tokens>) {
        match tokens {
            Some(t) => {
                if let Some(dir) = self.token_path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                if let Ok(json) = serde_json::to_string(&t) {
                    let _ = std::fs::write(&self.token_path, json);
                    restrict_permissions(&self.token_path);
                }
            }
            None => {
                let _ = std::fs::remove_file(&self.token_path);
            }
        }
    }

    async fn read_token_response(&self, resp: reqwest::Response, old_refresh: Option<&str>, client_id: &str) -> Result<Tokens> {
        let status = resp.status();
        if !status.is_success() {
            let body: Value = resp.json().await.unwrap_or(Value::Null);
            let msg = body["error_description"]
                .as_str()
                .or(body["error"].as_str())
                .unwrap_or("")
                .to_string();
            if status == StatusCode::BAD_REQUEST && body["error"] == "invalid_grant" {
                return Err(ServiceError::NotSignedIn);
            }
            return Err(ServiceError::Http(status.as_u16(), msg));
        }
        let t: TokenResponse = resp.json().await.map_err(|e| ServiceError::Network(e.to_string()))?;
        let refresh_token = t
            .refresh_token
            .or(old_refresh.map(String::from))
            .ok_or_else(|| ServiceError::Other("Spotify didn't return a refresh token.".into()))?;
        Ok(Tokens {
            client_id: client_id.into(),
            access_token: t.access_token,
            refresh_token,
            expires_at: now_secs() + t.expires_in,
            scope: t.scope,
        })
    }

    /// A valid access token, refreshed if it expires within a minute.
    async fn access_token(&self, force_refresh: bool) -> Result<String> {
        let mut guard = self.tokens.lock().await;
        let tokens = guard.as_ref().ok_or(ServiceError::NotSignedIn)?.clone();
        if !force_refresh && tokens.expires_at > now_secs() + 60 {
            return Ok(tokens.access_token);
        }
        let resp = self
            .http
            .post(TOKEN_URL)
            .form(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", tokens.refresh_token.as_str()),
                ("client_id", tokens.client_id.as_str()),
            ])
            .send()
            .await
            .map_err(|e| ServiceError::Network(e.to_string()))?;
        match self.read_token_response(resp, Some(&tokens.refresh_token), &tokens.client_id).await {
            Ok(mut fresh) => {
                if fresh.scope.is_empty() {
                    fresh.scope = tokens.scope.clone();
                }
                self.store_tokens(Some(fresh.clone()));
                let access = fresh.access_token.clone();
                *guard = Some(fresh);
                Ok(access)
            }
            Err(ServiceError::NotSignedIn) => {
                // The refresh token was revoked: the user has to sign in again.
                *guard = None;
                self.signed_in.store(false, std::sync::atomic::Ordering::SeqCst);
                self.store_tokens(None);
                Err(ServiceError::NotSignedIn)
            }
            Err(e) => Err(e),
        }
    }

    // ---------- Web API ----------

    async fn call(&self, method: Method, path: &str, query: &[(&str, &str)], body: Option<Value>) -> Result<Value> {
        let url = if path.starts_with("https://") { path.to_string() } else { format!("{API}{path}") };
        let mut retried = false;
        loop {
            let token = self.access_token(retried).await?;
            let mut req = self.http.request(method.clone(), &url).bearer_auth(token).query(query);
            req = match &body {
                Some(b) => req.json(b),
                // Spotify wants a body (even empty) on PUT/POST.
                None if method == Method::PUT || method == Method::POST => req.json(&json!({})),
                None => req,
            };
            let resp = req.send().await.map_err(|e| ServiceError::Network(e.to_string()))?;
            let status = resp.status();
            if status == StatusCode::UNAUTHORIZED && !retried {
                retried = true;
                continue;
            }
            if status == StatusCode::TOO_MANY_REQUESTS {
                let secs = resp
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(5);
                return Err(ServiceError::RateLimited(secs));
            }
            let text = resp.text().await.unwrap_or_default();
            let value: Value = if text.trim().is_empty() {
                Value::Null
            } else {
                serde_json::from_str(&text).unwrap_or(Value::Null)
            };
            if !status.is_success() {
                let msg = value["error"]["message"].as_str().unwrap_or("").to_string();
                return Err(ServiceError::Http(status.as_u16(), msg));
            }
            return Ok(value);
        }
    }

    /// Follows `next` links and collects every `items` entry.
    async fn collect_pages(&self, first: &str, query: &[(&str, &str)]) -> Result<Vec<Value>> {
        let mut out = Vec::new();
        let mut page = self.call(Method::GET, first, query, None).await?;
        loop {
            if let Some(items) = page["items"].as_array() {
                out.extend(items.iter().cloned());
            }
            match page["next"].as_str() {
                Some(next) if !next.is_empty() => {
                    page = self.call(Method::GET, next, &[], None).await?;
                }
                _ => return Ok(out),
            }
        }
    }

    async fn playlist_uris(&self, playlist_id: &str) -> Result<HashSet<String>> {
        if let Some((at, set)) = self.playlist_cache.lock().unwrap().get(playlist_id) {
            if at.elapsed() < PLAYLIST_CACHE_TTL {
                return Ok(set.clone());
            }
        }
        let items = self
            .collect_pages(&format!("/playlists/{playlist_id}/items"), &[("limit", "50")])
            .await?;
        let set: HashSet<String> = items
            .iter()
            // New responses wrap the song in `item`; older ones used `track`.
            .filter_map(|i| i["item"]["uri"].as_str().or(i["track"]["uri"].as_str()))
            .map(String::from)
            .collect();
        self.playlist_cache
            .lock()
            .unwrap()
            .insert(playlist_id.to_string(), (Instant::now(), set.clone()));
        Ok(set)
    }
}

fn parse_track(item: &Value) -> Option<Track> {
    if item["type"].as_str() != Some("track") {
        return None;
    }
    let images = item["album"]["images"].as_array();
    // Images come largest first; pick one around 300px for the small cards.
    let cover_url = images.and_then(|imgs| {
        imgs.iter()
            .rfind(|i| i["width"].as_u64().is_none_or(|w| w >= 200))
            .or_else(|| imgs.first())
            .and_then(|i| i["url"].as_str())
            .map(String::from)
    });
    Some(Track {
        id: item["id"].as_str()?.to_string(),
        uri: item["uri"].as_str()?.to_string(),
        title: item["name"].as_str().unwrap_or("").to_string(),
        artists: item["artists"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x["name"].as_str().map(String::from)).collect())
            .unwrap_or_default(),
        album: item["album"]["name"].as_str().unwrap_or("").to_string(),
        cover_url,
        duration_ms: item["duration_ms"].as_u64().unwrap_or(0),
        url: item["external_urls"]["spotify"].as_str().map(String::from),
        source: "spotify",
    })
}

/// The playlist with `known_id` if it's still there (even renamed), else the
/// first one called `name`.
fn pick_playlist(mine: Vec<PlaylistInfo>, name: &str, known_id: Option<&str>) -> Option<PlaylistInfo> {
    if let Some(id) = known_id {
        if let Some(p) = mine.iter().find(|p| p.id == id) {
            return Some(p.clone());
        }
    }
    mine.into_iter().find(|p| p.name == name)
}

fn parse_playlist(p: &Value) -> Option<PlaylistInfo> {
    Some(PlaylistInfo {
        id: p["id"].as_str()?.to_string(),
        name: p["name"].as_str().unwrap_or("").to_string(),
        image: p["images"]
            .as_array()
            .and_then(|i| i.last())
            .and_then(|i| i["url"].as_str())
            .map(String::from),
    })
}

#[async_trait]
impl MusicService for Spotify {
    fn is_signed_in(&self) -> bool {
        self.signed_in.load(std::sync::atomic::Ordering::SeqCst)
    }

    async fn account(&self) -> Result<Account> {
        if let Some(a) = self.account.lock().unwrap().clone() {
            return Ok(a);
        }
        let me = self.call(Method::GET, "/me", &[], None).await?;
        let id = me["id"].as_str().unwrap_or("").to_string();
        let account = Account {
            name: me["display_name"].as_str().filter(|s| !s.is_empty()).unwrap_or(&id).to_string(),
            id,
        };
        *self.account.lock().unwrap() = Some(account.clone());
        Ok(account)
    }

    async fn now_playing(&self) -> Result<NowPlaying> {
        let v = self
            .call(Method::GET, "/me/player/currently-playing", &[("additional_types", "episode")], None)
            .await?;
        if v.is_null() {
            return Ok(NowPlaying::default());
        }
        let track = parse_track(&v["item"]);
        Ok(NowPlaying {
            unsupported: track.is_none() && !v["currently_playing_type"].is_null(),
            is_playing: v["is_playing"].as_bool().unwrap_or(false),
            progress_ms: v["progress_ms"].as_u64().unwrap_or(0),
            track,
            error: None,
        })
    }

    async fn writable_playlists(&self) -> Result<Vec<PlaylistInfo>> {
        let me = self.account().await?;
        let all = self.collect_pages("/me/playlists", &[("limit", "50")]).await?;
        Ok(all
            .iter()
            .filter(|p| p["owner"]["id"].as_str() == Some(me.id.as_str()) || p["collaborative"] == true)
            .filter_map(parse_playlist)
            .collect())
    }

    async fn find_or_create_playlist(&self, name: &str, description: &str, known_id: Option<&str>) -> Result<(PlaylistInfo, bool)> {
        // A playlist the user deleted is gone from this list, though Spotify
        // would still accept songs for it.
        let mine = self.writable_playlists().await?;
        if let Some(existing) = pick_playlist(mine, name, known_id) {
            return Ok((existing, false));
        }
        // Private, so it's not on the user's profile either.
        let created = self
            .call(
                Method::POST,
                "/me/playlists",
                &[],
                Some(json!({ "name": name, "description": description, "public": false })),
            )
            .await?;
        let playlist = parse_playlist(&created).ok_or_else(|| ServiceError::Other("Couldn't create the playlist.".into()))?;
        Ok((playlist, true))
    }

    async fn set_playlist_cover(&self, playlist_id: &str, jpeg: &[u8]) -> Result<()> {
        if self.tokens.lock().await.as_ref().is_some_and(|t| !t.scope.is_empty() && !t.scope.split(' ').any(|s| s == COVER_SCOPE)) {
            return Err(ServiceError::Other(
                "Disconnect and connect Spotify again to let Tini change the cover.".into(),
            ));
        }
        let body = base64::engine::general_purpose::STANDARD.encode(jpeg);
        let url = format!("{API}/playlists/{playlist_id}/images");
        let mut retried = false;
        loop {
            let token = self.access_token(retried).await?;
            let resp = self
                .http
                .put(&url)
                .bearer_auth(token)
                .header("Content-Type", "image/jpeg")
                .body(body.clone())
                .send()
                .await
                .map_err(|e| ServiceError::Network(e.to_string()))?;
            let status = resp.status();
            if status == StatusCode::UNAUTHORIZED && !retried {
                retried = true;
                continue;
            }
            if status.is_success() {
                return Ok(());
            }
            return Err(match status {
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => ServiceError::Other(
                    "Spotify didn't allow Tini to change the cover. Disconnect and connect Spotify again, then try once more."
                        .into(),
                ),
                _ => ServiceError::Http(status.as_u16(), String::new()),
            });
        }
    }

    async fn playlist_contains(&self, playlist_id: &str, track: &Track) -> Result<bool> {
        if !self.playlist_uris(playlist_id).await?.contains(&track.uri) {
            return Ok(false);
        }
        // The saved copy says it's there: read the playlist again, in case
        // the song was removed in Spotify since.
        self.playlist_cache.lock().unwrap().remove(playlist_id);
        Ok(self.playlist_uris(playlist_id).await?.contains(&track.uri))
    }

    async fn add_to_playlist(&self, playlist_id: &str, track: &Track) -> Result<()> {
        let path = format!("/playlists/{playlist_id}/items");
        let body = json!({ "uris": [track.uri] });
        match self.call(Method::POST, &path, &[], Some(body)).await {
            Ok(_) => {}
            // Fall back to the query-string form if the body is rejected.
            Err(ServiceError::Http(400, _)) => {
                self.call(Method::POST, &path, &[("uris", track.uri.as_str())], None).await?;
            }
            Err(e) => return Err(e),
        }
        if let Some((_, set)) = self.playlist_cache.lock().unwrap().get_mut(playlist_id) {
            set.insert(track.uri.clone());
        }
        Ok(())
    }

    async fn liked_contains(&self, track: &Track) -> Result<bool> {
        let v = self
            .call(Method::GET, "/me/library/contains", &[("uris", track.uri.as_str())], None)
            .await?;
        Ok(v.as_array().and_then(|a| a.first()).and_then(Value::as_bool).unwrap_or(false))
    }

    async fn add_to_liked(&self, track: &Track) -> Result<()> {
        self.call(Method::PUT, "/me/library", &[("uris", track.uri.as_str())], None).await?;
        Ok(())
    }

    async fn play_pause(&self, currently_playing: bool) -> Result<()> {
        let path = if currently_playing { "/me/player/pause" } else { "/me/player/play" };
        self.call(Method::PUT, path, &[], None).await.map(|_| ())
    }

    async fn next(&self) -> Result<()> {
        self.call(Method::POST, "/me/player/next", &[], None).await.map(|_| ())
    }

    async fn previous(&self) -> Result<()> {
        self.call(Method::POST, "/me/player/previous", &[], None).await.map(|_| ())
    }
}

// ---------- local redirect listener ----------

const PAGE: &str = r#"<!doctype html><meta charset="utf-8"><title>Tini</title>
<body style="font-family:system-ui,sans-serif;background:#111;color:#eee;display:grid;place-items:center;height:100vh;margin:0">
<div style="text-align:center"><div style="font-size:42px">{icon}</div><h2>{title}</h2><p style="color:#aaa">You can close this tab.</p></div>"#;

fn respond(stream: &mut std::net::TcpStream, status: &str, icon: &str, title: &str) {
    let body = PAGE.replace("{icon}", icon).replace("{title}", title);
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

/// Waits (up to 5 minutes) for Spotify to redirect the browser back to us.
fn wait_for_code(listener: TcpListener, state: &str, cancel: &std::sync::atomic::AtomicBool) -> Result<String> {
    listener.set_nonblocking(true).ok();
    let deadline = Instant::now() + Duration::from_secs(300);
    while Instant::now() < deadline {
        if cancel.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(ServiceError::Other("Sign-in was cancelled.".into()));
        }
        let (mut stream, _) = match listener.accept() {
            Ok(c) => c,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            Err(e) => return Err(ServiceError::Other(e.to_string())),
        };
        stream.set_nonblocking(false).ok();
        stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
        let mut buf = [0u8; 8192];
        let n = stream.read(&mut buf).unwrap_or(0);
        let request = String::from_utf8_lossy(&buf[..n]);
        let path = request.split_whitespace().nth(1).unwrap_or("/");
        let Ok(url) = url::Url::parse(&format!("http://127.0.0.1{path}")) else { continue };
        if url.path() != "/callback" {
            let _ = write!(stream, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            continue;
        }
        let params: HashMap<_, _> = url.query_pairs().into_owned().collect();
        if params.get("state").map(String::as_str) != Some(state) {
            respond(&mut stream, "400 Bad Request", "⚠️", "Sign-in didn't match. Please try again from Tini.");
            continue;
        }
        if let Some(err) = params.get("error") {
            respond(&mut stream, "200 OK", "✋", "Sign-in cancelled");
            return Err(ServiceError::Other(if err == "access_denied" {
                "Sign-in was cancelled.".into()
            } else {
                format!("Spotify sign-in failed: {err}")
            }));
        }
        if let Some(code) = params.get("code") {
            respond(&mut stream, "200 OK", "🎧", "Tini is connected to Spotify");
            return Ok(code.clone());
        }
    }
    Err(ServiceError::Other("Sign-in timed out. Please try again.".into()))
}

#[cfg(unix)]
fn restrict_permissions(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn restrict_permissions(_path: &std::path::Path) {}

#[cfg(test)]
mod client_id_tests {
    use super::*;

    #[test]
    fn client_id_shape() {
        assert!(is_valid_client_id("789ed98510754bed80a823721755e5df"));
        assert!(!is_valid_client_id("789ed98510754bed80a823721755e5d"));
        assert!(!is_valid_client_id("789ed98510754bed80a823721755e5dz"));
    }

    #[test]
    fn old_tokens_keep_the_shared_app() {
        let t: Tokens = serde_json::from_str(r#"{"access_token":"a","refresh_token":"r","expires_at":1}"#).unwrap();
        assert_eq!(t.client_id, LEGACY_CLIENT_ID);
    }
}

#[cfg(test)]
mod pick_playlist_tests {
    use super::*;

    fn p(id: &str, name: &str) -> PlaylistInfo {
        PlaylistInfo { id: id.into(), name: name.into(), image: None }
    }

    #[test]
    fn keeps_the_known_playlist_even_renamed() {
        let mine = vec![p("a", "Tini Picks"), p("b", "My finds")];
        assert_eq!(pick_playlist(mine, "Tini Picks", Some("b")).unwrap().id, "b");
    }

    #[test]
    fn falls_back_to_the_name_when_the_known_one_is_gone() {
        let mine = vec![p("a", "Road trip"), p("c", "Tini Picks")];
        assert_eq!(pick_playlist(mine, "Tini Picks", Some("deleted")).unwrap().id, "c");
    }

    #[test]
    fn none_when_neither_is_there() {
        assert!(pick_playlist(vec![p("a", "Road trip")], "Tini Picks", Some("deleted")).is_none());
    }
}
