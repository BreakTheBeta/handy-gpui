//! Sound settings with their own state: device pickers (lists load off the
//! main thread, on first show and whenever a picker opens), the channel
//! picker, and the feedback volume slider.

use gpui::{div, prelude::*, px, Context, Entity, IntoElement, SharedString, Subscription, Window};
use gpui_component::{
    slider::{Slider, SliderEvent, SliderState, SliderValue},
    ActiveTheme as _,
};

use super::{dropdown, opt, reset_button, row, set, Opt};
use crate::commands::audio as audio_cmd;
use crate::ui::events::{EventHub, EventPayload};
use crate::ui::i18n::{t, t_with};
use crate::ui::state::AppState;

/// Input or output devices.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    Microphone,
    Output,
}

/// React `MicrophoneSelector` / `OutputDeviceSelector`: a device dropdown
/// with a reset button.
pub struct DeviceSelector {
    kind: DeviceKind,
    /// Device names, "Default" first. `None` until the first load.
    devices: Option<Vec<String>>,
    requested: bool,
    /// The output picker is greyed out while audio feedback is off.
    disabled: bool,
    _subscriptions: Vec<Subscription>,
}

impl DeviceSelector {
    pub fn new(kind: DeviceKind, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = AppState::global(cx);
        let hub = EventHub::global(cx);
        let subscriptions = vec![
            cx.observe(&state, |_, _, cx| cx.notify()),
            // The tray (or a device change) can switch the microphone.
            cx.subscribe(&hub, move |this, _, ev: &EventPayload, cx| {
                if this.kind == DeviceKind::Microphone
                    && &*ev.name == "settings-changed"
                    && ev.payload["setting"] == "selected_microphone"
                {
                    this.refresh(cx);
                }
            }),
        ];
        Self {
            kind,
            devices: None,
            requested: false,
            disabled: false,
            _subscriptions: subscriptions,
        }
    }

    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if self.disabled != disabled {
            self.disabled = disabled;
            cx.notify();
        }
    }

    /// Reload the device list (React `refreshAudioDevices`).
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.requested = true;
        let kind = self.kind;
        let this = cx.entity().downgrade();
        crate::ui::spawn_backend(
            cx,
            move |_| {
                super::block_on(async move {
                    match kind {
                        DeviceKind::Microphone => audio_cmd::get_available_microphones().await,
                        DeviceKind::Output => audio_cmd::get_available_output_devices().await,
                    }
                })
            },
            move |result, cx| {
                let mut names = vec!["Default".to_string()];
                match result {
                    Ok(devices) => names.extend(
                        devices
                            .into_iter()
                            .map(|d| d.name)
                            .filter(|n| n != "Default" && n != "default"),
                    ),
                    Err(e) => log::error!("Failed to load audio devices: {e}"),
                }
                let _ = this.update(cx, |this, cx| {
                    this.devices = Some(names);
                    cx.notify();
                });
            },
        );
    }

    fn keys(&self) -> (&'static str, &'static str, &'static str) {
        match self.kind {
            DeviceKind::Microphone => (
                "microphone",
                "settings.sound.microphone",
                "selected_microphone",
            ),
            DeviceKind::Output => (
                "output-device",
                "settings.sound.outputDevice",
                "selected_output_device",
            ),
        }
    }
}

/// Save a device choice through the backend setter React used.
fn select_device(kind: DeviceKind, name: &str, cx: &mut gpui::App) {
    let stored = if name == "Default" || name == "default" {
        None
    } else {
        Some(name.to_owned())
    };
    let backend_name = stored.clone().unwrap_or_else(|| "default".into());
    match kind {
        DeviceKind::Microphone => set(
            cx,
            {
                let stored = stored.clone();
                move |s| s.selected_microphone = stored
            },
            move |app| {
                super::block_on(audio_cmd::set_selected_microphone(
                    app.clone(),
                    backend_name,
                ))
            },
        ),
        DeviceKind::Output => set(
            cx,
            move |s| s.selected_output_device = stored,
            move |app| audio_cmd::set_selected_output_device(app.clone(), backend_name),
        ),
    }
}

impl Render for DeviceSelector {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Load on first show, not before: after onboarding, like React.
        if !self.requested {
            self.refresh(cx);
        }
        let settings = AppState::settings(cx);
        let (id, key, _) = self.keys();
        let kind = self.kind;
        let selected = match kind {
            DeviceKind::Microphone => settings.selected_microphone.clone(),
            DeviceKind::Output => settings.selected_output_device.clone(),
        }
        .filter(|n| n != "default")
        .unwrap_or_else(|| "Default".into());

        let devices = self.devices.clone().unwrap_or_default();
        let empty = devices.is_empty();
        let options: Vec<Opt> = devices.iter().map(|d| opt(d.clone(), d.clone())).collect();
        let placeholder = if empty {
            t(&format!("{key}.loading"))
        } else {
            t(&format!("{key}.placeholder"))
        };
        let title = t(&format!("{key}.title"));
        let this = cx.entity().downgrade();
        let disabled = self.disabled;

