//! Notices: the app's one toast and its list (React `stores/noticeStore.ts`,
//! `components/notices/NoticePanel.tsx`, `lib/notices.ts`).
//!
//! The backend's active notices are mirrored from `notices-changed`; the
//! frontend adds its own with [`notify`]. A new notice pops up as a toast;
//! dismissing it ends it, otherwise the toast times out and a kept notice
//! waits in the footer chip, which opens the full list.

use std::rc::Rc;
use std::time::Duration;

use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Entity, Global, IntoElement, SharedString,
    Window,
};
use gpui_component::{ActiveTheme as _, Icon, IconName, Sizable as _};

use crate::notices::{Notice, NoticeCode, NoticeLevel, NoticeSource, NoticesChanged};
use crate::ui::events::{EventHub, EventPayload};
use crate::ui::i18n::t;

/// Longer than a usual toast: a notice can carry a raw error worth reading.
const TOAST_MS: u64 = 8000;

pub type NoticeAction = Rc<dyn Fn(&mut Window, &mut App)>;

/// A message from the frontend, so the backend doesn't hold it.
#[derive(Clone)]
pub struct LocalNotice {
    pub id: String,
    pub level: NoticeLevel,
    pub title: String,
    pub detail: Option<String>,
    pub action: Option<(String, NoticeAction)>,
    /// Waits in the footer after its toast, like a backend notice.
    pub kept: bool,
}

#[derive(Default)]
pub struct NotifyOptions {
    pub title: String,
    pub detail: Option<String>,
    /// Defaults to error.
    pub level: Option<NoticeLevel>,
    pub action: Option<(String, NoticeAction)>,
    /// Keeps the notice in the footer until dismissed or cleared with this key.
    pub key: Option<String>,
}

/// Which toast is up: a backend notice's source or a local notice's id.
#[derive(Clone, PartialEq, Eq)]
enum ToastId {
    Source(NoticeSource),
    Local(String),
}

pub struct Notices {
    /// The backend's active notices, newest first.
    pub notices: Vec<Notice>,
    /// Newest first.
    pub local: Vec<LocalNotice>,
    toasts: Vec<ToastId>,
    pub panel_open: bool,
    /// The card sits above the footer; during onboarding there's none.
    pub footer_shown: bool,
    hovered: bool,
    /// Bumped whenever the toast timer should restart.
    generation: u64,
}

struct GlobalNotices(Entity<Notices>);
impl Global for GlobalNotices {}

pub fn init(cx: &mut App) {
    let entity = cx.new(|_| Notices {
        notices: Vec::new(),
        local: Vec::new(),
        toasts: Vec::new(),
        panel_open: false,
        footer_shown: false,
        hovered: false,
        generation: 0,
    });
    cx.set_global(GlobalNotices(entity.clone()));

    // Listen first so nothing is missed; an event outranks the snapshot.
    let hub = EventHub::global(cx);
    let changed = Rc::new(std::cell::Cell::new(false));
    let seen = changed.clone();
    let target = entity.clone();
    cx.subscribe(&hub, move |_, ev: &EventPayload, cx| {
        if &*ev.name != "notices-changed" {
            return;
        }
        let Some(payload) = ev.parse::<NoticesChanged>() else {
            return;
        };
        seen.set(true);
        target.update(cx, |n, cx| n.on_changed(payload, cx));
    })
    .detach();

    crate::ui::spawn_backend(
        cx,
        |app| {
            app.try_state::<crate::notices::NoticeStore>()
                .map(crate::notices::get_active_notices)
                .unwrap_or_default()
        },
        move |notices, cx| {
            if !changed.get() {
                entity.update(cx, |n, cx| {
                    n.notices = notices;
                    cx.notify();
                });
            }
        },
    );
}

impl Notices {
    pub fn global(cx: &App) -> Entity<Notices> {
        cx.global::<GlobalNotices>().0.clone()
    }

    fn on_changed(&mut self, payload: NoticesChanged, cx: &mut Context<Self>) {
        self.notices = payload.notices;
        // The open panel is already showing it.
        if let Some(raised) = payload.raised {
            if !self.panel_open {
                let id = ToastId::Source(raised.source);
                if !self.toasts.contains(&id) {
                    self.toasts.push(id);
                }
                self.restart_timer(cx);
            }
        }
        self.prune();
        cx.notify();
    }

    /// Drops toasts whose notice ended; closes the panel once it's empty.
    fn prune(&mut self) {
        let (notices, local) = (&self.notices, &self.local);
        self.toasts.retain(|id| match id {
            ToastId::Source(s) => notices.iter().any(|n| n.source == *s),
            ToastId::Local(l) => local.iter().any(|n| &n.id == l),
        });
        self.panel_open = self.panel_open && !(self.notices.is_empty() && self.local.is_empty());
    }

