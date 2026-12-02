//! Settings chosen from a short list (React `Dropdown` controls).

use gpui::{div, prelude::*, App, Entity};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    input::{Input, InputState},
    Sizable as _,
};

use super::{de, dropdown, opt, row, ser, set, set_notify, Opt, Row};
use crate::settings::{
    self, AppSettings, AutoSubmitKey, ChineseScript, ModelUnloadTimeout, OverlayPosition,
    OverlayStyle, ShortcutActivation, Theme, TranscribeAcceleratorSetting, VadBackend,
};
use crate::shortcut as sc;
use crate::ui::i18n::{t, t_with};
use crate::ui::state::AppState;

/// How the transcribe shortcut starts and stops recording.
pub fn shortcut_activation(s: &AppSettings) -> Row {
    let options = vec![
        opt(
            "hold_or_toggle",
            t("settings.general.shortcutActivation.options.holdOrToggle"),
        ),
        opt(
            "push_to_talk",
            t("settings.general.shortcutActivation.options.pushToTalk"),
        ),
        opt(
            "toggle",
            t("settings.general.shortcutActivation.options.toggle"),
        ),
    ];
    let selected = ser(&s.shortcut_activation);
    row(
        "shortcut-activation",
        t("settings.general.shortcutActivation.title"),
        t("settings.general.shortcutActivation.description"),
    )
    .control(dropdown(
        "shortcut-activation-select",
        options,
        Some(&selected),
        |value, _, cx| {
            let Some(activation) = de::<ShortcutActivation>(value) else {
                return;
            };
            set(
                cx,
                |s| s.shortcut_activation = activation,
                move |app| sc::change_shortcut_activation_setting(app.clone(), activation),
            );
        },
    ))
}

/// Simplified / Traditional output for Chinese.
pub fn chinese_script(s: &AppSettings) -> Row {
    // The script's own name leads, so it reads the same in every language.
    let options = vec![
        opt(
            "simplified",
            format!(
                "简体 {}",
                t("settings.advanced.chineseScript.options.simplified")
            ),
        ),
        opt(
            "traditional_tw",
            format!(
                "繁體 {}",
                t("settings.advanced.chineseScript.options.traditionalTw")
            ),
        ),
        opt(
            "traditional_hk",
            format!(
                "繁體 {}",
                t("settings.advanced.chineseScript.options.traditionalHk")
            ),
        ),
        opt(
            "as_transcribed",
            t("settings.advanced.chineseScript.options.asTranscribed"),
        ),
    ];
    let selected = ser(&s.chinese_script);
    row(
        "chinese-script",
        t("settings.advanced.chineseScript.title"),
        t("settings.advanced.chineseScript.description"),
    )
    .control(dropdown(
        "chinese-script-select",
        options,
        Some(&selected),
        |value, _, cx| {
            let Some(script) = de::<ChineseScript>(value) else {
                return;
            };
            set(
                cx,
                |s| s.chinese_script = script,
                move |app| sc::change_chinese_script_setting(app.clone(), script),
            );
        },
    ))
}

/// Overlay style, and its position unless it's off.
pub fn show_overlay(s: &AppSettings) -> Vec<Row> {
    let style_options = vec![
        opt("none", t("settings.advanced.overlay.style.options.none")),
        opt(
            "minimal",
            t("settings.advanced.overlay.style.options.minimal"),
        ),
        opt("live", t("settings.advanced.overlay.style.options.live")),
    ];
    let style = ser(&s.overlay_style);
    let mut rows = vec![row(
        "overlay-style",
        t("settings.advanced.overlay.style.title"),
        t("settings.advanced.overlay.style.description"),
    )
    .control(dropdown(
        "overlay-style-select",
        style_options,
        Some(&style),
        |value, _, cx| {
            let Some(style) = de::<OverlayStyle>(value) else {
                return;
            };
            let value = value.to_owned();
            set(
                cx,
                |s| s.overlay_style = style,
                move |app| sc::change_overlay_style_setting(app.clone(), value),
            );
        },
    ))];
    if s.overlay_style != OverlayStyle::None {
        let position = if s.overlay_position == OverlayPosition::Top {
            "top"
        } else {
            "bottom"
        };
        let position_options = vec![
            opt(
                "bottom",
                t("settings.advanced.overlay.position.options.bottom"),
            ),
            opt("top", t("settings.advanced.overlay.position.options.top")),
        ];
        rows.push(
            row(
                "overlay-position",
                t("settings.advanced.overlay.position.title"),
                t("settings.advanced.overlay.position.description"),
            )
            .control(dropdown(
                "overlay-position-select",
                position_options,
                Some(position),
                |value, _, cx| {
                    let position = if value == "top" {
                        OverlayPosition::Top
                    } else {
                        OverlayPosition::Bottom
                    };
                    let value = value.to_owned();
                    set(
                        cx,
                        |s| s.overlay_position = position,
                        move |app| sc::change_overlay_position_setting(app.clone(), value),
                    );
                },
            )),
        );
    }
    rows
}

