//! The settings window's footer (React `components/footer/*`): model
//! selector, background transcription status, the update checker, the
//! version, and the notices chip.
//!
//! The update checker (React `update-checker/*`) no longer installs updates:
//! the Tauri updater is gone. When update checks are enabled (and not locked
//! off by `HANDY_DISABLE_UPDATER`), it asks the GitHub releases API of
//! `BreakTheBeta/handy-gpui` for the latest release at launch and on
//! `check-for-updates`, and "Update available" opens that release's page.

use std::collections::HashMap;

use gpui::{div, prelude::*, px, App, Context, Entity, Global, IntoElement, Window};
use gpui_component::{ActiveTheme as _, Icon, IconName, Sizable as _};
use serde::Deserialize;

use crate::managers::transcription_jobs::{TranscriptionJob, TranscriptionJobStatus};
use crate::ui::events::{EventHub, EventPayload};
use crate::ui::i18n::{t, t_with};
use crate::ui::notices::Notices;
use crate::ui::state::AppState;

const RELEASES_API: &str = "https://api.github.com/repos/BreakTheBeta/handy-gpui/releases/latest";
const RELEASES_PAGE: &str = "https://github.com/BreakTheBeta/handy-gpui/releases";

/* ---------------- update checker ---------------- */

#[derive(Clone, Debug)]
pub struct AvailableUpdate {
    pub version: String,
    pub url: String,
}

pub struct UpdateChecker {
    pub checking: bool,
    pub available: Option<AvailableUpdate>,
    pub show_up_to_date: bool,
    manual: bool,
    generation: u64,
    started: bool,
}

struct GlobalUpdates(Entity<UpdateChecker>);
impl Global for GlobalUpdates {}

/// Effective state: the stored preference, unless forced off by the system.
fn checks_enabled(cx: &App) -> bool {
    crate::settings::update_checks_effectively_enabled(&AppState::settings(cx))
}

/// Create the checker and listen for `check-for-updates` (the tray's "Check
/// for updates"); the first check runs once the app screen is reached.
pub fn init(cx: &mut App) {
    let entity = cx.new(|cx| {
        let hub = EventHub::global(cx);
        cx.subscribe(
            &hub,
            |this: &mut UpdateChecker, _, ev: &EventPayload, cx| {
                if &*ev.name == "check-for-updates" {
                    this.check(true, cx);
                }
            },
        )
        .detach();
        // Turning checks off clears what was shown.
        cx.observe(&AppState::global(cx), |this: &mut UpdateChecker, _, cx| {
            if !checks_enabled(cx) {
                this.checking = false;
                this.available = None;
                this.show_up_to_date = false;
                cx.notify();
            } else if !this.started {
                this.check(false, cx);
            }
        })
        .detach();
        UpdateChecker {
            checking: false,
            available: None,
            show_up_to_date: false,
            manual: false,
            generation: 0,
            started: false,
        }
    });
    cx.set_global(GlobalUpdates(entity));
}

impl UpdateChecker {
    pub fn global(cx: &App) -> Entity<UpdateChecker> {
        cx.global::<GlobalUpdates>().0.clone()
    }

    /// Run the launch check once.
    pub fn start(cx: &mut App) {
        Self::global(cx).update(cx, |u, cx| {
            if !u.started {
                u.check(false, cx);
            }
        });
    }