    pub fn notify(&mut self, options: NotifyOptions, cx: &mut Context<Self>) {
        // The same failure twice is one row.
        let id = options.key.clone().unwrap_or_else(|| {
            format!(
                "{}|{}",
                options.title,
                options.detail.clone().unwrap_or_default()
            )
        });
        self.local.retain(|n| n.id != id);
        self.local.insert(
            0,
            LocalNotice {
                id: id.clone(),
                level: options.level.unwrap_or(NoticeLevel::Error),
                title: options.title,
                detail: options.detail,
                action: options.action,
                kept: options.key.is_some(),
            },
        );
        if !self.panel_open {
            let toast = ToastId::Local(id);
            if !self.toasts.contains(&toast) {
                self.toasts.push(toast);
            }
            self.restart_timer(cx);
        }
        cx.notify();
    }

    pub fn open_panel(&mut self, cx: &mut Context<Self>) {
        self.panel_open = true;
        self.toasts.clear();
        cx.notify();
    }

    /// Takes everything off screen. Kept notices wait in the footer.
    pub fn hide(&mut self, cx: &mut Context<Self>) {
        self.panel_open = false;
        self.toasts.clear();
        self.local.retain(|n| n.kept);
        cx.notify();
    }

    /// Ends a backend notice: here, in the tray and in the footer.
    pub fn dismiss(&mut self, notice: &Notice, cx: &mut Context<Self>) {
        let (source, code) = (notice.source, notice.code);
        crate::ui::spawn_backend(
            cx,
            move |app| crate::notices::dismiss_notice(app.clone(), source, code),
            |_, _| {},
        );
    }

    pub fn clear_local(&mut self, id: &str, cx: &mut Context<Self>) {
        self.local.retain(|n| n.id != id);
        self.prune();
        cx.notify();
    }

    pub fn set_footer_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        if self.footer_shown != shown {
            self.footer_shown = shown;
            cx.notify();
        }
    }

    /// Active notices and kept local ones, for the footer chip:
    /// `(errors, warnings)`.
    pub fn counts(&self) -> (usize, usize) {
        let levels = self
            .notices
            .iter()
            .map(|n| n.level)
            .chain(self.local.iter().filter(|n| n.kept).map(|n| n.level));
        levels.fold((0, 0), |(e, w), level| match level {
            NoticeLevel::Error => (e + 1, w),
            NoticeLevel::Warning => (e, w + 1),
        })
    }

    /// `toasts` changes with every new notice, which restarts the time.
    fn restart_timer(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(TOAST_MS))
                .await;
            let _ = this.update(cx, |n, cx| {
                if n.generation == generation && !n.panel_open && !n.hovered {
                    n.hide(cx);
                }
            });
        })
        .detach();
    }

    fn set_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        self.hovered = hovered;
        if !hovered && !self.panel_open && !self.toasts.is_empty() {
            self.restart_timer(cx);
        }
    }

    fn shown(&self, id: &ToastId) -> bool {
        self.panel_open || self.toasts.contains(id)
    }
}

/// Shows a message from the frontend. It's the app's only toast.
pub fn notify(cx: &mut App, title: impl Into<String>) {
    notify_with(
        cx,
        NotifyOptions {
            title: title.into(),
            ..Default::default()
        },
    );
}

pub fn notify_with(cx: &mut App, options: NotifyOptions) {
    if !cx.has_global::<GlobalNotices>() {
        log::warn!("notice before init: {}", options.title);
        return;
    }
    Notices::global(cx).update(cx, |n, cx| n.notify(options, cx));
}

/// `errors.*` keys for a backend notice: title and explanation.
pub fn notice_display(code: NoticeCode) -> (String, Option<String>) {
    let (title, explanation): (&str, Option<&str>) = match code {
        NoticeCode::TranscriptionFailed => ("errors.transcriptionFailedTitle", None),
        NoticeCode::PasteFailed => ("errors.pasteFailedTitle", Some("errors.pasteFailed")),
        NoticeCode::PasteBlockedElevated => (
            "errors.pasteBlockedElevatedTitle",
            Some("errors.pasteBlockedElevated"),
        ),
        NoticeCode::NoMicrophone => ("errors.noInputDeviceTitle", Some("errors.noInputDevice")),
        NoticeCode::MicrophoneSilent => (
            "errors.microphoneSilentTitle",
            Some("errors.microphoneSilent"),
        ),
        NoticeCode::MicPermissionDenied => {
            let platform = if cfg!(target_os = "macos") {
                "macos"
            } else if cfg!(target_os = "windows") {
                "windows"
            } else {
                "linux"
            };
            let key = format!("errors.micPermissionDenied.{platform}");
            let text = t(&key);
            let text = if text == key {
                t("errors.micPermissionDenied.generic")
            } else {
                text
            };
            return (t("errors.micPermissionDeniedTitle"), Some(text));
        }
        NoticeCode::RecordingFailed => ("errors.recordingFailedTitle", None),
        NoticeCode::ModelLoadFailed => (
            "errors.modelLoadFailedTitle",
            Some("errors.modelLoadFailed"),
        ),
        NoticeCode::NoModelSelected => (
            "errors.noModelSelectedTitle",
            Some("errors.noModelSelected"),
        ),
        NoticeCode::PostProcessFailed => (
            "errors.postProcessFailedTitle",
            Some("errors.postProcessFailed"),
        ),
        NoticeCode::FileTranscriptionFailed => ("errors.fileTranscriptionFailedTitle", None),
        NoticeCode::FilePostProcessFailed => (
            "errors.filePostProcessFailedTitle",
            Some("errors.filePostProcessFailed"),
        ),
    };
    (t(title), explanation.map(t))
}

