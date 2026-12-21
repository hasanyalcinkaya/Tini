//! Updates from Tini's GitHub releases. Tini looks for a new version when it
//! starts and once a day, downloads it in the background, and installs it when
//! the user chooses to restart. Every download is checked against the public
//! key in tauri.conf.json before it is installed.

use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

const FIRST_CHECK: Duration = Duration::from_secs(20);
const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone, Default, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Downloading { version: String, percent: Option<u8> },
    Ready { version: String },
    Failed { message: String },
}

#[derive(Default)]
pub struct Updates {
    status: Mutex<Status>,
    /// The downloaded update, waiting for a restart.
    ready: Mutex<Option<(Update, Vec<u8>)>>,
    busy: AtomicBool,
}

impl Updates {
    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }
}

fn set(app: &AppHandle, status: Status) {
    *app.state::<Updates>().status.lock().unwrap() = status.clone();
    let _ = app.emit("update-status", status);
}

/// Checks at start, then once a day, without showing errors.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK).await;
        loop {
            check(&app, false).await;
            tokio::time::sleep(CHECK_EVERY).await;
        }
    });
}

/// Looks for a newer version and downloads it. `manual` is a click on
/// "Check for updates": only then are "up to date" and errors shown.
pub async fn check(app: &AppHandle, manual: bool) {
    let updates = app.state::<Updates>();
    // The store keeps its edition up to date.
    if crate::store::is_store_edition() {
        return;
    }
    if matches!(updates.status(), Status::Ready { .. }) || updates.busy.swap(true, Ordering::SeqCst) {
        return;
    }
    if manual {
        set(app, Status::Checking);
    }
    let result = find_and_download(app).await;
    updates.busy.store(false, Ordering::SeqCst);
    match result {
        Ok(Some(version)) => set(app, Status::Ready { version }),
        Ok(None) => set(app, if manual { Status::UpToDate } else { Status::Idle }),
        Err(e) if manual => set(app, Status::Failed { message: e }),
        Err(_) => set(app, Status::Idle),
    }
}

async fn find_and_download(app: &AppHandle) -> Result<Option<String>, String> {
    let updater = app.updater().map_err(|e| e.to_string())?;
    let Some(update) = updater.check().await.map_err(|_| "Couldn't reach GitHub. Try again later.".to_string())? else {
        return Ok(None);
    };
    let version = update.version.clone();
    set(app, Status::Downloading { version: version.clone(), percent: None });
    let mut got = 0u64;
    let mut shown = None;
    let bytes = update
        .download(
            |chunk, total| {
                got += chunk as u64;
                let percent = total.filter(|t| *t > 0).map(|t| (got * 100 / t).min(100) as u8);
                if percent != shown {
                    shown = percent;
                    set(app, Status::Downloading { version: version.clone(), percent });
                }
            },
            || {},
        )
        .await
        .map_err(|_| "The download didn't finish. Try again later.".to_string())?;
    *app.state::<Updates>().ready.lock().unwrap() = Some((update, bytes));
    Ok(Some(version))
}

/// Installs the downloaded update and starts the new version. On Windows the
/// installer closes Tini and opens it again by itself.
pub fn install(app: &AppHandle) -> Result<(), String> {
    let Some((update, bytes)) = app.state::<Updates>().ready.lock().unwrap().take() else {
        return Err("There's no update to install.".into());
    };
    if let Err(e) = update.install(bytes) {
        set(app, Status::Failed { message: format!("Couldn't install the update: {e}") });
        return Err(e.to_string());
    }
    app.restart();
}
