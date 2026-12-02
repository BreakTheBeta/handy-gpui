//! Recording overlay: session state and events.
//!
//! The backend decides *what* the overlay shows; the GPUI side
//! (`ui::overlay`) owns the window. Everything here is thread-safe; window work
//! hops to the main thread with `AppHandle::dispatch`.
//!
//! Events consumed by the overlay view (same names the webview used):
//! `show-overlay` (state string), `hide-overlay`, `mic-level` (`Vec<f32>`),
//! `overlay-notice` (`Notice`), `recording-ready`.

use crate::notices::Notice;
use crate::settings;
use crate::settings::OverlayStyle;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use crate::runtime::{AppHandle, Emitter};

const OVERLAY_WIDTH: f64 = 266.0;
const OVERLAY_HEIGHT: f64 = 50.0;
const OVERLAY_STREAM_WIDTH: f64 = 400.0;
const OVERLAY_STREAM_HEIGHT: f64 = 120.0;
const NOTICE_STATE: &str = "notice";
const LIVE_NOTICE_STATE: &str = "live_notice";
const NOTICE_HOLD: Duration = Duration::from_secs(4);
const EMIT_THROTTLE_MS: u64 = 33; // ~30 FPS

static LAST_MIC_LEVEL_EMIT: AtomicU64 = AtomicU64::new(0);

/// Bumped on every show, so a delayed hide from an older session can tell it
/// has been superseded.
static OVERLAY_SHOW_GENERATION: AtomicU64 = AtomicU64::new(0);
/// The show generation a notice was displayed under.
static OVERLAY_NOTICE_GENERATION: AtomicU64 = AtomicU64::new(u64::MAX);
/// A dictation session (not a notice) is on the overlay.
static OVERLAY_SESSION_SHOWING: AtomicBool = AtomicBool::new(false);
/// Whether the overlay's current session uses the Live window.
static OVERLAY_SESSION_LIVE: AtomicBool = AtomicBool::new(false);
/// Cached "overlay is enabled" flag, kept in sync with overlay_style so the
/// audio path does one atomic load per callback.
static OVERLAY_ENABLED: AtomicBool = AtomicBool::new(false);

fn is_live_state(state: &str) -> bool {
    state == "streaming" || state == LIVE_NOTICE_STATE
}

/// The notice form that matches the session it replaces, so the window never
/// changes size for one. A notice with no session gets the compact form.
fn notice_state(session_is_live: bool) -> &'static str {
    if session_is_live {
        LIVE_NOTICE_STATE
    } else {
        NOTICE_STATE
    }
}

/// Overlay window size (logical) for a given UI state.
fn overlay_dimensions(state: &str) -> (f64, f64) {
    if is_live_state(state) {
        (OVERLAY_STREAM_WIDTH, OVERLAY_STREAM_HEIGHT)
    } else {
        (OVERLAY_WIDTH, OVERLAY_HEIGHT)
    }
}

/// Logical size of the overlay window for `state`.
pub fn overlay_size(state: &str) -> (f64, f64) {
    overlay_dimensions(state)
}

/// The GPUI overlay window is created lazily on first show.
pub fn create_recording_overlay(_app_handle: &AppHandle) {}

fn show_overlay_state(app_handle: &AppHandle, state: &str) {
    let settings = settings::get_settings(app_handle);
    if settings.overlay_style == OverlayStyle::None {
        return;
    }
    OVERLAY_SESSION_SHOWING.store(true, Ordering::SeqCst);
    OVERLAY_SESSION_LIVE.store(is_live_state(state), Ordering::SeqCst);
    let handle = app_handle.clone();
    let state = state.to_string();
    app_handle.dispatch(move |cx| show_overlay_state_on_main(cx, &handle, &state));
}

fn show_overlay_state_on_main(cx: &mut gpui::App, app_handle: &AppHandle, state: &str) {
    OVERLAY_SHOW_GENERATION.fetch_add(1, Ordering::SeqCst);
    let (width, height) = overlay_dimensions(state);
    crate::ui::overlay::show_window(cx, app_handle, width, height);
    let _ = app_handle.emit("show-overlay", state.to_string());
}

/// Notify the overlay that the input stream delivered its first samples.
pub fn emit_recording_ready(app_handle: &AppHandle) {
    if !OVERLAY_ENABLED.load(Ordering::Relaxed) {
        return;
    }
    // Queued behind show-overlay on the main thread so it can't overtake it.
    let handle = app_handle.clone();
    app_handle.dispatch(move |_| {
        let _ = handle.emit("recording-ready", ());
    });
}