/// When an idle model is unloaded from memory.
pub fn model_unload_timeout(s: &AppSettings) -> Row {
    let mut options: Vec<Opt> = [
        "never",
        "immediately",
        "min2",
        "min5",
        "min10",
        "min15",
        "hour1",
    ]
    .iter()
    .map(|v| opt(*v, t(&format!("settings.advanced.modelUnload.options.{v}"))))
    .collect();
    if s.debug_mode {
        options.push(opt(
            "sec15",
            t("settings.advanced.modelUnload.options.sec15"),
        ));
    }
    let selected = ser(&s.model_unload_timeout);
    row(
        "model-unload",
        t("settings.advanced.modelUnload.title"),
        t("settings.advanced.modelUnload.description"),
    )
    .control(dropdown(
        "model-unload-select",
        options,
        Some(&selected),
        |value, _, cx| {
            let Some(timeout) = de::<ModelUnloadTimeout>(value) else {
                return;
            };
            set(
                cx,
                |s| s.model_unload_timeout = timeout,
                move |app| {
                    crate::commands::transcription::set_model_unload_timeout(app.clone(), timeout);
                    Ok(())
                },
            );
        },
    ))
}

/// How the transcription reaches the focused app; on Linux an external
/// script path appears under it when that method is chosen.
pub fn paste_method(s: &AppSettings, script_input: &Entity<InputState>) -> Row {
    let selected = ser(&s.paste_method);
    let modifier = if super::is_macos() { "Cmd" } else { "Ctrl" };
    let mut options = vec![opt(
        "ctrl_v",
        t_with(
            "settings.advanced.pasteMethod.options.clipboard",
            &[("modifier", modifier)],
        ),
    )];
    // Direct input is not offered on macOS, but an existing selection stays
    // visible so the UI shows the saved setting.
    if !super::is_macos() || selected == "direct" {
        options.push(
            opt("direct", t("settings.advanced.pasteMethod.options.direct"))
                .disabled(super::is_macos()),
        );
    }
    options.push(opt("none", t("settings.advanced.pasteMethod.options.none")));
    if !super::is_macos() {
        options.push(opt(
            "ctrl_shift_v",
            t("settings.advanced.pasteMethod.options.clipboardCtrlShiftV"),
        ));
        options.push(opt(
            "shift_insert",
            t("settings.advanced.pasteMethod.options.clipboardShiftInsert"),
        ));
    }
    if super::is_linux() {
        options.push(opt(
            "external_script",
            t("settings.advanced.pasteMethod.options.externalScript"),
        ));
    }
    let external = selected == "external_script";
    row(
        "paste-method",
        t("settings.advanced.pasteMethod.title"),
        t("settings.advanced.pasteMethod.description"),
    )
    .control(
        div()
            .flex()
            .flex_col()
            .items_end()
            .gap_2()
            .child(dropdown(
                "paste-method-select",
                options,
                Some(&selected),
                |value, _, cx| {
                    let Some(method) = de::<settings::PasteMethod>(value) else {
                        return;
                    };
                    let value = value.to_owned();
                    set(
                        cx,
                        |s| s.paste_method = method,
                        move |app| sc::change_paste_method_setting(app.clone(), value),
                    );
                },
            ))
            .when(external, |el| {
                el.child(
                    div()
                        .w(gpui::px(220.))
                        .child(Input::new(script_input).small()),
                )
            }),
    )
}

/// Save the external script path typed into `input` (React saves on change).
pub fn save_external_script_path(value: String, cx: &mut App) {
    let path = (!value.is_empty()).then_some(value);
    if AppState::settings(cx).external_script_path == path {
        return;
    }
    set(
        cx,
        {
            let path = path.clone();
            |s| s.external_script_path = path
        },
        move |app| sc::change_external_script_path_setting(app.clone(), path),
    );
}

