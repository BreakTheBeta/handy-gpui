//! The overlay's content: a port of `src/overlay/RecordingOverlay.tsx` and
//! `RecordingOverlay.css`. One view lives for the whole app run and is the
//! root of the overlay window (re-attached if the window is reopened).
//!
//! CSS transitions and keyframes become [`Tween`]s and loop phases sampled
//! in `render`; the view asks for animation frames only while something is
//! on screen and moving.

use std::time::{Duration, Instant};

use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, rgb, BoxShadow, Context, FontStyle,
    HighlightStyle, Hsla, IntoElement, ScrollHandle, SharedString, StyledText, Task, Window,
};
use gpui_component::ActiveTheme as _;

use super::anim::{self, loop_phase, Tween, EASE, EASE_IN_OUT, EASE_OUT, MORPH};
use super::paint;
use crate::managers::transcription::{
    StreamPhase, StreamPhaseEvent, StreamTextEvent, StreamWorkKind,
};
use crate::notices::{Notice, NoticeCode, NoticeLevel};
use crate::settings::OverlayPosition;
use crate::ui::events::{EventHub, EventPayload};
use crate::ui::i18n::{self, t};
use crate::ui::state::AppState;

// ---- Geometry (the `--ov-*` vars in RecordingOverlay.css) -------------------
const REST_W: f32 = 172.0;
const PILL_W: f32 = 184.0;
const WORK_W: f32 = 216.0;
const OPEN_W: f32 = 392.0;
const BASE_H: f32 = 40.0;
const CAP_MAX_H: f32 = 64.0;
/// `.stext-cap` padding on the side facing away from the pill.
const CAP_PAD: f32 = 12.0;
/// 13px padding on each side, the 16px badge and its 7px gap.
const NOTICE_PILL_CHROME: f32 = 49.0;

/// Mic levels arrive as 16 FFT buckets; the waveform shows the first N.
const WAVE_BARS: usize = 9;
const BUCKETS: usize = 16;
/// Only call out a model load in the Live preview once it has run this long.
const SLOW_MODEL_LOAD: Duration = Duration::from_millis(2000);
/// Matches the delay in `overlay::hide_recording_overlay`.
const OVERLAY_FADE: Duration = Duration::from_millis(300);

const MORPH_MS: Duration = Duration::from_millis(460);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OverlayState {
    Recording,
    Streaming,
    Transcribing,
    Processing,
    Notice,
    LiveNotice,
}

impl OverlayState {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "recording" => Self::Recording,
            "streaming" => Self::Streaming,
            "transcribing" => Self::Transcribing,
            "processing" => Self::Processing,
            "notice" => Self::Notice,
            "live_notice" => Self::LiveNotice,
            _ => return None,
        })
    }

    fn is_notice(self) -> bool {
        matches!(self, Self::Notice | Self::LiveNotice)
    }
}

/// `noticeDisplay(code).title` from `src/lib/notices.ts`.
fn notice_title_key(code: NoticeCode) -> &'static str {
    match code {
        NoticeCode::TranscriptionFailed => "errors.transcriptionFailedTitle",
        NoticeCode::PasteFailed => "errors.pasteFailedTitle",
        NoticeCode::PasteBlockedElevated => "errors.pasteBlockedElevatedTitle",
        NoticeCode::NoMicrophone => "errors.noInputDeviceTitle",
        NoticeCode::MicrophoneSilent => "errors.microphoneSilentTitle",
        NoticeCode::MicPermissionDenied => "errors.micPermissionDeniedTitle",
        NoticeCode::RecordingFailed => "errors.recordingFailedTitle",
        NoticeCode::ModelLoadFailed => "errors.modelLoadFailedTitle",
        NoticeCode::NoModelSelected => "errors.noModelSelectedTitle",
        NoticeCode::PostProcessFailed => "errors.postProcessFailedTitle",
        NoticeCode::FileTranscriptionFailed => "errors.fileTranscriptionFailedTitle",
        NoticeCode::FilePostProcessFailed => "errors.filePostProcessFailedTitle",
    }
}