    pub fn check(&mut self, manual: bool, cx: &mut Context<Self>) {
        if !checks_enabled(cx) || self.checking {
            return;
        }
        self.started = true;
        self.checking = true;
        self.manual = manual;
        cx.notify();
        let this = cx.entity();
        crate::ui::spawn_backend_async(cx, |_| async move { latest_release().await }, {
            move |result, cx| {
                this.update(cx, |u, cx| {
                    u.checking = false;
                    match result {
                        Ok(Some(update)) => {
                            u.available = Some(update);
                            u.show_up_to_date = false;
                        }
                        Ok(None) => {
                            u.available = None;
                            if u.manual {
                                u.show_up_to_date = true;
                                u.generation += 1;
                                let generation = u.generation;
                                cx.spawn(async move |this, cx| {
                                    cx.background_executor()
                                        .timer(std::time::Duration::from_secs(3))
                                        .await;
                                    let _ = this.update(cx, |u, cx| {
                                        if u.generation == generation {
                                            u.show_up_to_date = false;
                                            cx.notify();
                                        }
                                    });
                                })
                                .detach();
                            }
                        }
                        Err(e) => log::error!("Failed to check for updates: {e}"),
                    }
                    u.manual = false;
                    cx.notify();
                })
            }
        });
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// The latest GitHub release, if newer than this build.
async fn latest_release() -> Result<Option<AvailableUpdate>, String> {
    let client = reqwest::Client::builder()
        .user_agent(concat!("handy-gpui/", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;
    let response = client
        .get(RELEASES_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    // No releases yet.
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let response = response.error_for_status().map_err(|e| e.to_string())?;
    let release: Release = response.json().await.map_err(|e| e.to_string())?;
    if release.draft || release.prerelease {
        return Ok(None);
    }
    let current = semver::Version::parse(env!("CARGO_PKG_VERSION")).map_err(|e| e.to_string())?;
    let tag = release.tag_name.trim_start_matches(['v', 'V']);
    let Ok(latest) = semver::Version::parse(tag) else {
        log::warn!("Unrecognised release tag {}", release.tag_name);
        return Ok(None);
    };
    Ok((latest > current).then(|| AvailableUpdate {
        version: latest.to_string(),
        url: release
            .html_url
            .unwrap_or_else(|| RELEASES_PAGE.to_string()),
    }))
}

/* ---------------- the footer ---------------- */

pub enum FooterEvent {
    /// Transcription status was clicked: show History.
    ShowHistory,
}

pub struct Footer {
    model_selector: gpui::Entity<crate::ui::models::ModelSelector>,
    /// Background transcriptions, by History entry id (React
    /// `transcriptionJobsStore`).
    jobs: HashMap<i64, TranscriptionJobStatus>,
}

impl gpui::EventEmitter<FooterEvent> for Footer {}

impl Footer {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let model_selector = cx.new(|cx| crate::ui::models::ModelSelector::new(window, cx));
        let hub = EventHub::global(cx);
        cx.subscribe(&hub, |this, _, ev: &EventPayload, cx| {
            if &*ev.name == "transcription-job" {
                if let Some(job) = ev.parse::<TranscriptionJob>() {
                    match job.status {
                        TranscriptionJobStatus::Queued | TranscriptionJobStatus::Running { .. } => {
                            this.jobs.insert(job.entry_id, job.status);
                        }
                        TranscriptionJobStatus::Failed { ref error } => {
                            log::error!("Transcription of entry {} failed: {error}", job.entry_id);
                            this.jobs.remove(&job.entry_id);
                        }
                        TranscriptionJobStatus::Finished => {
                            this.jobs.remove(&job.entry_id);
                        }
                    }
                    cx.notify();
                }
            }
        })
        .detach();
        cx.observe(&UpdateChecker::global(cx), |_, _, cx| cx.notify())
            .detach();
        cx.observe(&Notices::global(cx), |_, _, cx| cx.notify())
            .detach();
        cx.observe(&AppState::global(cx), |_, _, cx| cx.notify())
            .detach();
        Self {
            model_selector,
            jobs: HashMap::new(),
        }
    }

    fn transcription_status(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if self.jobs.is_empty() {
            return None;
        }
        // Jobs run one at a time; the rest wait behind it.
        let running = self.jobs.values().find_map(|s| match s {
            TranscriptionJobStatus::Running { percent } => Some(*percent),
            _ => None,
        });
        let text = match running {
            None => t("settings.history.waiting"),
            Some(p) if p > 0 => t_with(
                "settings.history.transcribingPercent",
                &[("percent", &p.to_string())],
            ),
            Some(_) => t("settings.history.transcribing"),
        };
        let theme = cx.theme().clone();
        Some(
            div()
                .id("transcription-status")
                .cursor_pointer()
                .text_color(theme.muted_foreground)
                .hover(|el| el.text_color(theme.foreground))
                .child(text)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(FooterEvent::ShowHistory))),
        )
    }

    fn update_status(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let u = UpdateChecker::global(cx).read(cx);
        let enabled = checks_enabled(cx);
        let text = if !enabled {
            t("footer.updateCheckingDisabled")
        } else if u.checking {
            t("footer.checkingUpdates")
        } else if u.show_up_to_date {
            t("footer.upToDate")
        } else if u.available.is_some() {
            t("footer.updateAvailableShort")
        } else {
            t("footer.checkForUpdates")
        };
        let clickable = enabled && !u.checking && (u.available.is_some() || !u.show_up_to_date);
        let available = u.available.clone();
        let el = div()
            .id("update-status")
            .text_color(theme.muted_foreground)
            .when(available.is_some(), |el| {
                el.text_color(theme.primary)
                    .font_weight(gpui::FontWeight::MEDIUM)
            })
            .child(text);
        if !clickable {
            return el;
        }
        el.cursor_pointer()
            .hover(|el| el.text_color(theme.foreground))
            .on_click(move |_, _, cx| match &available {
                Some(update) => {
                    log::info!("Opening release v{}", update.version);
                    if let Err(e) = open::that(&update.url) {
                        log::error!("Failed to open release page: {e}");
                    }
                }
                None => UpdateChecker::global(cx).update(cx, |u, cx| u.check(true, cx)),
            })
    }

    fn notice_chip(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let notices = Notices::global(cx);
        let (errors, warnings) = notices.read(cx).counts();
        if errors + warnings == 0 {
            return None;
        }
        // Plain keys, not plural ones, as in the React chip.
        let error_text = t_with(
            if errors == 1 {
                "notices.errorOne"
            } else {
                "notices.errorMany"
            },
            &[("n", &errors.to_string())],
        );
        let warning_text = t_with(
            if warnings == 1 {
                "notices.warningOne"
            } else {
                "notices.warningMany"
            },
            &[("n", &warnings.to_string())],
        );
        let text = if errors > 0 && warnings > 0 {
            t_with(
                "notices.errorsAndWarnings",
                &[("errors", &error_text), ("warnings", &warning_text)],
            )
        } else if errors > 0 {
            error_text
        } else {
            warning_text
        };
        let theme = cx.theme().clone();
        let open = notices.read(cx).panel_open;
        Some(
            div()
                .id("notice-chip")
                .flex()
                .items_center()
                .gap_1p5()
                .cursor_pointer()
                .text_color(if open {
                    theme.foreground
                } else {
                    theme.muted_foreground
                })
                .hover(|el| el.text_color(theme.foreground))
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .xsmall()
                        .text_color(if errors > 0 {
                            theme.danger
                        } else {
                            theme.warning
                        }),
                )
                .child(text)
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, _, cx| {
                    notices.update(cx, |n, cx| {
                        if n.panel_open {
                            n.hide(cx)
                        } else {
                            n.open_panel(cx)
                        }
                    })
                }),
        )
    }
}

impl Render for Footer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        div()
            .w_full()
            .flex_none()
            .border_t_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_4()
                    .py(px(10.))
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_4()
                            .child(self.model_selector.clone())
                            .children(self.transcription_status(cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(self.update_status(cx))
                                    .child("•")
                                    .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
                            )
                            .children(self.notice_chip(cx)),
                    ),
            )
    }
}