/// Linux typing tool for direct input; shown only with that paste method.
/// `tools` is the backend's list (`None` while loading).
pub fn typing_tool(s: &AppSettings, tools: Option<&[String]>) -> Option<Row> {
    if !super::is_linux() || s.paste_method != settings::PasteMethod::Direct {
        return None;
    }
    let auto = ["auto".to_string()];
    let options = tools
        .unwrap_or(&auto)
        .iter()
        .map(|tool| {
            if tool == "auto" {
                opt("auto", t("settings.advanced.typingTool.options.auto"))
            } else {
                opt(tool.clone(), tool.clone())
            }
        })
        .collect();
    let selected = ser(&s.typing_tool);
    Some(
        row(
            "typing-tool",
            t("settings.advanced.typingTool.title"),
            t("settings.advanced.typingTool.description"),
        )
        .control(dropdown(
            "typing-tool-select",
            options,
            Some(&selected),
            |value, _, cx| {
                let Some(tool) = de::<settings::TypingTool>(value) else {
                    return;
                };
                let value = value.to_owned();
                set(
                    cx,
                    |s| s.typing_tool = tool,
                    move |app| sc::change_typing_tool_setting(app.clone(), value),
                );
            },
        )),
    )
}

/// Whether the transcription is left on the clipboard.
pub fn clipboard_handling(s: &AppSettings) -> Row {
    let options = vec![
        opt(
            "dont_modify",
            t("settings.advanced.clipboardHandling.options.dontModify"),
        ),
        opt(
            "copy_to_clipboard",
            t("settings.advanced.clipboardHandling.options.copyToClipboard"),
        ),
    ];
    let selected = ser(&s.clipboard_handling);
    row(
        "clipboard-handling",
        t("settings.advanced.clipboardHandling.title"),
        t("settings.advanced.clipboardHandling.description"),
    )
    .control(dropdown(
        "clipboard-handling-select",
        options,
        Some(&selected),
        |value, _, cx| {
            let Some(handling) = de::<settings::ClipboardHandling>(value) else {
                return;
            };
            let value = value.to_owned();
            set(
                cx,
                |s| s.clipboard_handling = handling,
                move |app| sc::change_clipboard_handling_setting(app.clone(), value),
            );
        },
    ))
}

/// Press a submit key after pasting: off, or which key.
pub fn auto_submit(s: &AppSettings) -> Row {
    let meta_label = if super::is_macos() {
        t("settings.advanced.autoSubmit.options.cmdEnter")
    } else {
        t("settings.advanced.autoSubmit.options.superEnter")
    };
    let options = vec![
        opt("off", t("settings.advanced.autoSubmit.options.off")),
        opt("enter", t("settings.advanced.autoSubmit.options.enter")),
        opt(
            "ctrl_enter",
            t("settings.advanced.autoSubmit.options.ctrlEnter"),
        ),
        opt("cmd_enter", meta_label),
    ];
    let selected = if s.auto_submit {
        ser(&s.auto_submit_key)
    } else {
        "off".to_string()
    };
    let enabled = s.auto_submit;
    row(
        "auto-submit",
        t("settings.advanced.autoSubmit.title"),
        t("settings.advanced.autoSubmit.description"),
    )
    .control(dropdown(
        "auto-submit-select",
        options,
        Some(&selected),
        move |value, _, cx| {
            if value == "off" {
                set(
                    cx,
                    |s| s.auto_submit = false,
                    |app| sc::change_auto_submit_setting(app.clone(), false),
                );
                return;
            }
            let Some(key) = de::<AutoSubmitKey>(value) else {
                return;
            };
            let value = value.to_owned();
            set(
                cx,
                |s| {
                    s.auto_submit_key = key;
                    s.auto_submit = true;
                },
                move |app| {
                    sc::change_auto_submit_key_setting(app.clone(), value)?;
                    if !enabled {
                        sc::change_auto_submit_setting(app.clone(), true)?;
                    }
                    Ok(())
                },
            );
        },
    ))
}