/// `noticeDisplay(code).explanation?.(t)`; `None` means "show the detail".
fn notice_explanation(code: NoticeCode) -> Option<String> {
    let key = match code {
        NoticeCode::PasteFailed => "errors.pasteFailed",
        NoticeCode::PasteBlockedElevated => "errors.pasteBlockedElevated",
        NoticeCode::NoMicrophone => "errors.noInputDevice",
        NoticeCode::MicrophoneSilent => "errors.microphoneSilent",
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
            return Some(if text == key {
                t("errors.micPermissionDenied.generic")
            } else {
                text
            });
        }
        NoticeCode::ModelLoadFailed => "errors.modelLoadFailed",
        NoticeCode::NoModelSelected => "errors.noModelSelected",
        NoticeCode::PostProcessFailed => "errors.postProcessFailed",
        NoticeCode::FilePostProcessFailed => "errors.filePostProcessFailed",
        NoticeCode::TranscriptionFailed
        | NoticeCode::RecordingFailed
        | NoticeCode::FileTranscriptionFailed => return None,
    };
    Some(t(key))
}

/// `clamp(3 + v^0.7 * 15, 3, 18)`: a bar's height for a smoothed level.
pub(crate) fn bar_height(level: f32) -> f32 {
    (3.0 + level.max(0.0).powf(0.7) * 15.0).clamp(3.0, 18.0)
}

/// `m:ss`.
pub(crate) fn fmt_time(secs: u64) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// The colours of `RecordingOverlay.css`, resolved from `theme.css` for the
/// active light/dark mode.
#[derive(Clone, Copy)]
struct Palette {
    text: Hsla,
    background: Hsla,
    surface: Hsla,
    accent: Hsla,
    accent_soft: Hsla,
    muted: Hsla,
    faint: Hsla,
    border: Hsla,
    hair: Hsla,
    warning: Hsla,
    error: Hsla,
}

impl Palette {
    fn new(dark: bool) -> Self {
        let hex =
            |light: u32, dark_hex: u32| -> Hsla { rgb(if dark { dark_hex } else { light }).into() };
        let text = hex(0x0f0f0f, 0xfbfbfb);
        let background = hex(0xfbfbfb, 0x2c2b29);
        let accent = hex(0xfaa2ca, 0xf28cbb);
        let mid_gray: Hsla = rgb(0x808080).into();
        Self {
            text,
            background,
            surface: background.opacity(0.98),
            accent,
            accent_soft: accent.opacity(0.2),
            muted: text.opacity(0.6),
            faint: mid_gray,
            border: mid_gray.opacity(0.2),
            hair: mid_gray.opacity(0.1),
            warning: hex(0xd97706, 0xfbbf24),
            error: hex(0xdc2626, 0xf87171),
        }
    }
}

pub struct OverlayView {
    app: crate::runtime::AppHandle,
    is_visible: bool,
    state: OverlayState,
    /// First microphone samples have arrived (`recording-ready`).
    capture_ready: bool,
    ready_at: Option<Instant>,
    model_loading: bool,
    model_load_slow: bool,
    model_load_timer: Option<Task<()>>,
    /// Latched per Live session once the slow-load notice opened the panel.
    load_notice_shown: bool,
    smoothed: [f32; BUCKETS],
    /// Displayed bar heights, easing towards the levels (CSS `height 80ms linear`).
    bars: [f32; WAVE_BARS],
    stream: StreamTextEvent,
    stream_dirty: bool,
    phase: StreamPhase,
    work_kind: StreamWorkKind,
    session: u64,
    position: OverlayPosition,
    notice: Option<Notice>,
    fade_timer: Option<Task<()>>,

    scroll: ScrollHandle,
    pinned: bool,
    check_pin: bool,
    cancel_hovered: bool,

    // What was on screen last frame, to tell a mount from an update.
    mounted: Option<(bool, u64)>,
    leaving: bool,
    last_frame: Instant,
    epoch: Instant,
    width: Tween,
    radius: Tween,
    open: Tween,
    text_opacity: Tween,
    card_opacity: Tween,
}

