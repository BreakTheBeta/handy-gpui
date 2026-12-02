//! Screens 5 and 6: Try it, then All set with its tray panel (React
//! `screens/TryIt.tsx`, `TrayPanel.tsx`, `useTryEngine.ts`). The glove's
//! high-five flight is not animated here; the bubble's lines, the lessons and
//! All set's panel are.

use gpui::{div, prelude::*, px, AnyElement, Context, IntoElement, Window};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    input::Textarea,
    switch::Switch,
    ActiveTheme as _, Icon, IconName, Sizable as _,
};

use super::super::flow::{lesson, OnboardingFlow, Phase, Stage, TakeResult, Way};
use super::super::models::DownloadState;
use super::super::shell::{self, keycaps, language_list, with_keys, Shell};
use super::super::store::Step;
use super::download_status::download_status;
use crate::ui::i18n::{t, t_with};

const LINUX_SETUP_URL: &str = "https://handy.computer/docs/linux";

impl OnboardingFlow {
    fn linux_guide(&self, key: &str, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let text = t(key);
        let (before, rest) = text.split_once("<guide>").unwrap_or((&text, ""));
        let (label, after) = rest.split_once("</guide>").unwrap_or(("", rest));
        div()
            .flex()
            .gap_1()
            .child(before.trim().to_string())
            .child(shell::link(
                "linux-guide",
                label.to_string(),
                theme.foreground,
                |_, _, _| {
                    if let Err(e) = open::that(LINUX_SETUP_URL) {
                        log::error!("Failed to open the Linux guide: {e}");
                    }
                },
            ))
            .child(after.trim().to_string())
            .into_any_element()
    }

