//! The main window (React `App.tsx` + `Sidebar.tsx`): onboarding or a
//! returning user's screen when [`AppFlow`] says so, otherwise the sidebar,
//! the active section, the Secure Input banner, the footer and What's New.
//! Notices are drawn over every screen.

use gpui::{
    div, prelude::*, px, size, App, Bounds, Context, Entity, Global, IntoElement, SharedString,
    Subscription, Window, WindowBounds, WindowHandle, WindowOptions,
};
use gpui_component::{button::Button, ActiveTheme as _, Icon, Root};

use crate::ui::footer::{Footer, FooterEvent};
use crate::ui::i18n::t;
use crate::ui::onboarding::{
    self, AppFlow, FlowEvent, FlowMode, MigrationEvent, ModelMigration, OnboardingFlow,
    ReturningPermissions, ReturningPermissionsDone, Route,
};
use crate::ui::secure_input::SecureInputWarning;
use crate::ui::settings::{self, Section};
use crate::ui::state::AppState;

struct MainWindowHandle(Option<WindowHandle<Root>>);
impl Global for MainWindowHandle {}

pub fn init(cx: &mut App) {
    cx.set_global(MainWindowHandle(None));
    onboarding::init(cx);
    crate::ui::notices::init(cx);
    crate::ui::footer::init(cx);

    let state = AppState::global(cx);
    apply_direction(cx);
    cx.observe(&state, |state, cx| {
        apply_direction(cx);
        // Backend errors from settings writes surface as the app's toast.
        if let Some(error) = state.read(cx).last_error.clone() {
            state.update(cx, |s, cx| s.clear_error(cx));
            crate::ui::notices::notify(cx, error);
        }
    })
    .detach();

    // The launch update check runs once the app itself is reached, as the
    // React footer's checker did when it mounted.
    let flow = AppFlow::global(cx);
    cx.observe(&flow, |flow, cx| {
        if flow.read(cx).route == Route::Done {
            crate::ui::footer::UpdateChecker::start(cx);
        }
    })
    .detach();
}

/// Decide the first screen; called once the backend managers exist.
pub fn startup(cx: &mut App) {
    onboarding::startup(cx);
}

/// Right-to-left layout for Arabic and Hebrew (React `initializeRTL`).
fn apply_direction(cx: &mut App) {
    let direction = if crate::ui::i18n::is_rtl() {
        gpui_base::LayoutDirection::Rtl
    } else {
        gpui_base::LayoutDirection::Ltr
    };
    if gpui_base::LayoutDirection::global(cx) != direction {
        direction.set_global(cx);
        cx.refresh_windows();
    }
}

/// Open the window, or focus it if it already exists.
pub fn show(cx: &mut App) {
    if let Some(handle) = cx.global::<MainWindowHandle>().0 {
        if handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
        {
            return;
        }
    }
    let (w, h) = crate::utils::MAIN_WINDOW_SIZE;
    let bounds = Bounds::centered(None, size(px(w as f32), px(h as f32)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(w as f32), px(h as f32))),
        titlebar: Some(gpui::TitlebarOptions {
            title: Some("rusty-hand".into()),
            ..Default::default()
        }),
        focus: true,
        show: true,
        ..Default::default()
    };
    let handle = cx.open_window(options, |window, cx| {
        let view = cx.new(|cx| MainWindow::new(window, cx));
        cx.new(|cx| Root::new(view, window, cx))
    });
    match handle {
        Ok(handle) => {
            // Closing the window hides Handy to the tray rather than quitting.
            let _ = handle.update(cx, |_, window, cx| {
                window.on_window_should_close(cx, |_, cx| {
                    let tray = {
                        let s = AppState::settings(cx);
                        let no_tray = crate::runtime::AppHandle::global()
                            .try_state::<crate::cli::CliArgs>()
                            .is_some_and(|a| a.no_tray);
                        s.show_tray_icon && !no_tray
                    };
                    if tray {
                        crate::ui::set_dock_visible(cx, false);
                    }
                    cx.global_mut::<MainWindowHandle>().0 = None;
                    true
                });
            });
            cx.global_mut::<MainWindowHandle>().0 = Some(handle);
            cx.activate(true);
        }
        Err(e) => log::error!("Failed to open main window: {e}"),
    }
}

/// What fills the window for the current route.
enum Screen {
    Empty,
    Flow(Entity<OnboardingFlow>),
    Permissions(Entity<ReturningPermissions>),
    Migration(Entity<ModelMigration>),
    Replace(Entity<OnboardingFlow>),
    App,
}

