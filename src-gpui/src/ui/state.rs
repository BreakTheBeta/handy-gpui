//! Shared UI state: the settings snapshot every view renders from.
//!
//! Views `cx.observe(&AppState::global(cx), ..)` to re-render when settings
//! change. To change a setting, call the same backend function the React app
//! invoked, through [`AppState::apply`]:
//!
//! ```ignore
//! AppState::apply(cx, |app| crate::shortcut::change_start_hidden_setting(app.clone(), true));
//! ```

use gpui::{App, AppContext as _, Context, Entity, Global};

use crate::runtime::AppHandle;
use crate::settings::{self, AppSettings};

pub struct AppState {
    pub app: AppHandle,
    pub settings: AppSettings,
    /// Last backend error, shown as a toast by the main window.
    pub last_error: Option<String>,
}

struct GlobalState(Entity<AppState>);
impl Global for GlobalState {}

pub fn init(cx: &mut App, app: AppHandle) {
    let settings = settings::get_settings(&app);
    crate::ui::i18n::set_locale(&settings.app_language);
    let state = cx.new(|_| AppState {
        app,
        settings,
        last_error: None,
    });
    cx.set_global(GlobalState(state));
}

impl AppState {
    pub fn global(cx: &App) -> Entity<AppState> {
        cx.global::<GlobalState>().0.clone()
    }

    pub fn settings(cx: &App) -> AppSettings {
        Self::global(cx).read(cx).settings.clone()
    }

    /// Re-read settings from the backend and notify observers.
    pub fn reload(cx: &mut App) {
        let state = Self::global(cx);
        state.update(cx, |s, cx| {
            s.settings = settings::get_settings(&s.app);
            crate::ui::i18n::set_locale(&s.settings.app_language);
            cx.notify();
        });
    }

    /// Run a backend settings call off the main thread, then reload.
    pub fn apply<F>(cx: &mut App, f: F)
    where
        F: FnOnce(&AppHandle) -> Result<(), String> + Send + 'static,
    {
        crate::ui::spawn_backend(cx, f, |result, cx| {
            if let Err(e) = result {
                log::error!("settings update failed: {e}");
                Self::global(cx).update(cx, |s, cx| {
                    s.last_error = Some(e);
                    cx.notify();
                });
            }
            Self::reload(cx);
        });
    }

    pub fn clear_error(&mut self, cx: &mut Context<Self>) {
        self.last_error = None;
        cx.notify();
    }
}
