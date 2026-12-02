//! The GPUI front end. Replaces the React/Tauri webview.
//!
//! Layout:
//! * [`state`]     – `AppState` entity (settings snapshot, helpers to call the backend)
//! * [`events`]    – `EventHub` entity re-broadcasting backend events to views
//! * [`main_window`] – settings window: sidebar + sections in [`settings`]
//! * [`overlay`]   – the recording overlay window
//! * [`onboarding`] – first-run flow
//! * [`i18n`], [`theme`], [`widgets`] – shared helpers

pub mod audio_player;
pub mod controls;
pub mod events;
pub mod footer;
pub mod i18n;
pub mod main_window;
pub mod models;
pub mod notices;
pub mod onboarding;
pub mod overlay;
pub mod permissions;
pub mod secure_input;
pub mod settings;
pub mod state;
pub mod theme;
pub mod whats_new;
pub mod widgets;

use gpui::{App, AppContext as _};

use crate::runtime::AppHandle;

/// Start GPUI on the main thread. `on_ready` runs once the app has launched.
/// Never returns until the app quits.
pub fn run(app: AppHandle, on_ready: impl FnOnce(&mut App) + 'static) {
    let application = gpui_platform::application().with_assets(gpui_kit_assets::AllAssets);

    let reopen_app = app.clone();
    application.on_reopen(move |cx| {
        crate::tray::recreate_tray_icon(&reopen_app);
        show_main_window(cx);
    });

    let exit_app = app.clone();
    application.run(move |cx: &mut App| {
        gpui_component::init(cx);
        state::init(cx, app.clone());
        events::init(cx, &app);
        main_window::init(cx);

        // Drain closures queued by AppHandle::dispatch from any thread.
        let rx = app.main_thread_receiver();
        cx.spawn(async move |cx| {
            while let Ok(task) = rx.recv_async().await {
                cx.update(|cx| task(cx));
            }
        })
        .detach();

        // Keep running with no windows open: Handy lives in the tray.
        on_ready(cx);

        // Onboarding / permissions / the app: decided once the backend is up,
        // window or not (Handy may start hidden).
        main_window::startup(cx);
    });

    let code = exit_app.exit_code();
    if code != 0 {
        std::process::exit(code);
    }
}

/// Show, focus and (re)create the settings window.
pub fn show_main_window(cx: &mut App) {
    set_dock_visible(cx, true);
    main_window::show(cx);
}

/// On macOS, toggle the Dock icon (Regular vs Accessory activation policy).
pub fn set_dock_visible(cx: &mut App, visible: bool) {
    #[cfg(target_os = "macos")]
    {
        let policy = if visible {
            gpui::ActivationPolicy::Regular
        } else {
            gpui::ActivationPolicy::Accessory
        };
        cx.set_activation_policy(policy);
        if visible {
            cx.activate(true);
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (cx, visible);
}

/// Run blocking backend work off the main thread and hand the result back
/// on it. The standard way views call into `commands::*`.
pub fn spawn_backend<R, W>(cx: &mut App, work: W, done: impl FnOnce(R, &mut App) + 'static)
where
    R: Send + 'static,
    W: FnOnce(&AppHandle) -> R + Send + 'static,
{
    let app = AppHandle::global().clone();
    let task = cx.background_spawn(async move { work(&app) });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| done(result, cx));
    })
    .detach();
}

/// Like [`spawn_backend`] for async backend functions, run on the tokio runtime.
pub fn spawn_backend_async<R, Fut, W>(
    cx: &mut App,
    work: W,
    done: impl FnOnce(R, &mut App) + 'static,
) where
    R: Send + 'static,
    Fut: std::future::Future<Output = R> + Send + 'static,
    W: FnOnce(AppHandle) -> Fut + Send + 'static,
{
    let app = AppHandle::global().clone();
    let handle = crate::runtime::async_runtime::spawn(work(app));
    cx.spawn(async move |cx| {
        if let Ok(result) = handle.await {
            cx.update(|cx| done(result, cx));
        }
    })
    .detach();
}
