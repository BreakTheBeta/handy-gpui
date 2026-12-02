//! Shared building blocks matching the React `components/ui` set
//! (SettingContainer, SettingsGroup, ...). Section ports add here only when
//! a widget is genuinely shared; keep section-specific UI in its own file.

use gpui::{div, prelude::*, px, AnyElement, IntoElement, SharedString, Styled};
use gpui_component::ActiveTheme as _;

/// A titled group of setting rows (React `SettingsGroup`).
pub fn settings_group(
    title: Option<SharedString>,
    rows: Vec<AnyElement>,
    cx: &gpui::App,
) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .flex()
        .flex_col()
        .gap_2()
        .when_some(title, |el, t| {
            el.child(
                div()
                    .px_1()
                    .text_xs()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme.muted_foreground)
                    .child(t.to_uppercase()),
            )
        })
        .child(
            div()
                .flex()
                .flex_col()
                .rounded(px(8.))
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .children(rows),
        )
}

/// One row: label + description on the left, control on the right
/// (React `SettingContainer`, horizontal layout).
pub fn setting_row(
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    control: impl IntoElement,
    cx: &gpui::App,
) -> AnyElement {
    let theme = cx.theme();
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .px_4()
        .py_3()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(title.into()),
                )
                .when_some(description, |el, d| {
                    el.child(div().text_xs().text_color(theme.muted_foreground).child(d))
                }),
        )
        .child(div().flex_none().child(control))
        .into_any_element()
}