        row(id, title.clone(), t(&format!("{key}.description")))
            .disabled(disabled)
            .control(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        dropdown(
                            SharedString::from(format!("{id}-select")),
                            options,
                            Some(&selected),
                            move |value, _, cx| select_device(kind, value, cx),
                        )
                        .placeholder(placeholder)
                        .disabled(disabled || empty)
                        .on_open(move |_, cx| {
                            let _ = this.update(cx, |this, cx| this.refresh(cx));
                        }),
                    )
                    .child(reset_button(
                        SharedString::from(format!("{id}-reset")),
                        t_with("common.resetSetting", &[("setting", &title)]),
                        disabled,
                        move |_, cx| {
                            let defaults = super::defaults();
                            let name = match kind {
                                DeviceKind::Microphone => defaults.selected_microphone,
                                DeviceKind::Output => defaults.selected_output_device,
                            }
                            .unwrap_or_else(|| "Default".into());
                            select_device(kind, &name, cx);
                        },
                    )),
            )
    }
}

/// React `ChannelSelector`: which channel of a multi-channel microphone to
/// record, or their average. Hidden for single-channel devices.
pub struct ChannelSelector {
    channel_count: u16,
    /// The microphone the count was read for.
    counted_for: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl ChannelSelector {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = AppState::global(cx);
        Self {
            channel_count: 1,
            counted_for: None,
            _subscriptions: vec![cx.observe(&state, |_, _, cx| cx.notify())],
        }
    }

    fn count_channels(&mut self, microphone: String, cx: &mut Context<Self>) {
        self.counted_for = Some(microphone.clone());
        self.channel_count = 1;
        let this = cx.entity().downgrade();
        let device = microphone.clone();
        crate::ui::spawn_backend(
            cx,
            move |_| super::block_on(audio_cmd::get_microphone_channels(device)),
            move |result, cx| {
                let _ = this.update(cx, |this, cx| {
                    // Ignore a count for a microphone no longer selected.
                    if this.counted_for.as_deref() != Some(microphone.as_str()) {
                        return;
                    }
                    match result {
                        Ok(count) => this.channel_count = count,
                        Err(e) => log::error!("Failed to get microphone channel count: {e}"),
                    }
                    cx.notify();
                });
            },
        );
    }
}

impl Render for ChannelSelector {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = AppState::settings(cx);
        let microphone = settings
            .selected_microphone
            .clone()
            .filter(|m| m != "Default")
            .unwrap_or_else(|| "default".into());
        if self.counted_for.as_deref() != Some(microphone.as_str()) {
            self.count_channels(microphone, cx);
        }
        if self.channel_count <= 1 {
            return div().into_any_element();
        }
        let mut options = vec![opt("average", t("settings.sound.channel.average"))];
        options.extend((0..self.channel_count).map(|i| {
            opt(
                i.to_string(),
                t_with(
                    "settings.sound.channel.channel",
                    &[("n", &(i + 1).to_string())],
                ),
            )
        }));
        // An old selection may not exist on this device; the recorder averages
        // then, so show that.
        let current = match settings.selected_channel {
            Some(c) if c < self.channel_count => c.to_string(),
            _ => "average".into(),
        };
        row(
            "channel",
            t("settings.sound.channel.title"),
            t("settings.sound.channel.description"),
        )
        .control(dropdown(
            "channel-select",
            options,
            Some(&current),
            |value, _, cx| {
                let channel = value.parse::<u16>().ok();
                set(
                    cx,
                    move |s| s.selected_channel = channel,
                    move |app| {
                        super::block_on(audio_cmd::set_selected_channel(app.clone(), channel))
                    },
                );
            },
        ))
        .into_any_element()
    }
}

/// React `VolumeSlider`: audio feedback volume, 0–100%.
pub struct VolumeSlider {
    slider: Entity<SliderState>,
    value: f32,
    disabled: bool,
    _subscriptions: Vec<Subscription>,
}

impl VolumeSlider {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let value = AppState::settings(cx).audio_feedback_volume;
        let slider = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(1.0)
                .step(0.01)
                .default_value(value)
        });
        let state = AppState::global(cx);
        let subscriptions = vec![
            cx.subscribe(&slider, |this, _, ev: &SliderEvent, cx| match ev {
                SliderEvent::Change(SliderValue::Single(v)) => {
                    this.value = *v;
                    cx.notify();
                }
                SliderEvent::Release(SliderValue::Single(v)) => {
                    let v = *v;
                    this.value = v;
                    set(
                        cx,
                        move |s| s.audio_feedback_volume = v,
                        move |app| {
                            crate::shortcut::change_audio_feedback_volume_setting(app.clone(), v)
                        },
                    );
                }
                _ => {}
            }),
            // Follow changes made elsewhere.
            cx.observe_in(&state, window, |this, state, window, cx| {
                let v = state.read(cx).settings.audio_feedback_volume;
                if (v - this.value).abs() > f32::EPSILON {
                    this.value = v;
                    this.slider.update(cx, |s, cx| s.set_value(v, window, cx));
                }
                cx.notify();
            }),
        ];
        Self {
            slider,
            value,
            disabled: false,
            _subscriptions: subscriptions,
        }
    }

    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if self.disabled != disabled {
            self.disabled = disabled;
            cx.notify();
        }
    }
}

impl Render for VolumeSlider {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = t("settings.sound.volume.title");
        row(
            "volume",
            title.clone(),
            t("settings.sound.volume.description"),
        )
        .disabled(self.disabled)
        .control(
            div()
                .flex()
                .items_center()
                .gap_2()
                .w(px(220.))
                .child(
                    div().flex_1().min_w_0().child(
                        Slider::new(&self.slider)
                            .disabled(self.disabled)
                            .accessibility_label(title),
                    ),
                )
                .child(
                    div()
                        .w(px(48.))
                        .text_sm()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(cx.theme().foreground)
                        .text_right()
                        .child(format!("{}%", (self.value * 100.0).round() as i32)),
                ),
        )
    }
}
