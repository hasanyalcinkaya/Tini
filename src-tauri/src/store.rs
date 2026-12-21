//! The store editions: the Microsoft Store package and the Mac App Store app.
//!
//! The store keeps them up to date, so Tini's own updater stays off, and they
//! start at login the store's way:
//! - Microsoft Store: the same app, installed from an MSIX package, starts
//!   through the package's startup task (the registry entry the installer
//!   edition uses isn't seen by Windows there).
//! - Mac App Store: built with the `app-store` feature, sandboxed, starts as
//!   a login item registered with macOS (`SMAppService`).

use std::sync::OnceLock;
use tauri::AppHandle;

/// The startup task declared in the package manifest (`msix/AppxManifest.xml`).
#[cfg(windows)]
const STARTUP_TASK: &str = "TiniStartup";

/// True for the Microsoft Store and Mac App Store editions.
pub fn is_store_edition() -> bool {
    cfg!(feature = "app-store") || is_packaged()
}

/// True when Tini runs from an MSIX package, i.e. the Microsoft Store edition.
fn is_packaged() -> bool {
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

/// True when the system started a store edition at login.
#[allow(unreachable_code)]
pub fn started_at_login() -> bool {
    #[cfg(all(target_os = "macos", feature = "app-store"))]
    return login_item::launched_at_login();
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

/// How this edition opens at login.
enum Launcher {
    /// The installer editions: the autostart plugin (a registry entry on
    /// Windows, a launch agent on macOS).
    Plugin,
    #[cfg(windows)]
    StartupTask,
    #[cfg(all(target_os = "macos", feature = "app-store"))]
    LoginItem,
}

#[allow(unreachable_code)]
fn launcher() -> Launcher {
    #[cfg(all(target_os = "macos", feature = "app-store"))]
    return Launcher::LoginItem;
    #[cfg(windows)]
    if is_packaged() {
        return Launcher::StartupTask;
    }
    Launcher::Plugin
}

/// Whether Tini opens when the user logs in.
pub async fn autostart_enabled(app: AppHandle) -> bool {
    match launcher() {
        Launcher::Plugin => {
            use tauri_plugin_autostart::ManagerExt;
            app.autolaunch().is_enabled().unwrap_or(false)
        }
        #[cfg(windows)]
        Launcher::StartupTask => tauri::async_runtime::spawn_blocking(|| startup_task::enabled().unwrap_or(false))
            .await
            .unwrap_or(false),
        #[cfg(all(target_os = "macos", feature = "app-store"))]
        Launcher::LoginItem => login_item::enabled(),
    }
}

/// Turns opening at login on or off; returns whether it is on now.
pub async fn set_autostart(app: AppHandle, on: bool) -> Result<bool, String> {
    match launcher() {
        Launcher::Plugin => {
            use tauri_plugin_autostart::ManagerExt;
            let launcher = app.autolaunch();
            let result = if on { launcher.enable() } else { launcher.disable() };
            result.map_err(|e| e.to_string())?;
            Ok(launcher.is_enabled().unwrap_or(on))
        }
        #[cfg(windows)]
        Launcher::StartupTask => tauri::async_runtime::spawn_blocking(move || startup_task::set(on))
            .await
            .map_err(|e| e.to_string())?,
        #[cfg(all(target_os = "macos", feature = "app-store"))]
        Launcher::LoginItem => login_item::set(on),
    }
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

/// The Mac App Store edition opens at login as a login item.
#[cfg(all(target_os = "macos", feature = "app-store"))]
mod login_item {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventManager};
    use objc2_service_management::{SMAppService, SMAppServiceStatus};

    pub fn enabled() -> bool {
        let status = unsafe { SMAppService::mainAppService().status() };
        status == SMAppServiceStatus::Enabled
    }

    pub fn set(on: bool) -> Result<bool, String> {
        let service = unsafe { SMAppService::mainAppService() };
        let result = if on { unsafe { service.registerAndReturnError() } } else { unsafe { service.unregisterAndReturnError() } };
        result.map_err(|e| e.localizedDescription().to_string())?;
        let status = unsafe { service.status() };
        if on && status == SMAppServiceStatus::RequiresApproval {
            return Err("macOS needs your OK: turn Tini on in System Settings → General → Login Items.".into());
        }
        Ok(status == SMAppServiceStatus::Enabled)
    }

    /// Whether macOS opened Tini as a login item: the "open application"
    /// event that launched it says so. Read while Tini starts up.
    pub fn launched_at_login() -> bool {
        const OPEN_APPLICATION: u32 = u32::from_be_bytes(*b"oapp");
        const PROP_DATA: u32 = u32::from_be_bytes(*b"prdt");
        const LAUNCHED_AS_LOGIN_ITEM: u32 = u32::from_be_bytes(*b"lgit");
        let Some(event) = NSAppleEventManager::sharedAppleEventManager().currentAppleEvent() else { return false };
        let id: u32 = unsafe { msg_send![&*event, eventID] };
        if id != OPEN_APPLICATION {
            return false;
        }
        let prop: Option<Retained<NSAppleEventDescriptor>> = unsafe { msg_send![&*event, paramDescriptorForKeyword: PROP_DATA] };
        prop.is_some_and(|p| p.enumCodeValue() == LAUNCHED_AS_LOGIN_ITEM)
    }
}
