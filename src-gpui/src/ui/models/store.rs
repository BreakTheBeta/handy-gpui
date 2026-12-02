//! The model list and download state (React `src/stores/modelStore.ts`), plus
//! the "models locked while History transcribes" flag
//! (`src/stores/transcriptionJobsStore.ts`).
//!
//! One global entity, created on first use by [`ModelStore::global`]. Views
//! `cx.observe` it to re-render and `cx.subscribe` to it for
//! [`ModelStoreEvent`]s (download failures, completed downloads, load state).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Global};
use serde::Deserialize;

use crate::commands::models as cmd;
use crate::managers::model::{ModelInfo, ModelManager, ModelSource};
use crate::managers::transcription::TranscriptionManager;
use crate::ui::events::{EventHub, EventPayload};
use crate::ui::{spawn_backend, spawn_backend_async};

/// `model-download-progress` payload.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct DownloadProgress {
    pub model_id: String,
    pub downloaded: u64,
    pub total: u64,
    pub percentage: f64,
    /// Measured by the backend over this transfer only; `None` until known.
    pub bytes_per_sec: Option<f64>,
}

/// `model-state-changed` payload (`managers::transcription::ModelStateEvent`).
#[derive(Clone, Debug, Deserialize)]
pub struct ModelStateEvent {
    pub event_type: String,
    #[allow(dead_code)]
    pub model_id: Option<String>,
    #[allow(dead_code)]
    pub model_name: Option<String>,
    pub error: Option<String>,
}

#[derive(Deserialize)]
struct DownloadFailed {
    model_id: String,
    error: String,
}

#[derive(Deserialize)]
struct JobEvent {
    entry_id: i64,
    status: JobStatus,
}

#[derive(Deserialize)]
struct JobStatus {
    state: String,
}

/// What the store tells its views beyond "something changed".
#[derive(Clone, Debug)]
pub enum ModelStoreEvent {
    /// `model-download-failed`: shown as an error notification.
    DownloadFailed { model_id: String, error: String },
    /// `model-download-complete` (also fires for the language detector).
    DownloadComplete(String),
    /// `model-state-changed`: the transcription model's load lifecycle.
    ModelState(ModelStateEvent),
    /// A command failed (switch, cancel, delete, rescan).
    Error(String),
}

/// Where a model's download is (React `lib/models/downloadState.ts`).
#[derive(Clone, Debug, PartialEq)]
pub enum DownloadState {
    None,
    Downloading {
        /// 0–1.
        progress: f64,
        downloaded: u64,
        total: u64,
        bytes_per_sec: Option<f64>,
    },
    Checking,
    Ready,
}

pub struct ModelStore {
    pub models: Vec<ModelInfo>,
    pub current_model: String,
    pub downloading: HashSet<String>,
    pub verifying: HashSet<String>,
    /// Keyed by model id; ordered so multi-download displays are stable.
    pub progress: BTreeMap<String, DownloadProgress>,
    pub loading: bool,
    pub error: Option<String>,
    pub rescanning: bool,
    /// A GPU is available (React `useMachineTier`); assumed until known.
    pub has_gpu: bool,
    /// Unfinished History transcription jobs: while any run, the model in use
    /// can't change or go away.
    jobs: HashMap<i64, ()>,
}

struct GlobalModelStore(Entity<ModelStore>);
impl Global for GlobalModelStore {}

impl EventEmitter<ModelStoreEvent> for ModelStore {}

impl ModelStore {
    /// The app's model store, created and loaded on first use.
    pub fn global(cx: &mut App) -> Entity<ModelStore> {
        if let Some(g) = cx.try_global::<GlobalModelStore>() {
            return g.0.clone();
        }
        let store = cx.new(ModelStore::new);
        cx.set_global(GlobalModelStore(store.clone()));
        store
    }

