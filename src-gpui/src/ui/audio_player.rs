//! Recording playback (React `components/ui/AudioPlayer.tsx`).
//!
//! React played history recordings through an `<audio>` element, with the
//! file path from `commands.getAudioFilePath` (via the asset protocol, or a
//! blob on Linux). Here the file is played natively with rodio.
//!
//! One [`engine`] thread owns the output stream and plays one file at a time,
//! so starting one player pauses whichever was playing (React's
//! `AudioPlayerGroup`). Each [`AudioPlayer`] view keeps its own position and
//! polls the engine while it is the one playing.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    canvas, div, prelude::*, px, relative, Bounds, Context, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, SharedString, Window,
};
use gpui_component::{ActiveTheme as _, Icon, IconName};

use crate::runtime::AppHandle;

/// Resolves the file to play, off the main thread. Called on first play.
pub type LoadRequest = Arc<dyn Fn(&AppHandle) -> Option<PathBuf> + Send + Sync>;

/// How often a playing view re-reads the engine position.
const POLL_INTERVAL: Duration = Duration::from_millis(50);

static NEXT_PLAYER_ID: AtomicU64 = AtomicU64::new(1);

pub struct AudioPlayer {
    id: u64,
    load: LoadRequest,
    path: Option<PathBuf>,
    loading: bool,
    playing: bool,
    duration: f32,
    current_time: f32,
    dragging: bool,
    /// Sequence number of this player's latest play command.
    play_seq: u64,
    track_bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl AudioPlayer {
    /// A player that resolves its file with `load` when play is first pressed.
    pub fn new(load: LoadRequest, _cx: &mut Context<Self>) -> Self {
        Self {
            id: NEXT_PLAYER_ID.fetch_add(1, Ordering::Relaxed),
            load,
            path: None,
            loading: false,
            playing: false,
            duration: 0.0,
            current_time: 0.0,
            dragging: false,
            play_seq: 0,
            track_bounds: Rc::new(Cell::new(Bounds::default())),
        }
    }

    /// A player for a file already on disk.
    pub fn with_path(path: PathBuf, cx: &mut Context<Self>) -> Self {
        let p = path.clone();
        let mut this = Self::new(Arc::new(move |_| Some(p.clone())), cx);
        this.path = Some(path);
        this
    }

    fn toggle_play(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        if self.playing {
            engine::send(engine::Command::Pause { owner: self.id });
            self.playing = false;
            cx.notify();
            return;
        }
        match self.path.clone() {
            Some(path) => self.start(path, cx),
            None => {
                self.loading = true;
                cx.notify();
                let load = self.load.clone();
                let this = cx.entity().downgrade();
                crate::ui::spawn_backend(
                    cx,
                    move |app| load(app),
                    move |path, cx| {
                        let _ = this.update(cx, |this, cx| {
                            this.loading = false;
                            match path {
                                Some(path) => {
                                    this.path = Some(path.clone());
                                    this.start(path, cx);
                                }
                                None => log::error!("Failed to get audio file path"),
                            }
                            cx.notify();
                        });
                    },
                );
            }
        }
    }

    fn start(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        // An ended `<audio>` restarts from the top.
        let at_end = self.duration > 0.0 && self.duration - self.current_time < 0.1;
        let start_at = if at_end { 0.0 } else { self.current_time };
        self.play_seq = engine::play(self.id, path, Duration::from_secs_f32(start_at.max(0.0)));
        self.playing = true;
        self.current_time = start_at;
        cx.notify();
        self.poll(cx);
    }

    /// Follow the engine while this player is the one playing.
    fn poll(&mut self, cx: &mut Context<Self>) {
        let seq = self.play_seq;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(POLL_INTERVAL).await;
            let snap = engine::snapshot();
            let keep_going = this
                .update(cx, |this, cx| {
                    if !this.playing {
                        return false;
                    }
                    if snap.play_seq < seq {
                        // The engine has not picked our command up yet.
                        return true;
                    }
                    if snap.play_seq > seq || this.play_seq != seq {
                        // Another player (or a newer play of ours) took over.
                        if this.play_seq == seq {
                            this.playing = false;
                            cx.notify();
                        }
                        return false;
                    }
                    if let Some(err) = &snap.error {
                        log::error!("Playback failed: {err}");
                        this.playing = false;
                        cx.notify();
                        return false;
                    }
                    if snap.duration > 0.0 {
                        this.duration = snap.duration;
                    }
                    if !this.dragging {
                        this.current_time = snap.position;
                    }
                    if snap.ended {
                        this.playing = false;
                        this.current_time = this.duration;
                    }
                    cx.notify();
                    this.playing
                })
                .unwrap_or(false);
            if !keep_going {
                break;
            }
        })
        .detach();
    }

    fn fraction_at(&self, x: Pixels) -> f32 {
        let b = self.track_bounds.get();
        let w = f32::from(b.size.width);
        if w <= 0.0 {
            return 0.0;
        }
        ((f32::from(x) - f32::from(b.origin.x)) / w).clamp(0.0, 1.0)
    }

    fn seek_to_fraction(&mut self, fraction: f32, commit: bool, cx: &mut Context<Self>) {
        if self.duration <= 0.0 {
            return;
        }
        self.current_time = fraction * self.duration;
        if commit && self.playing {
            engine::send(engine::Command::Seek {
                owner: self.id,
                to: Duration::from_secs_f32(self.current_time),
            });
        }
        cx.notify();
    }

    fn progress_percent(&self) -> f32 {
        progress_percent(self.current_time, self.duration)
    }
}

