//! Advanced settings (React `components/settings/advanced/AdvancedSettings.tsx`):
//! app behaviour, output, transcription, history, and (when enabled) the
//! experimental group.

use gpui::{div, prelude::*, AnyElement, Context, Entity, IntoElement, Subscription, Window};
use gpui_component::input::{InputEvent, InputState};

use crate::ui::controls::{
    languages::{language_detection, LanguageDetector},
    misc::{self, accelerator_options},
    text::{CustomWords, HistoryLimit},
    toggles, Opt,
};
use crate::ui::i18n::t;
use crate::ui::state::AppState;
use crate::ui::widgets::settings_group;

pub struct AdvancedSettings {
    script_path: Entity<InputState>,
    custom_words: Entity<CustomWords>,
    history_limit: Entity<HistoryLimit>,
    detector: Entity<LanguageDetector>,
    /// Linux typing tools, once loaded.
    typing_tools: Option<Vec<String>>,
    typing_tools_requested: bool,
    /// transcribe.cpp accelerator choices, once loaded.
    accelerators: Option<Vec<Opt>>,
    accelerators_requested: bool,
    _subscriptions: Vec<Subscription>,
}

impl AdvancedSettings {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let s = AppState::settings(cx);
        let script_path = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("settings.advanced.pasteMethod.externalScriptPlaceholder"))
                .default_value(s.external_script_path.clone().unwrap_or_default())
        });
        let detector = LanguageDetector::global(cx);
        let state = AppState::global(cx);
        let subscriptions = vec![
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.observe(&detector, |_, _, cx| cx.notify()),
            cx.subscribe(&script_path, |_, input, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    let value = input.read(cx).value().to_string();
                    misc::save_external_script_path(value, cx);
                }
            }),
        ];
        Self {
            script_path,
            custom_words: cx.new(|cx| CustomWords::new(window, cx)),
            history_limit: cx.new(|cx| HistoryLimit::new(window, cx)),
            detector,
            typing_tools: None,
            typing_tools_requested: false,
            accelerators: None,
            accelerators_requested: false,
            _subscriptions: subscriptions,
        }
    }

    fn load_typing_tools(&mut self, cx: &mut Context<Self>) {
        self.typing_tools_requested = true;
        let this = cx.entity().downgrade();
        crate::ui::spawn_backend(
            cx,
            |_| crate::shortcut::get_available_typing_tools(),
            move |tools, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.typing_tools = Some(tools);
                    cx.notify();
                });
            },
        );
    }

    fn load_accelerators(&mut self, cx: &mut Context<Self>) {
        self.accelerators_requested = true;
        let this = cx.entity().downgrade();
        crate::ui::spawn_backend_async(
            cx,
            crate::shortcut::get_available_accelerators,
            move |available, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.accelerators = Some(accelerator_options(&available));
                    cx.notify();
                });
            },
        );
    }
}

impl Render for AdvancedSettings {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = AppState::settings(cx);

        let mut app: Vec<AnyElement> = vec![
            toggles::start_hidden(&s).into_any_element(),
            toggles::autostart(&s).into_any_element(),
            toggles::show_tray_icon(&s).into_any_element(),
        ];
        app.extend(
            misc::show_overlay(&s)
                .into_iter()
                .map(IntoElement::into_any_element),
        );
        app.push(misc::model_unload_timeout(&s).into_any_element());
        app.push(toggles::experimental(&s).into_any_element());

        if cfg!(target_os = "linux") && !self.typing_tools_requested {
            self.load_typing_tools(cx);
        }
        let mut output: Vec<AnyElement> =
            vec![misc::paste_method(&s, &self.script_path).into_any_element()];
        if let Some(row) = misc::typing_tool(&s, self.typing_tools.as_deref()) {
            output.push(row.into_any_element());
        }
        output.push(misc::clipboard_handling(&s).into_any_element());
        output.push(misc::auto_submit(&s).into_any_element());

        let transcription: Vec<AnyElement> = vec![
            toggles::voice_activity_detection(&s).into_any_element(),
            toggles::long_form_chunking(&s).into_any_element(),
            toggles::filler_word_removal(&s).into_any_element(),
            self.custom_words.clone().into_any_element(),
            toggles::append_trailing_space(&s).into_any_element(),
        ];

        let history: Vec<AnyElement> = vec![
            self.history_limit.clone().into_any_element(),
            misc::recording_retention(&s).into_any_element(),
        ];

        let experimental = s.experimental_enabled.then(|| {
            if !self.accelerators_requested {
                self.load_accelerators(cx);
            }
            let mut rows: Vec<AnyElement> = vec![
                toggles::post_processing(&s).into_any_element(),
                misc::keyboard_implementation(&s).into_any_element(),
                misc::acceleration(&s, self.accelerators.clone().unwrap_or_default())
                    .into_any_element(),
                toggles::lazy_stream_close(&s).into_any_element(),
            ];
            if let Some(row) = toggles::airpods_mode(&s) {
                rows.push(row.into_any_element());
            }
            rows.push(misc::vad_backend(&s).into_any_element());
            rows.push(language_detection(&s, &self.detector, cx).into_any_element());
            rows
        });

        div()
            .flex()
            .flex_col()
            .gap_6()
            .w_full()
            .child(settings_group(
                Some(t("settings.advanced.groups.app").into()),
                app,
                cx,
            ))
            .child(settings_group(
                Some(t("settings.advanced.groups.output").into()),
                output,
                cx,
            ))
            .child(settings_group(
                Some(t("settings.advanced.groups.transcription").into()),
                transcription,
                cx,
            ))
            .child(settings_group(
                Some(t("settings.advanced.groups.history").into()),
                history,
                cx,
            ))
            .when_some(experimental, |el, rows| {
                el.child(settings_group(
                    Some(t("settings.advanced.groups.experimental").into()),
                    rows,
                    cx,
                ))
            })
    }
}