    fn new(cx: &mut Context<Self>) -> Self {
        let hub = EventHub::global(cx);
        cx.subscribe(&hub, |this, _, ev: &EventPayload, cx| {
            this.on_backend_event(ev, cx)
        })
        .detach();
        let this = Self {
            models: Vec::new(),
            current_model: String::new(),
            downloading: HashSet::new(),
            verifying: HashSet::new(),
            progress: BTreeMap::new(),
            loading: true,
            error: None,
            rescanning: false,
            has_gpu: true,
            jobs: HashMap::new(),
        };
        // `transcription-job` events only report changes; seed from the backend.
        let entity = cx.entity();
        spawn_backend(
            cx,
            |app| app.state::<Arc<TranscriptionManager>>().job_active(),
            move |active, cx| {
                if active {
                    entity.update(cx, |s, cx| {
                        s.jobs.insert(-1, ());
                        cx.notify();
                    });
                }
            },
        );
        let entity = cx.entity();
        spawn_backend_async(
            cx,
            |app| async move { crate::shortcut::get_available_accelerators(app).await },
            move |acc, cx| {
                entity.update(cx, |s, cx| {
                    s.has_gpu = !acc.gpu_devices.is_empty();
                    cx.notify();
                })
            },
        );
        this.load_models_in(cx);
        this.load_current_model_in(cx);
        this
    }

    // ───────────────────────── queries ─────────────────────────

    pub fn model(&self, id: &str) -> Option<&ModelInfo> {
        self.models.iter().find(|m| m.id == id)
    }

    pub fn is_on_disk(&self, id: &str) -> bool {
        self.model(id).is_some_and(|m| m.is_downloaded)
    }

    /// Download or check in flight.
    pub fn in_flight(&self, id: &str) -> bool {
        self.downloading.contains(id) || self.verifying.contains(id)
    }

    pub fn download_state(&self, id: &str) -> DownloadState {
        if self.verifying.contains(id) {
            return DownloadState::Checking;
        }
        if self.downloading.contains(id) {
            let p = self.progress.get(id);
            let rate = p.and_then(|p| p.bytes_per_sec).filter(|r| *r > 0.0);
            return DownloadState::Downloading {
                progress: p.map_or(0.0, |p| p.percentage / 100.0),
                downloaded: p.map_or(0, |p| p.downloaded),
                total: p.map_or(0, |p| p.total),
                bytes_per_sec: rate,
            };
        }
        if self.is_on_disk(id) {
            DownloadState::Ready
        } else {
            DownloadState::None
        }
    }

    pub fn percent(&self, id: &str) -> f64 {
        self.progress.get(id).map_or(0.0, |p| p.percentage)
    }

    /// While History transcribes, the model can't be switched or deleted.
    pub fn models_locked(&self) -> bool {
        !self.jobs.is_empty()
    }

    // ───────────────────────── loading ─────────────────────────

    pub fn load_models(&mut self, cx: &mut Context<Self>) {
        self.load_models_in(cx);
    }

    fn load_models_in(&self, cx: &mut Context<Self>) {
        let entity = cx.entity();
        spawn_backend_async(
            cx,
            |app| async move { cmd::get_available_models(app.state::<Arc<ModelManager>>()).await },
            move |result, cx| entity.update(cx, |s, cx| s.apply_models(result, cx)),
        );
    }

    fn apply_models(&mut self, result: Result<Vec<ModelInfo>, String>, cx: &mut Context<Self>) {
        match result {
            Ok(models) => {
                log::debug!("Model store: {} models", models.len());
                // Sync downloading state: keep ours while we still have
                // progress for it, add the backend's.
                let backend: HashSet<String> = models
                    .iter()
                    .filter(|m| m.is_downloading)
                    .map(|m| m.id.clone())
                    .collect();
                self.downloading.extend(backend.iter().cloned());
                let progress = &self.progress;
                self.downloading
                    .retain(|id| backend.contains(id) || progress.contains_key(id));
                self.models = models;
                self.error = None;
            }
            Err(e) => self.error = Some(format!("Failed to load models: {e}")),
        }
        self.loading = false;
        cx.notify();
    }

