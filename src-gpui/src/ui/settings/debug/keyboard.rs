//! React `debug/KeyboardDiagnostic.tsx` and
//! `debug/KeyboardImplementationSelector.tsx`.

use gpui::{div, prelude::*, Context, IntoElement, Subscription, Window};
use gpui_component::button::Button;
use gpui_component::{ActiveTheme as _, Disableable as _, Sizable as _};

use super::controls::{self, new_select, select, sync_select, Opt, SelectEntity};
use crate::secure_input::KeyboardDiagnosticReport;
use crate::settings::KeyboardImplementation;
use crate::ui::i18n::{t, t_with};
use crate::ui::state::AppState;

// MARK: KeyboardDiagnostic

/// Count-only keyboard capture test (macOS). Tallies how many key-down /
/// key-up / modifier / mouse events reach Handy, never which keys.
pub struct KeyboardDiagnostic {
    running: bool,
    report: Option<KeyboardDiagnosticReport>,
    error: Option<String>,
}

impl KeyboardDiagnostic {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self {
            running: false,
            report: None,
            error: None,
        }
    }

    fn run(&mut self, cx: &mut Context<Self>) {
        self.running = true;
        self.report = None;
        self.error = None;
        cx.notify();
        let this = cx.entity().downgrade();
        crate::ui::spawn_backend_async(
            cx,
            |_| crate::secure_input::run_keyboard_diagnostic(Some(10)),
            move |res, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.running = false;
                    match res {
                        Ok(r) => this.report = Some(r),
                        Err(e) => this.error = Some(e),
                    }
                    cx.notify();
                });
            },
        );
    }
}

pub fn verdict(r: &KeyboardDiagnosticReport) -> String {
    let key = if r.secure_input_enabled && r.key_down == 0 {
        "verdictBlocked"
    } else if !r.secure_input_enabled && r.key_down == 0 && r.flags_changed > 0 {
        "verdictSuspicious"
    } else if r.key_down == 0 && r.flags_changed == 0 && r.mouse == 0 {
        "verdictNoEvents"
    } else {
        "verdictOk"
    };
    t(&format!("settings.debug.keyboardDiagnostic.{key}"))
}

fn secure_input_line(r: &KeyboardDiagnosticReport) -> String {
    let p = "settings.debug.keyboardDiagnostic";
    if !r.secure_input_enabled {
        return t(&format!("{p}.disabled"));
    }
    let holder = match &r.culprit_name {
        Some(name) => {
            let pid = r.culprit_pid.map(|p| p.to_string()).unwrap_or_default();
            t_with(&format!("{p}.holder"), &[("name", name), ("pid", &pid)])
        }
        None => t(&format!("{p}.holderUnknown")),
    };
    format!("{} — {holder}", t(&format!("{p}.enabled")))
}

impl Render for KeyboardDiagnostic {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let p = "settings.debug.keyboardDiagnostic";
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .child(t(&format!("{p}.title"))),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(t(&format!("{p}.description"))),
                            ),
                    )
                    .child(
                        Button::new("kbd-diagnostic-run")
                            .small()
                            .outline()
                            .disabled(self.running)
                            .label(t(&format!("{p}.run")))
                            .on_click(cx.listener(|this, _, _, cx| this.run(cx))),
                    ),
            )
            .when(self.running, |el| {
                el.child(div().text_sm().child(t(&format!("{p}.running"))))
            })
            .when_some(self.error.clone(), |el, e| {
                el.child(
                    div()
                        .text_sm()
                        .text_color(theme.danger)
                        .child(t_with(&format!("{p}.failed"), &[("error", &e)])),
                )
            })
            .when_some(self.report.clone(), |el, r| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .text_sm()
                        .font_family(theme.mono_font_family.clone())
                        .child(format!(
                            "{}: {}",
                            t(&format!("{p}.secureInputLabel")),
                            secure_input_line(&r)
                        ))
                        .child(format!(
                            "{}: {} · {}: {} · {}: {} · {}: {}",
                            t(&format!("{p}.keyDown")),
                            r.key_down,
                            t(&format!("{p}.keyUp")),
                            r.key_up,
                            t(&format!("{p}.flagsChanged")),
                            r.flags_changed,
                            t(&format!("{p}.mouse")),
                            r.mouse
                        ))
                        .child(
                            div()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .font_family(theme.font_family.clone())
                                .child(verdict(&r)),
                        ),
                )
            })
    }
}

