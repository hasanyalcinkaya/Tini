//! Instant "something changed" signals from the operating system.
//!
//! On Windows, every player that shows up in the volume flyout (the Spotify
//! app, a browser playing open.spotify.com, ...) reports song and play/pause
//! changes through the system media controls. Tini listens to them and reads
//! the details from the music service right away, instead of waiting for
//! the next regular check.
//!
//! On macOS, the Spotify app announces song and play/pause changes to the
//! whole system, and Tini listens for that.
//!
//! Elsewhere Tini relies on its regular checks.

/// Calls `on_change` whenever a player reports a new song or a play/pause
/// change. Runs in the background; failures are logged and ignored.
pub fn start(on_change: impl Fn() + Send + Sync + 'static) {
    #[cfg(windows)]
    std::thread::spawn(move || {
        if let Err(e) = windows_impl::run(on_change) {
            eprintln!("Couldn't watch the system media controls: {e}");
        }
    });
    #[cfg(target_os = "macos")]
    macos_impl::run(on_change);
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = on_change;
}

#[cfg(target_os = "macos")]
mod macos_impl {
    use block2::RcBlock;
    use objc2_foundation::{NSDistributedNotificationCenter, NSNotification, NSOperationQueue, NSString};
    use std::ptr::NonNull;

    /// Must be called on the main thread (Tauri's setup is), whose run loop
    /// receives the notifications.
    pub fn run(on_change: impl Fn() + Send + Sync + 'static) {
        let center = NSDistributedNotificationCenter::defaultCenter();
        let name = NSString::from_str("com.spotify.client.PlaybackStateChanged");
        let block = RcBlock::new(move |_: NonNull<NSNotification>| on_change());
        let queue = NSOperationQueue::mainQueue();
        let token = unsafe { center.addObserverForName_object_queue_usingBlock(Some(&name), None, Some(&queue), &block) };
        // Tini listens for as long as it runs.
        std::mem::forget(token);
    }
}

#[cfg(windows)]
mod windows_impl {
    use std::sync::{Arc, Mutex};
    use windows::Foundation::TypedEventHandler;
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as SessionManager,
    };

    /// A session we listen to, with the tokens needed to stop listening.
    struct Watched {
        session: Session,
        media_token: i64,
        playback_token: i64,
    }

    type Callback = Arc<dyn Fn() + Send + Sync>;

    pub fn run(on_change: impl Fn() + Send + Sync + 'static) -> windows::core::Result<()> {
        let on_change: Callback = Arc::new(on_change);
        let manager = SessionManager::RequestAsync()?.join()?;
        let watched: Arc<Mutex<Vec<Watched>>> = Arc::default();

        watch_sessions(&manager, &watched, &on_change)?;

        // Players come and go (Spotify closed, a browser tab opened):
        // listen to the current set every time it changes.
        {
            let watched = watched.clone();
            let on_change = on_change.clone();
            manager.SessionsChanged(&TypedEventHandler::new(move |sender: windows::core::Ref<SessionManager>, _| {
                if let Some(manager) = sender.as_ref() {
                    let _ = watch_sessions(manager, &watched, &on_change);
                }
                on_change();
                Ok(())
            }))?;
        }
        {
            let on_change = on_change.clone();
            manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
                on_change();
                Ok(())
            }))?;
        }

        // The handlers live as long as `manager`; keep this thread (and it) alive.
        loop {
            std::thread::park();
        }
    }

    fn watch_sessions(
        manager: &SessionManager,
        watched: &Mutex<Vec<Watched>>,
        on_change: &Callback,
    ) -> windows::core::Result<()> {
        let mut watched = watched.lock().unwrap();
        for w in watched.drain(..) {
            let _ = w.session.RemoveMediaPropertiesChanged(w.media_token);
            let _ = w.session.RemovePlaybackInfoChanged(w.playback_token);
        }
        for session in manager.GetSessions()? {
            let media = on_change.clone();
            let media_token = session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                media();
                Ok(())
            }))?;
            let playback = on_change.clone();
            let playback_token = session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                playback();
                Ok(())
            }))?;
            watched.push(Watched { session, media_token, playback_token });
        }
        Ok(())
    }
}