impl Drop for AudioPlayer {
    fn drop(&mut self) {
        if self.playing {
            engine::send(engine::Command::Stop { owner: self.id });
        }
    }
}

/// `m:ss`, as the React player showed it.
pub fn format_time(secs: f32) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "0:00".into();
    }
    let total = secs.floor() as u64;
    format!("{}:{:02}", total / 60, total % 60)
}

/// Playhead position in percent; snaps to 100 within 0.1s of the end.
pub fn progress_percent(current: f32, duration: f32) -> f32 {
    if duration <= 0.0 {
        return 0.0;
    }
    if duration - current < 0.1 {
        return 100.0;
    }
    (current / duration * 100.0).clamp(0.0, 100.0)
}

impl Render for AudioPlayer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let pct = self.progress_percent();
        let bounds_cell = self.track_bounds.clone();
        let icon = if self.playing {
            IconName::Pause
        } else {
            IconName::Play
        };

        let track = div()
            .id(SharedString::from(format!("audio-track-{}", self.id)))
            .flex_1()
            .min_w_0()
            .h(px(14.))
            .flex()
            .items_center()
            .cursor_pointer()
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(4.))
                    .rounded(px(4.))
                    .bg(theme.border)
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .h_full()
                            .rounded(px(4.))
                            .w(relative(pct / 100.0))
                            .bg(theme.primary),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(-4.))
                            .left(relative(pct / 100.0))
                            .ml(px(-6.))
                            .size(px(12.))
                            .rounded_full()
                            .bg(theme.primary),
                    )
                    .child(
                        canvas(move |b, _, _| bounds_cell.set(b), |_, _, _, _| {})
                            .absolute()
                            .size_full(),
                    ),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    this.dragging = true;
                    let f = this.fraction_at(ev.position.x);
                    this.seek_to_fraction(f, false, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                if this.dragging && ev.dragging() {
                    let f = this.fraction_at(ev.position.x);
                    this.seek_to_fraction(f, false, cx);
                }
            }))
            .capture_any_mouse_up(cx.listener(|this, _, _, cx| {
                if this.dragging {
                    this.dragging = false;
                    let f = this.progress_percent() / 100.0;
                    this.seek_to_fraction(f, true, cx);
                }
            }));

        div()
            .flex()
            .items_center()
            .gap_3()
            .w_full()
            .child(
                div()
                    .id(SharedString::from(format!("audio-play-{}", self.id)))
                    .cursor_pointer()
                    .text_color(theme.foreground)
                    .when(self.loading, |el| el.opacity(0.5))
                    .hover(|el| el.text_color(theme.primary))
                    .child(Icon::new(icon).size(px(20.)))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_play(cx))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .min_w(px(30.))
                            .text_color(theme.muted_foreground)
                            .child(format_time(self.current_time)),
                    )
                    .child(track)
                    .child(
                        div()
                            .text_xs()
                            .min_w(px(30.))
                            .text_color(theme.muted_foreground)
                            .child(format_time(self.duration)),
                    ),
            )
    }
}

