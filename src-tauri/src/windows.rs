//! Tini's windows, all frameless:
//! - "main": history and settings, with its own title bar and tabs; the tray
//!   icon opens it
//! - "mini": the mini player
//! - "toast": the now-playing card
//! - "hud": the small "Saved to …" confirmation at the bottom of the screen

use crate::service::Track;
use crate::config::Corner;
use crate::state::AppState;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

pub const TOAST_W: f64 = 360.0;
pub const TOAST_H: f64 = 96.0;
const MINI_W: f64 = 316.0;
const MINI_H: f64 = 60.0;
const HUD_W: f64 = 440.0;
const HUD_H: f64 = 64.0;
const MARGIN: f64 = 16.0;

/// Whether the main window got the system's frosted background (Windows 11).
/// If not, the page draws its own solid one.
static GLASS: AtomicBool = AtomicBool::new(false);
static HUD_GEN: AtomicU64 = AtomicU64::new(0);

pub fn has_glass() -> bool {
    GLASS.load(Ordering::Relaxed)
}

fn frameless<'a>(app: &'a AppHandle, label: &'a str, page: &str, w: f64, h: f64) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    WebviewWindowBuilder::new(app, label, WebviewUrl::App(page.into()))
        .title("Tini")
        .inner_size(w, h)
        .resizable(false)
        .maximizable(false)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .visible(false)
}

pub fn create_windows(app: &AppHandle, show_settings_now: bool, show_mini: bool) -> tauri::Result<()> {
    let main = frameless(app, "main", "index.html", 680.0, 520.0).center();
    // macOS: the system's own close, minimize and zoom buttons at the top
    // left, over Tini's title bar, with the system's corners and shadow.
    // Always dark, so the frosted glass stays dark in Light Mode too.
    #[cfg(target_os = "macos")]
    let main = main
        .theme(Some(tauri::Theme::Dark))
        .decorations(true)
        .shadow(true)
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true)
        .traffic_light_position(tauri::LogicalPosition::new(16.0, 17.0));
    let main = main.build()?;
    GLASS.store(apply_glass(&main), Ordering::Relaxed);
    if show_settings_now {
        show_settings(app);
    }

    frameless(app, "mini", "mini.html", MINI_W, MINI_H)
        .always_on_top(true)
        .skip_taskbar(true)
        .build()?;
    if show_mini {
        set_mini_visible(app, true);
    }

    frameless(app, "toast", "toast.html", TOAST_W, TOAST_H)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        .focusable(false)
        .build()?;

    let hud = frameless(app, "hud", "hud.html", HUD_W, HUD_H)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        .focusable(false)
        .build()?;
    // Clicks go through to whatever is underneath.
    let _ = hud.set_ignore_cursor_events(true);
    Ok(())
}

/// Gives the window Windows 11's Mica background, with the system's rounded
/// corners and border. Returns false where that isn't available.
#[cfg(windows)]
fn apply_glass(w: &WebviewWindow) -> bool {
    if window_vibrancy::apply_mica(w, Some(true)).is_err() {
        return false;
    }
    let _ = w.set_shadow(true);
    true
}