/// How long recordings' audio is kept.
pub fn recording_retention(s: &AppSettings) -> Row {
    let limit = s.history_limit.to_string();
    let options = vec![
        opt("never", t("settings.debug.recordingRetention.never")),
        opt(
            "preserve_limit",
            t_with(
                "settings.debug.recordingRetention.preserveLimit",
                &[("count", &limit)],
            ),
        ),
        opt("days3", t("settings.debug.recordingRetention.days3")),
        opt("weeks2", t("settings.debug.recordingRetention.weeks2")),
        opt("months3", t("settings.debug.recordingRetention.months3")),
    ];
    let selected = ser(&s.recording_retention_period);
    row(
        "recording-retention",
        t("settings.debug.recordingRetention.title"),
        t("settings.debug.recordingRetention.description"),
    )
    .control(
        dropdown(
            "recording-retention-select",
            options,
            Some(&selected),
            |value, _, cx| {
                let Some(period) = de::<settings::RecordingRetentionPeriod>(value) else {
                    return;
                };
                let value = value.to_owned();
                set(
                    cx,
                    |s| s.recording_retention_period = period,
                    move |app| {
                        let history =
                            app.state::<std::sync::Arc<crate::managers::history::HistoryManager>>();
                        super::block_on(
                            crate::commands::history::update_recording_retention_period(
                                app.clone(),
                                history,
                                value,
                            ),
                        )
                    },
                );
            },
        )
        .placeholder(t("settings.debug.recordingRetention.placeholder")),
    )
}

/// Silero or Earshot voice activity detection. A refusal (mid-recording)
/// rolls back and tells the user why.
pub fn vad_backend(s: &AppSettings) -> Row {
    let options = vec![
        opt("silero", t("settings.advanced.vadBackend.options.silero")),
        opt("earshot", t("settings.advanced.vadBackend.options.earshot")),
    ];
    let selected = ser(&s.vad_backend);
    row(
        "vad-backend",
        t("settings.advanced.vadBackend.title"),
        t("settings.advanced.vadBackend.description"),
    )
    .control(dropdown(
        "vad-backend-select",
        options,
        Some(&selected),
        |value, window, cx| {
            let Some(backend) = de::<VadBackend>(value) else {
                return;
            };
            set_notify(
                window.window_handle(),
                cx,
                |s| s.vad_backend = backend,
                move |app| super::block_on(sc::change_vad_backend_setting(app.clone(), backend)),
            );
        },
    ))
}

/// Which global-shortcut backend is used (React's debug
/// `KeyboardImplementationSelector`, shown under Advanced → Experimental).
pub fn keyboard_implementation(s: &AppSettings) -> Row {
    let mut options = vec![
        opt("tauri", "Tauri Global Shortcut"),
        opt("handy_keys", "Handy Keys"),
    ];
    // Linux only: for Wayland, where the compositor owns keybindings and
    // triggers Handy via `handy --toggle-transcription`.
    if super::is_linux() {
        options.push(opt("none", "None"));
    }
    let current = ser(&s.keyboard_implementation);
    let current_for_select = current.clone();
    row(
        "keyboard-implementation",
        t("settings.debug.keyboardImplementation.title"),
        t("settings.debug.keyboardImplementation.description"),
    )
    .control(dropdown(
        "keyboard-implementation-select",
        options,
        Some(&current),
        move |value, window, cx| {
            if value == current_for_select {
                return;
            }
            let window = window.window_handle();
            let value = value.to_owned();
            crate::ui::spawn_backend(
                cx,
                move |app| sc::change_keyboard_implementation_setting(app.clone(), value),
                move |result, cx| {
                    match result {
                        Ok(result) if !result.reset_bindings.is_empty() => super::notify(
                            window,
                            t("settings.debug.keyboardImplementation.bindingsReset"),
                            cx,
                        ),
                        Ok(_) => {}
                        Err(e) => {
                            log::error!("Failed to update keyboard implementation: {e}");
                            super::notify(window, e, cx);
                        }
                    }
                    AppState::reload(cx);
                },
            );
        },
    ))
}

/// Light, dark, or follow the system. Applied at once, then saved.
pub fn theme(s: &AppSettings) -> Row {
    let options = ["system", "light", "dark"]
        .iter()
        .map(|v| opt(*v, t(&format!("theme.options.{v}"))))
        .collect();
    let selected = ser(&s.theme);
    row("theme", t("theme.title"), t("theme.description")).control(dropdown(
        "theme-select",
        options,
        Some(&selected),
        |value, _, cx| {
            let Some(theme) = de::<Theme>(value) else {
                return;
            };
            // The backend applies it only where native chrome needs it
            // (macOS/Windows); apply it here so Linux follows too.
            crate::ui::theme::apply(cx, theme);
            let value = value.to_owned();
            set(
                cx,
                |s| s.theme = theme,
                move |app| sc::change_theme_setting(app.clone(), value),
            );
        },
    ))
}

