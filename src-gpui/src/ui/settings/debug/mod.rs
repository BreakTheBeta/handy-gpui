//! Debug section (React `components/settings/debug/DebugSettings.tsx`).

pub mod controls;
pub mod keyboard;
pub mod live_logs;

use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Entity, IntoElement, SharedString, Subscription,
    Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::switch::Switch;
use gpui_component::{Disableable as _, IconName, Sizable as _};
use serde::Serialize;

use self::controls::{
    default_settings, dir_content, new_select, select, stacked_row, sync_select, DirState, Opt,
    SelectEntity, SettingSlider,
};
use self::keyboard::KeyboardDiagnostic;
use self::live_logs::LiveLogViewer;
use crate::runtime::{AppHandle, Emitter as _};
use crate::settings::AppSettings;
use crate::ui::i18n::t;
use crate::ui::state::AppState;
use crate::ui::widgets::{setting_row, settings_group};

/// Onboarding screens, in order (React `onboardingStore.STEP_ORDER`).
pub const ONBOARDING_STEPS: [&str; 6] = ["welcome", "permissions", "model", "demo", "try", "done"];

/// Events the Debug section emits for flows it does not own. React passed
/// callbacks down from `App.tsx`; here `ui::main_window` listens on the
/// event bus and opens the matching flow.
pub mod debug_events {
    /// Payload: `{ "step": "<OnboardingStep>" }`. Open onboarding inert at that screen.
    pub const PREVIEW_ONBOARDING: &str = "debug-preview-onboarding";
    /// No payload. Run onboarding for real from the start.
    pub const RUN_ONBOARDING: &str = "debug-run-onboarding";
    /// No payload. Open the old-format model migration screen for real.
    pub const RUN_MODEL_MIGRATION: &str = "debug-run-model-migration";
    /// No payload. Show the latest bundled release note (What's New modal).
    pub const PREVIEW_WHATS_NEW: &str = "debug-preview-whats-new";
}

#[derive(Clone, Serialize)]
struct PreviewStep {
    step: String,
}

fn emit_debug<S: Serialize + Clone>(name: &'static str, payload: S) {
    log::info!("debug action: {name}");
    let _ = AppHandle::global().emit(name, payload);
}

fn enum_str<T: Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

fn ms(v: f32) -> String {
    format!("{}ms", v.round() as i64)
}

fn secs(v: f32) -> String {
    format!("{}s", v.round() as i64)
}

fn two_dp(v: f32) -> String {
    format!("{v:.2}")
}

/// Restores a slider's setting from the defaults.
type ResetFn = fn(&AppHandle, &AppSettings) -> Result<(), String>;

pub struct DebugSettings {
    log_level: SelectEntity,
    onboarding_preview: SelectEntity,
    sound_theme: SelectEntity,
    custom_sounds: bool,
    clamshell: SelectEntity,
    is_laptop: bool,
    microphones: Vec<String>,
    update_checks_locked: bool,
    sliders: Vec<(SettingSlider, ResetFn)>,
    sound_items_dirty: bool,
    mic_items_dirty: bool,
    keyboard_diagnostic: Entity<KeyboardDiagnostic>,
    live_logs: Entity<LiveLogViewer>,
    _subs: Vec<Subscription>,
}

impl DebugSettings {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let s = AppState::settings(cx);
        let mut subs = Vec::new();

        let (log_level, sub) = new_select(
            ["error", "warn", "info", "debug", "trace"]
                .iter()
                .map(|v| {
                    let mut label = v.to_string();
                    label[..1].make_ascii_uppercase();
                    Opt::new(*v, label)
                })
                .collect(),
            Some(&enum_str(&s.log_level)),
            window,
            cx,
            |_, value, _, cx| {
                let Ok(level) = serde_json::from_value(serde_json::json!(value.as_ref())) else {
                    return;
                };
                AppState::apply(cx, move |app| {
                    crate::commands::set_log_level(app.clone(), level)
                });
            },
        );
        subs.push(sub);

