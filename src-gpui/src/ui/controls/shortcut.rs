//! A binding's shortcut; click to record a new one (React `ShortcutInput` +
//! `useShortcutCapture`). With handy-keys the backend reports the keys
//! (`handy-keys-event`) while recording; otherwise every binding is
//! suspended and this window's own key events are recorded. Clicking
//! elsewhere cancels; Escape is recorded like any key.

use gpui::{
    div, prelude::*, px, Context, FocusHandle, IntoElement, KeyDownEvent, KeyUpEvent, Modifiers,
    ModifiersChangedEvent, SharedString, Subscription, WeakEntity, Window,
};
use gpui_component::ActiveTheme as _;

use super::{notify, reset_button, row};
use crate::settings::KeyboardImplementation;
use crate::shortcut as sc;
use crate::ui::events::{EventHub, EventPayload};
use crate::ui::i18n::{t, t_with};
use crate::ui::state::AppState;

/// What a capture holds in the backend, released when it ends.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Held {
    HandyKeys,
    Bindings,
}

pub struct ShortcutInput {
    binding_id: SharedString,
    capturing: bool,
    /// The keys so far, as a hotkey string.
    partial: String,
    held: Option<Held>,
    /// Set once a combination is committed, so late events are ignored.
    stopped: bool,
    /// handy-keys: the last combination with a non-modifier key, and the
    /// last modifiers-only one.
    keyed: String,
    modifier_only: String,
    /// Window keys: what's held now, and everything pressed in order.
    pressed: Vec<String>,
    recorded: Vec<String>,
    modifiers: Modifiers,
    resetting: bool,
    /// The window capturing, for notices.
    window: Option<gpui::AnyWindowHandle>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl ShortcutInput {
    pub fn new(binding_id: &str, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = AppState::global(cx);
        let hub = EventHub::global(cx);
        let subscriptions = vec![
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.subscribe(&hub, |this, _, ev: &EventPayload, cx| {
                if &*ev.name == "handy-keys-event" {
                    this.on_handy_keys_event(&ev.payload, cx);
                }
            }),
        ];
        Self {
            binding_id: SharedString::from(binding_id.to_owned()),
            capturing: false,
            partial: String::new(),
            held: None,
            stopped: false,
            keyed: String::new(),
            modifier_only: String::new(),
            pressed: Vec::new(),
            recorded: Vec::new(),
            modifiers: Modifiers::default(),
            resetting: false,
            window: None,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.held.is_some() || self.capturing {
            return;
        }
        let handy_keys =
            AppState::settings(cx).keyboard_implementation == KeyboardImplementation::HandyKeys;
        self.reset_capture();
        let id = self.binding_id.to_string();
        let this = cx.entity().downgrade();
        let window_handle = window.window_handle();
        self.window = Some(window_handle);
        if handy_keys {
            // Refused while macOS Secure Input is on (no key events would arrive).
            crate::ui::spawn_backend(
                cx,
                move |app| sc::handy_keys::start_handy_keys_recording(app.clone(), id),
                move |result, cx| match result {
                    Ok(()) => {
                        let _ = this.update(cx, |this, cx| {
                            this.held = Some(Held::HandyKeys);
                            this.capturing = true;
                            cx.notify();
                        });
                    }
                    Err(e) if e.contains("secure-input-active") => {
                        notify(window_handle, t("secureInput.recorderBlocked"), cx)
                    }
                    Err(e) => notify(
                        window_handle,
                        t_with("settings.general.shortcut.errors.set", &[("error", &e)]),
                        cx,
                    ),
                },
            );
        } else {
            crate::ui::spawn_backend(cx, |app| sc::suspend_all_bindings(app.clone()), |_, _| {});
            self.held = Some(Held::Bindings);
            self.capturing = true;
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    fn reset_capture(&mut self) {
        self.partial.clear();
        self.stopped = false;
        self.keyed.clear();
        self.modifier_only.clear();
        self.pressed.clear();
        self.recorded.clear();
        self.modifiers = Modifiers::default();
    }

    /// End the capture and release what it held.
    fn finish(&mut self, cx: &mut Context<Self>) {
        self.capturing = false;
        self.reset_capture();
        if let Some(held) = self.held.take() {
            crate::ui::spawn_backend(
                cx,
                move |app| match held {
                    Held::HandyKeys => sc::handy_keys::stop_handy_keys_recording(app.clone()),
                    Held::Bindings => sc::resume_all_bindings(app.clone()),
                },
                |result, _| {
                    if let Err(e) = result {
                        log::error!("Failed to end shortcut capture: {e}");
                    }
                },
            );
        }
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.capturing {
            self.finish(cx);
        }
    }

    /// Save `binding`, then end the capture.
    fn commit(
        &mut self,
        binding: String,
        window: Option<gpui::AnyWindowHandle>,
        cx: &mut Context<Self>,
    ) {
        self.stopped = true;
        let id = self.binding_id.to_string();
        let held = self.held.take();
        self.capturing = false;
        self.reset_capture();
        self.stopped = true;
        // Optimistic, like the React store.
        AppState::global(cx).update(cx, |s, cx| {
            if let Some(b) = s.settings.bindings.get_mut(&id) {
                b.current_binding = binding.clone();
            }
            cx.notify();
        });
        crate::ui::spawn_backend(
            cx,
            move |app| {
                let result = sc::change_binding(app.clone(), id, binding).and_then(|r| {
                    let r = serde_json::to_value(r).unwrap_or_default();
                    if r["success"] == true {
                        Ok(())
                    } else {
                        Err(r["error"]
                            .as_str()
                            .unwrap_or("Failed to update binding")
                            .to_string())
                    }
                });
                let released = match held {
                    Some(Held::HandyKeys) => sc::handy_keys::stop_handy_keys_recording(app.clone()),
                    Some(Held::Bindings) => sc::resume_all_bindings(app.clone()),
                    None => Ok(()),
                };
                if let Err(e) = released {
                    log::error!("Failed to end shortcut capture: {e}");
                }
                result
            },
            move |result, cx| {
                if let Err(e) = result {
                    log::error!("Failed to change binding: {e}");
                    if let Some(window) = window {
                        notify(
                            window,
                            t_with("settings.general.shortcut.errors.set", &[("error", &e)]),
                            cx,
                        );
                    }
                }
                AppState::reload(cx);
            },
        );
        cx.notify();
    }

    /// handy-keys reports every key while recording.
    fn on_handy_keys_event(&mut self, payload: &serde_json::Value, cx: &mut Context<Self>) {
        if !self.capturing || self.held != Some(Held::HandyKeys) || self.stopped {
            return;
        }
        let hotkey = payload["hotkey_string"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let is_key_down = payload["is_key_down"].as_bool().unwrap_or(false);
        let has_key = payload["key"].as_str().is_some();
        let no_modifiers = payload["modifiers"].as_array().is_none_or(|m| m.is_empty());
        let window = self.window;
        if is_key_down && !hotkey.is_empty() {
            if has_key {
                self.keyed = hotkey.clone();
            } else {
                self.modifier_only = hotkey.clone();
            }
            self.partial = hotkey;
            cx.notify();
        } else if !is_key_down && has_key {
            // Commit the keyed combo, never bare modifiers (that overwrote bindings).
            let binding = if self.keyed.is_empty() {
                hotkey
            } else {
                self.keyed.clone()
            };
            if !binding.is_empty() {
                self.commit(binding, window, cx);
            }
        } else if !is_key_down
            && !has_key
            && no_modifiers
            && self.keyed.is_empty()
            && !self.modifier_only.is_empty()
        {
            let binding = self.modifier_only.clone();
            self.commit(binding, window, cx);
        }
    }

    fn modifier_names() -> [(ModifierGetter, &'static str); 4] {
        let alt = if cfg!(target_os = "macos") {
            "option"
        } else {
            "alt"
        };
        let meta = if cfg!(target_os = "macos") {
            "command"
        } else {
            "super"
        };
        [
            (|m| m.control, "ctrl"),
            (|m| m.alt, alt),
            (|m| m.shift, "shift"),
            (|m| m.platform, meta),
        ]
    }

    fn press(&mut self, key: String) {
        if !self.pressed.contains(&key) {
            self.pressed.push(key.clone());
        }
        if !self.recorded.contains(&key) {
            self.recorded.push(key);
        }
        self.partial = self.recorded.join("+");
    }

    fn release(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.pressed.retain(|k| k != key);
        if !self.pressed.is_empty() || self.recorded.is_empty() {
            cx.notify();
            return;
        }
        // Modifiers first, then the rest in the order pressed.
        let mut sorted = self.recorded.clone();
        sorted.sort_by_key(|k| !MODIFIERS.contains(&k.as_str()));
        self.commit(sorted.join("+"), Some(window.window_handle()), cx);
    }

    fn on_modifiers_changed(
        &mut self,
        ev: &ModifiersChangedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.capturing || self.held != Some(Held::Bindings) || self.stopped {
            return;
        }
        let before = self.modifiers;
        self.modifiers = ev.modifiers;
        for (get, name) in Self::modifier_names() {
            match (get(&before), get(&ev.modifiers)) {
                (false, true) => {
                    self.press(name.to_string());
                    cx.notify();
                }
                (true, false) => {
                    self.release(name, window, cx);
                    if self.stopped {
                        return;
                    }
                }
                _ => {}
            }
        }
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.capturing || self.held != Some(Held::Bindings) || self.stopped {
            return;
        }
        cx.stop_propagation();
        if ev.is_held {
            return;
        }
        self.press(key_name(&ev.keystroke.key));
        cx.notify();
    }

    fn on_key_up(&mut self, ev: &KeyUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.capturing || self.held != Some(Held::Bindings) || self.stopped {
            return;
        }
        cx.stop_propagation();
        self.release(&key_name(&ev.keystroke.key), window, cx);
    }

    fn reset(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.resetting = true;
        cx.notify();
        let id = self.binding_id.to_string();
        let this: WeakEntity<Self> = cx.entity().downgrade();
        crate::ui::spawn_backend(
            cx,
            move |app| sc::reset_binding(app.clone(), id).map(|_| ()),
            move |result, cx| {
                if let Err(e) = result {
                    log::error!("Failed to reset binding: {e}");
                }
                let _ = this.update(cx, |this, cx| {
                    this.resetting = false;
                    cx.notify();
                });
                AppState::reload(cx);
            },
        );
    }
}

type ModifierGetter = fn(&Modifiers) -> bool;

/// Keys that only modify another: a binding needs a key besides these.
const MODIFIERS: &[&str] = &[
    "ctrl", "control", "shift", "alt", "option", "meta", "command", "cmd", "super", "win",
    "windows", "fn",
];

/// GPUI's key name as the shortcut parsers spell it.
fn key_name(key: &str) -> String {
    match key {
        "escape" => "esc".into(),
        " " => "space".into(),
        other => other.to_lowercase(),
    }
}

/// "option_left+shift+space" → "Left Option + Shift + Space"
/// (React `formatKeyCombination`).
pub fn format_key_combination(combination: &str) -> String {
    combination
        .split('+')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|part| {
            if let Some(name) = part.strip_suffix("_left") {
                format!("Left {}", capitalize_key(name))
            } else if let Some(name) = part.strip_suffix("_right") {
                format!("Right {}", capitalize_key(name))
            } else {
                capitalize_key(part)
            }
        })
        .collect::<Vec<_>>()
        .join(" + ")
}

fn capitalize_key(key: &str) -> String {
    match key {
        "fn" => return "fn".into(),
        "capslock" => return "Caps Lock".into(),
        "numlock" => return "Num Lock".into(),
        "pageup" => return "Page Up".into(),
        "pagedown" => return "Page Down".into(),
        "printscreen" => return "Print Screen".into(),
        "scrolllock" => return "Scroll Lock".into(),
        _ => {}
    }
    if key.len() > 1 && key.starts_with('f') && key[1..].chars().all(|c| c.is_ascii_digit()) {
        return key.to_uppercase();
    }
    if key.chars().count() == 1 {
        return key.to_uppercase();
    }
    // Capitalize the first letter of each word.
    let mut out = String::with_capacity(key.len());
    let mut start = true;
    for c in key.chars() {
        if start && c.is_alphanumeric() {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
        start = !c.is_alphanumeric() && c != '_';
    }
    out
}

impl Render for ShortcutInput {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = AppState::settings(cx);
        let id = self.binding_id.to_string();
        let row_id = format!("shortcut-{id}");
        let theme = cx.theme().clone();

        if settings.bindings.is_empty() {
            return row(
                row_id,
                t("settings.general.shortcut.title"),
                t("settings.general.shortcut.description"),
            )
            .control(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(t("settings.general.shortcut.none")),
            )
            .into_any_element();
        }
        let Some(binding) = settings.bindings.get(&id) else {
            return row(
                row_id,
                t("settings.general.shortcut.title"),
                t("settings.general.shortcut.notFound"),
            )
            .control(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(t("settings.general.shortcut.none")),
            )
            .into_any_element();
        };

        let name_key = format!("settings.general.shortcut.bindings.{id}.name");
        let description_key = format!("settings.general.shortcut.bindings.{id}.description");
        let name = Some(t(&name_key))
            .filter(|n| n != &name_key)
            .unwrap_or_else(|| binding.name.clone());
        let description = Some(t(&description_key))
            .filter(|d| d != &description_key)
            .unwrap_or_else(|| binding.description.clone());

        let keys = if self.capturing {
            let label = if self.partial.is_empty() {
                t("settings.general.shortcut.pressKeys")
            } else {
                format_key_combination(&self.partial)
            };
            div()
                .id(SharedString::from(format!("shortcut-capture-{id}")))
                .track_focus(&self.focus)
                .px_2()
                .py_1()
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .border_1()
                .border_color(theme.primary)
                .bg(theme.primary.opacity(0.2))
                .rounded(px(6.))
                .on_modifiers_changed(cx.listener(Self::on_modifiers_changed))
                .capture_key_down(cx.listener(Self::on_key_down))
                .on_key_up(cx.listener(Self::on_key_up))
                .on_mouse_down_out(cx.listener(|this, _, _, cx| this.cancel(cx)))
                .child(label)
        } else {
            div()
                .id(SharedString::from(format!("shortcut-keys-{id}")))
                .px_2()
                .py_1()
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .bg(theme.secondary)
                .border_1()
                .border_color(theme.input)
                .rounded(px(6.))
                .cursor_pointer()
                .hover(|el| {
                    el.border_color(theme.primary)
                        .bg(theme.primary.opacity(0.1))
                })
                .on_click(cx.listener(|this, _, window, cx| this.start(window, cx)))
                .child(format_key_combination(&binding.current_binding))
        };

        row(row_id, name.clone(), description)
            .control(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(keys)
                    .child(reset_button(
                        SharedString::from(format!("shortcut-reset-{id}")),
                        t_with("common.resetSetting", &[("setting", &name)]),
                        self.resetting,
                        {
                            let this = cx.entity().downgrade();
                            move |window, cx| {
                                let _ = this.update(cx, |this, cx| this.reset(window, cx));
                            }
                        },
                    )),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::format_key_combination;

    #[test]
    fn formats_like_react() {
        assert_eq!(
            format_key_combination("option_left+shift+space"),
            "Left Option + Shift + Space"
        );
        assert_eq!(format_key_combination("ctrl+f13"), "Ctrl + F13");
        assert_eq!(
            format_key_combination("command+pageup"),
            "Command + Page Up"
        );
        assert_eq!(format_key_combination("fn"), "fn");
        assert_eq!(format_key_combination(""), "");
    }
}
