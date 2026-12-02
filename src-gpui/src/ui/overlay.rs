//! Recording overlay window. PORT IN PROGRESS (see src/overlay/RecordingOverlay.tsx
//! and src-tauri/src/overlay.rs for positioning and per-platform window setup).

use gpui::App;

use crate::runtime::AppHandle;

/// Show (creating on first use) the overlay at `width`×`height` logical px,
/// positioned per the `overlay_position` setting. Main thread.
pub fn show_window(_cx: &mut App, _app: &AppHandle, _width: f64, _height: f64) {}

/// Hide the overlay window. Main thread.
pub fn hide_window(_cx: &mut App, _app: &AppHandle) {}

/// Re-place the overlay after the position setting changed. Main thread.
pub fn reposition_window(_cx: &mut App, _app: &AppHandle) {}