impl OverlayView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let hub = EventHub::global(cx);
        cx.subscribe(&hub, |this, _, ev: &EventPayload, cx| this.on_event(ev, cx))
            .detach();
        let now = Instant::now();
        Self {
            app: crate::runtime::AppHandle::global().clone(),
            is_visible: false,
            state: OverlayState::Recording,
            capture_ready: false,
            ready_at: None,
            model_loading: false,
            model_load_slow: false,
            model_load_timer: None,
            load_notice_shown: false,
            smoothed: [0.0; BUCKETS],
            bars: [3.0; WAVE_BARS],
            stream: empty_stream(),
            stream_dirty: false,
            phase: StreamPhase::Listening,
            work_kind: StreamWorkKind::Transcribing,
            session: 0,
            position: OverlayPosition::Bottom,
            notice: None,
            fade_timer: None,
            scroll: ScrollHandle::new(),
            pinned: true,
            check_pin: false,
            cancel_hovered: false,
            mounted: None,
            leaving: false,
            last_frame: now,
            epoch: now,
            width: Tween::new(REST_W, MORPH_MS, MORPH),
            radius: Tween::new(24.0, MORPH_MS, MORPH),
            open: Tween::new(0.0, Duration::from_millis(440), MORPH),
            text_opacity: Tween::new(0.0, Duration::from_millis(260), EASE),
            card_opacity: Tween::new(1.0, MORPH_MS, MORPH),
        }
    }

    fn on_event(&mut self, ev: &EventPayload, cx: &mut Context<Self>) {
        match &*ev.name {
            "overlay-notice" => {
                self.fade_timer = None;
                self.notice = ev.parse::<Notice>();
            }
            "show-overlay" => {
                let Some(state) = ev
                    .parse::<String>()
                    .as_deref()
                    .and_then(OverlayState::parse)
                else {
                    return;
                };
                self.fade_timer = None;
                if !state.is_notice() {
                    self.notice = None;
                }
                if matches!(state, OverlayState::Recording | OverlayState::Streaming) {
                    self.capture_ready = false;
                    self.ready_at = None;
                    self.smoothed = [0.0; BUCKETS];
                    self.bars = [3.0; WAVE_BARS];
                    self.stream = empty_stream();
                    self.stream_dirty = true;
                }
                // The Live panel grows down from a top overlay, up from a bottom one.
                self.position = AppState::settings(cx).overlay_position;
                self.state = state;
                if state == OverlayState::Streaming {
                    self.phase = StreamPhase::Listening;
                    self.work_kind = StreamWorkKind::Transcribing;
                    self.load_notice_shown = false;
                    self.session += 1;
                    self.pinned = true;
                }
                self.is_visible = true;
            }
            "hide-overlay" => {
                self.is_visible = false;
                self.capture_ready = false;
                // A notice keeps rendering while it fades. Dropping the
                // transcript stops a later notice showing old text.
                self.fade_timer = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(OVERLAY_FADE).await;
                    let _ = this.update(cx, |this, cx| {
                        this.notice = None;
                        this.stream = empty_stream();
                        this.stream_dirty = true;
                        cx.notify();
                    });
                }));
            }
            "recording-ready" => {
                self.ready_at = Some(Instant::now());
                self.capture_ready = true;
            }
            "mic-level" => {
                let Some(levels) = ev.parse::<Vec<f32>>() else {
                    return;
                };
                for (i, prev) in self.smoothed.iter_mut().enumerate() {
                    let target = levels.get(i).copied().unwrap_or(0.0);
                    *prev = *prev * 0.7 + target * 0.3;
                }
            }
            "stream-text-event" => {
                if let Some(text) = ev.parse::<StreamTextEvent>() {
                    self.stream = text;
                    self.stream_dirty = true;
                }
            }
            "stream-phase-event" => {
                if let Some(p) = ev.parse::<StreamPhaseEvent>() {
                    self.phase = p.phase;
                    if let Some(kind) = p.kind {
                        self.work_kind = kind;
                    }
                }
            }
            // Every `loading_started` ends in exactly one completed/failed;
            // other events aren't ordered against an in-flight load.
            "model-state-changed" => {
                let event_type = ev.payload.get("event_type").and_then(|v| v.as_str());
                match event_type.unwrap_or_default() {
                    "loading_started" => {
                        self.model_loading = true;
                        self.model_load_slow = false;
                        self.model_load_timer = Some(cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(SLOW_MODEL_LOAD).await;
                            let _ = this.update(cx, |this, cx| {
                                this.model_load_slow = true;
                                this.latch_load_notice();
                                cx.notify();
                            });
                        }));
                    }
                    "loading_completed" | "loading_failed" => {
                        self.model_load_timer = None;
                        self.model_loading = false;
                        self.model_load_slow = false;
                    }
                    _ => return,
                }
            }
            _ => return,
        }
        self.latch_load_notice();
        cx.notify();
    }

    fn latch_load_notice(&mut self) {
        if self.model_load_slow && self.state == OverlayState::Streaming {
            self.load_notice_shown = true;
        }
    }

    fn shown_notice(&self) -> Option<&Notice> {
        self.notice.as_ref().filter(|_| self.state.is_notice())
    }

    fn transcribing_label(&self) -> String {
        if self.model_loading {
            t("overlay.loadingModel")
        } else {
            t("overlay.transcribing")
        }
    }

    fn elapsed_secs(&self, now: Instant) -> u64 {
        match (self.state, self.is_visible, self.ready_at) {
            (OverlayState::Streaming, true, Some(at)) if self.capture_ready => {
                now.saturating_duration_since(at).as_secs()
            }
            _ => 0,
        }
    }

    /// Ease the displayed bars towards the smoothed levels.
    fn step_bars(&mut self, dt: Duration) {
        let k = (dt.as_secs_f32() / 0.08).min(1.0);
        for (bar, level) in self.bars.iter_mut().zip(self.smoothed.iter()) {
            let target = bar_height(*level);
            *bar += (target - *bar) * k;
        }
    }

    fn notice_width(&self, title: &str, window: &Window) -> f32 {
        let style = window.text_style();
        let font_size = px(12.0);
        let run = gpui::TextRun {
            len: title.len(),
            font: style.font(),
            color: style.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window.text_system().shape_line(
            SharedString::from(title.to_string()),
            font_size,
            &[run],
            None,
        );
        line.width.as_f32().ceil() + NOTICE_PILL_CHROME
    }
}

