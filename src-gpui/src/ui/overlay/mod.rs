//! Recording overlay window (Tauri: `src-tauri/src/overlay.rs` window half;
//! React: `src/overlay/RecordingOverlay.tsx`).
//!
//! The backend (`crate::overlay`) decides what shows and when; this module
//! owns the window. It is created on first show and never takes focus.
//!
//! * macOS: a GPUI `PopUp` panel, re-classed so it can't become key, floating
//!   at status level on every Space including fullscreen ones. Created once;
//!   show/hide are `orderFrontRegardless`/`orderOut`, moves are `setFrame`.
//! * Wayland: a layer-shell surface on the overlay layer, anchored to the top
//!   or bottom edge with the same offsets as margins, no keyboard.
//! * X11: an override-redirect `PopUp` placed on the cursor's monitor.
//!
//! GPUI has no hide or move on Linux, so there the window is closed on hide
//! and reopened on show (and on a size or position change).

mod anim;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod paint;
pub mod placement;
mod view;

use std::time::Instant;

use gpui::{
    point, px, size, App, AppContext as _, Bounds, Entity, Global, WindowBackgroundAppearance,
    WindowBounds, WindowHandle, WindowKind, WindowOptions,
};

use crate::runtime::AppHandle;
use crate::settings::OverlayPosition;
use view::OverlayView;

#[derive(Default)]
struct OverlayWindow {
    view: Option<Entity<OverlayView>>,
    handle: Option<WindowHandle<OverlayView>>,
    #[cfg(target_os = "macos")]
    native: Option<macos::NativeWindow>,
    /// Logical size of the window as last shown.
    size: (f64, f64),
    /// Placement the open window was created with (Linux reopens on change).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    placed: Option<((f64, f64), OverlayPosition)>,
    shown: bool,
}

impl Global for OverlayWindow {}

fn overlay_position(cx: &App) -> OverlayPosition {
    crate::ui::state::AppState::settings(cx).overlay_position
}

fn view(cx: &mut App) -> Entity<OverlayView> {
    if let Some(v) = &cx.default_global::<OverlayWindow>().view {
        return v.clone();
    }
    let v = cx.new(OverlayView::new);
    cx.global_mut::<OverlayWindow>().view = Some(v.clone());
    v
}

fn base_options(width: f64, height: f64) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(width as f32), px(height as f32)),
        })),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some("handy-overlay".into()),
        // The overlay is never the active window; don't throttle its
        // animations to the inactive-window rate.
        inactive_frame_interval: None,
        ..Default::default()
    }
}

/// Show (creating on first use) the overlay at `width`×`height` logical px,
/// positioned per the `overlay_position` setting. Main thread.
pub fn show_window(cx: &mut App, _app: &AppHandle, width: f64, height: f64) {
    let started = Instant::now();
    let position = overlay_position(cx);
    let view = view(cx);
    platform_show(cx, view, width, height, position);
    let state = cx.global_mut::<OverlayWindow>();
    state.size = (width, height);
    state.shown = true;
    log::debug!(
        "overlay shown at {width}x{height} ({position:?}) in {:?}",
        started.elapsed()
    );
}

/// Hide the overlay window. Main thread.
pub fn hide_window(cx: &mut App, _app: &AppHandle) {
    let started = Instant::now();
    if !cx.default_global::<OverlayWindow>().shown {
        return;
    }
    platform_hide(cx);
    cx.global_mut::<OverlayWindow>().shown = false;
    log::debug!("overlay hidden in {:?}", started.elapsed());
}

/// Re-place the overlay after the position setting changed. Main thread.
pub fn reposition_window(cx: &mut App, app: &AppHandle) {
    let state = cx.default_global::<OverlayWindow>();
    if !state.shown {
        return;
    }
    let (w, h) = state.size;
    show_window(cx, app, w, h);
}

// ---- macOS ------------------------------------------------------------------

#[cfg(target_os = "macos")]
fn platform_show(
    cx: &mut App,
    view: Entity<OverlayView>,
    width: f64,
    height: f64,
    position: OverlayPosition,
) {
    if cx.global::<OverlayWindow>().native.is_none() {
        let opened = Instant::now();
        let handle = match cx.open_window(base_options(width, height), move |_, _| view) {
            Ok(h) => h,
            Err(e) => {
                log::error!("Failed to open the recording overlay window: {e}");
                return;
            }
        };
        let native = handle
            .update(cx, |_, window, _| macos::configure(window))
            .ok()
            .flatten();
        if native.is_none() {
            log::error!("Recording overlay: no NSWindow behind the GPUI window");
        }
        log::debug!("overlay window created in {:?}", opened.elapsed());
        let state = cx.global_mut::<OverlayWindow>();
        state.handle = Some(handle);
        state.native = native;
    }
    let Some(native) = cx.global::<OverlayWindow>().native else {
        return;
    };
    // AppKit reports the move/resize synchronously, and GPUI's handlers need
    // the App, which this call is borrowing: run the native calls just after.
    cx.spawn(async move |_| {
        if let Some(frame) = macos::place(native, width, height, position) {
            log::trace!("overlay frame {frame:?}");
        }
        macos::order_front(native);
    })
    .detach();
}

