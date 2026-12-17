//! Opening songs: in the music service's app when it's installed, else in
//! the browser.

/// Whether an app on this computer handles links like "spotify:track:…".
pub fn can_open(uri: &str) -> bool {
    #[cfg(windows)]
    return windows_impl::can_open(uri);
    #[cfg(target_os = "macos")]
    return macos_impl::can_open(uri);
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = uri;
        false
    }
}

#[cfg(target_os = "macos")]
mod macos_impl {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSString, NSURL};

    /// Asks macOS which app would open the link, if any.
    pub fn can_open(uri: &str) -> bool {
        let Some(url) = NSURL::URLWithString(&NSString::from_str(uri)) else { return false };
        NSWorkspace::sharedWorkspace().URLForApplicationToOpenURL(&url).is_some()
    }
}

#[cfg(windows)]
mod windows_impl {
    pub fn can_open(uri: &str) -> bool {
        match query_launcher(uri) {
            Ok(v) => v,
            // The system's answer isn't available (unusual): look the scheme up
            // in the registry instead.
            Err(_) => scheme_registered(uri.split(':').next().unwrap_or_default()),
        }
    }

    /// Asks Windows, which also knows about apps from the Microsoft Store.
    fn query_launcher(uri: &str) -> windows::core::Result<bool> {
        use windows::core::HSTRING;
        use windows::Foundation::Uri;
        use windows::System::{LaunchQuerySupportStatus, LaunchQuerySupportType, Launcher};
        let uri = Uri::CreateUri(&HSTRING::from(uri))?;
        let status = Launcher::QueryUriSupportAsync(&uri, LaunchQuerySupportType::Uri)?.join()?;
        Ok(status == LaunchQuerySupportStatus::Available)
    }

    fn scheme_registered(scheme: &str) -> bool {
        use windows::core::HSTRING;
        use windows::Win32::System::Registry::{RegCloseKey, RegOpenKeyExW, HKEY, HKEY_CLASSES_ROOT, KEY_READ};
        if scheme.is_empty() {
            return false;
        }
        let mut key = HKEY::default();
        let name = HSTRING::from(scheme);
        let ok = unsafe { RegOpenKeyExW(HKEY_CLASSES_ROOT, &name, None, KEY_READ, &mut key) }.is_ok();
        if ok {
            unsafe {
                let _ = RegCloseKey(key);
            }
        }
        ok
    }
}
