//! The onboarding flow (React `OnboardingFlow.tsx` + `StandaloneScreens.tsx`'s
//! `ReplaceModel`): screen order, navigation, the model pick and its
//! download, and saving progress so a relaunch resumes.

use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable as _,
    IntoElement, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState, TextareaState};

use super::catalog::{CatalogModel, ModelCatalog};
use super::models::{DownloadState, Models};
use super::store::{Lessons, Progress, Step, STEP_ORDER};
use crate::actions::{TranscriptionCompleteEvent, TranscriptionOutcome};
use crate::settings::ShortcutActivation;
use crate::transcription_coordinator::{RecordingPhase, RecordingStateEvent};
use crate::ui::events::{EventHub, EventPayload};
use crate::ui::permissions::Permissions;
use crate::ui::state::AppState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowMode {
    /// First-run onboarding.
    Flow,
    /// A returning user replacing a retired model: just the Model screen.
    Replace,
}

pub enum FlowEvent {
    /// The last screen closed (or the replacement model is in use).
    Done,
    /// Replace mode's Back: return to the migration screen.
    Back,
}

impl EventEmitter<FlowEvent> for OnboardingFlow {}

/* ---------------- Try it's engine state (React `useTryEngine`) ---------------- */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Hold,
    Tap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Listening,
    Typing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TakeResult {
    None,
    Done(Way),
    Finale,
    NothingTyped,
    Silent,
    NoWords,
}

/// Try it's screen: practising, or All set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Try,
    Set,
}

const ADVANCE: Duration = Duration::from_millis(2000);
const NO_WORDS: Duration = Duration::from_millis(5000);
/// Slack past the hold threshold before calling it a hold.
const HOLD_MARGIN_MS: u64 = 150;
const WAIT_AFTER: Duration = Duration::from_millis(400);

pub struct TryState {
    pub take: Option<Way>,
    pub phase: Phase,
    pub keys_down: bool,
    pub result: TakeResult,
    pub slow_wait: Option<f64>,
    pub waiting: bool,
    pub fives: u32,
    pub stage: Stage,
    locked: bool,
    /// Bumped per take/result, to drop stale timers.
    generation: u64,
}

impl TryState {
    fn new(finished: bool) -> Self {
        Self {
            take: None,
            phase: Phase::Idle,
            keys_down: false,
            result: TakeResult::None,
            slow_wait: None,
            waiting: false,
            fives: 0,
            stage: if finished { Stage::Set } else { Stage::Try },
            locked: false,
            generation: 0,
        }
    }
}

/* ---------------- the flow ---------------- */

pub struct OnboardingFlow {
    pub(super) mode: FlowMode,
    pub(super) preview: bool,
    pub(super) p: Progress,
    pub(super) download_failed: bool,
    pub(super) permissions: Entity<Permissions>,
    pub(super) models: Entity<Models>,
    decided_start: bool,
    activation_set: bool,
    /// The info id being made active, so it's asked once.
    selecting: Option<String>,
    /// Replace mode: a finished pick being selected.
    finishing: bool,
    /// The UI language before a preview, restored after.
    ui_language_before: String,
    // Welcome
    pub(super) lang_input: Entity<InputState>,
    pub(super) lang_menu_open: bool,
    // Model
    pub(super) show_all: bool,
    pub(super) model_input: Entity<InputState>,
    // Demo
    pub(super) demo_way: Way,
    // Try it
    pub(super) t: TryState,
    pub(super) note: Entity<TextareaState>,
    pub(super) note_focused: bool,
    /// The note's text when the take started, to see if words landed.
    note_before: String,
    pub(super) focus: FocusHandle,
    /// Permissions: the microphone row says to turn it on in Settings.
    pub(super) mic_in_settings: std::rc::Rc<std::cell::Cell<bool>>,
    /// A download was seen in progress, so "Ready" may show.
    pub(super) download_seen: std::cell::Cell<bool>,
    _subscriptions: Vec<Subscription>,
}