#[cfg(target_os = "macos")]
fn platform_hide(cx: &mut App) {
    if let Some(native) = cx.global::<OverlayWindow>().native {
        cx.spawn(async move |_| macos::order_out(native)).detach();
    }
}

// ---- Linux ------------------------------------------------------------------

#[cfg(target_os = "linux")]
fn platform_show(
    cx: &mut App,
    view: Entity<OverlayView>,
    width: f64,
    height: f64,
    position: OverlayPosition,
) {
    let wanted = ((width, height), position);
    let state = cx.global::<OverlayWindow>();
    if state.handle.is_some() && state.placed == Some(wanted) {
        // Same size and edge: an X11 window stays on the monitor it opened on.
        return;
    }
    close_window(cx);

    let opened = Instant::now();
    let wayland = cx.compositor_name() == "Wayland";
    let mut handle = None;
    if wayland && !crate::utils::env_flag_enabled("HANDY_NO_GTK_LAYER_SHELL") {
        let v = view.clone();
        match cx.open_window(layer_shell_options(width, height, position), move |_, _| v) {
            Ok(h) => handle = Some(h),
            Err(e) => log::debug!("Layer shell unavailable for the overlay ({e}); using a popup"),
        }
    }
    if handle.is_none() {
        let mut options = base_options(width, height);
        options.show = true;
        if !wayland {
            if let Some(origin) = x11_origin(cx, width, height, position) {
                options.window_bounds = Some(WindowBounds::Windowed(Bounds {
                    origin,
                    size: size(px(width as f32), px(height as f32)),
                }));
            }
        }
        match cx.open_window(options, move |_, _| view) {
            Ok(h) => handle = Some(h),
            Err(e) => log::error!("Failed to open the recording overlay window: {e}"),
        }
    }
    log::debug!("overlay window opened in {:?}", opened.elapsed());
    let state = cx.global_mut::<OverlayWindow>();
    state.placed = handle.is_some().then_some(wanted);
    state.handle = handle;
}

#[cfg(target_os = "linux")]
fn layer_shell_options(width: f64, height: f64, position: OverlayPosition) -> WindowOptions {
    use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
    let (top, right, bottom, left) = placement::layer_shell_margins(position);
    let anchor = match position {
        OverlayPosition::Top => Anchor::TOP,
        OverlayPosition::Bottom => Anchor::BOTTOM,
    };
    WindowOptions {
        show: true,
        kind: WindowKind::LayerShell(LayerShellOptions {
            namespace: "handy-overlay".into(),
            layer: Layer::Overlay,
            anchor,
            exclusive_zone: None,
            exclusive_edge: None,
            margin: Some((
                px(top as f32),
                px(right as f32),
                px(bottom as f32),
                px(left as f32),
            )),
            keyboard_interactivity: KeyboardInteractivity::None,
        }),
        ..base_options(width, height)
    }
}

/// Top-left of the overlay in GPUI's X11 coordinates (logical root pixels).
#[cfg(target_os = "linux")]
fn x11_origin(
    cx: &App,
    width: f64,
    height: f64,
    position: OverlayPosition,
) -> Option<gpui::Point<gpui::Pixels>> {
    let linux::X11Layout {
        monitors,
        cursor,
        screen,
    } = linux::layout()?;
    // GPUI's X11 display is the whole screen in logical px.
    let logical_w = cx.primary_display()?.bounds().size.width.as_f32() as f64;
    let scale = if logical_w > 0.0 {
        screen.0 / logical_w
    } else {
        1.0
    };
    let scale_rect = |r: placement::Rect| {
        placement::Rect::new(r.x / scale, r.y / scale, r.width / scale, r.height / scale)
    };
    let monitors: Vec<_> = monitors
        .into_iter()
        .map(|m| placement::Monitor {
            frame: scale_rect(m.frame),
            work_area: scale_rect(m.work_area),
            primary: m.primary,
        })
        .collect();
    let cursor = cursor.map(|(x, y)| (x / scale, y / scale));
    let monitor = placement::monitor_with_cursor(&monitors, cursor)?;
    let (x, y) = placement::overlay_origin(&monitor, width, height, position);
    Some(point(px(x as f32), px(y as f32)))
}

#[cfg(target_os = "linux")]
fn close_window(cx: &mut App) {
    if let Some(handle) = cx.global_mut::<OverlayWindow>().handle.take() {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
    cx.global_mut::<OverlayWindow>().placed = None;
}

#[cfg(target_os = "linux")]
fn platform_hide(cx: &mut App) {
    close_window(cx);
}

// ---- Other platforms (not built here) -------------------------------------

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn platform_show(
    cx: &mut App,
    view: Entity<OverlayView>,
    width: f64,
    height: f64,
    _position: OverlayPosition,
) {
    if cx.global::<OverlayWindow>().handle.is_some() {
        return;
    }
    let mut options = base_options(width, height);
    options.show = true;
    if let Ok(h) = cx.open_window(options, move |_, _| view) {
        cx.global_mut::<OverlayWindow>().handle = Some(h);
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn platform_hide(cx: &mut App) {
    if let Some(handle) = cx.global_mut::<OverlayWindow>().handle.take() {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
}
