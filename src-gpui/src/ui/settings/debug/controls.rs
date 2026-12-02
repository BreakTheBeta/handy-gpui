//! Small controls shared by the Debug and About sections: the React
//! `Slider`, `Dropdown`, `PathDisplay`, stacked `SettingContainer` and
//! `notify()` equivalents.

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Entity, IntoElement, SharedString, Subscription,
    Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::notification::Notification;
use gpui_component::searchable_list::SearchableListItem;
use gpui_component::select::{Select, SelectEvent, SelectState};
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use gpui_component::{
    ActiveTheme as _, Disableable as _, IconName, IndexPath, Sizable as _, WindowExt as _,
};

use crate::runtime::AppHandle;
use crate::settings::AppSettings;
use crate::ui::i18n::{t, t_with};
use crate::ui::state::AppState;

/// Show a toast in the settings window (React `notify({ title })`).
pub fn notify(cx: &mut App, title: impl Into<SharedString>, warning: bool) {
    let title = title.into();
    // Only windows rooted in gpui-component's `Root` have a toast layer
    // (pushing to any other window panics). Prefer the active one.
    let Some(handle) = cx
        .active_window()
        .and_then(|w| w.downcast::<gpui_component::Root>())
        .or_else(|| {
            cx.windows()
                .into_iter()
                .find_map(|w| w.downcast::<gpui_component::Root>())
        })
    else {
        log::warn!("notify with no window: {title}");
        return;
    };
    let _ = handle.update(cx, |_, window, cx| {
        let note = if warning {
            Notification::warning(title)
        } else {
            Notification::error(title)
        };
        window.push_notification(note, cx);
    });
}

/// A row with its control below the label (React `SettingContainer`
/// `layout="stacked"`).
pub fn stacked_row(
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    content: impl IntoElement,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    div()
        .flex()
        .flex_col()
        .gap_2()
        .px_4()
        .py_3()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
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
        .child(content)
        .into_any_element()
}

/// A path in a mono box with an Open button (React `PathDisplay`).
pub fn path_display(
    id: &'static str,
    path: &str,
    on_open: impl Fn(&mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .px_2()
                .py_1p5()
                .rounded(px(6.))
                .border_1()
                .border_color(theme.border)
                .bg(theme.secondary)
                .text_xs()
                .font_family(theme.mono_font_family.clone())
                .truncate()
                .child(path.to_string()),
        )
        .child(
            Button::new(id)
                .small()
                .outline()
                .label(t("common.open"))
                .disabled(path.is_empty())
                .on_click(move |_, _, cx| on_open(cx)),
        )
        .into_any_element()
}

/// Loading / error / path states of a directory row (React `LogDirectory`,
/// `AppDataDirectory`).
#[derive(Clone)]
pub enum DirState {
    Loading,
    Error(String),
    Ready(String),
}

pub fn dir_content(
    id: &'static str,
    state: &DirState,
    on_open: impl Fn(&mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    match state {
        DirState::Loading => div()
            .h(px(32.))
            .rounded(px(6.))
            .bg(theme.secondary)
            .into_any_element(),
        DirState::Error(e) => div()
            .p_3()
            .rounded(px(6.))
            .bg(theme.danger.opacity(0.1))
            .text_xs()
            .text_color(theme.danger)
            .child(t_with("errors.loadDirectory", &[("error", e)]))
            .into_any_element(),
        DirState::Ready(path) => path_display(id, path, on_open, cx),
    }
}

// MARK: Select

/// One dropdown option.
#[derive(Clone)]
pub struct Opt {
    pub value: SharedString,
    pub label: SharedString,
}

impl Opt {
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
        }
    }
}

impl SearchableListItem for Opt {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &SharedString {
        &self.value
    }
}

pub type SelectEntity = Entity<SelectState<Vec<Opt>>>;