        let (onboarding_preview, sub) = new_select(
            ONBOARDING_STEPS
                .iter()
                .map(|s| {
                    Opt::new(
                        *s,
                        t(&format!("settings.debug.onboardingPreview.screens.{s}")),
                    )
                })
                .collect(),
            None,
            window,
            cx,
            |this: &mut Self, value, window, cx| {
                emit_debug(
                    debug_events::PREVIEW_ONBOARDING,
                    PreviewStep {
                        step: value.to_string(),
                    },
                );
                // Back to the placeholder: this is an action, not a setting.
                this.onboarding_preview
                    .update(cx, |s, cx| s.set_selected_index(None, window, cx));
            },
        );
        subs.push(sub);

        let (sound_theme, sub) = new_select(
            Self::sound_options(false),
            Some(&enum_str(&s.sound_theme)),
            window,
            cx,
            |_, value, _, cx| {
                let value = value.to_string();
                AppState::apply(cx, move |app| {
                    crate::shortcut::change_sound_theme_setting(app.clone(), value)
                });
            },
        );
        subs.push(sub);

        let (clamshell, sub) = new_select(Vec::new(), None, window, cx, |_, value, _, cx| {
            let value = if value.as_ref() == "Default" {
                "default".to_string()
            } else {
                value.to_string()
            };
            AppState::apply(cx, move |app| {
                crate::commands::audio::set_clamshell_microphone(app.clone(), value)
            });
        });
        subs.push(sub);

        let state = AppState::global(cx);
        subs.push(cx.observe_in(&state, window, |this, state, window, cx| {
            let s = state.read(cx).settings.clone();
            this.sync(&s, window, cx);
            cx.notify();
        }));

        let sliders = Self::build_sliders(cx);
        let keyboard_diagnostic = cx.new(|cx| KeyboardDiagnostic::new(window, cx));
        let live_logs = cx.new(|cx| LiveLogViewer::new(window, cx));

