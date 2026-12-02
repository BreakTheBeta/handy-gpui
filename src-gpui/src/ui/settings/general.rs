//! General settings (React `components/settings/general/GeneralSettings.tsx`):
//! shortcuts, languages, the current model's settings, and sound.

use gpui::{div, prelude::*, AnyElement, Context, Entity, IntoElement, Subscription, Window};

use crate::ui::controls::{
    audio::{ChannelSelector, DeviceKind, DeviceSelector, VolumeSlider},
    languages::{is_chinese, ModelSettingsCard, PreferredLanguages},
    misc,
    shortcut::ShortcutInput,
    toggles,
};
use crate::ui::events::{EventHub, EventPayload};
use crate::ui::i18n::t;
use crate::ui::state::AppState;
use crate::ui::widgets::settings_group;

pub struct GeneralSettings {
    transcribe: Entity<ShortcutInput>,
    cancel: Entity<ShortcutInput>,
    preferred: Entity<PreferredLanguages>,
    model_card: Entity<ModelSettingsCard>,
    microphone: Entity<DeviceSelector>,
    channel: Entity<ChannelSelector>,
    output: Entity<DeviceSelector>,
    volume: Entity<VolumeSlider>,
    _subscriptions: Vec<Subscription>,
}

impl GeneralSettings {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = AppState::global(cx);
        let hub = EventHub::global(cx);
        let subscriptions = vec![
            cx.observe(&state, |this, _, cx| {
                this.sync_feedback_controls(cx);
                cx.notify();
            }),
            // The backend is the source of truth: re-read settings when it
            // changes them (tray, model switch resetting the language, ...),
            // as the React settings store does.
            cx.subscribe(&hub, |_, _, ev: &EventPayload, cx| {
                if matches!(&*ev.name, "settings-changed" | "model-state-changed") {
                    AppState::reload(cx);
                }
            }),
        ];
        let this = Self {
            transcribe: cx.new(|cx| ShortcutInput::new("transcribe", window, cx)),
            cancel: cx.new(|cx| ShortcutInput::new("cancel", window, cx)),
            preferred: cx.new(|cx| PreferredLanguages::new(window, cx)),
            model_card: cx.new(|cx| ModelSettingsCard::new(window, cx)),
            microphone: cx.new(|cx| DeviceSelector::new(DeviceKind::Microphone, window, cx)),
            channel: cx.new(|cx| ChannelSelector::new(window, cx)),
            output: cx.new(|cx| DeviceSelector::new(DeviceKind::Output, window, cx)),
            volume: cx.new(|cx| VolumeSlider::new(window, cx)),
            _subscriptions: subscriptions,
        };
        this.sync_feedback_controls(cx);
        this
    }

    /// The output device and volume are greyed out while audio feedback is off.
    fn sync_feedback_controls(&self, cx: &mut Context<Self>) {
        let disabled = !AppState::settings(cx).audio_feedback;
        self.output.update(cx, |o, cx| o.set_disabled(disabled, cx));
        self.volume.update(cx, |v, cx| v.set_disabled(disabled, cx));
    }
}

impl Render for GeneralSettings {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = AppState::settings(cx);

        let mut shortcuts: Vec<AnyElement> = vec![
            self.transcribe.clone().into_any_element(),
            misc::shortcut_activation(&s).into_any_element(),
        ];
        // The cancel shortcut stays hidden on Linux: dynamic shortcuts are unstable there.
        if !cfg!(target_os = "linux") {
            shortcuts.push(self.cancel.clone().into_any_element());
        }

        // Chinese script only for Chinese speakers, or anyone who already picked one.
        let speaks_chinese = s.spoken_languages.iter().any(|l| is_chinese(l))
            || s.chinese_script != crate::settings::ChineseScript::AsTranscribed;
        let mut languages: Vec<AnyElement> = vec![self.preferred.clone().into_any_element()];
        if speaks_chinese {
            languages.push(misc::chinese_script(&s).into_any_element());
        }

        let sound: Vec<AnyElement> = vec![
            self.microphone.clone().into_any_element(),
            self.channel.clone().into_any_element(),
            toggles::mute_while_recording(&s).into_any_element(),
            toggles::audio_feedback(&s).into_any_element(),
            self.output.clone().into_any_element(),
            self.volume.clone().into_any_element(),
        ];

        div()
            .flex()
            .flex_col()
            .gap_6()
            .w_full()
            .child(settings_group(
                Some(t("settings.general.title").into()),
                shortcuts,
                cx,
            ))
            .child(settings_group(
                Some(t("settings.languages.title").into()),
                languages,
                cx,
            ))
            .child(self.model_card.clone())
            .child(settings_group(
                Some(t("settings.sound.title").into()),
                sound,
                cx,
            ))
    }
}