/// UI languages with their own and English names, in the React order.
const UI_LANGUAGES: &[(&str, &str, &str)] = &[
    ("en", "English", "English"),
    ("zh", "Simplified Chinese", "简体中文"),
    ("zh-TW", "Traditional Chinese", "繁體中文"),
    ("es", "Spanish", "Español"),
    ("fr", "French", "Français"),
    ("de", "German", "Deutsch"),
    ("ja", "Japanese", "日本語"),
    ("ko", "Korean", "한국어"),
    ("vi", "Vietnamese", "Tiếng Việt"),
    ("pl", "Polish", "Polski"),
    ("it", "Italian", "Italiano"),
    ("ru", "Russian", "Русский"),
    ("uk", "Ukrainian", "Українська"),
    ("pt", "Portuguese", "Português"),
    ("cs", "Czech", "Čeština"),
    ("tr", "Turkish", "Türkçe"),
    ("ar", "Arabic", "العربية"),
    ("he", "Hebrew", "עברית"),
    ("sv", "Swedish", "Svenska"),
    ("bg", "Bulgarian", "Български"),
    ("nl", "Dutch", "Nederlands"),
    ("ne", "Nepali", "नेपाली"),
    ("hi", "Hindi", "हिन्दी"),
    ("da", "Danish", "Dansk"),
    ("ca", "Catalan", "Català"),
    ("id", "Indonesian", "Bahasa Indonesia"),
    ("th", "Thai", "ไทย"),
    ("hu", "Hungarian", "Magyar"),
    ("hy", "Armenian", "Հայերեն"),
];

/// The app's own language. Switches at once and re-renders every window.
pub fn app_language(s: &AppSettings) -> Row {
    let shipped = crate::ui::i18n::available();
    let mut options: Vec<Opt> = UI_LANGUAGES
        .iter()
        .filter(|(code, _, _)| shipped.contains(code))
        .map(|(code, name, native)| opt(*code, format!("{native} ({name})")))
        .collect();
    // Shipped locales without metadata go last, alphabetically (as in React).
    let mut extra: Vec<&str> = shipped
        .iter()
        .copied()
        .filter(|c| !UI_LANGUAGES.iter().any(|(code, _, _)| code == c))
        .collect();
    extra.sort();
    options.extend(extra.into_iter().map(|c| opt(c, c)));
    let current = crate::ui::i18n::resolve(&s.app_language);
    row(
        "app-language",
        t("appLanguage.title"),
        t("appLanguage.description"),
    )
    .control(dropdown(
        "app-language-select",
        options,
        Some(current),
        |value, _, cx| {
            let value = value.to_owned();
            crate::ui::i18n::set_locale(&value);
            cx.refresh_windows();
            set(
                cx,
                {
                    let value = value.clone();
                    |s| s.app_language = value
                },
                move |app| sc::change_app_language_setting(app.clone(), value),
            );
        },
    ))
}

/// Start/stop sound theme with a preview button (React `SoundPicker`).
pub fn sound_picker(s: &AppSettings, label: String, description: String, cx: &App) -> Row {
    let custom = serde_json::to_value(crate::commands::audio::check_custom_sounds(
        AppState::global(cx).read(cx).app.clone(),
    ))
    .unwrap_or_default();
    let mut options = vec![opt("marimba", "Marimba"), opt("pop", "Pop")];
    if custom["start"] == true && custom["stop"] == true {
        options.push(opt("custom", "Custom"));
    }
    let selected = ser(&s.sound_theme);
    row("sound-theme", label, description).control(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(dropdown(
                "sound-theme-select",
                options,
                Some(&selected),
                |value, _, cx| {
                    let Some(theme) = de::<settings::SoundTheme>(value) else {
                        return;
                    };
                    let value = value.to_owned();
                    set(
                        cx,
                        |s| s.sound_theme = theme,
                        move |app| sc::change_sound_theme_setting(app.clone(), value),
                    );
                },
            ))
            .child(
                Button::new("sound-theme-preview")
                    .icon(gpui_component::Icon::new(gpui_kit_assets::IconName::Play))
                    .ghost()
                    .small()
                    .tooltip("Preview sound theme (plays start then stop)")
                    .on_click(|_, _, cx| {
                        crate::ui::spawn_backend(
                            cx,
                            |app| {
                                super::block_on(async {
                                    crate::commands::audio::play_test_sound(
                                        app.clone(),
                                        "start".into(),
                                    )
                                    .await;
                                    crate::commands::audio::play_test_sound(
                                        app.clone(),
                                        "stop".into(),
                                    )
                                    .await;
                                })
                            },
                            |_, _| {},
                        );
                    }),
            ),
    )
}

// ───────────────────────── acceleration ─────────────────────────