/// The playback thread. The output stream is not `Send` on every platform,
/// so it lives on its own thread and is driven by commands.
mod engine {
    use std::fs::File;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Mutex, OnceLock};
    use std::time::Duration;

    use rodio::{DeviceSinkBuilder, MixerDeviceSink, Player, Source};

    pub enum Command {
        Play {
            seq: u64,
            owner: u64,
            path: PathBuf,
            start_at: Duration,
        },
        Pause {
            owner: u64,
        },
        Seek {
            owner: u64,
            to: Duration,
        },
        Stop {
            owner: u64,
        },
    }

    #[derive(Clone, Default)]
    pub struct Snapshot {
        /// The latest play command the engine has handled. A view whose own
        /// play is older has been replaced by another player.
        pub play_seq: u64,
        pub position: f32,
        pub duration: f32,
        pub ended: bool,
        pub error: Option<String>,
    }

    struct Engine {
        tx: flume::Sender<Command>,
        state: Mutex<Snapshot>,
    }

    fn engine() -> &'static Engine {
        static ENGINE: OnceLock<Engine> = OnceLock::new();
        ENGINE.get_or_init(|| {
            let (tx, rx) = flume::unbounded();
            std::thread::Builder::new()
                .name("audio-player".into())
                .spawn(move || run(rx))
                .expect("spawn audio player thread");
            Engine {
                tx,
                state: Mutex::new(Snapshot::default()),
            }
        })
    }

    /// Start (or resume) `owner` playing `path`. Returns the command's
    /// sequence number.
    pub fn play(owner: u64, path: PathBuf, start_at: Duration) -> u64 {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        send(Command::Play {
            seq,
            owner,
            path,
            start_at,
        });
        seq
    }

    pub fn send(cmd: Command) {
        let _ = engine().tx.send(cmd);
    }

    pub fn snapshot() -> Snapshot {
        engine().state.lock().unwrap().clone()
    }

    fn update(f: impl FnOnce(&mut Snapshot)) {
        f(&mut engine().state.lock().unwrap());
    }

    struct Active {
        owner: u64,
        // Keep the stream alive as long as the player.
        _sink: MixerDeviceSink,
        player: Player,
        duration: f32,
    }

    fn wav_duration(path: &Path) -> Option<f32> {
        let reader = hound::WavReader::open(path).ok()?;
        let spec = reader.spec();
        Some(reader.duration() as f32 / spec.sample_rate as f32)
    }

    fn open(owner: u64, path: &Path, start_at: Duration) -> Result<Active, String> {
        let mut sink = DeviceSinkBuilder::from_default_device()
            .map_err(|e| e.to_string())?
            .with_buffer_size(rodio::cpal::BufferSize::Default)
            .open_stream()
            .map_err(|e| e.to_string())?;
        sink.log_on_drop(false);
        let file = File::open(path).map_err(|e| e.to_string())?;
        let decoder = rodio::Decoder::try_from(file).map_err(|e| e.to_string())?;
        let duration = decoder
            .total_duration()
            .map(|d| d.as_secs_f32())
            .or_else(|| wav_duration(path))
            .unwrap_or(0.0);
        let player = Player::connect_new(sink.mixer());
        player.append(decoder);
        if !start_at.is_zero() {
            let _ = player.try_seek(start_at);
        }
        player.play();
        Ok(Active {
            owner,
            _sink: sink,
            player,
            duration,
        })
    }

    fn run(rx: flume::Receiver<Command>) {
        let mut active: Option<Active> = None;
        loop {
            let timeout = if active.is_some() {
                Duration::from_millis(30)
            } else {
                Duration::from_secs(3600)
            };
            match rx.recv_timeout(timeout) {
                Ok(Command::Play {
                    seq,
                    owner,
                    path,
                    start_at,
                }) => {
                    // Resume in place when the same player un-pauses.
                    if let Some(a) = active.as_mut().filter(|a| a.owner == owner) {
                        let _ = a.player.try_seek(start_at);
                        a.player.play();
                        update(|s| {
                            s.play_seq = seq;
                            s.ended = false;
                            s.error = None;
                        });
                        continue;
                    }
                    active = None;
                    match open(owner, &path, start_at) {
                        Ok(a) => {
                            let duration = a.duration;
                            active = Some(a);
                            update(|s| {
                                *s = Snapshot {
                                    play_seq: seq,
                                    position: start_at.as_secs_f32(),
                                    duration,
                                    ended: false,
                                    error: None,
                                }
                            });
                        }
                        Err(e) => update(|s| {
                            *s = Snapshot {
                                play_seq: seq,
                                error: Some(e),
                                ..Default::default()
                            }
                        }),
                    }
                }
                Ok(Command::Pause { owner }) => {
                    if let Some(a) = active.as_ref().filter(|a| a.owner == owner) {
                        a.player.pause();
                    }
                }
                Ok(Command::Seek { owner, to }) => {
                    if let Some(a) = active.as_ref().filter(|a| a.owner == owner) {
                        let _ = a.player.try_seek(to);
                        update(|s| s.position = to.as_secs_f32());
                    }
                }
                Ok(Command::Stop { owner }) => {
                    if active.as_ref().is_some_and(|a| a.owner == owner) {
                        active = None;
                        update(|s| {
                            s.position = 0.0;
                            s.ended = false;
                        });
                    }
                }
                Err(flume::RecvTimeoutError::Timeout) => {}
                Err(flume::RecvTimeoutError::Disconnected) => break,
            }
            if let Some(a) = active.as_ref() {
                if a.player.empty() {
                    // Finished: release the output device.
                    let duration = a.duration;
                    active = None;
                    update(|s| {
                        s.position = duration;
                        s.ended = true;
                    });
                } else {
                    let pos = a.player.get_pos().as_secs_f32();
                    update(|s| s.position = pos);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_time_like_react() {
        assert_eq!(format_time(0.0), "0:00");
        assert_eq!(format_time(9.9), "0:09");
        assert_eq!(format_time(75.2), "1:15");
        assert_eq!(format_time(f32::NAN), "0:00");
    }

    #[test]
    fn progress_snaps_at_end() {
        assert_eq!(progress_percent(0.0, 0.0), 0.0);
        assert_eq!(progress_percent(5.0, 10.0), 50.0);
        assert_eq!(progress_percent(9.95, 10.0), 100.0);
    }
}