    pub fn load_current_model(&mut self, cx: &mut Context<Self>) {
        self.load_current_model_in(cx);
    }

    fn load_current_model_in(&self, cx: &mut Context<Self>) {
        let entity = cx.entity();
        spawn_backend_async(
            cx,
            |app| async move { cmd::get_current_model(app).await },
            move |result, cx| {
                if let Ok(id) = result {
                    entity.update(cx, |s, cx| {
                        s.current_model = id;
                        cx.notify();
                    });
                }
            },
        );
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.load_models_in(cx);
        self.load_current_model_in(cx);
    }

    // ───────────────────────── actions ─────────────────────────

    /// Look for model files added outside Handy. On success the backend
    /// emits `models-updated`, which reloads the list.
    pub fn rescan(&mut self, cx: &mut Context<Self>) {
        self.rescanning = true;
        cx.notify();
        let entity = cx.entity();
        spawn_backend_async(
            cx,
            |app| async move { cmd::rescan_local_models(app.state::<Arc<ModelManager>>()).await },
            move |result, cx| {
                entity.update(cx, |s, cx| {
                    s.rescanning = false;
                    if let Err(e) = result {
                        s.fail(format!("Failed to rescan models: {e}"), cx);
                    }
                    cx.notify();
                })
            },
        );
    }

    /// Switch the active model (`set_active_model`). `done` gets whether it worked.
    pub fn select_model(
        &mut self,
        id: String,
        cx: &mut Context<Self>,
        done: impl FnOnce(bool, &mut App) + 'static,
    ) {
        self.error = None;
        let entity = cx.entity();
        let model_id = id.clone();
        spawn_backend_async(
            cx,
            move |app| async move {
                let mm = app.state::<Arc<ModelManager>>();
                let tm = app.state::<Arc<TranscriptionManager>>();
                cmd::set_active_model(app.clone(), mm, tm, model_id).await
            },
            move |result, cx| {
                let ok = result.is_ok();
                entity.update(cx, |s, cx| {
                    match result {
                        Ok(()) => s.current_model = id,
                        Err(e) => s.fail(format!("Failed to switch to model: {e}"), cx),
                    }
                    cx.notify();
                });
                done(ok, cx);
            },
        );
    }

    /// Download a model. `done` runs when the download command returns
    /// (finished, failed or cancelled) with whether it succeeded.
    pub fn download_model(
        &mut self,
        id: String,
        cx: &mut Context<Self>,
        done: impl FnOnce(bool, &mut App) + 'static,
    ) {
        self.error = None;
        self.downloading.insert(id.clone());
        self.progress.insert(
            id.clone(),
            DownloadProgress {
                model_id: id.clone(),
                downloaded: 0,
                total: 0,
                percentage: 0.0,
                bytes_per_sec: None,
            },
        );
        cx.notify();
        let entity = cx.entity();
        let model_id = id.clone();
        spawn_backend_async(
            cx,
            move |app| async move {
                let mm = app.state::<Arc<ModelManager>>();
                cmd::download_model(app.clone(), mm, model_id).await
            },
            move |result, cx| {
                let ok = result.is_ok();
                if !ok {
                    // Fallback cleanup in case `model-download-failed` was missed.
                    entity.update(cx, |s, cx| {
                        s.downloading.remove(&id);
                        s.progress.remove(&id);
                        cx.notify();
                    });
                }
                done(ok, cx);
            },
        );
    }

    pub fn cancel_download(&mut self, id: String, cx: &mut Context<Self>) {
        self.error = None;
        let entity = cx.entity();
        let model_id = id.clone();
        spawn_backend_async(
            cx,
            move |app| async move {
                cmd::cancel_download(app.state::<Arc<ModelManager>>(), model_id).await
            },
            move |result, cx| {
                entity.update(cx, |s, cx| {
                    match result {
                        Ok(()) => {
                            s.downloading.remove(&id);
                            s.progress.remove(&id);
                            s.load_models_in(cx);
                        }
                        Err(e) => s.fail(format!("Failed to cancel download: {e}"), cx),
                    }
                    cx.notify();
                })
            },
        );
    }