        let mut this = Self {
            log_level,
            onboarding_preview,
            sound_theme,
            custom_sounds: false,
            clamshell,
            is_laptop: false,
            microphones: Vec::new(),
            update_checks_locked: crate::commands::is_update_checks_locked(),
            sliders,
            sound_items_dirty: false,
            mic_items_dirty: false,
            keyboard_diagnostic,
            live_logs,
            _subs: subs,
        };
        this.load(cx);
        this
    }

    fn sound_options(custom: bool) -> Vec<Opt> {
        let mut o = vec![Opt::new("marimba", "Marimba"), Opt::new("pop", "Pop")];
        // Only offered when both custom sound files exist.
        if custom {
            o.push(Opt::new("custom", "Custom"));
        }
        o
    }

    fn build_sliders(cx: &mut Context<Self>) -> Vec<(SettingSlider, ResetFn)> {
        use crate::shortcut as sc;
        vec![
            (
                SettingSlider::new(
                    "word-correction",
                    "settings.debug.wordCorrectionThreshold.title",
                    "settings.debug.wordCorrectionThreshold.description",
                    (0.0, 1.0, 0.01),
                    |s| s.word_correction_threshold as f32,
                    |app, v| sc::change_word_correction_threshold_setting(app.clone(), v as f64),
                    two_dp,
                    cx,
                ),
                |app, d| {
                    sc::change_word_correction_threshold_setting(
                        app.clone(),
                        d.word_correction_threshold,
                    )
                },
            ),
            (
                SettingSlider::new(
                    "paste-delay",
                    "settings.debug.pasteDelay.title",
                    "settings.debug.pasteDelay.description",
                    (10.0, 5000.0, 10.0),
                    |s| s.paste_delay_ms as f32,
                    |app, v| sc::change_paste_delay_ms_setting(app.clone(), v.round() as u64),
                    ms,
                    cx,
                ),
                |app, d| sc::change_paste_delay_ms_setting(app.clone(), d.paste_delay_ms),
            ),
            (
                SettingSlider::new(
                    "paste-delay-after",
                    "settings.debug.pasteDelayAfter.title",
                    "settings.debug.pasteDelayAfter.description",
                    (10.0, 5000.0, 10.0),
                    |s| s.paste_delay_after_ms as f32,
                    |app, v| sc::change_paste_delay_after_ms_setting(app.clone(), v.round() as u64),
                    ms,
                    cx,
                ),
                |app, d| {
                    sc::change_paste_delay_after_ms_setting(app.clone(), d.paste_delay_after_ms)
                },
            ),
            (
                SettingSlider::new(
                    "hold-threshold",
                    "settings.debug.holdThreshold.title",
                    "settings.debug.holdThreshold.description",
                    (100.0, 1000.0, 50.0),
                    |s| s.hold_threshold_ms as f32,
                    |app, v| sc::change_hold_threshold_ms_setting(app.clone(), v.round() as u64),
                    ms,
                    cx,
                ),
                |app, d| sc::change_hold_threshold_ms_setting(app.clone(), d.hold_threshold_ms),
            ),
            (
                SettingSlider::new(
                    "recording-buffer",
                    "settings.debug.recordingBuffer.title",
                    "settings.debug.recordingBuffer.description",
                    (0.0, 1500.0, 50.0),
                    |s| s.extra_recording_buffer_ms as f32,
                    |app, v| {
                        sc::change_extra_recording_buffer_setting(app.clone(), v.round() as u64)
                    },
                    ms,
                    cx,
                ),
                |app, d| {
                    sc::change_extra_recording_buffer_setting(
                        app.clone(),
                        d.extra_recording_buffer_ms,
                    )
                },
            ),
            (
                SettingSlider::new(
                    "language-detection-window",
                    "settings.debug.languageDetectionWindow.title",
                    "settings.debug.languageDetectionWindow.description",
                    (2.0, 30.0, 1.0),
                    |s| s.language_detection_window_secs as f32,
                    |app, v| {
                        sc::change_language_detection_window_setting(app.clone(), v.round() as u32)
                    },
                    secs,
                    cx,
                ),
                |app, d| {
                    sc::change_language_detection_window_setting(
                        app.clone(),
                        d.language_detection_window_secs,
                    )
                },
            ),
        ]
    }

    /// Backend lookups React did on mount.
    fn load(&mut self, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        self.check_custom_sounds(cx);
        crate::ui::spawn_backend(
            cx,
            |_| crate::helpers::clamshell::is_laptop().unwrap_or(false),
            {
                let this = this.clone();
                move |laptop, cx| {
                    let _ = this.update(cx, |v, cx| {
                        v.is_laptop = laptop;
                        if laptop {
                            v.refresh_microphones(cx);
                        }
                        cx.notify();
                    });
                }
            },
        );
    }

    fn check_custom_sounds(&mut self, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        crate::ui::spawn_backend(
            cx,
            |app| {
                let v =
                    serde_json::to_value(crate::commands::audio::check_custom_sounds(app.clone()))
                        .unwrap_or_default();
                v["start"].as_bool().unwrap_or(false) && v["stop"].as_bool().unwrap_or(false)
            },
            move |custom, cx| {
                let _ = this.update(cx, |v, cx| {
                    if v.custom_sounds != custom {
                        v.custom_sounds = custom;
                        v.sound_items_dirty = true;
                        cx.notify();
                    }
                });
            },
        );
    }

    fn refresh_microphones(&mut self, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        crate::ui::spawn_backend_async(
            cx,
            |_| crate::commands::audio::get_available_microphones(),
            move |res, cx| match res {
                Ok(devices) => {
                    let _ = this.update(cx, |v, cx| {
                        v.microphones = devices.into_iter().map(|d| d.name).collect();
                        v.mic_items_dirty = true;
                        cx.notify();
                    });
                }
                Err(e) => log::error!("Failed to list microphones: {e}"),
            },
        );
    }

    fn sync(&mut self, s: &AppSettings, window: &mut Window, cx: &mut Context<Self>) {
        sync_select(&self.log_level, &enum_str(&s.log_level), window, cx);
        sync_select(&self.sound_theme, &enum_str(&s.sound_theme), window, cx);
        sync_select(&self.clamshell, &Self::clamshell_value(s), window, cx);
        for (slider, _) in &self.sliders {
            slider.sync(s, window, cx);
        }
    }

    fn clamshell_value(s: &AppSettings) -> String {
        match s.clamshell_microphone.as_deref() {
            None | Some("default") | Some("") => "Default".to_string(),
            Some(name) => name.to_string(),
        }
    }

    fn button_row(
        &self,
        key: &str,
        id: &'static str,
        on_click: impl Fn(&mut App) + 'static,
        cx: &App,
    ) -> AnyElement {
        setting_row(
            t(&format!("settings.debug.{key}.title")),
            Some(t(&format!("settings.debug.{key}.description")).into()),
            Button::new(id)
                .small()
                .outline()
                .label(t(&format!("settings.debug.{key}.button")))
                .on_click(move |_, _, cx| on_click(cx)),
            cx,
        )
    }

    fn switch_row(
        id: &'static str,
        label: String,
        description: String,
        checked: bool,
        disabled: bool,
        on_change: impl Fn(bool, &mut App) + 'static,
        cx: &App,
    ) -> AnyElement {
        setting_row(
            label,
            Some(description.into()),
            Switch::new(id)
                .checked(checked)
                .disabled(disabled)
                .on_click(move |v, _, cx| on_change(*v, cx)),
            cx,
        )
    }
}