pub struct MainWindow {
    section: Section,
    sections: settings::SectionViews,
    footer: Entity<Footer>,
    secure_input: Entity<SecureInputWarning>,
    screen: Screen,
    /// The route and flow generation `screen` was built for.
    built_for: Option<(Route, u64)>,
    preview: Option<(onboarding::Step, Entity<OnboardingFlow>)>,
    whats_new_shown: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl MainWindow {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = AppState::global(cx);
        let flow = AppFlow::global(cx);
        let footer = cx.new(|cx| Footer::new(window, cx));
        let subscriptions = vec![
            cx.observe(&state, |this, state, cx| {
                // Leave a section that just got disabled (e.g. debug mode off).
                let s = &state.read(cx).settings;
                if !this.section.enabled(s) {
                    this.section = Section::General;
                }
                cx.notify();
            }),
            cx.observe_in(&flow, window, |this, _, window, cx| this.sync(window, cx)),
            cx.subscribe(&footer, |this, _, ev: &FooterEvent, cx| match ev {
                FooterEvent::ShowHistory => this.select(Section::History, cx),
            }),
            cx.observe(&crate::ui::notices::Notices::global(cx), |_, _, cx| {
                cx.notify()
            }),
            // Debug-section buttons for flows the main window owns.
            cx.subscribe_in(
                &crate::ui::events::EventHub::global(cx),
                window,
                |_, _, ev: &crate::ui::events::EventPayload, window, cx| {
                    use crate::ui::settings::debug::debug_events as d;
                    match &*ev.name {
                        d::PREVIEW_ONBOARDING => {
                            let step =
                                ev.payload
                                    .get("step")
                                    .and_then(|s| s.as_str())
                                    .and_then(|id| {
                                        onboarding::store::STEP_ORDER
                                            .iter()
                                            .copied()
                                            .find(|s| s.id() == id)
                                    });
                            onboarding::preview(cx, step);
                        }
                        d::RUN_ONBOARDING => onboarding::run_onboarding(cx),
                        d::RUN_MODEL_MIGRATION => onboarding::run_model_migration(cx),
                        d::PREVIEW_WHATS_NEW => crate::ui::whats_new::preview_latest(window, cx),
                        _ => {}
                    }
                },
            ),
        ];
        let sections = settings::SectionViews::new(window, cx);
        let mut this = Self {
            section: Section::General,
            sections,
            footer,
            secure_input: cx.new(SecureInputWarning::new),
            screen: Screen::Empty,
            built_for: None,
            preview: None,
            whats_new_shown: None,
            _subscriptions: subscriptions,
        };
        this.sync(window, cx);
        this
    }

    pub fn select(&mut self, section: Section, cx: &mut Context<Self>) {
        self.section = section;
        cx.notify();
    }

    /// Build the screen for the current route (and the debug preview).
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (route, generation, preview, migration_id) = {
            let f = AppFlow::global(cx).read(cx);
            (
                f.route.clone(),
                f.generation,
                f.preview,
                f.migration_model_id.clone(),
            )
        };

        match preview {
            None => self.preview = None,
            Some(step) if self.preview.as_ref().map(|p| p.0) != Some(step) => {
                let view = cx.new(|cx| OnboardingFlow::new(FlowMode::Flow, Some(step), window, cx));
                cx.subscribe(&view, |_, _, ev: &FlowEvent, cx| {
                    if let FlowEvent::Done = ev {
                        onboarding::preview(cx, None);
                    }
                })
                .detach();
                self.preview = Some((step, view));
            }
            Some(_) => {}
        }

        if self.built_for.as_ref() != Some(&(route.clone(), generation)) {
            self.built_for = Some((route.clone(), generation));
            self.screen = match route {
                Route::Checking => Screen::Empty,
                Route::Flow => {
                    let view = cx.new(|cx| OnboardingFlow::new(FlowMode::Flow, None, window, cx));
                    cx.subscribe(&view, |_, _, ev: &FlowEvent, cx| {
                        if let FlowEvent::Done = ev {
                            onboarding::set_route(cx, Route::Done);
                        }
                    })
                    .detach();
                    Screen::Flow(view)
                }
                Route::Permissions => {
                    let view = cx.new(ReturningPermissions::new);
                    cx.subscribe(&view, |_, _, _: &ReturningPermissionsDone, cx| {
                        onboarding::permissions_done(cx)
                    })
                    .detach();
                    Screen::Permissions(view)
                }
                Route::Migration => match migration_id {
                    Some(id) => {
                        let view = cx.new(|cx| ModelMigration::new(id, cx));
                        cx.subscribe(&view, |_, _, ev: &MigrationEvent, cx| match ev {
                            MigrationEvent::Complete => onboarding::set_route(cx, Route::Done),
                            MigrationEvent::ChooseAnother => {
                                onboarding::set_route(cx, Route::ReplaceModel)
                            }
                        })
                        .detach();
                        Screen::Migration(view)
                    }
                    None => Screen::App,
                },
                Route::ReplaceModel => {
                    let view =
                        cx.new(|cx| OnboardingFlow::new(FlowMode::Replace, None, window, cx));
                    cx.subscribe(&view, |_, _, ev: &FlowEvent, cx| match ev {
                        FlowEvent::Done => onboarding::replace_model_done(cx),
                        FlowEvent::Back => onboarding::set_route(cx, Route::Migration),
                    })
                    .detach();
                    Screen::Replace(view)
                }
                Route::Done => Screen::App,
            };
        }

