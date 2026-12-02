//! Individual setting controls (React `components/settings/*.tsx`), shared by
//! the settings sections. Stateless controls are functions that render one or
//! more rows from the current [`AppSettings`]; controls with their own state
//! (device lists, key capture, text inputs) are entities a section creates
//! once and renders as children.
//!
//! Every control writes through the backend function React called, via
//! [`set`] (optimistic local update + `AppState::apply`).

pub mod audio;
pub mod languages;
pub mod misc;
pub mod shortcut;
pub mod text;
pub mod toggles;

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, AnyElement, AnyWindowHandle, App, ElementId, IntoElement, SharedString,
    Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    menu::{DropdownMenu as _, PopupMenuItem},
    tooltip::Tooltip,
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, WindowExt as _,
};
use serde::{de::DeserializeOwned, Serialize};

use crate::runtime::AppHandle;
use crate::settings::AppSettings;
use crate::ui::state::AppState;

// ───────────────────────── settings plumbing ─────────────────────────

/// Change a setting: update the local snapshot at once (like the React
/// store's optimistic update), then run the backend setter off-thread and
/// reload, which rolls the snapshot back if the backend refused.
pub fn set<F>(cx: &mut App, local: impl FnOnce(&mut AppSettings), backend: F)
where
    F: FnOnce(&AppHandle) -> Result<(), String> + Send + 'static,
{
    AppState::global(cx).update(cx, |s, cx| {
        local(&mut s.settings);
        cx.notify();
    });
    AppState::apply(cx, backend);
}

/// Like [`set`], but a refusal is also shown to the user as a notice in
/// `window` (React's `notify({ title: result.error })`).
pub fn set_notify<F>(
    window: AnyWindowHandle,
    cx: &mut App,
    local: impl FnOnce(&mut AppSettings),
    backend: F,
) where
    F: FnOnce(&AppHandle) -> Result<(), String> + Send + 'static,
{
    AppState::global(cx).update(cx, |s, cx| {
        local(&mut s.settings);
        cx.notify();
    });
    crate::ui::spawn_backend(cx, backend, move |result, cx| {
        if let Err(e) = result {
            log::error!("settings update failed: {e}");
            notify(window, e, cx);
        }
        AppState::reload(cx);
    });
}

/// Run an async backend function to completion from a background thread.
pub fn block_on<T>(f: impl std::future::Future<Output = T>) -> T {
    crate::runtime::async_runtime::block_on(f)
}

/// Show a notice in a window.
pub fn notify(window: AnyWindowHandle, message: impl Into<SharedString>, cx: &mut App) {
    let message: SharedString = message.into();
    let _ = window.update(cx, |_, window, cx| {
        window.push_notification(message.to_string(), cx);
    });
}

/// A serde enum's wire name (`ShortcutActivation::PushToTalk` → `push_to_talk`),
/// the strings React and the backend's string setters use.
pub fn ser<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Parse a serde enum from its wire name.
pub fn de<T: DeserializeOwned>(value: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(value.to_owned())).ok()
}

pub fn is_macos() -> bool {
    cfg!(target_os = "macos")
}

pub fn is_linux() -> bool {
    cfg!(target_os = "linux")
}

// ───────────────────────── rows ─────────────────────────

/// The ⓘ that explains a row in a tooltip (React `InfoTooltip`).
pub fn info_tooltip(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    cx: &App,
) -> impl IntoElement {
    let text: SharedString = text.into();
    div()
        .id(id)
        .flex()
        .cursor_default()
        .text_color(cx.theme().muted_foreground)
        .hover(|el| el.text_color(cx.theme().primary))
        .child(Icon::new(IconName::Info).size_4())
        .tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
}

/// One horizontal setting row with its description in a tooltip (React
/// `SettingContainer` with `descriptionMode="tooltip" grouped`).
#[derive(IntoElement)]
pub struct Row {
    id: SharedString,
    title: SharedString,
    description: SharedString,
    disabled: bool,
    grow: bool,
    control: Option<AnyElement>,
}

pub fn row(
    id: impl Into<SharedString>,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
) -> Row {
    Row {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        disabled: false,
        grow: false,
        control: None,
    }
}

