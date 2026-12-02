//! The settings window: sidebar + active section (React `App.tsx` + `Sidebar.tsx`).

use gpui::{
    div, prelude::*, px, size, App, AppContext as _, Bounds, Context, Entity, Global,
    IntoElement, SharedString, Window, WindowBounds, WindowHandle, WindowOptions,
};
use gpui_component::{ActiveTheme as _, Icon, IconName, Root};

use crate::ui::i18n::t;
use crate::ui::settings::{self, Section};
use crate::ui::state::AppState;

struct MainWindowHandle(Option<WindowHandle<Root>>);
impl Global for MainWindowHandle {}

pub fn init(cx: &mut App) {
    cx.set_global(MainWindowHandle(None));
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
            title: Some("Handy".into()),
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

pub struct MainWindow {
    section: Section,
    sections: settings::SectionViews,
    onboarding: Option<Entity<crate::ui::onboarding::Onboarding>>,
}

impl MainWindow {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = AppState::global(cx);
        cx.observe(&state, |this, state, cx| {
            // Leave a section that just got disabled (e.g. debug mode off).
            let s = &state.read(cx).settings;
            if !this.section.enabled(s) {
                this.section = Section::General;
            }
            cx.notify();
        })
        .detach();
        let sections = settings::SectionViews::new(window, cx);
        let onboarding = crate::ui::onboarding::Onboarding::needed(cx)
            .then(|| cx.new(|cx| crate::ui::onboarding::Onboarding::new(window, cx)));
        if let Some(ob) = &onboarding {
            cx.subscribe(ob, |this, _, _: &crate::ui::onboarding::OnboardingDone, cx| {
                this.onboarding = None;
                cx.notify();
            })
            .detach();
        }
        Self {
            section: Section::General,
            sections,
            onboarding,
        }
    }

    pub fn select(&mut self, section: Section, cx: &mut Context<Self>) {
        self.section = section;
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
}

impl gpui::Render for MainWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let body = if let Some(ob) = &self.onboarding {
            div().size_full().child(ob.clone()).into_any_element()
        } else {
            div()
                .flex()
                .size_full()
                .child(self.sidebar(cx))
                .child(
                    div()
                        .id("section-scroll")
                        .flex_1()
                        .h_full()
                        .overflow_y_scroll()
                        .child(
                            div()
                                .max_w(px(640.))
                                .mx_auto()
                                .p_6()
                                .child(self.sections.view(self.section)),
                        ),
                )
                .into_any_element()
        };
        div()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(body)
    }
}

#[allow(dead_code)]
fn _icon_check() -> IconName {
    IconName::Settings
}
