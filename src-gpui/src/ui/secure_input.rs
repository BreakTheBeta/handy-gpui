//! Warning banner while macOS Secure Input is stuck on (React
//! `SecureInputWarning.tsx`). Secure Input blocks key events from reaching
//! Handy, so keyed shortcuts silently stop firing (#1578). The backend emits
//! `secure-input-changed` on transitions; `sustained` filters out the
//! momentary activation from focusing a password field.

use gpui::{div, prelude::*, px, Context, IntoElement, Window};
use gpui_component::{ActiveTheme as _, Icon, IconName, Sizable as _};
use serde::Deserialize;

use crate::ui::events::{EventHub, EventPayload};
use crate::ui::i18n::{t, t_with};

/// Detailed remediation steps live in the docs rather than in the banner.
pub const SECURE_INPUT_HELP_URL: &str =
    "https://handy.computer/docs/troubleshooting#shortcuts-stopped-working-on-macos-secure-input";

/// The parts of `crate::secure_input::SecureInputStatus` the banner reads.
#[derive(Clone, Debug, Default, Deserialize)]
struct Status {
    sustained: bool,
    culprit_name: Option<String>,
    degraded_bindings: Vec<String>,
    uncovered_bindings: Vec<String>,
    recorder_blocked: bool,
}

impl Status {
    /// Only warn when the user is actually impacted.
    fn impacted(&self) -> bool {
        (self.sustained
            && (!self.degraded_bindings.is_empty() || !self.uncovered_bindings.is_empty()))
            || self.recorder_blocked
    }
}

pub struct SecureInputWarning {
    status: Option<Status>,
    /// Lasts for the current episode only.
    dismissed: bool,
}

impl SecureInputWarning {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let hub = EventHub::global(cx);
        cx.subscribe(&hub, |this, _, ev: &EventPayload, cx| {
            if &*ev.name == "secure-input-changed" {
                if let Some(s) = ev.parse::<Status>() {
                    this.set(s, cx);
                }
            }
        })
        .detach();
        let this = cx.entity();
        crate::ui::spawn_backend(
            cx,
            |app| {
                serde_json::to_value(crate::secure_input::get_secure_input_status(app.clone()))
                    .ok()
                    .and_then(|v| serde_json::from_value::<Status>(v).ok())
            },
            move |status, cx| {
                if let Some(s) = status {
                    this.update(cx, |w, cx| w.set(s, cx));
                }
            },
        );
        Self {
            status: None,
            dismissed: false,
        }
    }

    fn set(&mut self, status: Status, cx: &mut Context<Self>) {
        // Once the condition clears, the next occurrence warns again.
        if !status.impacted() {
            self.dismissed = false;
        }
        self.status = Some(status);
        cx.notify();
    }
}

impl Render for SecureInputWarning {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(status) = self
            .status
            .clone()
            .filter(|s| s.impacted() && !self.dismissed)
        else {
            return div().into_any_element();
        };
        let theme = cx.theme().clone();
        let mut affected: Vec<&String> = status
            .uncovered_bindings
            .iter()
            .chain(&status.degraded_bindings)
            .collect();
        affected.sort();
        affected.dedup();
        let count = affected.len();
        let suffix = if count == 1 { "one" } else { "other" };
        let n = count.to_string();
        let message = match (count > 0, &status.culprit_name) {
            (true, Some(name)) => t_with(
                &format!("secureInput.blockedWithCulprit_{suffix}"),
                &[("name", name), ("count", &n)],
            ),
            (true, None) => t_with(
                &format!("secureInput.blockedNoCulprit_{suffix}"),
                &[("count", &n)],
            ),
            (false, Some(name)) => {
                t_with("secureInput.recorderBlockedWithCulprit", &[("name", name)])
            }
            (false, None) => t("secureInput.recorderBlockedNoCulprit"),
        };
        div()
            .w_full()
            .rounded(px(8.))
            .bg(theme.warning.opacity(0.15))
            .px_3()
            .py_2p5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(Icon::new(IconName::TriangleAlert).text_color(theme.warning))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(message),
                    )
                    .child(
                        div()
                            .id("secure-input-help")
                            .flex()
                            .items_center()
                            .gap_1()
                            .px_2()
                            .py_1p5()
                            .cursor_pointer()
                            .text_sm()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .underline()
                            .hover(|el| el.text_color(theme.warning))
                            .child(t("secureInput.learnMore"))
                            .child(Icon::new(IconName::ExternalLink).xsmall())
                            .on_click(|_, _, _| {
                                if let Err(e) = open::that(SECURE_INPUT_HELP_URL) {
                                    log::error!("Failed to open help: {e}");
                                }
                            }),
                    )
                    .child(
                        div()
                            .id("secure-input-dismiss")
                            .p_1p5()
                            .rounded(px(4.))
                            .cursor_pointer()
                            .text_color(theme.muted_foreground)
                            .hover(|el| el.text_color(theme.warning))
                            .child(Icon::new(IconName::Close).small())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.dismissed = true;
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }
}