        // The notice card sits above the footer, which only the app has.
        let footer_shown = matches!(self.screen, Screen::App) && self.preview.is_none();
        crate::ui::notices::Notices::global(cx)
            .update(cx, |n, cx| n.set_footer_shown(footer_shown, cx));
        cx.notify();
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = AppState::settings(cx);
        let theme = cx.theme().clone();
        let items = Section::ALL
            .iter()
            .copied()
            .filter(|s| s.enabled(&settings))
            .map(|section| {
                let active = section == self.section;
                div()
                    .id(SharedString::from(format!("nav-{}", section.id())))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_1p5()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_sm()
                    .when(active, |el| {
                        el.bg(theme.accent).text_color(theme.accent_foreground)
                    })
                    .when(!active, |el| el.hover(|el| el.bg(theme.secondary_hover)))
                    .child(Icon::new(section.icon()).size_4())
                    .child(t(section.label_key()))
                    .on_click(cx.listener(move |this, _, _, cx| this.select(section, cx)))
            });
        div()
            .flex()
            .flex_col()
            .gap_1()
            .w(px(170.))
            .h_full()
            .p_2()
            .pt_4()
            .border_r_1()
            .border_color(theme.border)
            .bg(theme.sidebar)
            .child(
                div()
                    .px_3()
                    .pb_4()
                    .text_lg()
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(theme.primary)
                    .child("Handy"),
            )
            .children(items)
    }

    fn app(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        // What's New, once the app is up.
        cx.defer_in(window, |this, window, cx| {
            crate::ui::whats_new::gate(&mut this.whats_new_shown, window, cx);
        });
        let rtl = crate::ui::i18n::is_rtl();
        let fill = self.section == Section::Models;
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .when(rtl, |el| el.flex_row_reverse())
                    .child(self.sidebar(cx))
                    .child(
                        div()
                            .id(SharedString::from(format!(
                                "section-scroll-{}",
                                self.section.id()
                            )))
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_y_scroll()
                            .child(
                                div()
                                    .max_w(px(640.))
                                    .mx_auto()
                                    .p_6()
                                    .flex()
                                    .flex_col()
                                    .gap_4()
                                    .when(fill, |el| el.h_full())
                                    .child(self.secure_input.clone())
                                    .child(self.sections.view(self.section)),
                            ),
                    ),
            )
            .child(self.footer.clone())
            .into_any_element()
    }
}

impl gpui::Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let body = if let Some((_, view)) = &self.preview {
            // Previews render in the same slot as real onboarding, inert.
            div()
                .size_full()
                .relative()
                .child(view.clone())
                .child(
                    div().absolute().top_4().right_4().child(
                        Button::new("exit-preview")
                            .outline()
                            .label(t("settings.debug.onboardingPreview.exitButton"))
                            .on_click(|_, _, cx| onboarding::preview(cx, None)),
                    ),
                )
                .into_any_element()
        } else {
            match &self.screen {
                Screen::Empty => div().into_any_element(),
                Screen::Flow(v) | Screen::Replace(v) => v.clone().into_any_element(),
                Screen::Permissions(v) => v.clone().into_any_element(),
                Screen::Migration(v) => v.clone().into_any_element(),
                Screen::App => self.app(window, cx),
            }
        };
        div()
            .id("main-window")
            .relative()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            // Cmd+Shift+D (macOS) / Ctrl+Shift+D toggles debug mode.
            .on_key_down(cx.listener(|_, ev: &gpui::KeyDownEvent, _, cx| {
                let m = &ev.keystroke.modifiers;
                if m.shift
                    && (m.control || m.platform)
                    && ev.keystroke.key.eq_ignore_ascii_case("d")
                {
                    let enabled = !AppState::settings(cx).debug_mode;
                    AppState::apply(cx, move |app| {
                        crate::shortcut::change_debug_mode_setting(app.clone(), enabled)
                    });
                    cx.stop_propagation();
                }
            }))
            .child(body)
            .children(crate::ui::notices::render_panel(cx))
    }
}
