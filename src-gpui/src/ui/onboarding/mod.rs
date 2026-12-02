//! First-run onboarding and the screens returning users may need (React
//! `App.tsx`'s startup decision, `components/onboarding/*`).
//!
//! [`AppFlow`] holds which top-level screen the app is on — the onboarding
//! flow, a returning user's permissions screen, the model migration, its
//! replace-model picker, or the app itself — and [`startup`] decides it the
//! way `App.tsx` `checkOnboardingStatus` did. It runs at launch whether or
//! not the window is open (Handy may start hidden), and once the app is
//! reached it initializes input and global shortcuts, as `App.tsx` did on
//! `onboardingStep === "done"`.

pub mod catalog;
mod flow;
mod migration;
pub mod models;
mod screens;
mod shell;
pub mod store;

use std::sync::Arc;

use gpui::{App, AppContext as _, Context, Entity, Global};

pub use flow::{FlowEvent, FlowMode, OnboardingFlow};
pub use migration::{MigrationEvent, ModelMigration};
pub use screens::{ReturningPermissions, ReturningPermissionsDone};
pub use store::Step;

use crate::managers::model::ModelManager;
use crate::ui::permissions;

/// The top-level screen (React `App.tsx` `OnboardingStep`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    /// Still deciding; nothing is drawn.
    Checking,
    /// First-run onboarding.
    Flow,
    /// A returning user with a permission missing.
    Permissions,
    /// The selected model is a retired one still on disk.
    Migration,
    /// Picking a different model instead of updating.
    ReplaceModel,
    /// Settings.
    Done,
}

pub struct AppFlow {
    pub route: Route,
    /// The retired model in use, when the migration screen applies.
    pub migration_model_id: Option<String>,
    /// Debug preview of one onboarding screen, drawn over everything.
    pub preview: Option<Step>,
    /// Bumped to start a fresh flow (Debug's "run onboarding").
    pub generation: u64,
    initialized: bool,
}

struct GlobalFlow(Entity<AppFlow>);
impl Global for GlobalFlow {}

pub fn init(cx: &mut App) {
    let flow = cx.new(|_| AppFlow {
        route: Route::Checking,
        migration_model_id: None,
        preview: None,
        generation: 0,
        initialized: false,
    });
    cx.set_global(GlobalFlow(flow));
}

impl AppFlow {
    pub fn global(cx: &App) -> Entity<AppFlow> {
        cx.global::<GlobalFlow>().0.clone()
    }

    pub fn route(cx: &App) -> Route {
        Self::global(cx).read(cx).route.clone()
    }

    fn set_route(&mut self, route: Route, cx: &mut Context<Self>) {
        log::info!("App screen: {:?}", route);
        self.route = route;
        if self.route == Route::Done && !self.initialized {
            self.initialized = true;
            // Initialize Enigo and shortcuts once the main app is reached.
            permissions::initialize_input(cx);
        }
        cx.notify();
    }
}

pub fn set_route(cx: &mut App, route: Route) {
    AppFlow::global(cx).update(cx, |f, cx| f.set_route(route, cx));
}

/// Returning users land in the app unless their model needs updating. The
/// window may be hidden, so bring it forward for the update screen.
fn finish_returning_user(cx: &mut App, retired_model_id: Option<String>) {
    if retired_model_id.is_some() {
        crate::ui::show_main_window(cx);
        set_route(cx, Route::Migration);
    } else {
        set_route(cx, Route::Done);
    }
}

/// Decide the first screen (React `checkOnboardingStatus`). Called once the
/// backend managers exist; never blocks the main thread.
pub fn startup(cx: &mut App) {
    struct Decision {
        completed: bool,
        retired: Option<String>,
        needs_permissions: bool,
    }
    crate::ui::spawn_backend(
        cx,
        |app| {
            let settings = crate::settings::get_settings(app);
            if !settings.onboarding_completed {
                return Decision {
                    completed: false,
                    retired: None,
                    needs_permissions: false,
                };
            }
            let retired = app
                .try_state::<Arc<ModelManager>>()
                .map(|mm| mm.get_retired_models())
                .unwrap_or_default()
                .into_iter()
                .find(|m| m.id == settings.selected_model)
                .map(|m| m.id);
            Decision {
                completed: true,
                retired,
                needs_permissions: permissions::returning_user_needs_permissions(),
            }
        },
        |d, cx| {
            if !d.completed {
                // New user: the full onboarding.
                set_route(cx, Route::Flow);
                return;
            }
            AppFlow::global(cx).update(cx, |f, _| f.migration_model_id = d.retired.clone());
            if d.needs_permissions {
                crate::ui::show_main_window(cx);
                set_route(cx, Route::Permissions);
                return;
            }
            finish_returning_user(cx, d.retired);
        },
    );
}

/// The returning-user permissions screen finished.
pub fn permissions_done(cx: &mut App) {
    let retired = AppFlow::global(cx).read(cx).migration_model_id.clone();
    finish_returning_user(cx, retired);
}

/// Reached when the user picks a different model instead of updating: the
/// old-format models are removed (best effort), then the app.
pub fn replace_model_done(cx: &mut App) {
    crate::ui::spawn_backend(
        cx,
        |app| {
            if let Some(mm) = app.try_state::<Arc<ModelManager>>() {
                for model in mm.get_retired_models() {
                    if let Err(e) = mm.delete_retired_model(&model.id) {
                        log::warn!("Failed to delete retired model {}: {e}", model.id);
                    }
                }
            }
        },
        |_, cx| set_route(cx, Route::Done),
    );
}

/// Debug: the real onboarding from Welcome, for testing it end to end.
pub fn run_onboarding(cx: &mut App) {
    crate::ui::spawn_backend(cx, store::Progress::clear, |_, cx| {
        AppFlow::global(cx).update(cx, |f, cx| {
            f.generation += 1;
            f.set_route(Route::Flow, cx);
        });
    });
}

/// Debug: the real model migration screen. It leads with the selected model
/// if that's retired, otherwise with the first retired model on disk.
pub fn run_model_migration(cx: &mut App) {
    let selected = crate::ui::state::AppState::settings(cx).selected_model;
    crate::ui::spawn_backend(
        cx,
        |app| {
            app.try_state::<Arc<ModelManager>>()
                .map(|mm| mm.get_retired_models())
                .unwrap_or_default()
        },
        move |retired, cx| {
            if retired.is_empty() {
                log::info!("Model migration: no old-format models on disk");
                return;
            }
            let id = retired
                .iter()
                .find(|m| m.id == selected)
                .unwrap_or(&retired[0])
                .id
                .clone();
            AppFlow::global(cx).update(cx, |f, cx| {
                f.migration_model_id = Some(id);
                f.set_route(Route::Migration, cx);
            });
        },
    );
}

/// Debug: preview one onboarding screen, inert (no prompts, downloads or
/// setting writes). `None` exits the preview.
pub fn preview(cx: &mut App, step: Option<Step>) {
    AppFlow::global(cx).update(cx, |f, cx| {
        f.preview = step;
        cx.notify();
    });
}