impl Row {
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The control takes the row's free width (React `grow`).
    pub fn grow(mut self) -> Self {
        self.grow = true;
        self
    }

    pub fn control(mut self, control: impl IntoElement) -> Self {
        self.control = Some(control.into_any_element());
        self
    }
}

impl RenderOnce for Row {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let info_id = SharedString::from(format!("{}-info", self.id));
        div()
            .id(ElementId::Name(self.id.clone()))
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .min_h(px(48.))
            .px_4()
            .py_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(!self.grow, |el| el.max_w(gpui::relative(0.66)))
                    .when(self.grow, |el| el.flex_shrink_0())
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .when(self.disabled, |el| el.opacity(0.5))
                            .child(self.title),
                    )
                    .child(info_tooltip(info_id, self.description, cx)),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .when(self.grow, |el| el.flex_1().min_w_0())
                    .children(self.control),
            )
    }
}

// ───────────────────────── dropdown ─────────────────────────

/// One choice in a [`dropdown`].
#[derive(Clone)]
pub struct Opt {
    pub value: SharedString,
    pub label: SharedString,
    pub disabled: bool,
}

pub fn opt(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Opt {
    Opt {
        value: value.into(),
        label: label.into(),
        disabled: false,
    }
}

impl Opt {
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// React `Dropdown`: a button showing the selected label that opens a menu
/// of the options, the selected one ticked.
pub struct Dropdown {
    id: ElementId,
    options: Vec<Opt>,
    selected: Option<SharedString>,
    placeholder: Option<SharedString>,
    disabled: bool,
    on_select: OnSelect,
    on_open: Option<OnOpen>,
}

type OnSelect = Rc<dyn Fn(&str, &mut Window, &mut App)>;
type OnOpen = Rc<dyn Fn(&mut Window, &mut App)>;

pub fn dropdown(
    id: impl Into<ElementId>,
    options: Vec<Opt>,
    selected: Option<&str>,
    on_select: impl Fn(&str, &mut Window, &mut App) + 'static,
) -> Dropdown {
    Dropdown {
        id: id.into(),
        options,
        selected: selected.map(|s| SharedString::from(s.to_owned())),
        placeholder: None,
        disabled: false,
        on_select: Rc::new(on_select),
        on_open: None,
    }
}

impl Dropdown {
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Called as the menu opens (React `onOpen`, e.g. to refresh devices).
    pub fn on_open(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_open = Some(Rc::new(f));
        self
    }
}

impl IntoElement for Dropdown {
    type Element = AnyElement;

    fn into_element(self) -> Self::Element {
        let label = self
            .selected
            .as_ref()
            .and_then(|s| self.options.iter().find(|o| &o.value == s))
            .map(|o| o.label.clone())
            .or(self.placeholder.clone())
            .unwrap_or_default();
        let options = Rc::new(self.options);
        let selected = self.selected;
        let on_select = self.on_select;
        let on_open = self.on_open;
        let menu = Button::new(self.id)
            .label(label)
            .outline()
            .small()
            .dropdown_caret(true)
            .min_w(px(160.))
            .disabled(self.disabled)
            .dropdown_menu_with_anchor(gpui::Anchor::TopRight, move |mut menu, _, _| {
                for o in options.iter() {
                    let value = o.value.clone();
                    let on_select = on_select.clone();
                    menu = menu.item(
                        PopupMenuItem::new(o.label.clone())
                            .checked(selected.as_ref() == Some(&o.value))
                            .disabled(o.disabled)
                            .on_click(move |_, window, cx| on_select(&value, window, cx)),
                    );
                }
                menu.max_h(px(320.)).scrollable(true)
            });
        match on_open {
            Some(f) => menu
                .on_open_change(move |open, window, cx| {
                    if *open {
                        f(window, cx);
                    }
                })
                .into_any_element(),
            None => menu.into_any_element(),
        }
    }
}

/// React `ResetButton`.
pub fn reset_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    disabled: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    Button::new(id)
        .icon(IconName::Undo2)
        .ghost()
        .small()
        .tooltip(label)
        .disabled(disabled)
        .on_click(move |_, window, cx| on_click(window, cx))
}

/// The default value of a setting, for reset buttons (React `resetSetting`).
pub fn defaults() -> AppSettings {
    crate::settings::get_default_settings()
}