// MARK: KeyboardImplementationSelector

/// Stored value of a keyboard implementation.
pub fn implementation_value(i: KeyboardImplementation) -> &'static str {
    match i {
        KeyboardImplementation::Tauri => "tauri",
        KeyboardImplementation::HandyKeys => "handy_keys",
        KeyboardImplementation::None => "none",
    }
}

/// The options. The `tauri` value is kept for stored settings, but there is
/// no Tauri here: it is the system (`global-hotkey`) backend.
pub fn implementation_options() -> Vec<Opt> {
    let mut opts = vec![
        Opt::new("tauri", "System Global Shortcut"),
        Opt::new("handy_keys", "Handy Keys"),
    ];
    // Linux only: for Wayland, where the compositor owns keybindings and
    // triggers Handy via `handy --toggle-transcription`.
    if cfg!(target_os = "linux") {
        opts.push(Opt::new("none", "None"));
    }
    opts
}

/// React renders this in the Advanced section; it is a standalone view so
/// that section can embed it (`cx.new(|cx| KeyboardImplementationSelector::new(window, cx))`).
pub struct KeyboardImplementationSelector {
    select: SelectEntity,
    updating: bool,
    _subs: Vec<Subscription>,
}

impl KeyboardImplementationSelector {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let current = implementation_value(AppState::settings(cx).keyboard_implementation);
        let (select, pick) = new_select(
            implementation_options(),
            Some(current),
            window,
            cx,
            |this: &mut Self, value, _, cx| this.pick(value.to_string(), cx),
        );
        let state = AppState::global(cx);
        let observe = cx.observe_in(&state, window, |this, state, window, cx| {
            let v = implementation_value(state.read(cx).settings.keyboard_implementation);
            sync_select(&this.select, v, window, cx);
        });
        Self {
            select,
            updating: false,
            _subs: vec![pick, observe],
        }
    }

    fn pick(&mut self, value: String, cx: &mut Context<Self>) {
        let current = implementation_value(AppState::settings(cx).keyboard_implementation);
        if value == current {
            return;
        }
        self.updating = true;
        cx.notify();
        let this = cx.entity().downgrade();
        crate::ui::spawn_backend(
            cx,
            move |app| crate::shortcut::change_keyboard_implementation_setting(app.clone(), value),
            move |res, cx| {
                match res {
                    Err(e) => {
                        log::error!("Failed to update keyboard implementation: {e}");
                        controls::notify(cx, e, false);
                    }
                    Ok(r) if !r.reset_bindings.is_empty() => controls::notify(
                        cx,
                        t("settings.debug.keyboardImplementation.bindingsReset"),
                        true,
                    ),
                    Ok(_) => {}
                }
                AppState::reload(cx);
                let _ = this.update(cx, |this, cx| {
                    this.updating = false;
                    cx.notify();
                });
            },
        );
    }
}

impl Render for KeyboardImplementationSelector {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::ui::widgets::setting_row(
            t("settings.debug.keyboardImplementation.title"),
            Some(t("settings.debug.keyboardImplementation.description").into()),
            select(&self.select, "keyboard-implementation").disabled(self.updating),
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(secure: bool, down: u32, flags: u32, mouse: u32) -> KeyboardDiagnosticReport {
        KeyboardDiagnosticReport {
            secure_input_enabled: secure,
            culprit_pid: None,
            culprit_name: None,
            key_down: down,
            key_up: down,
            flags_changed: flags,
            mouse,
            duration_ms: 10_000,
        }
    }

    #[test]
    fn verdicts_match_react() {
        let p = "settings.debug.keyboardDiagnostic";
        assert_eq!(
            verdict(&report(true, 0, 3, 0)),
            t(&format!("{p}.verdictBlocked"))
        );
        assert_eq!(
            verdict(&report(false, 0, 3, 0)),
            t(&format!("{p}.verdictSuspicious"))
        );
        assert_eq!(
            verdict(&report(false, 0, 0, 0)),
            t(&format!("{p}.verdictNoEvents"))
        );
        assert_eq!(
            verdict(&report(false, 4, 0, 0)),
            t(&format!("{p}.verdictOk"))
        );
    }

    #[test]
    fn tauri_value_is_kept_but_relabelled() {
        let opts = implementation_options();
        let tauri = opts.iter().find(|o| o.value.as_ref() == "tauri").unwrap();
        assert!(!tauri.label.contains("Tauri"));
    }
}
