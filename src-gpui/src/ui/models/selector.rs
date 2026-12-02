//! The footer model switcher (React `components/model-selector/*`:
//! ModelSelector, ModelStatusButton, ModelDropdown, DownloadProgressDisplay).
//!
//! Embed it anywhere: `cx.new(|cx| ModelSelector::new(window, cx))`.

use std::time::Duration;

use gpui::{
    deferred, div, prelude::*, px, Context, Entity, FontWeight, Hsla, IntoElement, SharedString,
    Window,
};
use gpui_component::{progress::Progress, ActiveTheme as _, Icon, IconName};

use crate::managers::model::LANGUAGE_DETECTOR_ID;
use crate::managers::transcription::TranscriptionManager;
use crate::ui::i18n::{t, t_with};
use crate::ui::models::store::{ModelStore, ModelStoreEvent};
use crate::ui::models::table::{ink, model_description, model_name};
use crate::ui::spawn_backend_async;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModelStatus {
    Ready,
    Loading,
    Downloading,
    Verifying,
    Error,
    Unloaded,
    None,
}

pub struct ModelSelector {
    store: Entity<ModelStore>,
    status: ModelStatus,
    error: Option<String>,
    open: bool,
    /// A switch in flight, shown before the backend confirms it.
    pending: Option<String>,
    /// The current model the status was last checked for.
    checked_for: Option<String>,
}

