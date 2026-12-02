//! The app's models and their downloads, as onboarding needs them (the parts
//! of React `stores/modelStore.ts` that `useOnboardingModels`, `downloadPick`,
//! `DownloadStatus` and `ModelMigration` read). Self-contained: it calls the
//! backend model commands directly and listens to the download events.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{App, AppContext as _, Context, Entity, Global};

use super::catalog::{CatalogModel, ModelCatalog, Tier};
use crate::managers::model::{DownloadProgress, ModelInfo, ModelManager};
use crate::settings::TranscribeAcceleratorSetting;
use crate::ui::events::{EventHub, EventPayload};
use crate::ui::i18n::t;

/// Where a model's download is (React `lib/models/downloadState.ts`).
#[derive(Clone, Debug, PartialEq)]
pub enum DownloadState {
    None,
    Downloading {
        progress: f64,
        eta_seconds: Option<f64>,
        downloaded: u64,
        total: u64,
        bytes_per_sec: Option<f64>,
    },
    Checking,
    Ready,
    /// It stopped before it finished: failed, or cut off by a quit.
    Failed,
}

pub struct Models {
    pub infos: Vec<ModelInfo>,
    pub current_model: String,
    downloading: HashSet<String>,
    verifying: HashSet<String>,
    progress: HashMap<String, DownloadProgress>,
    has_gpu: bool,
    pub loaded: bool,
}

struct GlobalModels(Entity<Models>);
impl Global for GlobalModels {}

impl Models {
    /// One shared tracker, created on first use.
    pub fn global(cx: &mut App) -> Entity<Models> {
        if let Some(g) = cx.try_global::<GlobalModels>() {
            return g.0.clone();
        }
        let entity = cx.new(|cx| {
            let hub = EventHub::global(cx);
            cx.subscribe(&hub, |this: &mut Models, _, ev: &EventPayload, cx| {
                this.on_event(ev, cx)
            })
            .detach();
            Models {
                infos: Vec::new(),
                current_model: crate::ui::state::AppState::settings(cx).selected_model,
                downloading: HashSet::new(),
                verifying: HashSet::new(),
                progress: HashMap::new(),
                has_gpu: true,
                loaded: false,
            }
        });
        cx.set_global(GlobalModels(entity.clone()));
        entity.update(cx, |m, cx| {
            m.reload(cx);
            m.load_tier(cx);
        });
        entity
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let this = cx.entity();
        crate::ui::spawn_backend(
            cx,
            |app| {
                let infos = app
                    .try_state::<Arc<ModelManager>>()
                    .map(|mm| mm.get_available_models())
                    .unwrap_or_default();
                (infos, crate::settings::get_settings(app).selected_model)
            },
            move |(infos, current), cx| {
                this.update(cx, |m, cx| {
                    // Sync downloading state from the backend, keeping ours
                    // while progress is flowing.
                    let backend: HashSet<String> = infos
                        .iter()
                        .filter(|i| i.is_downloading)
                        .map(|i| i.id.clone())
                        .collect();
                    m.downloading.extend(backend.iter().cloned());
                    let progress = &m.progress;
                    m.downloading
                        .retain(|id| backend.contains(id) || progress.contains_key(id));
                    m.infos = infos;
                    m.current_model = current;
                    m.loaded = true;
                    cx.notify();
                });
            },
        );
    }

    fn load_tier(&mut self, cx: &mut Context<Self>) {
        let this = cx.entity();
        crate::ui::spawn_backend(
            cx,
            |app| {
                app.try_state::<Arc<crate::managers::transcription::TranscriptionManager>>()
                    .map(|tm| {
                        !crate::managers::transcription::get_available_accelerators(&tm)
                            .gpu_devices
                            .is_empty()
                    })
                    .unwrap_or(false)
            },
            move |has_gpu, cx| {
                this.update(cx, |m, cx| {
                    m.has_gpu = has_gpu;
                    cx.notify();
                })
            },
        );
    }

