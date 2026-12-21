//! The Microsoft Store edition: the same app, installed from an MSIX package.
//!
//! Inside a package the Store keeps Tini up to date, so its own updater stays
//! off, and Tini starts at login through the package's startup task (the
//! registry entry the installer edition uses isn't seen by Windows there).

use std::sync::OnceLock;
use tauri::AppHandle;

/// The startup task declared in the package manifest (`msix/AppxManifest.xml`).
#[cfg(windows)]
const STARTUP_TASK: &str = "TiniStartup";

/// True when Tini runs from an MSIX package, i.e. the Microsoft Store edition.
pub fn is_packaged() -> bool {
    static PACKAGED: OnceLock<bool> = OnceLock::new();
    *PACKAGED.get_or_init(|| {
        #[cfg(windows)]
        {
            use windows::Win32::Foundation::APPMODEL_ERROR_NO_PACKAGE;
            use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
            let mut len = 0u32;
            // Outside a package this reports "no package"; inside one it asks
            // for a bigger buffer.
            let result = unsafe { GetCurrentPackageFullName(&mut len, None) };
            result != APPMODEL_ERROR_NO_PACKAGE
        }
        #[cfg(not(windows))]
        false
    })
}

/// True when Windows started the Store edition at login.
pub fn started_at_login() -> bool {
    #[cfg(windows)]
    if is_packaged() {
        use windows::ApplicationModel::Activation::ActivationKind;
        use windows::ApplicationModel::AppInstance;
        return AppInstance::GetActivatedEventArgs()
            .and_then(|args| args.Kind())
            .is_ok_and(|kind| kind == ActivationKind::StartupTask);
    }
    false
}

/// Whether Tini opens when the user logs in.
pub async fn autostart_enabled(app: AppHandle) -> bool {
    if is_packaged() {
        #[cfg(windows)]
        return tauri::async_runtime::spawn_blocking(|| startup_task::enabled().unwrap_or(false))
            .await
            .unwrap_or(false);
    }
    use tauri_plugin_autostart::ManagerExt;
    app.autolaunch().is_enabled().unwrap_or(false)
}

/// Turns opening at login on or off; returns whether it is on now.
pub async fn set_autostart(app: AppHandle, on: bool) -> Result<bool, String> {
    if is_packaged() {
        #[cfg(windows)]
        return tauri::async_runtime::spawn_blocking(move || startup_task::set(on))
            .await
            .map_err(|e| e.to_string())?;
    }
    use tauri_plugin_autostart::ManagerExt;
    let launcher = app.autolaunch();
    let result = if on { launcher.enable() } else { launcher.disable() };
    result.map_err(|e| e.to_string())?;
    Ok(launcher.is_enabled().unwrap_or(on))
}

#[cfg(windows)]
mod startup_task {
    use super::STARTUP_TASK;
    use windows::core::HSTRING;
    use windows::ApplicationModel::{StartupTask, StartupTaskState};

    fn task() -> windows::core::Result<StartupTask> {
        StartupTask::GetAsync(&HSTRING::from(STARTUP_TASK))?.join()
    }

    fn is_on(state: StartupTaskState) -> bool {
        state == StartupTaskState::Enabled || state == StartupTaskState::EnabledByPolicy
    }

    pub fn enabled() -> windows::core::Result<bool> {
        Ok(is_on(task()?.State()?))
    }

    pub fn set(on: bool) -> Result<bool, String> {
        let task = task().map_err(|e| e.to_string())?;
        if on {
            let state = task.RequestEnableAsync().and_then(|op| op.join()).map_err(|e| e.to_string())?;
            if state == StartupTaskState::DisabledByUser {
                return Err("Windows has Tini turned off at startup. Turn it on in Settings → Apps → Startup.".into());
            }
            Ok(is_on(state))
        } else {
            task.Disable().map_err(|e| e.to_string())?;
            Ok(false)
        }
    }
}
