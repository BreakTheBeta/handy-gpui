//! Screen 2: microphone, plus Accessibility on macOS, granted in order (React
//! `screens/Permissions.tsx`), and the standalone version a returning user
//! sees when a permission was revoked (`StandaloneScreens.tsx`).

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Entity, EventEmitter, IntoElement, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    spinner::Spinner,
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
};

use super::super::flow::OnboardingFlow;
use super::super::shell::{self, header, main_block, Handler, Shell};
use crate::ui::i18n::t;
use crate::ui::permissions::{PermissionPlatform, PermissionStatus, Permissions};

type OnContinue = Rc<dyn Fn(&mut Window, &mut App)>;
type OnRelaunch = Rc<dyn Fn(&mut App)>;

/// What the screen needs from its host.
pub struct PermissionsArgs {
    pub progress: Option<(usize, usize)>,
    pub on_back: Option<Handler>,
    pub on_continue: OnContinue,
    pub welcome_back: bool,
    /// Relaunch for the shortcut (sets the welcome-back flag first).
    pub on_relaunch: Option<OnRelaunch>,
}

pub fn render_permissions_screen(
    perms: &Entity<Permissions>,
    mic_in_settings: Rc<std::cell::Cell<bool>>,
    args: PermissionsArgs,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.theme().clone();
    let p = perms.read(cx);
    let is_mac = p.platform == PermissionPlatform::Macos;
    let all = p.all_granted();
    let mic = p.microphone;
    let acc = p.accessibility;
    let asked = p.microphone_asked;
    let next = if mic != PermissionStatus::Granted {
        Some("microphone")
    } else if is_mac && acc != PermissionStatus::Granted {
        Some("accessibility")
    } else {
        None
    };
    let turn_on = t(if is_mac {
        "onboarding.permissions.turnOnMac"
    } else {
        "onboarding.permissions.turnOnWindows"
    });

    let row = |id: &'static str,
               icon: gpui_kit_assets::IconName,
               title: String,
               why: String,
               status: PermissionStatus,
               action: String,
               instruction: Option<String>,
               on_request: Rc<dyn Fn(&mut App)>| {
        let waiting = status == PermissionStatus::Waiting;
        let text = if waiting {
            instruction.clone().unwrap_or(why.clone())
        } else {
            why.clone()
        };
        let state: AnyElement = match status {
            PermissionStatus::Granted => div()
                .flex()
                .items_center()
                .gap_1p5()
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme.success)
                .child(Icon::new(IconName::CircleCheck).small())
                .child(t("onboarding.permissions.allowed"))
                .into_any_element(),
            PermissionStatus::Waiting => div()
                .flex()
                .items_center()
                .gap_1p5()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(Spinner::new().small())
                .child(t("onboarding.permissions.waiting"))
                .into_any_element(),
            _ => Button::new(id)
                .primary()
                .label(action)
                .disabled(next != Some(id))
                .on_click(move |_, _, cx| on_request(cx))
                .into_any_element(),
        };
        div()
            .flex()
            .items_center()
            .gap(px(18.))
            .py(px(18.))
            .child(
                div()
                    .size(px(46.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(11.))
                    .bg(theme.secondary)
                    .text_color(theme.muted_foreground)
                    .child(Icon::new(icon)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(title))
                    .child(
                        div()
                            .mt_0p5()
                            .text_sm()
                            .text_color(if waiting && instruction.is_some() {
                                theme.foreground
                            } else {
                                theme.muted_foreground
                            })
                            .child(text),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .min_w(px(112.))
                    .flex()
                    .justify_end()
                    .child(state),
            )
            .into_any_element()
    };

    let mic_entity = perms.clone();
    let mic_flag = mic_in_settings.clone();
    let mic_row = row(
        "microphone",
        gpui_kit_assets::IconName::Mic,
        t("onboarding.permissions.microphone.name"),
        t("onboarding.permissions.microphone.why"),
        mic,
        t(if asked && is_mac {
            "onboarding.permissions.openSettings"
        } else {
            "onboarding.permissions.allow"
        }),
        mic_in_settings.get().then(|| turn_on.clone()),
        Rc::new(move |cx| {
            let asked = mic_entity.read(cx).microphone_asked;
            mic_flag.set(!is_mac || asked);
            mic_entity.update(cx, |p, cx| p.request_microphone(cx));
        }),
    );
    let acc_entity = perms.clone();
    let acc_row = is_mac.then(|| {
        row(
            "accessibility",
            gpui_kit_assets::IconName::Keyboard,
            t("onboarding.permissions.accessibility.name"),
            t("onboarding.permissions.accessibility.why"),
            acc,
            t("onboarding.permissions.allow"),
            Some(turn_on.clone()),
            Rc::new(move |cx| acc_entity.update(cx, |p, cx| p.request_accessibility(cx))),
        )
    });

    let relaunch_line = (is_mac && acc == PermissionStatus::Granted)
        .then_some(args.on_relaunch)
        .flatten()
        .map(|relaunch| {
            // "Shortcut not responding after this? <relaunch>Relaunch Handy</relaunch> …"
            let text = t("onboarding.permissions.relaunch");
            let (before, rest) = text.split_once("<relaunch>").unwrap_or((&text, ""));
            let (label, after) = rest.split_once("</relaunch>").unwrap_or(("", rest));
            div()
                .mt(px(18.))
                .flex()
                .flex_wrap()
                .justify_center()
                .gap_1()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(before.trim().to_string())
                .child(shell::link(
                    "relaunch",
                    label.to_string(),
                    theme.foreground,
                    move |_, _, cx| relaunch(cx),
                ))
                .child(after.trim().to_string())
        });

    let title = t(if is_mac {
        "onboarding.permissions.titleMac"
    } else {
        "onboarding.permissions.titleWindows"
    });
    let sub = t(if is_mac {
        "onboarding.permissions.subtitleMac"
    } else {
        "onboarding.permissions.subtitleWindows"
    });
    let welcome = args.welcome_back.then(|| {
        div()
            .mb_3()
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .text_sm()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(theme.success)
            .child(Icon::new(IconName::CircleCheck).small())
            .child(t("onboarding.permissions.welcomeBack"))
    });
    let head = div()
        .flex()
        .flex_col()
        .children(welcome)
        .child(header(title, Some(div().child(sub).into_any_element()), cx))
        .into_any_element();
    let content = div()
        .flex()
        .flex_col()
        .items_center()
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .rounded(px(12.))
                .border_1()
                .border_color(theme.border)
                .px(px(22.))
                .py_1()
                .child(mic_row)
                .children(acc_row.map(|r| div().border_t_1().border_color(theme.border).child(r))),
        )
        .children(relaunch_line);

    let hint = (!all).then(|| {
        div()
            .child(t(if is_mac {
                "onboarding.permissions.hintBoth"
            } else {
                "onboarding.permissions.hintMicrophone"
            }))
            .into_any_element()
    });
    let on_continue = args.on_continue.clone();
    Shell {
        progress: args.progress,
        on_back: args.on_back,
        hint,
        primary: Some(shell::primary(
            "permissions-continue",
            t("onboarding.shell.continue"),
            !all,
            move |_, window, cx| on_continue(window, cx),
        )),
        ..Default::default()
    }
    .render(main_block(head, content), cx)
}

