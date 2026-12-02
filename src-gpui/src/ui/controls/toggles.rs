//! On/off settings (React `ToggleSwitch` controls). Each returns one row.

use gpui::{App, Window};
use gpui_component::{switch::Switch, Disableable as _};

use super::{row, set, set_notify, Row};
use crate::runtime::AppHandle;
use crate::settings::AppSettings;
use crate::shortcut as sc;
use crate::ui::i18n::t;

/// A row whose control is a switch (React `ToggleSwitch`).
pub fn toggle(
    id: &'static str,
    label: String,
    description: String,
    checked: bool,
    disabled: bool,
    on_change: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> Row {
    row(id, label.clone(), description)
        .disabled(disabled)
        .control(
            Switch::new(id)
                .checked(checked)
                .disabled(disabled)
                .accessibility_label(label)
                .on_click(move |checked, window, cx| on_change(*checked, window, cx)),
        )
}

/// A toggle whose backend setter is a plain `fn(AppHandle, bool)`.
fn simple(
    id: &'static str,
    label_key: &str,
    description_key: &str,
    checked: bool,
    local: fn(&mut AppSettings, bool),
    backend: fn(AppHandle, bool) -> Result<(), String>,
) -> Row {
    toggle(
        id,
        t(label_key),
        t(description_key),
        checked,
        false,
        move |on, _, cx| set(cx, |s| local(s, on), move |app| backend(app.clone(), on)),
    )
}

pub fn start_hidden(s: &AppSettings) -> Row {
    simple(
        "start-hidden",
        "settings.advanced.startHidden.label",
        "settings.advanced.startHidden.description",
        s.start_hidden,
        |s, v| s.start_hidden = v,
        sc::change_start_hidden_setting,
    )
}

pub fn autostart(s: &AppSettings) -> Row {
    simple(
        "autostart",
        "settings.advanced.autostart.label",
        "settings.advanced.autostart.description",
        s.autostart_enabled,
        |s, v| s.autostart_enabled = v,
        sc::change_autostart_setting,
    )
}

pub fn show_tray_icon(s: &AppSettings) -> Row {
    simple(
        "show-tray-icon",
        "settings.advanced.showTrayIcon.label",
        "settings.advanced.showTrayIcon.description",
        s.show_tray_icon,
        |s, v| s.show_tray_icon = v,
        sc::change_show_tray_icon_setting,
    )
}

pub fn experimental(s: &AppSettings) -> Row {
    simple(
        "experimental",
        "settings.advanced.experimentalToggle.label",
        "settings.advanced.experimentalToggle.description",
        s.experimental_enabled,
        |s, v| s.experimental_enabled = v,
        sc::change_experimental_enabled_setting,
    )
}

pub fn voice_activity_detection(s: &AppSettings) -> Row {
    simple(
        "vad-enabled",
        "settings.advanced.voiceActivityDetection.title",
        "settings.advanced.voiceActivityDetection.description",
        s.vad_enabled,
        |s, v| s.vad_enabled = v,
        sc::change_vad_enabled_setting,
    )
}

pub fn long_form_chunking(s: &AppSettings) -> Row {
    simple(
        "long-form-chunking",
        "settings.advanced.longFormChunking.title",
        "settings.advanced.longFormChunking.description",
        s.long_form_chunking,
        |s, v| s.long_form_chunking = v,
        sc::change_long_form_chunking_setting,
    )
}

pub fn filler_word_removal(s: &AppSettings) -> Row {
    simple(
        "filler-word-removal",
        "settings.advanced.fillerWordRemoval.title",
        "settings.advanced.fillerWordRemoval.description",
        s.filler_word_removal_enabled,
        |s, v| s.filler_word_removal_enabled = v,
        sc::change_filler_word_removal_enabled_setting,
    )
}

pub fn append_trailing_space(s: &AppSettings) -> Row {
    simple(
        "append-trailing-space",
        "settings.debug.appendTrailingSpace.label",
        "settings.debug.appendTrailingSpace.description",
        s.append_trailing_space,
        |s, v| s.append_trailing_space = v,
        sc::change_append_trailing_space_setting,
    )
}

pub fn mute_while_recording(s: &AppSettings) -> Row {
    simple(
        "mute-while-recording",
        "settings.debug.muteWhileRecording.label",
        "settings.debug.muteWhileRecording.description",
        s.mute_while_recording,
        |s, v| s.mute_while_recording = v,
        sc::change_mute_while_recording_setting,
    )
}

pub fn audio_feedback(s: &AppSettings) -> Row {
    simple(
        "audio-feedback",
        "settings.sound.audioFeedback.label",
        "settings.sound.audioFeedback.description",
        s.audio_feedback,
        |s, v| s.audio_feedback = v,
        sc::change_audio_feedback_setting,
    )
}

pub fn translate_to_english(s: &AppSettings) -> Row {
    simple(
        "translate-to-english",
        "settings.advanced.translateToEnglish.label",
        "settings.advanced.translateToEnglish.description",
        s.translate_to_english,
        |s, v| s.translate_to_english = v,
        sc::change_translate_to_english_setting,
    )
}

pub fn post_processing(s: &AppSettings) -> Row {
    simple(
        "post-processing",
        "settings.debug.postProcessingToggle.label",
        "settings.debug.postProcessingToggle.description",
        s.post_process_enabled,
        |s, v| s.post_process_enabled = v,
        sc::change_post_process_enabled_setting,
    )
}

pub fn lazy_stream_close(s: &AppSettings) -> Row {
    simple(
        "lazy-stream-close",
        "settings.advanced.lazyStreamClose.label",
        "settings.advanced.lazyStreamClose.description",
        s.lazy_stream_close,
        |s, v| s.lazy_stream_close = v,
        sc::change_lazy_stream_close_setting,
    )
}

pub fn show_whats_new_on_update(s: &AppSettings) -> Row {
    simple(
        "show-whats-new",
        "settings.about.whatsNewUpdates.label",
        "settings.about.whatsNewUpdates.description",
        s.show_whats_new_on_update,
        |s, v| s.show_whats_new_on_update = v,
        sc::change_show_whats_new_on_update_setting,
    )
}

/// Update checks; locked off when the system disables the updater
/// (`HANDY_DISABLE_UPDATER`, e.g. the Nix package).
pub fn update_checks(s: &AppSettings) -> Row {
    let locked = crate::commands::is_update_checks_locked();
    let description = if locked {
        t("settings.debug.updateChecks.lockedDescription")
    } else {
        t("settings.debug.updateChecks.description")
    };
    toggle(
        "update-checks",
        t("settings.debug.updateChecks.label"),
        description,
        !locked && s.update_checks_enabled,
        locked,
        |on, _, cx| {
            set(
                cx,
                |s| s.update_checks_enabled = on,
                move |app| sc::change_update_checks_setting(app.clone(), on),
            )
        },
    )
}

/// Keep the microphone open between recordings.
pub fn always_on_microphone(s: &AppSettings) -> Row {
    toggle(
        "always-on-microphone",
        t("settings.debug.alwaysOnMicrophone.label"),
        t("settings.debug.alwaysOnMicrophone.description"),
        s.always_on_microphone,
        false,
        |on, _, cx| {
            set(
                cx,
                |s| s.always_on_microphone = on,
                move |app| {
                    super::block_on(crate::commands::audio::update_microphone_mode(
                        app.clone(),
                        on,
                    ))
                },
            )
        },
    )
}

/// AirPods mode (macOS only). A refusal (e.g. mid-recording) rolls the
/// switch back and tells the user why.
pub fn airpods_mode(s: &AppSettings) -> Option<Row> {
    if !super::is_macos() {
        return None;
    }
    Some(toggle(
        "airpods-mode",
        t("settings.advanced.airpodsMode.label"),
        t("settings.advanced.airpodsMode.description"),
        s.airpods_mode,
        false,
        |on, window, cx| {
            set_notify(
                window.window_handle(),
                cx,
                |s| s.airpods_mode = on,
                move |app| {
                    super::block_on(crate::commands::audio::change_airpods_mode_setting(
                        app.clone(),
                        on,
                    ))
                },
            )
        },
    ))
}