/// Build a select over `options` with `selected` chosen. `on_pick` runs when
/// the user confirms a different value.
pub fn new_select<V: 'static>(
    options: Vec<Opt>,
    selected: Option<&str>,
    window: &mut Window,
    cx: &mut Context<V>,
    on_pick: impl Fn(&mut V, SharedString, &mut Window, &mut Context<V>) + 'static,
) -> (SelectEntity, Subscription) {
    let ix = selected
        .and_then(|s| options.iter().position(|o| o.value.as_ref() == s))
        .map(|ix| IndexPath::default().row(ix));
    let state = cx.new(|cx| SelectState::new(options, ix, window, cx));
    let sub = cx.subscribe_in(
        &state,
        window,
        move |this, _, ev: &SelectEvent<Vec<Opt>>, window, cx| {
            let SelectEvent::Confirm(Some(value)) = ev else {
                return;
            };
            on_pick(this, value.clone(), window, cx);
        },
    );
    (state, sub)
}

/// Point a select at `value` without emitting a pick.
pub fn sync_select(state: &SelectEntity, value: &str, window: &mut Window, cx: &mut App) {
    state.update(cx, |s, cx| {
        if s.selected_value().map(|v| v.as_ref()) != Some(value) {
            s.set_selected_value(&SharedString::from(value.to_string()), window, cx);
        }
    });
}

pub fn select(state: &SelectEntity, id: impl Into<SharedString>) -> Select<Vec<Opt>> {
    Select::new(state)
        .id(gpui::ElementId::Name(id.into()))
        .small()
        .w(px(200.))
}

// MARK: Slider

/// A settings slider with value label and reset button (React `Slider`).
pub struct SettingSlider {
    pub id: &'static str,
    pub label_key: &'static str,
    pub description_key: &'static str,
    pub state: Entity<SliderState>,
    get: Rc<dyn Fn(&AppSettings) -> f32>,
    format: fn(f32) -> String,
    _sub: Subscription,
}

impl SettingSlider {
    #[allow(clippy::too_many_arguments)]
    pub fn new<V: 'static>(
        id: &'static str,
        label_key: &'static str,
        description_key: &'static str,
        (min, max, step): (f32, f32, f32),
        get: impl Fn(&AppSettings) -> f32 + 'static,
        apply: impl Fn(&AppHandle, f32) -> Result<(), String> + Send + Sync + Clone + 'static,
        format: fn(f32) -> String,
        cx: &mut Context<V>,
    ) -> Self {
        let current = get(&AppState::settings(cx));
        let state = cx.new(|_| {
            SliderState::new()
                .min(min)
                .max(max)
                .step(step)
                .default_value(current)
        });
        let sub = cx.subscribe(&state, move |_, _, ev: &SliderEvent, cx| {
            if let SliderEvent::Release(v) = ev {
                let v = v.start();
                let apply = apply.clone();
                AppState::apply(cx, move |app| apply(app, v));
            }
            cx.notify();
        });
        Self {
            id,
            label_key,
            description_key,
            state,
            get: Rc::new(get),
            format,
            _sub: sub,
        }
    }

    /// Follow the stored setting (after a reset or an external change).
    pub fn sync(&self, settings: &AppSettings, window: &mut Window, cx: &mut App) {
        let v = (self.get)(settings);
        self.state.update(cx, |s, cx| {
            if (s.value().start() - v).abs() > f32::EPSILON {
                s.set_value(v, window, cx);
            }
        });
    }

    /// `reset` restores the default (React `resetSetting`).
    pub fn render(&self, reset: impl Fn(&mut App) + 'static, cx: &App) -> AnyElement {
        let value = self.state.read(cx).value().start();
        let theme = cx.theme();
        let label = t(self.label_key);
        crate::ui::widgets::setting_row(
            label.clone(),
            Some(t(self.description_key).into()),
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().w(px(160.)).child(Slider::new(&self.state)))
                .child(
                    div()
                        .min_w(px(56.))
                        .text_xs()
                        .font_family(theme.mono_font_family.clone())
                        .text_color(theme.muted_foreground)
                        .child((self.format)(value)),
                )
                .child(
                    Button::new(SharedString::from(format!("reset-{}", self.id)))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Undo2)
                        .tooltip(t_with("common.resetSetting", &[("setting", &label)]))
                        .on_click(move |_, _, cx| reset(cx)),
                ),
            cx,
        )
    }
}

/// The backend defaults (React `getDefaultSettings`).
pub fn default_settings() -> AppSettings {
    crate::settings::get_default_settings()
}