/// Gives the window macOS's frosted background.
#[cfg(target_os = "macos")]
fn apply_glass(w: &WebviewWindow) -> bool {
    use window_vibrancy::{NSVisualEffectMaterial, NSVisualEffectState};
    window_vibrancy::apply_vibrancy(w, NSVisualEffectMaterial::HudWindow, Some(NSVisualEffectState::Active), None).is_ok()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn apply_glass(_w: &WebviewWindow) -> bool {
    false
}

pub fn show_settings(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Opens the settings window on one of its tabs.
pub fn show_settings_tab(app: &AppHandle, tab: &str) {
    show_settings(app);
    let _ = app.emit_to("main", "open-tab", tab);
}

// ---------- mini player ----------

pub fn set_mini_visible(app: &AppHandle, visible: bool) {
    let Some(w) = app.get_webview_window("mini") else { return };
    if visible {
        // Its size never changes, whatever was saved.
        let _ = w.set_size(tauri::LogicalSize::new(MINI_W, MINI_H));
        // First run, or the saved spot is off every screen (a monitor was
        // unplugged, or it was saved while hidden): the bottom-left corner.
        if !on_a_screen(&w) {
            if let Ok(Some(m)) = w.primary_monitor() {
                let wa = m.work_area();
                let s = m.scale_factor();
                let y = wa.position.y + wa.size.height as i32 - ((MINI_H + MARGIN) * s) as i32;
                let _ = w.set_position(PhysicalPosition::new(wa.position.x + (MARGIN * s) as i32, y));
            }
        }
        let _ = w.show();
    } else {
        let _ = w.hide();
    }
}

/// Whether most of the window lies on one of the screens. A window at 0,0
/// hasn't been placed yet.
fn on_a_screen(w: &WebviewWindow) -> bool {
    let Ok(p) = w.outer_position() else { return false };
    if p.x == 0 && p.y == 0 {
        return false;
    }
    let Ok(monitors) = w.available_monitors() else { return false };
    monitors.iter().any(|m| {
        let (mp, ms, s) = (m.position(), m.size(), m.scale_factor());
        let (cx, cy) = (p.x + (MINI_W * s / 2.0) as i32, p.y + (MINI_H * s / 2.0) as i32);
        cx >= mp.x && cy >= mp.y && cx < mp.x + ms.width as i32 && cy < mp.y + ms.height as i32
    })
}

// ---------- now-playing card ----------

#[derive(Debug, Clone, Serialize)]
pub struct ToastPayload {
    pub track: Track,
    pub seconds: u32,
    pub hotkey: String,
    /// So the card slides in from its own side of the screen.
    pub from_left: bool,
}

/// The monitor under the mouse, else the main one.
fn active_monitor(w: &WebviewWindow) -> Option<tauri::Monitor> {
    w.cursor_position()
        .ok()
        .and_then(|p| w.monitor_from_point(p.x, p.y).ok().flatten())
        .or_else(|| w.primary_monitor().ok().flatten())
}

/// In the corner the user picked, on the screen under the mouse.
fn position_toast(w: &WebviewWindow, corner: Corner) {
    let Some(m) = active_monitor(w) else { return };
    let wa = m.work_area();
    let s = m.scale_factor();
    let margin = (MARGIN * s) as i32;
    let x = if corner.is_left() {
        wa.position.x + margin
    } else {
        wa.position.x + wa.size.width as i32 - (TOAST_W * s) as i32 - margin
    };
    let y = if corner.is_top() {
        wa.position.y + margin
    } else {
        wa.position.y + wa.size.height as i32 - (TOAST_H * s) as i32 - margin
    };
    let _ = w.set_position(PhysicalPosition::new(x, y));
}

/// Shows the now-playing card, if the user has it switched on.
pub fn show_toast(app: &AppHandle, track: Option<Track>) {
    let state = app.state::<AppState>();
    let (seconds, hotkey, corner) = {
        let s = state.settings.lock().unwrap();
        if !s.show_toast {
            return;
        }
        (s.toast_seconds, s.hotkey.clone(), s.toast_corner)
    };
    let (Some(track), Some(w)) = (track, app.get_webview_window("toast")) else { return };
    state.toast_held.store(false, Ordering::SeqCst);
    position_toast(&w, corner);
    let from_left = corner.is_left();
    let _ = app.emit_to("toast", "toast", ToastPayload { track, seconds, hotkey, from_left });
    let _ = w.show();
    schedule_toast_hide(app, Duration::from_secs(seconds as u64));
}

pub fn schedule_toast_hide(app: &AppHandle, after: Duration) {
    let state = app.state::<AppState>();
    let gen = state.toast_gen.fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(after).await;
        let state = app.state::<AppState>();
        let still_current = || state.toast_gen.load(Ordering::SeqCst) == gen && !state.toast_held.load(Ordering::SeqCst);
        if !still_current() {
            return;
        }
        let _ = app.emit_to("toast", "toast-hide", ());
        tokio::time::sleep(Duration::from_millis(240)).await;
        if still_current() {
            if let Some(w) = app.get_webview_window("toast") {
                let _ = w.hide();
            }
        }
    });
}

pub fn hide_toast_now(app: &AppHandle) {
    let state = app.state::<AppState>();
    state.toast_gen.fetch_add(1, Ordering::SeqCst);
    state.toast_held.store(false, Ordering::SeqCst);
    if let Some(w) = app.get_webview_window("toast") {
        let _ = w.hide();
    }
}

// ---------- HUD ----------

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HudKind {
    Added,
    Exists,
    Error,
}

#[derive(Debug, Clone, Serialize)]
struct HudPayload {
    kind: HudKind,
    message: String,
}

/// A short message in a pill at the bottom centre of the screen.
pub fn show_hud(app: &AppHandle, kind: HudKind, message: impl Into<String>) {
    let Some(w) = app.get_webview_window("hud") else { return };
    if let Some(m) = active_monitor(&w) {
        let wa = m.work_area();
        let s = m.scale_factor();
        let x = wa.position.x + (wa.size.width as i32 - (HUD_W * s) as i32) / 2;
        let y = wa.position.y + wa.size.height as i32 - ((HUD_H + 48.0) * s) as i32;
        let _ = w.set_position(PhysicalPosition::new(x, y));
    }
    let _ = app.emit_to("hud", "hud", HudPayload { kind, message: message.into() });
    let _ = w.show();

    let gen = HUD_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let stay = match kind {
        HudKind::Error => Duration::from_millis(4000),
        _ => Duration::from_millis(1600),
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(stay).await;
        if HUD_GEN.load(Ordering::SeqCst) != gen {
            return;
        }
        let _ = app.emit_to("hud", "hud-hide", ());
        tokio::time::sleep(Duration::from_millis(200)).await;
        if HUD_GEN.load(Ordering::SeqCst) == gen {
            if let Some(w) = app.get_webview_window("hud") {
                let _ = w.hide();
            }
        }
    });
}