fn empty_stream() -> StreamTextEvent {
    StreamTextEvent {
        committed: String::new(),
        tentative: String::new(),
    }
}

/// What a frame draws, computed from the state before building elements.
struct Frame {
    p: Palette,
    now: Instant,
    rtl: bool,
}

impl OverlayView {
    // ---- Shared building blocks (one visual language for every form) ----

    fn waveform(&self, f: &Frame) -> impl IntoElement {
        let ready = self.capture_ready;
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(3.0))
            .pr(px(8.0))
            .h(px(18.0))
            .children((0..WAVE_BARS).map(|i| {
                let (h, color, opacity) = if ready {
                    (self.bars[i], f.p.accent, 1.0)
                } else {
                    // A muted travelling pulse while the mic is arming.
                    let delay = Duration::from_millis(75 * i.min(WAVE_BARS - 1 - i) as u64);
                    let phase = loop_phase(self.epoch, f.now, Duration::from_millis(900), delay);
                    let frames_scale = [(0.0, 0.55), (0.5, 1.5), (1.0, 0.55)];
                    let frames_alpha = [(0.0, 0.25), (0.5, 0.7), (1.0, 0.25)];
                    (
                        6.0 * anim::keyframes(phase, &frames_scale, EASE_IN_OUT),
                        f.p.muted,
                        anim::keyframes(phase, &frames_alpha, EASE_IN_OUT),
                    )
                };
                div()
                    .w(px(4.0))
                    .h(px(h))
                    .rounded(px(2.0))
                    .bg(color)
                    .opacity(opacity)
            }))
    }

    fn dot(&self, f: &Frame) -> impl IntoElement {
        let dot = div().size(px(7.0)).rounded_full().flex_none();
        if self.capture_ready {
            // `sdot-pulse`: a soft ring spreading 0→7px over the first 70%.
            let phase = loop_phase(
                self.epoch,
                f.now,
                Duration::from_millis(1900),
                Duration::ZERO,
            );
            let t = (phase / 0.7).min(1.0);
            let spread = if phase < 0.7 { 7.0 * EASE.at(t) } else { 0.0 };
            let ring = if phase < 0.7 {
                f.p.accent_soft.opacity(1.0 - EASE.at(t))
            } else {
                f.p.accent_soft
            };
            dot.bg(f.p.accent).shadow(vec![BoxShadow {
                color: ring,
                offset: gpui::point(px(0.0), px(0.0)),
                blur_radius: px(0.0),
                spread_radius: px(spread),
                inset: false,
            }])
        } else {
            dot.bg(f.p.muted).opacity(0.45)
        }
    }

    fn cancel_button(&self, f: &Frame, cx: &mut Context<Self>) -> impl IntoElement {
        let hovered = self.cancel_hovered;
        let (bg, fg) = if hovered {
            (f.p.accent_soft, f.p.text)
        } else {
            (f.p.hair, f.p.muted)
        };
        div()
            .id("overlay-cancel")
            .size(px(22.0))
            .flex_none()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(bg)
            .cursor_pointer()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.cancel_hovered = *hovered;
                cx.notify();
            }))
            .on_click(cx.listener(|_, _, _, cx| {
                cx.stop_propagation();
                crate::ui::spawn_backend(cx, crate::utils::cancel_current_operation, |_, _| {});
            }))
            .child(paint::cross(9.0, fg))
    }

    /// The 3-zone control row: `minmax(22px, 1fr) auto minmax(22px, 1fr)`.
    fn base_row(
        &self,
        f: &Frame,
        left: Option<gpui::AnyElement>,
        center: gpui::AnyElement,
        right: Vec<gpui::AnyElement>,
    ) -> impl IntoElement {
        let side = || {
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .flex_basis(px(0.0))
                .min_w(px(22.0))
                .items_center()
        };
        let mut l = side().pl(px(5.0));
        let mut r = side().gap(px(10.0));
        if f.rtl {
            l = l.justify_end().pl(px(0.0)).pr(px(5.0));
            r = r.justify_start().flex_row_reverse();
        } else {
            r = r.justify_end();
        }
        let l = l.children(left);
        let r = r.children(right);
        let row = div()
            .h(px(BASE_H))
            .flex_none()
            .px(px(10.0))
            .flex()
            .items_center();
        if f.rtl {
            row.flex_row_reverse().child(l).child(center).child(r)
        } else {
            row.child(l).child(center).child(r)
        }
    }

    fn listening_row(
        &self,
        f: &Frame,
        show_timer: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut right = Vec::new();
        if show_timer {
            right.push(
                div()
                    .text_size(px(12.0))
                    .text_color(f.p.faint)
                    .whitespace_nowrap()
                    .child(fmt_time(self.elapsed_secs(f.now)))
                    .into_any_element(),
            );
        }
        right.push(self.cancel_button(f, cx).into_any_element());
        self.base_row(
            f,
            Some(self.dot(f).into_any_element()),
            self.waveform(f).into_any_element(),
            right,
        )
    }

    fn working_row(&self, f: &Frame, label: String, cx: &mut Context<Self>) -> impl IntoElement {
        let angle = loop_phase(
            self.epoch,
            f.now,
            Duration::from_millis(700),
            Duration::ZERO,
        ) * 360.0;
        self.base_row(
            f,
            Some(paint::spinner(13.0, 2.0, f.p.hair, f.p.accent, angle).into_any_element()),
            div()
                .flex_shrink(1.0)
                .min_w(px(0.0))
                .px(px(8.0))
                .text_size(px(12.0))
                .text_color(f.p.muted)
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(label)
                .into_any_element(),
            vec![self.cancel_button(f, cx).into_any_element()],
        )
    }

    fn notice_row(&self, f: &Frame, notice: &Notice, title: String) -> impl IntoElement {
        let color = match notice.level {
            NoticeLevel::Error => f.p.error,
            NoticeLevel::Warning => f.p.warning,
        };
        let row = div()
            .h(px(BASE_H))
            .flex_none()
            .px(px(13.0))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(7.0))
            .child(paint::notice_badge(16.0, color, f.p.background))
            .child(
                div()
                    .min_w(px(0.0))
                    .text_size(px(12.0))
                    .text_color(f.p.text)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(title),
            );
        if f.rtl {
            row.flex_row_reverse()
        } else {
            row
        }
    }

    fn card(
        &self,
        f: &Frame,
        clickable_notice: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let card = div()
            .id("overlay-card")
            .w(px(self.width.value(f.now)))
            .rounded(px(self.radius.value(f.now)))
            .overflow_hidden()
            .flex()
            .flex_col()
            .flex_none()
            .bg(f.p.surface)
            .border_1()
            .border_color(f.p.border)
            .opacity(self.card_opacity.value(f.now));
        if clickable_notice {
            card.cursor_pointer().on_click(cx.listener(|this, _, _, _| {
                crate::notices::dismiss_overlay_notice(this.app.clone());
            }))
        } else {
            card
        }
    }

    /// The Live text region: committed + tentative text with a blinking caret,
    /// or the slow-load / notice explanation, in a capped scroll area.
    fn text_region(
        &self,
        f: &Frame,
        loading_notice: bool,
        notice_text: Option<String>,
        show_caret: bool,
    ) -> impl IntoElement {
        let top = self.position == OverlayPosition::Top;
        let mut content = div().px(px(14.0)).w_full();
        content = if top {
            content.pb(px(CAP_PAD))
        } else {
            content.pt(px(CAP_PAD))
        };
        if f.rtl {
            content = content.text_right();
        }
        if let Some(detail) = notice_text {
            content = content.child(
                div()
                    .text_size(px(13.0))
                    .line_height(px(13.0 * 1.4))
                    .text_color(f.p.muted)
                    .child(detail),
            );
        }

        let mut text = String::new();
        let mut highlights = Vec::new();
        if loading_notice {
            let s = t("overlay.loadingModel");
            highlights.push((
                0..s.len(),
                HighlightStyle {
                    color: Some(f.p.muted),
                    ..Default::default()
                },
            ));
            text.push_str(&s);
        }
        if !self.stream.committed.is_empty() {
            text.push_str(&self.stream.committed);
            text.push(' ');
        }
        text.push_str(&self.stream.tentative);
        if show_caret {
            // `scaret-blink`: steps(1) at 1.05s, hidden for the second half.
            let on = loop_phase(
                self.epoch,
                f.now,
                Duration::from_millis(1050),
                Duration::ZERO,
            ) < 0.5;
            let caret = "\u{258F}";
            let start = text.len();
            text.push_str(caret);
            highlights.push((
                start..text.len(),
                HighlightStyle {
                    color: Some(if on {
                        f.p.accent
                    } else {
                        f.p.accent.opacity(0.0)
                    }),
                    font_style: Some(FontStyle::Normal),
                    ..Default::default()
                },
            ));
        }
        if !text.is_empty() {
            content = content.child(
                div()
                    .text_size(px(15.0))
                    .line_height(px(15.0 * 1.35))
                    .italic()
                    .text_color(f.p.text)
                    .child(StyledText::new(text).with_highlights(highlights)),
            );
        }

        let content_h = self
            .scroll
            .bounds_for_item(0)
            .map_or(0.0, |b| b.size.height.as_f32());
        let natural = content_h.min(CAP_MAX_H + CAP_PAD);
        let overflowing = self.scroll.max_offset().y.as_f32() > 1.0;
        let open = self.open.value(f.now);

        let viewport = div()
            .id("overlay-stext")
            .flex_none()
            .w_full()
            .max_h(px(CAP_MAX_H + CAP_PAD))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(content);

        // CSS masks the top 18px; a surface-coloured gradient does the same
        // on this opaque card. A top overlay fades only once it overflows.
        let fade = (!top || overflowing).then(|| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(18.0))
                .bg(linear_gradient(
                    180.0,
                    linear_color_stop(f.p.surface, 0.0),
                    linear_color_stop(f.p.surface.opacity(0.0), 1.0),
                ))
        });

        div()
            .relative()
            .flex_none()
            .w_full()
            .h(px(natural * open))
            .overflow_hidden()
            .opacity(self.text_opacity.value(f.now))
            .child(viewport)
            .children(fade)
    }
}