/// transcribe.cpp dropdown values: `auto`, `cpu`, or `gpu:<device id>`.
fn encode_accelerator(accelerator: TranscribeAcceleratorSetting, device: Option<&str>) -> String {
    match (accelerator, device) {
        (TranscribeAcceleratorSetting::Cpu, _) => "cpu".into(),
        (TranscribeAcceleratorSetting::Gpu, Some(d)) => format!("gpu:{d}"),
        _ => "auto".into(),
    }
}

fn decode_accelerator(value: &str) -> (TranscribeAcceleratorSetting, Option<String>) {
    if value == "cpu" {
        (TranscribeAcceleratorSetting::Cpu, None)
    } else if let Some(device) = value.strip_prefix("gpu:") {
        (TranscribeAcceleratorSetting::Gpu, Some(device.to_owned()))
    } else {
        (TranscribeAcceleratorSetting::Auto, None)
    }
}

/// The accelerator options from the backend's
/// `get_available_accelerators` (`None` while it loads).
pub fn accelerator_options(
    available: &crate::managers::transcription::AvailableAccelerators,
) -> Vec<Opt> {
    let mut options = Vec::new();
    if available.transcribe.iter().any(|a| a == "auto") {
        options.push(opt(
            "auto",
            t("settings.advanced.acceleration.gpuDevice.auto"),
        ));
    }
    if available.transcribe.iter().any(|a| a == "gpu") {
        for device in &available.gpu_devices {
            let vram = if device.total_vram_mb >= 1024 {
                format!("{:.1} GB", device.total_vram_mb as f64 / 1024.0)
            } else {
                format!("{} MB", device.total_vram_mb)
            };
            options.push(opt(
                format!("gpu:{}", device.id),
                format!("{} ({vram})", device.name),
            ));
        }
    }
    if available.transcribe.iter().any(|a| a == "cpu") {
        options.push(opt("cpu", "CPU"));
    }
    options
}

/// CPU, GPU (which device) or automatic, for transcribe.cpp.
pub fn acceleration(s: &AppSettings, options: Vec<Opt>) -> Row {
    let current = encode_accelerator(s.transcribe_accelerator, s.transcribe_gpu_device.as_deref());
    let shown = if options.iter().any(|o| o.value.as_ref() == current) {
        Some(current)
    } else {
        options.first().map(|o| o.value.to_string())
    };
    row(
        "acceleration",
        t("settings.advanced.acceleration.transcribe.title"),
        t("settings.advanced.acceleration.transcribe.description"),
    )
    .control(dropdown(
        "acceleration-select",
        options,
        shown.as_deref(),
        |value, _, cx| {
            let (accelerator, device) = decode_accelerator(value);
            set(
                cx,
                {
                    let device = device.clone();
                    move |s| {
                        s.transcribe_accelerator = accelerator;
                        s.transcribe_gpu_device = device;
                    }
                },
                move |app| {
                    // Save the device first so `gpu + null` isn't normalized to Auto.
                    sc::change_transcribe_gpu_device(app.clone(), device)?;
                    sc::change_transcribe_accelerator_setting(app.clone(), accelerator)
                },
            );
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accelerator_values_round_trip() {
        for (accelerator, device, value) in [
            (TranscribeAcceleratorSetting::Auto, None, "auto"),
            (TranscribeAcceleratorSetting::Cpu, None, "cpu"),
            (
                TranscribeAcceleratorSetting::Gpu,
                Some("metal:0"),
                "gpu:metal:0",
            ),
            // gpu without a device reads as auto, as in React.
            (TranscribeAcceleratorSetting::Gpu, None, "auto"),
        ] {
            assert_eq!(encode_accelerator(accelerator, device), value);
        }
        assert_eq!(
            decode_accelerator("gpu:metal:0"),
            (TranscribeAcceleratorSetting::Gpu, Some("metal:0".into()))
        );
        assert_eq!(
            decode_accelerator("cpu"),
            (TranscribeAcceleratorSetting::Cpu, None)
        );
        assert_eq!(
            decode_accelerator("auto"),
            (TranscribeAcceleratorSetting::Auto, None)
        );
    }

    #[test]
    fn enum_wire_names() {
        assert_eq!(ser(&ShortcutActivation::PushToTalk), "push_to_talk");
        assert_eq!(
            de::<ChineseScript>("traditional_hk"),
            Some(ChineseScript::TraditionalHk)
        );
        assert_eq!(ser(&ModelUnloadTimeout::Min15), "min15");
    }
}