impl ModelSelector {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = ModelStore::global(cx);
        cx.observe(&store, |this, store, cx| {
            let current = store.read(cx).current_model.clone();
            if this.checked_for.as_deref() != Some(current.as_str()) {
                this.check_status(current, cx);
            }
            cx.notify();
        })
        .detach();
        cx.subscribe(&store, |this, _, ev: &ModelStoreEvent, cx| {
            this.on_store_event(ev, cx)
        })
        .detach();
        let current = store.read(cx).current_model.clone();
        let mut this = Self {
            store,
            status: ModelStatus::Unloaded,
            error: None,
            open: false,
            pending: None,
            checked_for: None,
        };
        this.check_status(current, cx);
        this
    }

    /// Whether the current model is the one loaded.
    fn check_status(&mut self, current: String, cx: &mut Context<Self>) {
        self.checked_for = Some(current.clone());
        if current.is_empty() {
            self.status = ModelStatus::None;
            return;
        }
        let this = cx.entity();
        spawn_backend_async(
            cx,
            |app| async move {
                crate::commands::models::get_transcription_model_status(
                    app.state::<std::sync::Arc<TranscriptionManager>>(),
                )
                .await
            },
            move |result, cx| {
                this.update(cx, |s, cx| {
                    match result {
                        Ok(loaded) => {
                            s.status = if loaded.as_deref() == Some(current.as_str()) {
                                ModelStatus::Ready
                            } else {
                                ModelStatus::Unloaded
                            }
                        }
                        Err(_) => {
                            s.status = ModelStatus::Error;
                            s.error = Some("Failed to check model status".into());
                        }
                    }
                    cx.notify();
                })
            },
        );
    }

    fn on_store_event(&mut self, ev: &ModelStoreEvent, cx: &mut Context<Self>) {
        match ev {
            ModelStoreEvent::ModelState(e) => {
                match e.event_type.as_str() {
                    "loading_started" => {
                        self.status = ModelStatus::Loading;
                        self.error = None;
                    }
                    "loading_completed" => {
                        self.status = ModelStatus::Ready;
                        self.error = None;
                        self.pending = None;
                    }
                    "loading_failed" => {
                        self.status = ModelStatus::Error;
                        self.error = Some(
                            e.error
                                .clone()
                                .unwrap_or_else(|| "Failed to load model".into()),
                        );
                        self.pending = None;
                    }
                    "unloaded" => {
                        self.status = ModelStatus::Unloaded;
                        self.error = None;
                    }
                    _ => {}
                }
                cx.notify();
            }
            // Use a model as soon as it's downloaded, unless dictating or a
            // file job holds the current one.
            ModelStoreEvent::DownloadComplete(id) if id != LANGUAGE_DETECTOR_ID => {
                let id = id.clone();
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(500))
                        .await;
                    let recording = cx
                        .background_spawn(async {
                            let app = crate::runtime::AppHandle::global().clone();
                            crate::commands::audio::is_recording(app)
                        })
                        .await;
                    let _ = this.update(cx, |s, cx| {
                        if !recording && !s.store.read(cx).models_locked() {
                            s.open = false;
                            s.select(id, cx);
                        }
                    });
                })
                .detach();
            }
            _ => {}
        }
    }

    fn select(&mut self, id: String, cx: &mut Context<Self>) {
        self.pending = Some(id.clone());
        self.error = None;
        self.open = false;
        let this = cx.entity();
        self.store.update(cx, |store, cx| {
            store.select_model(id, cx, move |ok, cx| {
                if !ok {
                    this.update(cx, |s, cx| {
                        s.pending = None;
                        s.status = ModelStatus::Error;
                        s.error = Some("Failed to switch model".into());
                        cx.notify();
                    });
                }
            })
        });
        cx.notify();
    }

    fn display_status(&self, store: &ModelStore) -> ModelStatus {
        if !store.verifying.is_empty() {
            ModelStatus::Verifying
        } else if !store.progress.is_empty() {
            ModelStatus::Downloading
        } else {
            self.status
        }
    }

    fn display_text(&self, store: &ModelStore) -> String {
        if !store.verifying.is_empty() {
            if store.verifying.len() == 1 {
                let id = store.verifying.iter().next().unwrap();
                let name = store
                    .model(id)
                    .map(model_name)
                    .unwrap_or_else(|| t("modelSelector.verifyingGeneric").replace("...", ""));
                return t_with("modelSelector.verifying", &[("modelName", &name)]);
            }
            return t("modelSelector.verifyingGeneric");
        }
        if !store.progress.is_empty() {
            if store.progress.len() == 1 {
                let p = store.progress.values().next().unwrap();
                let pct = p.percentage.round().clamp(0.0, 100.0) as i64;
                return t_with(
                    "modelSelector.downloading",
                    &[("percentage", &pct.to_string())],
                );
            }
            return t_with(
                "modelSelector.downloadingMultiple",
                &[("count", &store.progress.len().to_string())],
            );
        }
        let id = self.pending.as_deref().unwrap_or(&store.current_model);
        let info = store.model(id);
        match self.status {
            ModelStatus::Ready => info
                .map(model_name)
                .unwrap_or_else(|| t("modelSelector.modelReady")),
            ModelStatus::Loading => info.map_or_else(
                || t("modelSelector.loadingGeneric"),
                |m| t_with("modelSelector.loading", &[("modelName", &model_name(m))]),
            ),
            ModelStatus::Error => self
                .error
                .clone()
                .unwrap_or_else(|| t("modelSelector.modelError")),
            ModelStatus::None => t("modelSelector.noModelDownloadRequired"),
            _ => info
                .map(model_name)
                .unwrap_or_else(|| t("modelSelector.modelUnloaded")),
        }
    }

    fn status_color(status: ModelStatus, cx: &gpui::App) -> Hsla {
        let theme = cx.theme();
        match status {
            ModelStatus::Ready => theme.success,
            ModelStatus::Loading => theme.warning,
            ModelStatus::Downloading => theme.primary,
            ModelStatus::Verifying => theme.muted_foreground.opacity(0.5),
            ModelStatus::Error | ModelStatus::None => theme.danger,
            ModelStatus::Unloaded => theme.muted_foreground,
        }
    }

    fn dropdown(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = ink(cx);
        let store = self.store.read(cx);
        let locked = store.models_locked();
        let current = self
            .pending
            .clone()
            .unwrap_or_else(|| store.current_model.clone());
        let downloaded: Vec<_> = store
            .models
            .iter()
            .filter(|m| m.is_downloaded)
            .cloned()
            .collect();
        let has_items = !downloaded.is_empty();
        let items = downloaded.into_iter().map(|model| {
            let active = model.id == current;
            let id = model.id.clone();
            div()
                .id(SharedString::from(format!("model-dd-{}", model.id)))
                .w_full()
                .px_3()
                .py_2()
                .when(locked, |d| d.opacity(0.5))
                .when(!locked, |d| d.cursor_pointer().hover(move |s| s.bg(c.wash)))
                .when(active, |d| d.bg(c.accent.opacity(0.1)).text_color(c.accent))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.store.read(cx).models_locked() {
                        this.select(id.clone(), cx);
                    }
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .text_sm()
                                        .child(div().text_color(c.text).child(model_name(&model)))
                                        .when(model.is_custom, |d| {
                                            d.child(
                                                div()
                                                    .text_size(px(10.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(c.ink3)
                                                    .child(
                                                        t("modelSelector.custom").to_uppercase(),
                                                    ),
                                            )
                                        })
                                        .when(model.supports_streaming, |d| {
                                            d.child(
                                                div()
                                                    .text_size(px(10.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(c.accent)
                                                    .child(
                                                        t("modelSelector.streaming").to_uppercase(),
                                                    ),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .pr_4()
                                        .text_xs()
                                        .italic()
                                        .text_color(c.ink3)
                                        .child(model_description(&model)),
                                ),
                        )
                        .when(active, |d| {
                            d.child(
                                div()
                                    .text_xs()
                                    .text_color(c.accent)
                                    .child(t("modelSelector.active")),
                            )
                        }),
                )
        });
        deferred(
            div()
                .id("model-dropdown")
                .absolute()
                .bottom(px(28.))
                .left_0()
                .w(px(256.))
                .max_h(px(360.))
                .overflow_y_scroll()
                .bg(c.background)
                .border_1()
                .border_color(c.line)
                .rounded(px(8.))
                .shadow_lg()
                .py_2()
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.open = false;
                    cx.notify();
                }))
                .when(locked, |d| {
                    d.child(
                        div()
                            .px_3()
                            .pb_2()
                            .mb_1()
                            .text_xs()
                            .text_color(c.ink2)
                            .border_b_1()
                            .border_color(c.line)
                            .child(t("modelSelector.lockedWhileTranscribing")),
                    )
                })
                .when(has_items, |d| d.children(items.collect::<Vec<_>>()))
                .when(!has_items, |d| {
                    d.child(
                        div()
                            .px_3()
                            .py_2()
                            .text_sm()
                            .text_color(c.ink2)
                            .child(t("modelSelector.noModelsAvailable")),
                    )
                }),
        )
        .with_priority(1)
    }

    /// React `DownloadProgressDisplay` / `ProgressBar`.
    fn progress(&self, store: &ModelStore, cx: &gpui::App) -> Option<impl IntoElement> {
        if store.progress.is_empty() {
            return None;
        }
        let c = ink(cx);
        let accent = c.accent;
        let bar = |id: String, pct: f64, w: f32| {
            Progress::new(SharedString::from(format!("dl-{id}")))
                .value(pct.clamp(0.0, 100.0) as f32)
                .color(accent)
                .w(px(w))
                .h(px(6.))
        };
        let el = if store.progress.len() == 1 {
            let p = store.progress.values().next().unwrap();
            let speed = p
                .bytes_per_sec
                .filter(|s| *s > 0.0)
                .map(|s| s / (1024.0 * 1024.0));
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(bar(p.model_id.clone(), p.percentage, 80.))
                .child(div().text_xs().text_color(c.ink2).child(match speed {
                    Some(s) => format!("{s:.1}MB/s"),
                    None => "Downloading...".to_string(),
                }))
        } else {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div().flex().gap_1().children(
                        store
                            .progress
                            .values()
                            .map(|p| bar(p.model_id.clone(), p.percentage, 12.)),
                    ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(c.ink2)
                        .child(format!("{} downloading...", store.progress.len())),
                )
        };
        Some(el)
    }
}

impl Render for ModelSelector {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let status = self.display_status(store);
        let text = self.display_text(store);
        let color = Self::status_color(status, cx);
        let busy = store.models_locked() && status == ModelStatus::Ready;
        let c = ink(cx);
        let dropdown = self.open.then(|| self.dropdown(cx));
        let progress = self.progress(self.store.read(cx), cx);
        div()
            .flex()
            .items_center()
            .gap_3()
            .text_xs()
            .text_color(c.ink2)
            .child(
                div()
                    .relative()
                    .child(
                        div()
                            .id("model-status-button")
                            .flex()
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .hover(move |s| s.text_color(c.text))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open = !this.open;
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .size(px(8.))
                                    .rounded_full()
                                    .bg(color)
                                    .when(busy, |d| d.opacity(0.7)),
                            )
                            .child(div().max_w(px(112.)).truncate().child(text))
                            .child(
                                Icon::new(if self.open {
                                    IconName::ChevronUp
                                } else {
                                    IconName::ChevronDown
                                })
                                .size(px(12.)),
                            ),
                    )
                    .children(dropdown),
            )
            .children(progress)
    }
}