impl Render for DebugSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = AppState::settings(cx);

        // Option lists changed off-thread; set_items needs the window.
        if std::mem::take(&mut self.sound_items_dirty) {
            let items = Self::sound_options(self.custom_sounds);
            let current = SharedString::from(enum_str(&s.sound_theme));
            self.sound_theme.update(cx, |st, cx| {
                st.set_items(items, window, cx);
                st.set_selected_value(&current, window, cx);
            });
        }
        if std::mem::take(&mut self.mic_items_dirty) {
            let items: Vec<Opt> = self
                .microphones
                .iter()
                .map(|m| Opt::new(m.clone(), m.clone()))
                .collect();
            let current = SharedString::from(Self::clamshell_value(&s));
            self.clamshell.update(cx, |st, cx| {
                st.set_items(items, window, cx);
                st.set_selected_value(&current, window, cx);
            });
        }

        let mut rows: Vec<AnyElement> = Vec::new();

        rows.push(setting_row(
            t("settings.debug.logLevel.title"),
            Some(t("settings.debug.logLevel.description").into()),
            select(&self.log_level, "log-level"),
            cx,
        ));

        rows.push(self.button_row(
            "whatsNewPreview",
            "whats-new-preview",
            |_| {
                // TODO(whats-new): the release-notes modal is not ported yet;
                // its owner should listen for this event.
                emit_debug(debug_events::PREVIEW_WHATS_NEW, ());
            },
            cx,
        ));

        rows.push(setting_row(
            t("settings.debug.onboardingPreview.title"),
            Some(t("settings.debug.onboardingPreview.description").into()),
            select(&self.onboarding_preview, "onboarding-preview")
                .placeholder(t("settings.debug.onboardingPreview.choose")),
            cx,
        ));
        rows.push(self.button_row(
            "onboardingRun",
            "onboarding-run",
            |_| emit_debug(debug_events::RUN_ONBOARDING, ()),
            cx,
        ));
        rows.push(self.button_row(
            "modelMigration",
            "model-migration",
            |_| emit_debug(debug_events::RUN_MODEL_MIGRATION, ()),
            cx,
        ));

        let locked = self.update_checks_locked;
        rows.push(Self::switch_row(
            "update-checks",
            t("settings.debug.updateChecks.label"),
            if locked {
                t("settings.debug.updateChecks.lockedDescription")
            } else {
                t("settings.debug.updateChecks.description")
            },
            !locked && s.update_checks_enabled,
            locked,
            |v, cx| {
                AppState::apply(cx, move |app| {
                    crate::shortcut::change_update_checks_setting(app.clone(), v)
                })
            },
            cx,
        ));

        let entity = cx.entity().downgrade();
        rows.push(setting_row(
            t("settings.debug.soundTheme.label"),
            Some(t("settings.debug.soundTheme.description").into()),
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(select(&self.sound_theme, "sound-theme"))
                .child(
                    Button::new("sound-theme-preview")
                        .ghost()
                        .small()
                        .icon(IconName::Play)
                        .tooltip("Preview sound theme (plays start then stop)")
                        .on_click(move |_, _, cx| {
                            let _ = entity.update(cx, |v, cx| v.check_custom_sounds(cx));
                            crate::ui::spawn_backend_async(
                                cx,
                                |app| async move {
                                    crate::commands::audio::play_test_sound(
                                        app.clone(),
                                        "start".into(),
                                    )
                                    .await;
                                    crate::commands::audio::play_test_sound(app, "stop".into())
                                        .await;
                                },
                                |_, _| {},
                            );
                        }),
                ),
            cx,
        ));

        let defaults = default_settings();
        for (slider, reset) in &self.sliders {
            let reset = *reset;
            let d = defaults.clone();
            rows.push(slider.render(
                move |cx| {
                    let d = d.clone();
                    AppState::apply(cx, move |app| reset(app, &d))
                },
                cx,
            ));
            // React order: paste delays, reliable paste, hold threshold, ...
            if slider.id == "paste-delay-after" && cfg!(target_os = "macos") {
                rows.push(Self::switch_row(
                    "reliable-paste",
                    t("settings.debug.reliablePaste.title"),
                    t("settings.debug.reliablePaste.description"),
                    s.reliable_paste,
                    false,
                    |v, cx| {
                        AppState::apply(cx, move |app| {
                            crate::shortcut::change_reliable_paste_setting(app.clone(), v)
                        })
                    },
                    cx,
                ));
            }
        }

        rows.push(Self::switch_row(
            "always-on-mic",
            t("settings.debug.alwaysOnMicrophone.label"),
            t("settings.debug.alwaysOnMicrophone.description"),
            s.always_on_microphone,
            false,
            |v, cx| {
                crate::ui::spawn_backend_async(
                    cx,
                    move |app| crate::commands::audio::update_microphone_mode(app, v),
                    |res, cx| {
                        if let Err(e) = res {
                            log::error!("Failed to update microphone mode: {e}");
                        }
                        AppState::reload(cx);
                    },
                );
            },
            cx,
        ));

        if self.is_laptop {
            let empty = self.microphones.is_empty();
            let title = t("settings.debug.clamshellMicrophone.title");
            let entity = cx.entity().downgrade();
            rows.push(setting_row(
                title.clone(),
                Some(t("settings.debug.clamshellMicrophone.description").into()),
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        select(&self.clamshell, "clamshell-mic")
                            .placeholder(if empty {
                                t("common.loading")
                            } else {
                                t("settings.sound.microphone.placeholder")
                            })
                            .disabled(empty),
                    )
                    .child(
                        Button::new("clamshell-refresh")
                            .ghost()
                            .xsmall()
                            .icon(IconName::RefreshCw)
                            .on_click(move |_, _, cx| {
                                let _ = entity.update(cx, |v, cx| v.refresh_microphones(cx));
                            }),
                    )
                    .child(
                        Button::new("clamshell-reset")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Undo2)
                            .tooltip(crate::ui::i18n::t_with(
                                "common.resetSetting",
                                &[("setting", &title)],
                            ))
                            .on_click(|_, _, cx| {
                                AppState::apply(cx, |app| {
                                    crate::commands::audio::set_clamshell_microphone(
                                        app.clone(),
                                        "default".into(),
                                    )
                                })
                            }),
                    ),
                cx,
            ));
        }

        if cfg!(target_os = "macos") {
            rows.push(self.keyboard_diagnostic.clone().into_any_element());
        }

        rows.push(stacked_row(
            t("settings.debug.liveLogs.title"),
            Some(t("settings.debug.liveLogs.description").into()),
            self.live_logs.clone(),
            cx,
        ));

        div()
            .flex()
            .flex_col()
            .gap_6()
            .w_full()
            .child(settings_group(
                Some(t("settings.debug.title").into()),
                rows,
                cx,
            ))
            .child(div().h(px(1.)))
    }
}

/// React `debug/LogDirectory.tsx`, also shown in About.
pub fn log_directory_row(state: &DirState, cx: &App) -> AnyElement {
    stacked_row(
        t("settings.debug.logDirectory.title"),
        Some(t("settings.debug.logDirectory.description").into()),
        dir_content(
            "open-log-dir",
            state,
            |cx| {
                crate::ui::spawn_backend(
                    cx,
                    |app| crate::commands::open_log_dir(app.clone()),
                    |res, _| {
                        if let Err(e) = res {
                            log::error!("Failed to open log directory: {e}");
                        }
                    },
                )
            },
            cx,
        ),
        cx,
    )
}