    pub(in super::super) fn render_try(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let settings = crate::ui::state::AppState::settings(cx);
        let shortcut = settings
            .bindings
            .get("transcribe")
            .map(|b| b.current_binding.clone())
            .unwrap_or_default();
        let lessons = self.p.lessons;
        let todo = [Way::Hold, Way::Tap]
            .into_iter()
            .find(|w| !lesson(lessons, *w));
        let any_done = lessons.hold || lessons.tap;
        let after = self.t.stage == Stage::Set;
        let is_linux = cfg!(target_os = "linux");
        let is_mac = cfg!(target_os = "macos");
        let keys_down = self.t.keys_down;
        let sc = shortcut.clone();
        let line_keys = |cx: &Context<Self>| keycaps(&sc, keys_down, cx);

        // What the glove says.
        let (line, sub): (AnyElement, Option<AnyElement>) = {
            let instruction = |key: &str, cx: &Context<Self>| -> (AnyElement, Option<AnyElement>) {
                (with_keys(&t(key), || line_keys(cx)), None)
            };
            let t_ = &self.t;
            if t_.phase == Phase::Typing && t_.waiting {
                instruction("onboarding.try.watch", cx)
            } else if t_.phase != Phase::Idle && t_.take.is_some() {
                instruction(
                    if t_.take == Some(Way::Tap) {
                        "onboarding.try.tapAgain"
                    } else {
                        "onboarding.try.letGo"
                    },
                    cx,
                )
            } else {
                match t_.result {
                    TakeResult::Done(Way::Hold) => (
                        div().child(t("onboarding.try.doneHold")).into_any_element(),
                        Some(
                            div()
                                .child(t("onboarding.try.doneHoldNext"))
                                .into_any_element(),
                        ),
                    ),
                    TakeResult::Done(Way::Tap) => (
                        div().child(t("onboarding.try.doneTap")).into_any_element(),
                        Some(
                            div()
                                .child(t("onboarding.try.doneTapNext"))
                                .into_any_element(),
                        ),
                    ),
                    // TODO(gpui-port): React offers the microphone picker inline here.
                    TakeResult::Silent => (
                        div().child(t("onboarding.try.silent")).into_any_element(),
                        Some(
                            div()
                                .child(t("onboarding.try.silentSub"))
                                .into_any_element(),
                        ),
                    ),
                    TakeResult::NothingTyped => (
                        div()
                            .child(t("onboarding.try.nothingTyped"))
                            .into_any_element(),
                        Some(
                            div()
                                .child(t("onboarding.try.nothingTypedSub"))
                                .into_any_element(),
                        ),
                    ),
                    TakeResult::NoWords => (
                        div().child(t("onboarding.try.noWords")).into_any_element(),
                        Some(
                            div()
                                .child(t("onboarding.try.noWordsSub"))
                                .into_any_element(),
                        ),
                    ),
                    TakeResult::Finale | TakeResult::None => match todo {
                        // Both already done (back from All set, or a relaunch).
                        None => (
                            div().child(t("onboarding.try.giveFive")).into_any_element(),
                            Some(
                                Button::new("high-five")
                                    .primary()
                                    .small()
                                    .label(t("onboarding.try.highFive"))
                                    .on_click(cx.listener(|this, _, _, cx| this.arrive(cx)))
                                    .into_any_element(),
                            ),
                        ),
                        Some(Way::Hold) => instruction("onboarding.try.hold", cx),
                        Some(Way::Tap) => instruction("onboarding.try.tapNext", cx),
                    },
                }
            }
        };

        let title = t(if after {
            "onboarding.done.title"
        } else {
            "onboarding.try.title"
        });
        let sub_line: AnyElement = if after {
            with_keys(
                &t(if is_mac {
                    "onboarding.done.subMac"
                } else {
                    "onboarding.done.subTray"
                }),
                || keycaps(&shortcut, false, cx),
            )
        } else {
            div().child(t("onboarding.try.subtitle")).into_any_element()
        };

        // The note the first takes type into.
        let note = div()
            .flex_1()
            .min_w_0()
            .rounded(px(12.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(
                div()
                    .px_3()
                    .py_1p5()
                    .border_b_1()
                    .border_color(theme.border)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(t("onboarding.demo.apps.notes")),
            )
            .child(
                div()
                    .p_3()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(t("onboarding.demo.noteTitle")),
                    )
                    .child(Textarea::new(&self.note).appearance(false).h(px(150.))),
            );

        let bubble = div()
            .w(px(220.))
            .flex_none()
            .p_3()
            .rounded(px(12.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.secondary)
            .text_sm()
            .flex()
            .flex_col()
            .gap_1()
            .child(Icon::new(gpui_kit_assets::IconName::Hand).text_color(theme.primary))
            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(line))
            .children(sub.map(|s| div().text_color(theme.muted_foreground).child(s)))
            .when_some(self.t.slow_wait, |el, wait| {
                let catalog = self.catalog(cx);
                let name = self
                    .downloaded(&catalog)
                    .map(|m| m.name.clone())
                    .unwrap_or_default();
                let secs = if wait < 10.0 {
                    format!("{wait:.1}")
                } else {
                    format!("{wait:.0}")
                };
                let seconds = t_with("onboarding.try.seconds", &[("value", &secs)]);
                let text = t_with(
                    "onboarding.try.slowLine",
                    &[("name", &name), ("wait", &seconds)],
                );
                let (before, rest) = text
                    .split_once("<faster>")
                    .map(|(a, b)| (a.to_string(), b.to_string()))
                    .unwrap_or((text.clone(), String::new()));
                let (label, rest) = rest
                    .split_once("</faster>")
                    .map(|(a, b)| (a.to_string(), b.to_string()))
                    .unwrap_or((String::new(), rest));
                el.child(
                    div()
                        .mt_2()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(before)
                        .child(shell::link(
                            "faster",
                            label,
                            theme.foreground,
                            cx.listener(|this, _, _, cx| {
                                this.set(|p| p.return_to = Some(Step::Done), cx);
                                this.go(Step::Model, cx);
                            }),
                        ))
                        .child(rest),
                )
            });

        // All set's summary panel.
        let catalog = self.catalog(cx);
        let downloaded = self.downloaded(&catalog);
        let model = downloaded.or_else(|| catalog.catalog_for(&settings.selected_model));
        let ready =
            self.preview || self.download_state(&catalog, downloaded, cx) == DownloadState::Ready;
        let panel = after.then(|| {
            let row = |id: &'static str,
                       label: String,
                       value: String,
                       to: Step,
                       cx: &mut Context<Self>| {
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .gap_2()
                    .py_1p5()
                    .cursor_pointer()
                    .hover(|el| el.text_color(theme.foreground))
                    .child(
                        div()
                            .w(px(110.))
                            .text_color(theme.muted_foreground)
                            .child(label),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(value),
                    )
                    .child(Icon::new(IconName::ChevronRight).xsmall())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set(
                            |p| {
                                p.step = to;
                                p.return_to = Some(Step::Done);
                            },
                            cx,
                        );
                    }))
            };
            div()
                .w(px(300.))
                .flex_none()
                .p_3()
                .rounded(px(12.))
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .shadow_md()
                .text_sm()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .pb_2()
                        .child(
                            div()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(t("onboarding.done.panel.name")),
                        )
                        .when(ready, |el| {
                            el.child(
                                div()
                                    .ml_auto()
                                    .text_xs()
                                    .text_color(theme.success)
                                    .child(t("onboarding.done.panel.ready")),
                            )
                        }),
                )
                .when(!ready, |el| {
                    el.children(download_status(self, &catalog, downloaded, cx))
                })
                .child(row(
                    "panel-languages",
                    t("onboarding.done.panel.languages"),
                    language_list(&self.p.languages),
                    Step::Welcome,
                    cx,
                ))
                .child(row(
                    "panel-model",
                    t("onboarding.done.panel.model"),
                    model.map(|m| m.name.clone()).unwrap_or_default(),
                    Step::Model,
                    cx,
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .py_1p5()
                        .child(
                            div()
                                .w(px(110.))
                                .text_color(theme.muted_foreground)
                                .child(t("onboarding.done.panel.shortcut")),
                        )
                        .child(keycaps(&shortcut, keys_down, cx)),
                )
                .child(div().my_2().h(px(1.)).bg(theme.border))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(t("onboarding.done.atLogin"))
                        .child(Switch::new("at-login").checked(self.p.at_login).on_click(
                            cx.listener(|this, checked: &bool, _, cx| {
                                let on = *checked;
                                this.set(|p| p.at_login = on, cx);
                            }),
                        )),
                )
        });

        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .px(px(48.))
            .child(
                div()
                    .text_center()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .text_size(px(26.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .mt_1()
                            .text_color(theme.muted_foreground)
                            .child(sub_line),
                    ),
            )
            .child(div().h(px(20.)).flex_none())
            .child(
                div()
                    .flex()
                    .gap_4()
                    .items_start()
                    .child(note)
                    .child(if after {
                        panel.unwrap().into_any_element()
                    } else {
                        bubble.into_any_element()
                    }),
            );

        // Skip before any take, Finish after one, none once both are done (the
        // bubble has the button), Done on All set.
        let hint: Option<AnyElement> = if after {
            Some(if is_linux {
                self.linux_guide("onboarding.linux.done", cx)
            } else {
                div().child(t("onboarding.done.hint")).into_any_element()
            })
        } else if !any_done && is_linux {
            Some(self.linux_guide("onboarding.linux.tryIt", cx))
        } else {
            None
        };
        let primary = if after {
            Some(shell::primary(
                "done-finish",
                t("onboarding.done.finish"),
                false,
                cx.listener(|this, _, _, cx| this.finish(cx)),
            ))
        } else if todo.is_none() {
            None
        } else {
            Some(shell::outline(
                "try-skip",
                t(if any_done {
                    "onboarding.try.finish"
                } else {
                    "onboarding.try.skip"
                }),
                cx.listener(|this, _, _, cx| this.arrive(cx)),
            ))
        };
        let on_back = if after {
            shell::handler(cx.listener(|this, _, _, cx| this.unfinish(cx)))
        } else {
            shell::handler(cx.listener(|this, _, _, cx| this.back(cx)))
        };
        let _ = window;
        Shell {
            progress: self.progress(cx),
            on_back: Some(on_back),
            hint,
            primary,
            ..Default::default()
        }
        .render(body, cx)
    }
}