struct Row {
    id: SharedString,
    level: NoticeLevel,
    title: String,
    explanation: Option<String>,
    detail: Option<String>,
    action: Option<(String, NoticeAction)>,
    dismiss: Rc<dyn Fn(&mut App)>,
}

/// The card: toasts, or the open list. Positioned over the window; render it
/// last in the window's root so it's on top. `None` when nothing is shown.
pub fn render_panel(cx: &mut App) -> Option<AnyElement> {
    let entity = Notices::global(cx);
    let n = entity.read(cx);
    let mut rows: Vec<Row> = Vec::new();
    for local in n
        .local
        .iter()
        .filter(|l| n.shown(&ToastId::Local(l.id.clone())))
    {
        let id = local.id.clone();
        let e = entity.clone();
        rows.push(Row {
            id: format!("local-{}", local.id).into(),
            level: local.level,
            title: local.title.clone(),
            explanation: None,
            detail: local.detail.clone(),
            action: local.action.clone(),
            dismiss: Rc::new(move |cx| e.update(cx, |n, cx| n.clear_local(&id, cx))),
        });
    }
    for notice in n
        .notices
        .iter()
        .filter(|x| n.shown(&ToastId::Source(x.source)))
    {
        let (title, explanation) = notice_display(notice.code);
        let e = entity.clone();
        let owned = notice.clone();
        rows.push(Row {
            id: format!("notice-{:?}", notice.source).into(),
            level: notice.level,
            title,
            explanation,
            detail: notice.detail.clone(),
            action: None,
            dismiss: Rc::new(move |cx| e.update(cx, |n, cx| n.dismiss(&owned, cx))),
        });
    }
    if rows.is_empty() {
        return None;
    }
    let footer_shown = n.footer_shown;
    let panel_open = n.panel_open;
    let theme = cx.theme().clone();
    let hover_entity = entity.clone();
    let key_entity = entity.clone();
    let outside_entity = entity.clone();

    let card = div()
        .id("notice-card")
        .absolute()
        .when(footer_shown, |el| el.bottom(px(36.)))
        .when(!footer_shown, |el| el.top(px(56.)))
        .right(px(16.))
        .w(px(320.))
        .max_h(px(420.))
        .overflow_y_scroll()
        .rounded(px(8.))
        .border_1()
        .border_color(theme.border)
        .bg(theme.background)
        .shadow_lg()
        .text_xs()
        .text_color(theme.muted_foreground)
        .on_hover(move |hovered, _, cx| {
            hover_entity.update(cx, |n, cx| n.set_hovered(*hovered, cx));
        })
        // Only the open list closes on Escape or a press elsewhere.
        .when(panel_open, |el| {
            el.on_key_down(move |ev, _, cx| {
                if ev.keystroke.key == "escape" {
                    key_entity.update(cx, |n, cx| n.hide(cx));
                }
            })
            .on_mouse_down_out(move |_, _, cx| {
                outside_entity.update(cx, |n, cx| n.hide(cx));
            })
        })
        .children(rows.into_iter().enumerate().map(|(i, row)| {
            let color = match row.level {
                NoticeLevel::Error => theme.danger,
                NoticeLevel::Warning => theme.warning,
            };
            let dismiss = row.dismiss.clone();
            div()
                .flex()
                .items_start()
                .gap_2p5()
                .px_3()
                .py_2p5()
                .when(i > 0, |el| el.border_t_1().border_color(theme.border))
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .size_3p5()
                        .text_color(color)
                        .mt(px(2.)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(theme.foreground)
                                .child(row.title),
                        )
                        .when_some(row.explanation, |el, x| el.child(div().mt_0p5().child(x)))
                        .when_some(row.detail, |el, d| {
                            el.child(div().mt_0p5().text_color(theme.muted_foreground).child(d))
                        })
                        .when_some(row.action, |el, (label, action)| {
                            el.child(
                                div()
                                    .id(SharedString::from(format!("{}-action", row.id)))
                                    .mt_1()
                                    .cursor_pointer()
                                    .underline()
                                    .text_color(theme.foreground)
                                    .child(label)
                                    .on_click(move |_, window, cx| action(window, cx)),
                            )
                        }),
                )
                .child(
                    div()
                        .id(row.id.clone())
                        .cursor_pointer()
                        .p_1()
                        .rounded(px(4.))
                        .hover(|el| el.text_color(theme.foreground))
                        .child(Icon::new(IconName::Close).xsmall())
                        .on_click(move |_, _, cx| dismiss(cx)),
                )
        }));
    Some(card.into_any_element())
}