impl OnboardingFlow {
    pub fn new(
        mode: FlowMode,
        preview: Option<Step>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let is_preview = preview.is_some();
        let app = crate::runtime::AppHandle::global().clone();
        let mut p = if is_preview {
            Progress::fresh()
        } else {
            Progress::load(&app)
        };
        if let Some(step) = preview {
            p.step = step;
        }
        if mode == FlowMode::Replace {
            // Seed with saved spoken languages, if any.
            let spoken = AppState::settings(cx).spoken_languages;
            p = Progress::fresh();
            if !spoken.is_empty() {
                p.languages = spoken;
            }
            p.step = Step::Model;
        }
        let permissions = Permissions::create(is_preview, cx);
        let models = Models::global(cx);
        let lang_input = cx.new(|cx| InputState::new(window, cx));
        let model_input = cx.new(|cx| InputState::new(window, cx));
        let note = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(crate::ui::i18n::t("onboarding.try.placeholder"))
        });
        let hub = EventHub::global(cx);
        let mut subs = vec![
            cx.observe(&permissions, |_, _, cx| cx.notify()),
            cx.observe(&models, |this, _, cx| {
                this.effects(cx);
                cx.notify();
            }),
            cx.observe(&AppState::global(cx), |this, _, cx| {
                this.effects(cx);
                cx.notify();
            }),
            cx.subscribe(&lang_input, |_, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&model_input, |_, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&hub, |this, _, ev: &EventPayload, cx| this.on_event(ev, cx)),
            cx.observe_window_activation(window, |_, _, cx| cx.notify()),
        ];
        subs.push(cx.subscribe_in(
            &lang_input,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.welcome_enter(window, cx);
                }
            },
        ));
        let mut this = Self {
            mode,
            preview: is_preview,
            p,
            download_failed: false,
            permissions,
            models,
            decided_start: false,
            activation_set: false,
            selecting: None,
            finishing: false,
            ui_language_before: crate::ui::i18n::locale(),
            lang_input,
            lang_menu_open: false,
            show_all: false,
            model_input,
            demo_way: Way::Hold,
            t: TryState::new(preview == Some(Step::Done)),
            note,
            note_focused: false,
            note_before: String::new(),
            focus: cx.focus_handle(),
            mic_in_settings: Default::default(),
            download_seen: Default::default(),
            _subscriptions: subs,
        };
        if this.p.step == Step::Done {
            this.t.stage = Stage::Set;
        }
        this.effects(cx);
        this.start_demo_loop(cx);
        let first = this.p.step;
        this.entered(first, cx);
        this
    }

    /* ---------- progress ---------- */

    pub(super) fn set(&mut self, f: impl FnOnce(&mut Progress), cx: &mut Context<Self>) {
        f(&mut self.p);
        if !self.preview && self.mode == FlowMode::Flow {
            let snapshot = self.p.clone();
            crate::ui::spawn_backend(cx, move |app| snapshot.save(app), |_, _| {});
        }
        cx.notify();
    }

    pub(super) fn catalog(&self, cx: &App) -> ModelCatalog {
        self.models.read(cx).catalog(&self.p.languages, cx)
    }

    pub(super) fn download_state(
        &self,
        catalog: &ModelCatalog,
        model: Option<&CatalogModel>,
        cx: &App,
    ) -> DownloadState {
        if self.preview {
            return DownloadState::None;
        }
        let failed = self
            .download_failed
            .then_some(self.p.download_id.as_deref())
            .flatten();
        self.models.read(cx).state_for(catalog, model, failed)
    }

    /// The picked model (on disk or downloading).
    pub(super) fn downloaded(&self, catalog: &ModelCatalog) -> Option<&'static CatalogModel> {
        self.p
            .download_id
            .as_deref()
            .and_then(|id| catalog.by_id(id))
    }

    /* ---------- effects (React useEffects) ---------- */

    fn effects(&mut self, cx: &mut Context<Self>) {
        if self.preview {
            return;
        }
        let catalog = self.catalog(cx);

        // Once models load: start from an on-disk model if there is one, or
        // flag a download interrupted by a quit.
        if !self.decided_start && !catalog.offered.is_empty() {
            self.decided_start = true;
            if let Some(id) = self.p.download_id.clone() {
                if let Some(model) = catalog.by_id(&id) {
                    if self.download_state(&catalog, Some(model), cx) == DownloadState::None {
                        self.download_failed = true;
                    }
                }
            } else {
                let on_disk: Vec<&'static CatalogModel> = catalog
                    .offered
                    .iter()
                    .copied()
                    .filter(|m| catalog.info_for(m).is_some_and(|i| i.is_downloaded))
                    .collect();
                if !on_disk.is_empty() && self.mode == FlowMode::Flow {
                    let selected = catalog.catalog_for(&AppState::settings(cx).selected_model);
                    let chosen = selected
                        .filter(|s| on_disk.iter().any(|m| m.id == s.id))
                        .or_else(|| on_disk.iter().copied().find(|m| catalog.is_pick(&m.id)))
                        .unwrap_or(on_disk[0]);
                    let id = chosen.id.clone();
                    self.set(|p| p.download_id = Some(id), cx);
                }
            }
        }

        // Select the picked model as soon as it's on disk, so Try it can use it.
        if let Some(info) = self
            .downloaded(&catalog)
            .and_then(|m| catalog.info_for(m))
            .filter(|i| i.is_downloaded)
            .cloned()
        {
            let current = self.models.read(cx).current_model.clone();
            match self.mode {
                FlowMode::Flow => {
                    if current != info.id && self.selecting.as_deref() != Some(&info.id) {
                        self.selecting = Some(info.id.clone());
                        let this = cx.entity().downgrade();
                        self.models.update(cx, |m, cx| {
                            m.select(info.id.clone(), cx, move |_, cx| {
                                let _ = this.update(cx, |f, _| f.selecting = None);
                            })
                        });
                    }
                }
                FlowMode::Replace => {
                    let ready = self.models.read(cx).state_of(&info.id) == DownloadState::Ready;
                    if ready && !self.finishing {
                        self.finishing = true;
                        let this = cx.entity().downgrade();
                        self.models.update(cx, |m, cx| {
                            m.select(info.id.clone(), cx, move |ok, cx| {
                                let _ = this.update(cx, |_, cx| {
                                    if ok {
                                        // Not a first run: leave no progress behind.
                                        crate::ui::spawn_backend(cx, Progress::clear, |_, _| {});
                                        cx.emit(FlowEvent::Done);
                                    }
                                });
                            })
                        });
                    }
                }
            }
        }

        // Demo and Try it teach hold and tap, which only hold_or_toggle supports.
        if !self.activation_set && self.mode == FlowMode::Flow {
            self.activation_set = true;
            if AppState::settings(cx).shortcut_activation != ShortcutActivation::HoldOrToggle {
                AppState::apply(cx, |app| {
                    crate::shortcut::change_shortcut_activation_setting(
                        app.clone(),
                        ShortcutActivation::HoldOrToggle,
                    )
                });
            }
        }
    }

    /* ---------- navigation ---------- */

    pub(super) fn steps(&self, cx: &App) -> Vec<Step> {
        let needed = self.permissions.read(cx).needed;
        STEP_ORDER
            .into_iter()
            .filter(|s| *s != Step::Permissions || needed || self.p.welcome_back)
            .collect()
    }

    pub(super) fn step(&self, cx: &App) -> Step {
        let steps = self.steps(cx);
        if steps.contains(&self.p.step) {
            self.p.step
        } else {
            steps[0]
        }
    }

    pub(super) fn progress(&self, cx: &App) -> Option<(usize, usize)> {
        if self.mode == FlowMode::Replace {
            return None;
        }
        let steps = self.steps(cx);
        let step = self.step(cx);
        Some((
            steps.iter().position(|s| *s == step).unwrap_or(0),
            steps.len(),
        ))
    }

    /// Reaching return_to ends the detour.
    pub(super) fn go(&mut self, to: Step, cx: &mut Context<Self>) {
        self.set(
            |p| {
                if p.return_to == Some(to) {
                    p.return_to = None;
                }
                p.step = to;
            },
            cx,
        );
        if to == Step::Done {
            self.t.stage = Stage::Set;
        } else if to == Step::Try {
            self.t.stage = Stage::Try;
        }
        self.entered(to, cx);
    }

    /// Demo and Try it need working shortcuts (and Try it, typing). Normally
    /// on since Permissions; repeated for when that screen was skipped.
    fn entered(&mut self, step: Step, cx: &mut Context<Self>) {
        if self.preview || self.mode != FlowMode::Flow {
            return;
        }
        match step {
            Step::Demo => crate::ui::permissions::initialize_shortcuts(cx),
            Step::Try | Step::Done => crate::ui::permissions::initialize_input(cx),
            _ => {}
        }
    }

    /// Next screen, or back to All set after a detour from its panel.
    pub(super) fn onward(&mut self, cx: &mut Context<Self>) {
        if let Some(to) = self.p.return_to {
            self.go(to, cx);
        } else {
            self.next(cx);
        }
    }

    pub(super) fn next(&mut self, cx: &mut Context<Self>) {
        let steps = self.steps(cx);
        let i = steps.iter().position(|s| *s == self.step(cx)).unwrap_or(0);
        if i + 1 < steps.len() {
            self.go(steps[i + 1], cx);
        } else {
            self.finish(cx);
        }
    }

    pub(super) fn back(&mut self, cx: &mut Context<Self>) {
        if self.mode == FlowMode::Replace {
            cx.emit(FlowEvent::Back);
            return;
        }
        let steps = self.steps(cx);
        let i = steps.iter().position(|s| *s == self.step(cx)).unwrap_or(0);
        if i > 0 {
            self.go(steps[i - 1], cx);
        }
    }

    pub(super) fn finish(&mut self, cx: &mut Context<Self>) {
        if self.preview {
            cx.emit(FlowEvent::Done);
            return;
        }
        // Saved only now: each login item change posts a macOS notification.
        let at_login = self.p.at_login;
        let this = cx.entity().downgrade();
        crate::ui::spawn_backend(
            cx,
            move |app| {
                if let Err(e) = crate::shortcut::change_autostart_setting(app.clone(), at_login) {
                    log::warn!("Failed to save autostart: {e}");
                }
                crate::commands::complete_onboarding(app.clone())
            },
            move |r, cx| {
                if let Err(e) = r {
                    log::error!("Failed to complete onboarding: {e}");
                }
                AppState::reload(cx);
                let _ = this.update(cx, |_, cx| cx.emit(FlowEvent::Done));
                // After Settings replaces the flow, so Welcome doesn't flash.
                crate::ui::spawn_backend(cx, Progress::clear, |_, _| {});
            },
        );
    }

    /* ---------- the model pick ---------- */

    pub(super) fn choose_model(&mut self, id: String, cx: &mut Context<Self>) {
        if self.mode == FlowMode::Replace {
            if !self.download_pick(&id, cx) {
                return;
            }
            self.finishing = false;
            self.set(
                |p| {
                    p.model_id = Some(id.clone());
                    p.download_id = Some(id);
                },
                cx,
            );
            self.effects(cx);
            return;
        }
        self.start_model(id, cx);
        self.onward(cx);
    }

    pub(super) fn start_model(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.preview {
            self.download_pick(&id, cx);
        }
        self.set(
            |p| {
                p.model_id = Some(id.clone());
                p.download_id = Some(id);
            },
            cx,
        );
    }

    /// Cancel the previous pick's download and start this one unless it's
    /// on disk. False when the app doesn't offer the model (`downloadPick`).
    fn download_pick(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let catalog = self.catalog(cx);
        let Some(model) = catalog.by_id(id) else {
            return false;
        };
        let Some(info) = catalog.info_for(model).cloned() else {
            return false;
        };
        if let Some(prev) = self.p.download_id.as_deref().and_then(|d| catalog.by_id(d)) {
            if let Some(prev_info) = catalog.info_for(prev) {
                let downloading = matches!(
                    self.download_state(&catalog, Some(prev), cx),
                    DownloadState::Downloading { .. }
                );
                if prev_info.id != info.id && downloading {
                    let pid = prev_info.id.clone();
                    self.models.update(cx, |m, cx| m.cancel(pid, cx));
                }
            }
        }
        // A new pick, or a retry after a failed download.
        let failed = self.download_state(&catalog, Some(model), cx) == DownloadState::Failed;
        if !info.is_downloaded && (self.p.download_id.as_deref() != Some(id) || failed) {
            self.start_download(model, info.id.clone(), cx);
        }
        true
    }

    /// Download a model; if it stops while it's still the pick, say so.
    fn start_download(
        &mut self,
        model: &'static CatalogModel,
        info_id: String,
        cx: &mut Context<Self>,
    ) {
        self.download_failed = false;
        let this = cx.entity().downgrade();
        let catalog_id = model.id.clone();
        let check_id = info_id.clone();
        self.models.update(cx, |m, cx| {
            m.download(info_id, cx, move |ok, cx| {
                let _ = this.update(cx, |f, cx| {
                    let done = f
                        .models
                        .read(cx)
                        .info(&check_id)
                        .is_some_and(|i| i.is_downloaded);
                    if !ok && !done && f.p.download_id.as_deref() == Some(&catalog_id) {
                        f.download_failed = true;
                        cx.notify();
                    }
                });
            })
        });
    }

    pub(super) fn retry_download(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.p.download_id.clone() {
            self.start_model(id, cx);
        }
    }

    /* ---------- Welcome ---------- */

    pub(super) fn set_languages(&mut self, next: Vec<String>, cx: &mut Context<Self>) {
        // A model picked for other languages no longer counts as the pick.
        let still_fits = self
            .p
            .model_id
            .as_deref()
            .and_then(|id| {
                super::catalog::curated_asr()
                    .into_iter()
                    .find(|m| m.id == id)
            })
            .is_none_or(|m| next.iter().all(|l| super::catalog::matches_language(m, l)));
        self.set(
            |p| {
                p.languages = next;
                if !still_fits {
                    p.model_id = None;
                }
            },
            cx,
        );
    }

    pub(super) fn toggle_language(
        &mut self,
        code: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut next = self.p.languages.clone();
        if let Some(i) = next.iter().position(|c| c == code) {
            next.remove(i);
        } else {
            next.push(code.to_string());
        }
        self.set_languages(next, cx);
        self.lang_input.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
    }

    fn welcome_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(first) = self.language_matches(cx).first().cloned() {
            self.toggle_language(&first, window, cx);
        }
    }

    pub(super) fn save_languages(&mut self, cx: &mut Context<Self>) {
        if self.preview {
            return;
        }
        let languages = self.p.languages.clone();
        let chinese = languages.iter().any(|l| is_chinese(l));
        let script = self.p.script.setting();
        // The model's own Language stays as is; effective_language uses these.
        AppState::apply(cx, move |app| {
            crate::shortcut::change_spoken_languages_setting(app.clone(), languages)?;
            if chinese {
                crate::shortcut::change_chinese_script_setting(app.clone(), script)?;
            }
            Ok(())
        });
    }

    pub(super) fn change_ui_language(&mut self, code: &str, cx: &mut Context<Self>) {
        crate::ui::i18n::set_locale(code);
        self.lang_menu_open = false;
        if !self.preview {
            let code = code.to_string();
            AppState::apply(cx, move |app| {
                crate::shortcut::change_app_language_setting(app.clone(), code)
            });
        }
        cx.refresh_windows();
        cx.notify();
    }

    /* ---------- Try it ---------- */

    fn on_event(&mut self, ev: &EventPayload, cx: &mut Context<Self>) {
        if self.step(cx) != Step::Try && self.step(cx) != Step::Done {
            return;
        }
        match &*ev.name {
            "recording-state-event" => {
                if let Some(e) = ev.parse::<RecordingStateEvent>() {
                    self.on_phase(e.phase, cx);
                }
            }
            "transcription-complete-event" => {
                if let Some(e) = ev.parse::<TranscriptionCompleteEvent>() {
                    self.on_complete(e, cx);
                }
            }
            _ => {}
        }
    }

    fn on_phase(&mut self, phase: RecordingPhase, cx: &mut Context<Self>) {
        self.t.generation += 1;
        let generation = self.t.generation;
        match phase {
            RecordingPhase::Started => {
                self.t.locked = false;
                self.t.keys_down = true;
                self.t.phase = Phase::Listening;
                self.note_before = self.note.read(cx).value().to_string();
                // Past the threshold without locking: a hold.
                let threshold = AppState::settings(cx).hold_threshold_ms + HOLD_MARGIN_MS;
                self.later(Duration::from_millis(threshold), generation, cx, |f| {
                    if !f.t.locked {
                        f.t.take = Some(Way::Hold);
                    }
                });
            }
            RecordingPhase::Locked => {
                self.t.locked = true;
                self.t.keys_down = false;
                self.t.take = Some(Way::Tap);
            }
            RecordingPhase::Cancelled => {
                self.t.keys_down = false;
                self.t.waiting = false;
                self.t.phase = Phase::Idle;
                self.t.take = None;
                self.t.result = TakeResult::None;
            }
            RecordingPhase::Stopped => {
                self.t.keys_down = false;
                self.t.phase = Phase::Typing;
                self.later(WAIT_AFTER, generation, cx, |f| f.t.waiting = true);
            }
        }
        cx.notify();
    }

    fn on_complete(&mut self, e: TranscriptionCompleteEvent, cx: &mut Context<Self>) {
        self.t.generation += 1;
        let way = self
            .t
            .take
            .unwrap_or(if self.t.locked { Way::Tap } else { Way::Hold });
        let text_changed = self.note.read(cx).value().as_ref() != self.note_before;
        let landed = self.note_focused || text_changed;
        self.t.waiting = false;
        self.t.phase = Phase::Idle;
        self.t.take = None;
        match e.outcome {
            // Failures already get the app's notice.
            TranscriptionOutcome::Failed => self.t.result = TakeResult::None,
            TranscriptionOutcome::Silent => self.t.result = TakeResult::Silent,
            TranscriptionOutcome::Empty => {
                self.t.result = TakeResult::NoWords;
                let generation = self.t.generation;
                self.later(NO_WORDS, generation, cx, |f| {
                    if f.t.result == TakeResult::NoWords {
                        f.t.result = TakeResult::None;
                    }
                });
            }
            TranscriptionOutcome::Typed if !landed => self.t.result = TakeResult::NothingTyped,
            TranscriptionOutcome::Typed => {
                let before = self.p.lessons;
                let fresh = !lesson(before, way);
                if fresh {
                    self.set(|p| set_lesson(&mut p.lessons, way), cx);
                }
                // Slow still counts; Try it suggests a faster model.
                if super::catalog::is_too_slow(e.audio_seconds, e.wait_seconds) {
                    self.t.slow_wait = Some(e.wait_seconds);
                }
                let other = if way == Way::Hold {
                    Way::Tap
                } else {
                    Way::Hold
                };
                if !fresh {
                    self.t.result = TakeResult::None;
                } else if lesson(before, other) {
                    // Both done: the last take finishes it automatically.
                    self.t.result = TakeResult::Finale;
                    self.arrive(cx);
                } else {
                    self.t.fives += 1;
                    self.t.result = TakeResult::Done(way);
                    let generation = self.t.generation;
                    self.later(ADVANCE, generation, cx, |f| f.t.result = TakeResult::None);
                }
            }
        }
        cx.notify();
    }

    /// Run `f` after `delay` unless another take or result came in.
    fn later(
        &mut self,
        delay: Duration,
        generation: u64,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self) + 'static,
    ) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |flow, cx| {
                if flow.t.generation == generation {
                    f(flow);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Into All set (React `start` → `onArrive`).
    pub(super) fn arrive(&mut self, cx: &mut Context<Self>) {
        if self.t.stage != Stage::Try {
            return;
        }
        self.t.stage = Stage::Set;
        self.t.result = TakeResult::None;
        self.go(Step::Done, cx);
    }

    pub(super) fn unfinish(&mut self, cx: &mut Context<Self>) {
        self.t.stage = Stage::Try;
        self.go(Step::Try, cx);
    }

    /* ---------- Demo ---------- */

    /// The demo alternates hold and tap, like the React loop's chapters.
    fn start_demo_loop(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(7200))
                .await;
            let alive = this
                .update(cx, |f, cx| {
                    if f.step(cx) == Step::Demo {
                        f.demo_way = if f.demo_way == Way::Hold {
                            Way::Tap
                        } else {
                            Way::Hold
                        };
                        cx.notify();
                    }
                })
                .is_ok();
            if !alive {
                break;
            }
        })
        .detach();
    }
}

