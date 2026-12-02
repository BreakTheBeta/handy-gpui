//! React `debug/LiveLogViewer.tsx`: streams `log://log` events.

use std::time::Duration;

use gpui::{
    div, prelude::*, px, App, Context, Hsla, IntoElement, ScrollHandle, SharedString, Window,
};
use gpui_component::button::Button;
use gpui_component::{ActiveTheme as _, Disableable as _, Sizable as _};

use crate::runtime::clipboard::ClipboardExt as _;
use crate::ui::events::{EventHub, EventPayload};
use crate::ui::i18n::{t, t_with};

/// Maximum number of lines kept in memory / rendered at once.
const MAX_LINES: usize = 1000;
/// Incoming logs are buffered and flushed on this cadence so a burst of log
/// activity never triggers a render per line.
const FLUSH_INTERVAL: Duration = Duration::from_millis(250);

#[derive(serde::Deserialize)]
struct LogEventPayload {
    message: String,
    level: u8,
}

struct LogLine {
    id: u64,
    level: u8,
    time: String,
    message: SharedString,
}

/// Tag for a numeric level (1=trace .. 5=error).
pub fn level_tag(level: u8) -> &'static str {
    match level {
        1 => "TRACE",
        2 => "DEBUG",
        3 => "INFO",
        4 => "WARN",
        5 => "ERROR",
        _ => "LOG",
    }
}

pub struct LiveLogViewer {
    logs: Vec<LogLine>,
    pending: Vec<LogLine>,
    next_id: u64,
    paused: bool,
    copied: bool,
    pinned: bool,
    scroll: ScrollHandle,
}

impl LiveLogViewer {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = EventHub::global(cx);
        cx.subscribe(&hub, |this, _, ev: &EventPayload, _| {
            if &*ev.name != "log://log" {
                return;
            }
            let Some(p) = ev.parse::<LogEventPayload>() else {
                return;
            };
            this.pending.push(LogLine {
                id: this.next_id,
                level: p.level,
                time: chrono::Local::now().format("%H:%M:%S").to_string(),
                message: p.message.into(),
            });
            this.next_id += 1;
            if this.pending.len() > MAX_LINES {
                let excess = this.pending.len() - MAX_LINES;
                this.pending.drain(..excess);
            }
        })
        .detach();

        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(FLUSH_INTERVAL).await;
            let alive = this.update(cx, |this, cx| this.flush(cx)).is_ok();
            if !alive {
                break;
            }
        })
        .detach();

        Self {
            logs: Vec::new(),
            pending: Vec::new(),
            next_id: 0,
            paused: false,
            copied: false,
            pinned: true,
            scroll: ScrollHandle::new(),
        }
    }

    fn flush(&mut self, cx: &mut Context<Self>) {
        // Keep the view pinned to the latest line unless the user scrolled up.
        let offset = self.scroll.offset().y;
        let max = self.scroll.max_offset().y;
        self.pinned = f32::from(max) + f32::from(offset) < 24.0;

        if self.paused || self.pending.is_empty() {
            return;
        }
        self.logs.append(&mut self.pending);
        if self.logs.len() > MAX_LINES {
            let excess = self.logs.len() - MAX_LINES;
            self.logs.drain(..excess);
        }
        if self.pinned {
            self.scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        self.pending.clear();
        self.logs.clear();
        self.pinned = true;
        cx.notify();
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let text = self
            .logs
            .iter()
            .map(|l| format!("{} {} {}", l.time, level_tag(l.level), l.message))
            .collect::<Vec<_>>()
            .join("\n");
        let this = cx.entity().downgrade();
        crate::ui::spawn_backend(
            cx,
            move |app| app.clipboard().write_text(text),
            move |res, cx| match res {
                Ok(()) => {
                    let _ = this.update(cx, |v, cx| {
                        v.copied = true;
                        cx.notify();
                        cx.spawn(async move |this, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(1500))
                                .await;
                            let _ = this.update(cx, |v, cx| {
                                v.copied = false;
                                cx.notify();
                            });
                        })
                        .detach();
                    });
                }
                Err(e) => log::error!("Failed to copy logs: {e}"),
            },
        );
    }

    fn colors(level: u8, cx: &App) -> (Hsla, Hsla) {
        let theme = cx.theme();
        match level {
            1 => (theme.muted_foreground, theme.muted_foreground),
            2 => (theme.muted_foreground, theme.foreground),
            3 => (theme.success, theme.foreground),
            4 => (theme.warning, theme.warning),
            5 => (theme.danger, theme.danger),
            _ => (theme.muted_foreground, theme.foreground),
        }
    }
}

impl Render for LiveLogViewer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let empty = self.logs.is_empty();
        let count = self.logs.len().to_string();

        let toolbar = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .mb_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(div().size(px(8.)).rounded_full().bg(if self.paused {
                        theme.muted_foreground
                    } else {
                        theme.success
                    }))
                    .child(if self.paused {
                        t("settings.debug.liveLogs.paused")
                    } else {
                        t("settings.debug.liveLogs.live")
                    })
                    .child("·")
                    .child(div().truncate().child(t_with(
                        "settings.debug.liveLogs.lineCount",
                        &[("count", &count)],
                    ))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("logs-pause")
                            .small()
                            .outline()
                            .label(if self.paused {
                                t("settings.debug.liveLogs.resume")
                            } else {
                                t("settings.debug.liveLogs.pause")
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.paused = !this.paused;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("logs-copy")
                            .small()
                            .outline()
                            .disabled(empty)
                            .label(if self.copied {
                                t("settings.debug.liveLogs.copied")
                            } else {
                                t("common.copy")
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.copy(cx))),
                    )
                    .child(
                        Button::new("logs-clear")
                            .small()
                            .outline()
                            .disabled(empty)
                            .label(t("common.clear"))
                            .on_click(cx.listener(|this, _, _, cx| this.clear(cx))),
                    ),
            );

        let lines = self.logs.iter().map(|line| {
            let (tag_color, msg_color) = Self::colors(line.level, cx);
            div()
                .id(("log-line", line.id as usize))
                .flex()
                .gap_2()
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(theme.muted_foreground)
                        .child(line.time.clone()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .w(px(48.))
                        .text_color(tag_color)
                        .child(level_tag(line.level)),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .min_w_0()
                        .text_color(msg_color)
                        .child(line.message.clone()),
                )
        });

        div().flex().flex_col().child(toolbar).child(
            div()
                .id("live-log-scroll")
                .h(px(288.))
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .rounded(px(8.))
                .border_1()
                .border_color(theme.border)
                .bg(theme.secondary)
                .p_3()
                .font_family(theme.mono_font_family.clone())
                .text_xs()
                .when(empty, |el| {
                    el.child(
                        div()
                            .text_color(theme.muted_foreground)
                            .child(t("settings.debug.liveLogs.empty")),
                    )
                })
                .children(lines),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::level_tag;

    #[test]
    fn level_tags_match_tauri_plugin_log() {
        assert_eq!(level_tag(1), "TRACE");
        assert_eq!(level_tag(5), "ERROR");
        assert_eq!(level_tag(9), "LOG");
    }
}