    /// Benchmark tier: accelerated when there's a GPU and CPU isn't forced.
    pub fn tier(&self, cx: &App) -> Tier {
        let accel = crate::ui::state::AppState::settings(cx).transcribe_accelerator;
        if self.has_gpu && accel != TranscribeAcceleratorSetting::Cpu {
            Tier::Accelerated
        } else {
            Tier::Cpu
        }
    }

    pub fn catalog(&self, languages: &[String], cx: &App) -> ModelCatalog {
        ModelCatalog::new(&self.infos, languages, self.tier(cx))
    }

    fn on_event(&mut self, ev: &EventPayload, cx: &mut Context<Self>) {
        let id = || ev.parse::<String>();
        match &*ev.name {
            "model-download-progress" => {
                if let Some(p) = ev.parse::<DownloadProgress>() {
                    self.downloading.insert(p.model_id.clone());
                    self.progress.insert(p.model_id.clone(), p);
                    cx.notify();
                }
            }
            "model-download-complete" => {
                if let Some(id) = id() {
                    self.clear(&id);
                }
                self.reload(cx);
            }
            "model-download-failed" => {
                #[derive(serde::Deserialize)]
                struct Failed {
                    model_id: String,
                    error: String,
                }
                if let Some(f) = ev.parse::<Failed>() {
                    self.clear(&f.model_id);
                    crate::ui::notices::notify_with(
                        cx,
                        crate::ui::notices::NotifyOptions {
                            title: t("errors.modelDownloadFailed"),
                            detail: Some(f.error),
                            key: Some(format!("model-download:{}", f.model_id)),
                            ..Default::default()
                        },
                    );
                    cx.notify();
                }
            }
            "model-verification-started" => {
                if let Some(id) = id() {
                    self.verifying.insert(id);
                    cx.notify();
                }
            }
            "model-verification-completed" => {
                if let Some(id) = id() {
                    self.verifying.remove(&id);
                    cx.notify();
                }
            }
            "model-download-cancelled" => {
                if let Some(id) = id() {
                    self.clear(&id);
                    cx.notify();
                }
            }
            "model-deleted" | "model-state-changed" | "models-updated" => self.reload(cx),
            _ => {}
        }
    }

    fn clear(&mut self, id: &str) {
        self.downloading.remove(id);
        self.verifying.remove(id);
        self.progress.remove(id);
    }

    pub fn progress_of(&self, id: &str) -> Option<&DownloadProgress> {
        self.progress.get(id)
    }

    pub fn is_downloading(&self, id: &str) -> bool {
        self.downloading.contains(id)
    }

    pub fn is_verifying(&self, id: &str) -> bool {
        self.verifying.contains(id)
    }

    pub fn info(&self, id: &str) -> Option<&ModelInfo> {
        self.infos.iter().find(|i| i.id == id)
    }

    /// By the app's model id. Never `Failed`: that's the caller's to track.
    pub fn state_of(&self, id: &str) -> DownloadState {
        if self.verifying.contains(id) {
            return DownloadState::Checking;
        }
        if self.downloading.contains(id) {
            let p = self.progress.get(id);
            let rate = p.and_then(|p| p.bytes_per_sec).filter(|r| *r > 0.0);
            return DownloadState::Downloading {
                progress: p.map(|p| p.percentage / 100.0).unwrap_or(0.0),
                eta_seconds: match (p, rate) {
                    (Some(p), Some(r)) if p.total > 0 => {
                        Some(p.total.saturating_sub(p.downloaded) as f64 / r)
                    }
                    _ => None,
                },
                downloaded: p.map(|p| p.downloaded).unwrap_or(0),
                total: p.map(|p| p.total).unwrap_or(0),
                bytes_per_sec: rate,
            };
        }
        if self.info(id).is_some_and(|i| i.is_downloaded) {
            DownloadState::Ready
        } else {
            DownloadState::None
        }
    }

