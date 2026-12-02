//! System tray. PORT IN PROGRESS: the full desired/applied tray model lives
//! in `src-tauri/src/tray.rs`; this placeholder keeps the backend API so the
//! crate builds while the native tray (tray-icon on macOS, ksni on Linux) is
//! ported.

use std::sync::Mutex;

use crate::runtime::clipboard::ClipboardExt;
use crate::runtime::AppHandle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayIconState {
    Idle,
    Recording,
    Transcribing,
}

pub struct TrayState(Mutex<TrayIconState>);

impl TrayState {
    pub fn new() -> Self {
        Self(Mutex::new(TrayIconState::Idle))
    }
}

impl Default for TrayState {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum AppTheme {
    Dark,
    Light,
    Colored,
}

pub fn get_current_theme(_app: &AppHandle) -> AppTheme {
    if cfg!(target_os = "linux") {
        AppTheme::Colored
    } else {
        AppTheme::Dark
    }
}

pub fn get_icon_path(theme: AppTheme, state: TrayIconState, badge: bool) -> &'static str {
    if badge && state == TrayIconState::Idle {
        return match theme {
            AppTheme::Dark => "resources/tray_idle_warning.png",
            AppTheme::Light => "resources/tray_idle_warning_dark.png",
            AppTheme::Colored => "resources/handy_warning.png",
        };
    }
    match (theme, state) {
        (AppTheme::Dark, TrayIconState::Idle) => "resources/tray_idle.png",
        (AppTheme::Dark, TrayIconState::Recording) => "resources/tray_recording.png",
        (AppTheme::Dark, TrayIconState::Transcribing) => "resources/tray_transcribing.png",
        (AppTheme::Light, TrayIconState::Idle) => "resources/tray_idle_dark.png",
        (AppTheme::Light, TrayIconState::Recording) => "resources/tray_recording_dark.png",
        (AppTheme::Light, TrayIconState::Transcribing) => "resources/tray_transcribing_dark.png",
        (AppTheme::Colored, TrayIconState::Idle) => "resources/handy.png",
        (AppTheme::Colored, TrayIconState::Recording) => "resources/recording.png",
        (AppTheme::Colored, TrayIconState::Transcribing) => "resources/transcribing.png",
    }
}

pub fn set_tray_state(app: &AppHandle, state: TrayIconState) {
    if let Some(s) = app.try_state::<TrayState>() {
        *s.0.lock().unwrap() = state;
    }
}

pub fn dictation_in_progress(app: &AppHandle) -> bool {
    app.try_state::<TrayState>()
        .is_some_and(|s| *s.0.lock().unwrap() != TrayIconState::Idle)
}

pub fn refresh_tray_icon(_app: &AppHandle) {}
pub fn update_tray_menu(_app: &AppHandle) {}
pub fn rebuild_tray_menu(_app: &AppHandle) {}
pub fn sync_tray(_app: &AppHandle) {}
pub fn set_tray_visibility(_app: &AppHandle, _visible: bool) {}
pub fn recreate_tray_icon(_app: &AppHandle) {}
pub fn init(_app: &AppHandle) {}

pub fn tray_tooltip() -> String {
    "Handy".to_string()
}

pub fn copy_last_transcript(app: &AppHandle) {
    use crate::managers::history::HistoryManager;
    use std::sync::Arc;
    let Some(history) = app.try_state::<Arc<HistoryManager>>() else {
        return;
    };
    if let Ok(Some(entry)) = history.get_latest_completed_entry() {
        let text = entry
            .post_processed_text
            .filter(|t| !t.is_empty())
            .unwrap_or(entry.transcription_text);
        let _ = app.clipboard().write_text(text);
    }
}