    pub fn delete_model(&mut self, id: String, cx: &mut Context<Self>) {
        self.error = None;
        let entity = cx.entity();
        spawn_backend_async(
            cx,
            move |app| async move {
                let mm = app.state::<Arc<ModelManager>>();
                let tm = app.state::<Arc<TranscriptionManager>>();
                cmd::delete_model(app.clone(), mm, tm, id).await
            },
            move |result, cx| {
                entity.update(cx, |s, cx| {
                    match result {
                        Ok(()) => s.reload(cx),
                        Err(e) => s.fail(format!("Failed to delete model: {e}"), cx),
                    }
                    cx.notify();
                })
            },
        );
    }

    fn fail(&mut self, error: String, cx: &mut Context<Self>) {
        log::error!("{error}");
        self.error = Some(error.clone());
        cx.emit(ModelStoreEvent::Error(error));
    }

    // ───────────────────────── backend events ─────────────────────────

    fn on_backend_event(&mut self, ev: &EventPayload, cx: &mut Context<Self>) {
        let as_id = || ev.parse::<String>();
        match &*ev.name {
            "model-download-progress" => {
                if let Some(p) = ev.parse::<DownloadProgress>() {
                    self.progress.insert(p.model_id.clone(), p);
                    cx.notify();
                }
            }
            "model-download-complete" => {
                if let Some(id) = as_id() {
                    self.forget_download(&id);
                    self.load_models_in(cx);
                    cx.emit(ModelStoreEvent::DownloadComplete(id));
                    cx.notify();
                }
            }
            "model-download-failed" => {
                if let Some(f) = ev.parse::<DownloadFailed>() {
                    self.forget_download(&f.model_id);
                    self.error = Some(f.error.clone());
                    cx.emit(ModelStoreEvent::DownloadFailed {
                        model_id: f.model_id,
                        error: f.error,
                    });
                    cx.notify();
                }
            }
            "model-verification-started" => {
                if let Some(id) = as_id() {
                    self.verifying.insert(id);
                    cx.notify();
                }
            }
            "model-verification-completed" => {
                if let Some(id) = as_id() {
                    self.verifying.remove(&id);
                    cx.notify();
                }
            }
            "model-download-cancelled" => {
                if let Some(id) = as_id() {
                    self.forget_download(&id);
                    cx.notify();
                }
            }
            "model-deleted" | "models-updated" => self.reload(cx),
            "model-state-changed" => {
                self.reload(cx);
                if let Some(e) = ev.parse::<ModelStateEvent>() {
                    cx.emit(ModelStoreEvent::ModelState(e));
                }
            }
            "transcription-job" => {
                if let Some(job) = ev.parse::<JobEvent>() {
                    // The seed marker is superseded by real job events.
                    self.jobs.remove(&-1);
                    match job.status.state.as_str() {
                        "queued" | "running" => {
                            self.jobs.insert(job.entry_id, ());
                        }
                        _ => {
                            self.jobs.remove(&job.entry_id);
                        }
                    }
                    cx.notify();
                }
            }
            _ => {}
        }
    }

    fn forget_download(&mut self, id: &str) {
        self.downloading.remove(id);
        self.verifying.remove(id);
        self.progress.remove(id);
    }
}

/// The HF repo a model comes from, if any (React `repoIdOf`).
pub fn repo_id_of(model: &ModelInfo) -> Option<&str> {
    match &model.source {
        ModelSource::HuggingFace { repo_id, .. } => Some(repo_id),
        _ => None,
    }
}

/// Old Url-sourced `.bin` downloads: still run from disk but aren't offered.
pub fn is_legacy_model(model: &ModelInfo) -> bool {
    matches!(model.source, ModelSource::Url { .. })
}