pub(super) fn lesson(l: Lessons, way: Way) -> bool {
    match way {
        Way::Hold => l.hold,
        Way::Tap => l.tap,
    }
}

fn set_lesson(l: &mut Lessons, way: Way) {
    match way {
        Way::Hold => l.hold = true,
        Way::Tap => l.tap = true,
    }
}

pub(super) fn is_chinese(code: &str) -> bool {
    code == "zh" || code == "yue"
}

impl Drop for OnboardingFlow {
    fn drop(&mut self) {
        // Restore the UI language a preview may have changed on Welcome.
        if self.preview && crate::ui::i18n::locale() != self.ui_language_before {
            crate::ui::i18n::set_locale(&self.ui_language_before);
        }
    }
}

impl Render for OnboardingFlow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.note_focused =
            self.note.read(cx).focus_handle(cx).is_focused(window) && window.is_window_active();
        if !self.permissions.read(cx).checked() {
            return div().size_full().into_any_element();
        }
        let body: AnyElement = match self.step(cx) {
            Step::Welcome => self.render_welcome(window, cx),
            Step::Permissions => self.render_permissions(cx),
            Step::Model => self.render_model(window, cx),
            Step::Demo => self.render_demo(cx),
            Step::Try | Step::Done => self.render_try(window, cx),
        };
        div()
            .size_full()
            .track_focus(&self.focus)
            .child(body)
            .into_any_element()
    }
}