impl OnboardingFlow {
    pub(in super::super) fn render_permissions(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let back = this.clone();
        let relaunch_this = this.clone();
        let preview = self.preview;
        let args = PermissionsArgs {
            progress: self.progress(cx),
            on_back: Some(shell::handler(move |_, _, cx| {
                back.update(cx, |f, cx| f.back(cx))
            })),
            on_continue: Rc::new(move |_, cx| {
                this.update(cx, |f, cx| {
                    if f.p.welcome_back {
                        f.set(|p| p.welcome_back = false, cx);
                    }
                    f.next(cx);
                })
            }),
            welcome_back: self.p.welcome_back,
            on_relaunch: Some(Rc::new(move |cx| {
                if preview {
                    return;
                }
                relaunch_this.update(cx, |f, cx| {
                    f.p.step = super::super::store::Step::Permissions;
                    f.p.welcome_back = true;
                    let snapshot = f.p.clone();
                    crate::ui::spawn_backend(
                        cx,
                        move |app| snapshot.save(app),
                        |_, _| crate::runtime::AppHandle::global().restart(),
                    );
                });
            })),
        };
        render_permissions_screen(&self.permissions, self.mic_in_settings.clone(), args, cx)
    }
}

/// A returning user whose permission was revoked.
pub struct ReturningPermissions {
    perms: Entity<Permissions>,
    mic_in_settings: Rc<std::cell::Cell<bool>>,
}

pub struct ReturningPermissionsDone;
impl EventEmitter<ReturningPermissionsDone> for ReturningPermissions {}

impl ReturningPermissions {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let perms = Permissions::create(false, cx);
        cx.observe(&perms, |_, _, cx| cx.notify()).detach();
        Self {
            perms,
            mic_in_settings: Rc::default(),
        }
    }
}

impl Render for ReturningPermissions {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.perms.read(cx).checked() {
            return div().size_full().into_any_element();
        }
        let this = cx.entity();
        let args = PermissionsArgs {
            progress: None,
            on_back: None,
            on_continue: Rc::new(move |_, cx| {
                this.update(cx, |_, cx| cx.emit(ReturningPermissionsDone))
            }),
            welcome_back: false,
            on_relaunch: Some(Rc::new(|_| crate::runtime::AppHandle::global().restart())),
        };
        render_permissions_screen(&self.perms, self.mic_in_settings.clone(), args, cx)
    }
}