pub fn show_recording_overlay(app_handle: &AppHandle) {
    show_overlay_state(app_handle, "recording");
}

pub fn show_streaming_overlay(app_handle: &AppHandle) {
    show_overlay_state(app_handle, "streaming");
}

pub fn show_transcribing_overlay(app_handle: &AppHandle) {
    show_overlay_state(app_handle, "transcribing");
}

pub fn show_processing_overlay(app_handle: &AppHandle) {
    show_overlay_state(app_handle, "processing");
}

/// Shows `notice` in place of the session's overlay and fades it after
/// [`NOTICE_HOLD`] unless something newer has shown.
pub fn show_overlay_notice(app_handle: &AppHandle, notice: &Notice) {
    if !OVERLAY_ENABLED.load(Ordering::Relaxed) {
        hide_recording_overlay(app_handle);
        return;
    }
    OVERLAY_SESSION_SHOWING.store(false, Ordering::SeqCst);
    let state = notice_state(OVERLAY_SESSION_LIVE.load(Ordering::SeqCst));
    let handle = app_handle.clone();
    let notice = notice.clone();
    app_handle.dispatch(move |cx| {
        let _ = handle.emit("overlay-notice", notice);
        show_overlay_state_on_main(cx, &handle, state);
        let generation = OVERLAY_SHOW_GENERATION.load(Ordering::SeqCst);
        OVERLAY_NOTICE_GENERATION.store(generation, Ordering::SeqCst);
        std::thread::spawn(move || {
            std::thread::sleep(NOTICE_HOLD);
            if OVERLAY_SHOW_GENERATION.load(Ordering::SeqCst) == generation {
                hide_recording_overlay(&handle);
            }
        });
    });
}

/// Hides the notice early, unless a new session has replaced it.
pub fn dismiss_overlay_notice(app_handle: &AppHandle) {
    let shown = OVERLAY_SHOW_GENERATION.load(Ordering::SeqCst);
    if OVERLAY_NOTICE_GENERATION.load(Ordering::SeqCst) == shown {
        hide_recording_overlay(app_handle);
    }
}

pub fn is_session_showing() -> bool {
    OVERLAY_SESSION_SHOWING.load(Ordering::SeqCst)
}

/// Re-place the overlay after the position setting changed.
pub fn update_overlay_position(app_handle: &AppHandle) {
    let handle = app_handle.clone();
    app_handle.dispatch(move |cx| crate::ui::overlay::reposition_window(cx, &handle));
}

/// Fade the overlay out, then hide its window unless a newer session showed it.
pub fn hide_recording_overlay(app_handle: &AppHandle) {
    OVERLAY_SESSION_SHOWING.store(false, Ordering::SeqCst);
    OVERLAY_SESSION_LIVE.store(false, Ordering::SeqCst);
    let scheduled_at = OVERLAY_SHOW_GENERATION.load(Ordering::SeqCst);
    let _ = app_handle.emit("hide-overlay", ());
    let handle = app_handle.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        if OVERLAY_SHOW_GENERATION.load(Ordering::SeqCst) != scheduled_at {
            log::debug!("Skipping stale overlay hide: a newer session is showing the overlay");
            return;
        }
        let h = handle.clone();
        handle.dispatch(move |cx| crate::ui::overlay::hide_window(cx, &h));
    });
}

pub fn update_overlay_enabled_cache(enabled: bool) {
    OVERLAY_ENABLED.store(enabled, Ordering::Relaxed);
}

/// Mic levels for the overlay's bars, throttled to ~30 FPS.
pub fn emit_levels(app_handle: &AppHandle, levels: &[f32]) {
    if !OVERLAY_ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let last = LAST_MIC_LEVEL_EMIT.load(Ordering::Relaxed);
    if now.saturating_sub(last) < EMIT_THROTTLE_MS {
        return;
    }
    LAST_MIC_LEVEL_EMIT.store(now, Ordering::Relaxed);
    let _ = app_handle.emit("mic-level", levels.to_vec());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_keeps_the_size_of_its_session() {
        for (session, live) in [("streaming", true), ("recording", false)] {
            assert_eq!(
                overlay_dimensions(notice_state(is_live_state(session))),
                overlay_dimensions(session)
            );
            assert_eq!(is_live_state(session), live);
        }
    }
}