impl Render for OverlayView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let dt = now.saturating_duration_since(self.last_frame);
        self.last_frame = now;
        self.step_bars(dt);

        let f = Frame {
            p: Palette::new(cx.theme().is_dark()),
            now,
            rtl: i18n::is_rtl(),
        };
        let stage = div()
            .size_full()
            .flex()
            .justify_center()
            .font_family(".SystemUIFont");
        let stage = if self.position == OverlayPosition::Top {
            stage.items_start()
        } else {
            stage.items_end()
        };

        let shown_notice = self.shown_notice().cloned();
        if !self.is_visible && shown_notice.is_none() {
            self.mounted = None;
            return stage;
        }

        let notice_title = shown_notice
            .as_ref()
            .map(|n| t(notice_title_key(n.code)))
            .unwrap_or_default();
        let max_w = window.viewport_size().width.as_f32() - 2.0;
        let notice_w = shown_notice
            .as_ref()
            .map(|_| self.notice_width(&notice_title, window).min(max_w));

        let live_notice = (self.state == OverlayState::LiveNotice)
            .then(|| shown_notice.clone())
            .flatten();
        let is_live = self.state == OverlayState::Streaming || live_notice.is_some();

        // Mount (or a new Live session) replays the pop and snaps geometry.
        let mount_key = (is_live, if is_live { self.session } else { 0 });
        let mounting = self.mounted != Some(mount_key);
        self.mounted = Some(mount_key);

        let has_text = !self.stream.committed.is_empty() || !self.stream.tentative.is_empty();

        let element = if is_live {
            let working = live_notice.is_none() && self.phase == StreamPhase::Working;
            let notice_text = live_notice.as_ref().filter(|_| !has_text).map(|n| {
                notice_explanation(n.code).unwrap_or_else(|| n.detail.clone().unwrap_or_default())
            });
            let loading_notice =
                live_notice.is_none() && self.model_load_slow && !working && !has_text;
            let open = if live_notice.is_some() {
                has_text || notice_text.is_some()
            } else {
                has_text || loading_notice || (self.load_notice_shown && !working)
            };
            let collapsed = working && !has_text;

            let (w, r) = if let (Some(_), false, Some(nw)) = (&live_notice, open, notice_w) {
                (nw, 24.0)
            } else if open {
                (OPEN_W, 16.0)
            } else if collapsed {
                (WORK_W, 18.0)
            } else {
                (PILL_W, 24.0)
            };
            let w = w.min(max_w);
            let open_v = if open { 1.0 } else { 0.0 };
            if mounting {
                self.width.snap(w);
                self.radius.snap(r);
                self.open.snap(open_v);
                self.text_opacity.snap(open_v);
                self.card_opacity = Tween::new(0.0, MORPH_MS, MORPH);
                self.card_opacity.play(0.0, 1.0, now);
                self.leaving = false;
                self.pinned = true;
            } else {
                self.width.set(w, now);
                self.radius.set(r, now);
                self.open.set(open_v, now);
                self.text_opacity.set(open_v, now);
            }
            // `.scard.leaving` fades a notice out after hide-overlay; dropping
            // the class (a re-show mid-fade) snaps back, as CSS does.
            if !self.is_visible {
                self.card_opacity
                    .set_with(0.0, Duration::from_millis(240), EASE, now);
                self.leaving = true;
            } else if self.leaving {
                self.leaving = false;
                self.card_opacity.snap(1.0);
            }

            // Stick to the newest line unless the user scrolled up to read.
            if self.check_pin {
                self.check_pin = false;
                let max = self.scroll.max_offset().y.as_f32();
                let off = -self.scroll.offset().y.as_f32();
                self.pinned = max - off <= 16.0;
            }
            if self.stream_dirty {
                self.stream_dirty = false;
                if self.pinned {
                    self.scroll.scroll_to_bottom();
                }
            }

            let row = if let Some(n) = &live_notice {
                self.notice_row(&f, n, notice_title.clone())
                    .into_any_element()
            } else if working {
                let label = if self.work_kind == StreamWorkKind::Polishing {
                    t("overlay.processing")
                } else {
                    self.transcribing_label()
                };
                self.working_row(&f, label, cx).into_any_element()
            } else {
                self.listening_row(&f, open, cx).into_any_element()
            };
            let show_caret = !working && !loading_notice && live_notice.is_none();
            let region = self.text_region(&f, loading_notice, notice_text, show_caret);
            let card = self
                .card(&f, live_notice.is_some(), cx)
                .on_scroll(cx.listener(|this, _, _, cx| {
                    this.check_pin = true;
                    cx.notify();
                }));
            let card = if self.position == OverlayPosition::Top {
                card.flex_col_reverse()
            } else {
                card
            };
            card.child(region).child(row).into_any_element()
        } else {
            // Minimal: one row at a time; the pill morphs its width between them.
            let working = matches!(
                self.state,
                OverlayState::Transcribing | OverlayState::Processing
            );
            let w = match notice_w {
                Some(nw) => nw,
                None if working && self.is_visible => WORK_W,
                None => REST_W,
            }
            .min(max_w);
            if mounting {
                self.width.snap(w);
                self.radius.snap(24.0);
                self.card_opacity = Tween::new(1.0, Duration::from_millis(200), EASE_OUT);
            } else {
                self.width.set(w, now);
                self.radius.set(24.0, now);
            }
            // `.ov-fade`: the whole pill fades out with a notice.
            self.card_opacity.set_with(
                if self.is_visible { 1.0 } else { 0.0 },
                Duration::from_millis(200),
                EASE_OUT,
                now,
            );
            let row = if let Some(n) = &shown_notice {
                self.notice_row(&f, n, notice_title.clone())
                    .into_any_element()
            } else if working {
                let label = if self.state == OverlayState::Processing {
                    t("overlay.processing")
                } else {
                    self.transcribing_label()
                };
                self.working_row(&f, label, cx).into_any_element()
            } else {
                self.listening_row(&f, false, cx).into_any_element()
            };
            self.card(&f, shown_notice.is_some(), cx)
                .child(row)
                .into_any_element()
        };

        // Loops (dot, spinner, caret, arming bars) run while anything shows.
        window.request_animation_frame();
        stage.child(element)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_heights_match_the_css_clamp() {
        assert_eq!(bar_height(0.0), 3.0);
        assert_eq!(bar_height(1.0), 18.0);
        assert_eq!(bar_height(5.0), 18.0);
        assert_eq!(bar_height(-1.0), 3.0);
        let mid = bar_height(0.5);
        assert!((mid - (3.0 + 0.5f32.powf(0.7) * 15.0)).abs() < 1e-5);
    }

    #[test]
    fn formats_the_timer() {
        assert_eq!(fmt_time(0), "0:00");
        assert_eq!(fmt_time(9), "0:09");
        assert_eq!(fmt_time(75), "1:15");
        assert_eq!(fmt_time(600), "10:00");
    }

    #[test]
    fn parses_every_backend_state() {
        for s in [
            "recording",
            "streaming",
            "transcribing",
            "processing",
            "notice",
            "live_notice",
        ] {
            assert!(OverlayState::parse(s).is_some(), "{s}");
        }
        assert!(OverlayState::parse("bogus").is_none());
    }

    #[test]
    fn every_notice_has_a_title_key() {
        // Keys must exist in the English bundle (t() echoes unknown keys).
        for code in [
            NoticeCode::TranscriptionFailed,
            NoticeCode::PasteFailed,
            NoticeCode::PasteBlockedElevated,
            NoticeCode::NoMicrophone,
            NoticeCode::MicrophoneSilent,
            NoticeCode::MicPermissionDenied,
            NoticeCode::RecordingFailed,
            NoticeCode::ModelLoadFailed,
            NoticeCode::NoModelSelected,
            NoticeCode::PostProcessFailed,
            NoticeCode::FileTranscriptionFailed,
            NoticeCode::FilePostProcessFailed,
        ] {
            let key = notice_title_key(code);
            assert_ne!(t(key), key, "{code:?}");
            if let Some(text) = notice_explanation(code) {
                assert!(!text.starts_with("errors."), "{code:?}: {text}");
            }
        }
    }
}