    /// Start a download; `done(ok)` runs when the command returns.
    pub fn download(
        &mut self,
        id: String,
        cx: &mut Context<Self>,
        done: impl FnOnce(bool, &mut App) + 'static,
    ) {
        self.downloading.insert(id.clone());
        self.progress.remove(&id);
        cx.notify();
        let this = cx.entity();
        let key = format!("model-download:{id}");
        crate::ui::notices::Notices::global(cx).update(cx, |n, cx| n.clear_local(&key, cx));
        crate::ui::spawn_backend_async(
            cx,
            move |app| async move {
                let mm = app.state::<Arc<ModelManager>>();
                crate::commands::models::download_model(app.clone(), mm, id.clone())
                    .await
                    .map_err(|e| (id, e))
            },
            move |result, cx| {
                let ok = match result {
                    Ok(()) => true,
                    Err((id, e)) => {
                        log::warn!("download of {id} failed: {e}");
                        this.update(cx, |m, cx| {
                            m.clear(&id);
                            cx.notify();
                        });
                        false
                    }
                };
                done(ok, cx);
            },
        );
    }

    pub fn cancel(&mut self, id: String, cx: &mut Context<Self>) {
        self.clear(&id);
        cx.notify();
        crate::ui::spawn_backend_async(
            cx,
            move |app| async move {
                let mm = app.state::<Arc<ModelManager>>();
                crate::commands::models::cancel_download(mm, id).await
            },
            |r, _| {
                if let Err(e) = r {
                    log::warn!("cancel download failed: {e}");
                }
            },
        );
    }

    /// Make a downloaded model the active one; `done(ok)`.
    pub fn select(
        &mut self,
        id: String,
        cx: &mut Context<Self>,
        done: impl FnOnce(bool, &mut App) + 'static,
    ) {
        let this = cx.entity();
        let selected = id.clone();
        crate::ui::spawn_backend(
            cx,
            move |app| crate::commands::models::switch_active_model(app, &id),
            move |r, cx| {
                let ok = match r {
                    Ok(()) => {
                        this.update(cx, |m, cx| {
                            m.current_model = selected;
                            cx.notify();
                        });
                        true
                    }
                    Err(e) => {
                        log::warn!("Failed to switch to model: {e}");
                        false
                    }
                };
                done(ok, cx);
            },
        );
    }

    /// The download state of a catalog model, with a failure the flow tracks.
    pub fn state_for(
        &self,
        catalog: &ModelCatalog,
        model: Option<&CatalogModel>,
        failed_id: Option<&str>,
    ) -> DownloadState {
        let Some(model) = model else {
            return DownloadState::None;
        };
        let Some(info) = catalog.info_for(model) else {
            return DownloadState::None;
        };
        let s = self.state_of(&info.id);
        if s == DownloadState::None && failed_id == Some(model.id.as_str()) {
            DownloadState::Failed
        } else {
            s
        }
    }
}

/* ---------------- words for a download (React `useDownloadWords`) ---------------- */

pub const BYTES_PER_MB: f64 = 1024.0 * 1024.0;

/// React `formatModelSize`: "Unknown size" for 0, MB under a GB, else GB.
pub fn format_size_mb(mb: f64) -> String {
    if !(mb.is_finite() && mb > 0.0) {
        return "Unknown size".to_string();
    }
    if mb >= 1024.0 {
        let gb = mb / 1024.0;
        if gb >= 10.0 {
            format!("{gb:.0} GB")
        } else {
            format!("{gb:.1} GB")
        }
    } else if mb >= 100.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{mb:.1} MB")
    }
}

pub fn format_bytes(n: u64) -> String {
    format_size_mb((n.max(1)) as f64 / BYTES_PER_MB)
}

/// Never 100 before it's done.
pub fn percent(progress: f64) -> u32 {
    ((progress * 100.0).floor() as u32).min(99)
}

pub fn time_left(eta_seconds: Option<f64>) -> Option<String> {
    let s = eta_seconds?;
    Some(if s >= 60.0 {
        format!("{} min", (s / 60.0).ceil() as u64)
    } else {
        format!("{} sec", s.ceil() as u64)
    })
}

pub fn speed(bytes_per_sec: Option<f64>) -> Option<String> {
    bytes_per_sec.map(|b| {
        crate::ui::i18n::t_with(
            "modelSelector.downloadSpeed",
            &[("speed", &format!("{:.1}", b / BYTES_PER_MB))],
        )
    })
}
