//! History section (React `components/settings/history/HistorySettings.tsx`,
//! the `FileDropOverlay` drop target and `AudioPlayer` per entry).

mod icons;
pub mod transcribe_files;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    canvas, div, prelude::*, pulsating_between, px, Animation, AnimationExt as _, AnyElement, App,
    Context, Entity, ExternalPaths, IntoElement, SharedString, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _};

use self::transcribe_files::{pick_and_transcribe_files, transcribe_files, FileReads};
use crate::managers::history::{HistoryEntry, HistoryManager, HistoryUpdatePayload};
use crate::managers::transcription_jobs::{
    TranscriptionJob, TranscriptionJobManager, TranscriptionJobStatus,
};
use crate::runtime::clipboard::ClipboardExt as _;
use crate::runtime::AppHandle;
use crate::ui::audio_player::{AudioPlayer, LoadRequest};
use crate::ui::events::{EventHub, EventPayload};
use crate::ui::i18n::{self, t, t_with};
use crate::ui::settings::debug::controls::notify;

const PAGE_SIZE: usize = 30;
/// Long text folds to this many lines until "Show more".
const FOLDED_LINES: usize = 4;

fn svg(data: &'static [u8]) -> Icon {
    Icon::empty().data(data)
}

/// Localized date and time of an entry (React `formatDateTime`). English
/// gets the long month form; other locales a numeric one, since month names
/// are not in the translation files.
pub fn format_date_time(timestamp: i64, locale: &str) -> String {
    let Some(utc) = chrono::DateTime::from_timestamp(timestamp, 0) else {
        return timestamp.to_string();
    };
    let local = utc.with_timezone(&chrono::Local);
    if locale == "en" {
        local.format("%B %-d, %Y at %I:%M %p").to_string()
    } else {
        local.format("%Y-%m-%d %H:%M").to_string()
    }
}

/// Whether folded text is likely cut off at [`FOLDED_LINES`] lines.
fn likely_overflows(text: &str) -> bool {
    text.lines().count() > FOLDED_LINES || text.chars().count() > 320
}

/// Fetch one page of history (React `commands.getHistoryEntries`).
async fn fetch_page(
    app: AppHandle,
    cursor: Option<i64>,
) -> Result<crate::managers::history::PaginatedHistory, String> {
    let hm = app.state::<Arc<HistoryManager>>();
    crate::commands::history::get_history_entries(app.clone(), hm, cursor, Some(PAGE_SIZE)).await
}

pub struct HistorySettings {
    entries: Vec<HistoryEntry>,
    loading: bool,
    loading_more: bool,
    has_more: bool,
    /// Queued or running background transcriptions, by entry id.
    jobs: HashMap<i64, TranscriptionJobStatus>,
    reads: Entity<FileReads>,
    copied: HashSet<i64>,
    cancelling: HashSet<i64>,
    expanded: HashSet<i64>,
    players: HashMap<i64, Entity<AudioPlayer>>,
}

impl HistorySettings {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = EventHub::global(cx);
        cx.subscribe(&hub, |this, _, ev: &EventPayload, cx| match &*ev.name {
            "history-update-payload" => {
                if let Some(p) = ev.parse::<HistoryUpdatePayload>() {
                    this.on_history_update(p, cx);
                }
            }
            "transcription-job" => {
                if let Some(job) = ev.parse::<TranscriptionJob>() {
                    this.on_job(job, cx);
                }
            }
            _ => {}
        })
        .detach();

        let reads = FileReads::global(cx);
        cx.observe(&reads, |_, _, cx| cx.notify()).detach();

        let mut this = Self {
            entries: Vec::new(),
            loading: true,
            loading_more: false,
            has_more: true,
            jobs: HashMap::new(),
            reads,
            copied: HashSet::new(),
            cancelling: HashSet::new(),
            expanded: HashSet::new(),
            players: HashMap::new(),
        };
        this.load_page(None, cx);
        this
    }

    fn load_page(&mut self, cursor: Option<i64>, cx: &mut Context<Self>) {
        let first = cursor.is_none();
        if !first && self.loading_more {
            return;
        }
        if first {
            self.loading = true;
        } else {
            self.loading_more = true;
        }
        let this = cx.entity().downgrade();
        crate::ui::spawn_backend_async(
            cx,
            move |app| fetch_page(app, cursor),
            move |res, cx| {
                let _ = this.update(cx, |this, cx| {
                    match res {
                        Ok(page) => {
                            if first {
                                this.entries = page.entries;
                            } else {
                                let have: HashSet<i64> =
                                    this.entries.iter().map(|e| e.id).collect();
                                this.entries.extend(
                                    page.entries.into_iter().filter(|e| !have.contains(&e.id)),
                                );
                            }
                            this.has_more = page.has_more;
                        }
                        Err(e) => log::error!("Failed to load history entries: {e}"),
                    }
                    this.loading = false;
                    this.loading_more = false;
                    cx.notify();
                });
            },
        );
    }

    fn load_more(&mut self, cx: &mut Context<Self>) {
        if self.loading || self.loading_more || !self.has_more {
            return;
        }
        if let Some(last) = self.entries.last() {
            self.load_page(Some(last.id), cx);
        }
    }

    fn on_history_update(&mut self, p: HistoryUpdatePayload, cx: &mut Context<Self>) {
        match p {
            HistoryUpdatePayload::Added { entry } => {
                self.entries.retain(|e| e.id != entry.id);
                self.entries.insert(0, entry);
            }
            HistoryUpdatePayload::Updated { entry } => {
                if let Some(e) = self.entries.iter_mut().find(|e| e.id == entry.id) {
                    *e = entry;
                }
            }
            // Handled by optimistic updates only, to avoid double-mutation.
            HistoryUpdatePayload::Deleted { .. } | HistoryUpdatePayload::Toggled { .. } => return,
        }
        cx.notify();
    }

    fn on_job(&mut self, job: TranscriptionJob, cx: &mut Context<Self>) {
        match &job.status {
            TranscriptionJobStatus::Queued | TranscriptionJobStatus::Running { .. } => {
                self.jobs.insert(job.entry_id, job.status);
            }
            TranscriptionJobStatus::Failed { error } => {
                log::error!("Transcription of entry {} failed: {error}", job.entry_id);
                self.jobs.remove(&job.entry_id);
                self.cancelling.remove(&job.entry_id);
            }
            TranscriptionJobStatus::Finished => {
                self.jobs.remove(&job.entry_id);
                self.cancelling.remove(&job.entry_id);
            }
        }
        cx.notify();
    }

    fn toggle_saved(&mut self, id: i64, cx: &mut Context<Self>) {
        let flip = move |this: &mut Self| {
            if let Some(e) = this.entries.iter_mut().find(|e| e.id == id) {
                e.saved = !e.saved;
            }
        };
        // Optimistic update, reverted on failure.
        flip(self);
        cx.notify();
        let this = cx.entity().downgrade();
        crate::ui::spawn_backend_async(
            cx,
            move |app| async move {
                let hm = app.state::<Arc<HistoryManager>>();
                crate::commands::history::toggle_history_entry_saved(app.clone(), hm, id).await
            },
            move |res, cx| {
                if let Err(e) = res {
                    log::error!("Failed to toggle saved status: {e}");
                    let _ = this.update(cx, |this, cx| {
                        flip(this);
                        cx.notify();
                    });
                }
            },
        );
    }

    fn delete_entry(&mut self, id: i64, cx: &mut Context<Self>) {
        self.entries.retain(|e| e.id != id);
        self.players.remove(&id);
        cx.notify();
        let this = cx.entity().downgrade();
        crate::ui::spawn_backend_async(
            cx,
            move |app| async move {
                let hm = app.state::<Arc<HistoryManager>>();
                let jobs = app.state::<Arc<TranscriptionJobManager>>();
                crate::commands::history::delete_history_entry(app.clone(), hm, jobs, id).await
            },
            move |res, cx| {
                if let Err(e) = res {
                    log::error!("Failed to delete entry: {e}");
                    notify(cx, t("settings.history.deleteError"), false);
                    let _ = this.update(cx, |this, cx| this.load_page(None, cx));
                }
            },
        );
    }

    fn copy_text(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(text) = self
            .entries
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.transcription_text.clone())
            .filter(|t| !t.trim().is_empty())
        else {
            return;
        };
        let this = cx.entity().downgrade();
        crate::ui::spawn_backend(
            cx,
            move |app| app.clipboard().write_text(text),
            move |res, cx| {
                if let Err(e) = res {
                    log::error!("Failed to copy to clipboard: {e}");
                    notify(cx, t("settings.history.copyError"), false);
                    return;
                }
                let _ = this.update(cx, |this, cx| {
                    this.copied.insert(id);
                    cx.notify();
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(Duration::from_secs(2)).await;
                        let _ = this.update(cx, |this, cx| {
                            this.copied.remove(&id);
                            cx.notify();
                        });
                    })
                    .detach();
                });
            },
        );
    }

    fn retry(&mut self, id: i64, cx: &mut Context<Self>) {
        crate::ui::spawn_backend(
            cx,
            move |app| {
                crate::commands::history::retry_history_entry_transcription(
                    app.state::<Arc<TranscriptionJobManager>>(),
                    id,
                )
            },
            |_, _| {},
        );
    }

    fn cancel(&mut self, id: i64, cx: &mut Context<Self>) {
        // A running job stops after its current chunk.
        self.cancelling.insert(id);
        cx.notify();
        crate::ui::spawn_backend(
            cx,
            move |app| {
                crate::commands::history::cancel_history_entry_transcription(
                    app.state::<Arc<TranscriptionJobManager>>(),
                    id,
                )
            },
            |_, _| {},
        );
    }

    fn player(&mut self, entry: &HistoryEntry, cx: &mut Context<Self>) -> Entity<AudioPlayer> {
        if let Some(p) = self.players.get(&entry.id) {
            return p.clone();
        }
        let file_name = entry.file_name.clone();
        let load: LoadRequest = Arc::new(move |app: &AppHandle| {
            let hm = app.state::<Arc<HistoryManager>>();
            let res = crate::runtime::async_runtime::block_on(
                crate::commands::history::get_audio_file_path(app.clone(), hm, file_name.clone()),
            );
            match res {
                Ok(p) => Some(p.into()),
                Err(e) => {
                    log::error!("Failed to get audio file path: {e}");
                    None
                }
            }
        });
        let p = cx.new(|cx| AudioPlayer::new(load, cx));
        self.players.insert(entry.id, p.clone());
        p
    }

    fn render_entry(&mut self, entry: &HistoryEntry, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let id = entry.id;
        let job = self.jobs.get(&id).cloned();
        let retrying = job.is_some();
        let has_text = !entry.transcription_text.trim().is_empty();
        let expanded = self.expanded.contains(&id);
        let folded = has_text && !retrying && !expanded;
        let player = self.player(entry, cx);

        let progress_text = match &job {
            Some(TranscriptionJobStatus::Queued) => t("settings.history.waiting"),
            Some(TranscriptionJobStatus::Running { percent }) if *percent > 0 => t_with(
                "settings.history.transcribingPercent",
                &[("percent", &percent.to_string())],
            ),
            _ => t("settings.history.transcribing"),
        };

        let icon_button = |name: &str, icon: Icon, tooltip: String| {
            Button::new(SharedString::from(format!("{name}-{id}")))
                .ghost()
                .small()
                .icon(icon)
                .tooltip(tooltip)
        };

        let actions = div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .child(
                icon_button(
                    "copy",
                    Icon::new(if self.copied.contains(&id) {
                        IconName::Check
                    } else {
                        IconName::Copy
                    }),
                    t("settings.history.copyToClipboard"),
                )
                .disabled(!has_text || retrying)
                .on_click(cx.listener(move |this, _, _, cx| this.copy_text(id, cx))),
            )
            .child(
                icon_button(
                    "star",
                    Icon::new(if entry.saved {
                        IconName::StarFill
                    } else {
                        IconName::Star
                    })
                    .when(entry.saved, |i| i.text_color(theme.primary)),
                    if entry.saved {
                        t("settings.history.unsave")
                    } else {
                        t("settings.history.save")
                    },
                )
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_saved(id, cx))),
            )
            .child(if retrying {
                icon_button(
                    "cancel",
                    Icon::new(IconName::Close),
                    t("settings.history.cancelTranscription"),
                )
                .disabled(self.cancelling.contains(&id))
                .on_click(cx.listener(move |this, _, _, cx| this.cancel(id, cx)))
            } else {
                icon_button(
                    "retry",
                    svg(icons::ROTATE_CCW),
                    t("settings.history.retranscribe"),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.retry(id, cx)))
            })
            .child(
                icon_button("delete", svg(icons::TRASH), t("settings.history.delete"))
                    .on_click(cx.listener(move |this, _, _, cx| this.delete_entry(id, cx))),
            );

        let header = div()
            .flex()
            .justify_between()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .flex_shrink_0()
                            .child(format_date_time(entry.timestamp, &i18n::locale())),
                    )
                    .when_some(entry.source_name.clone(), |el, name| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .min_w_0()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(svg(icons::FILE_AUDIO).size(px(14.)).flex_shrink_0())
                                .child(div().truncate().child(name)),
                        )
                    }),
            )
            .child(actions);

        let text: AnyElement = if retrying {
            div()
                .text_sm()
                .italic()
                .w_full()
                .text_color(theme.foreground)
                .child(progress_text)
                .with_animation(
                    ("transcribe-pulse", id as u64),
                    Animation::new(Duration::from_secs(3))
                        .repeat()
                        .with_easing(pulsating_between(0.4, 1.0)),
                    |el, delta| el.opacity(delta),
                )
                .into_any_element()
        } else if has_text {
            div()
                .text_sm()
                .italic()
                .w_full()
                .text_color(theme.foreground)
                .when(folded, |el| el.line_clamp(FOLDED_LINES))
                .child(entry.transcription_text.clone())
                .into_any_element()
        } else {
            div()
                .text_sm()
                .italic()
                .w_full()
                .text_color(theme.muted_foreground)
                // Cancelled, interrupted by a quit, or failed.
                .child(if entry.source_name.is_some() {
                    t("settings.history.notTranscribed")
                } else {
                    t("settings.history.transcriptionFailed")
                })
                .into_any_element()
        };

        let show_toggle =
            has_text && !retrying && (expanded || likely_overflows(&entry.transcription_text));

        div()
            .px_4()
            .pt_2()
            .pb_5()
            .flex()
            .flex_col()
            .gap_3()
            .border_b_1()
            .border_color(theme.border)
            .child(header)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_1()
                    .pb_2()
                    .child(text)
                    .when(show_toggle, |el| {
                        el.child(
                            div()
                                .id(("show-more", id as u64))
                                .text_xs()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(theme.muted_foreground)
                                .cursor_pointer()
                                .hover(|el| el.text_color(theme.primary))
                                .child(if expanded {
                                    t("settings.history.showLess")
                                } else {
                                    t("settings.history.showMore")
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.expanded.remove(&id) {
                                        this.expanded.insert(id);
                                    }
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .child(player)
            .into_any_element()
    }
}

impl Render for HistorySettings {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let reads = self.reads.read(cx).reads.clone();

        let content: AnyElement = if self.loading {
            div()
                .px_4()
                .py_3()
                .text_center()
                .text_color(theme.muted_foreground)
                .child(t("settings.history.loading"))
                .into_any_element()
        } else if self.entries.is_empty() && reads.is_empty() {
            div()
                .px_4()
                .py_3()
                .text_center()
                .text_color(theme.muted_foreground)
                .child(t("settings.history.empty"))
                .into_any_element()
        } else {
            let read_rows = reads.iter().map(|read| {
                div()
                    .px_4()
                    .pt_2()
                    .pb_5()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .h(px(28.))
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(svg(icons::FILE_AUDIO).size(px(14.)))
                            .child(div().truncate().child(read.name.clone())),
                    )
                    .child(
                        div()
                            .text_sm()
                            .italic()
                            .child(t("settings.history.readingFile"))
                            .with_animation(
                                ("read-pulse", read.id),
                                Animation::new(Duration::from_secs(3))
                                    .repeat()
                                    .with_easing(pulsating_between(0.4, 1.0)),
                                |el, delta| el.opacity(delta),
                            ),
                    )
            });
            let entries = std::mem::take(&mut self.entries);
            let rows: Vec<AnyElement> = entries.iter().map(|e| self.render_entry(e, cx)).collect();
            self.entries = entries;

            // Infinite scroll: load the next page once this sentinel is on
            // screen (React used an IntersectionObserver).
            let this = cx.entity().downgrade();
            let sentinel = canvas(
                move |bounds, window, cx| {
                    if bounds.origin.y < window.viewport_size().height {
                        cx.defer(move |cx| {
                            let _ = this.update(cx, |v, cx| v.load_more(cx));
                        });
                    }
                },
                |_, _, _, _| {},
            )
            .w_full()
            .h(px(4.));

            div()
                .flex()
                .flex_col()
                .children(read_rows)
                .children(rows)
                .when(self.has_more, |el| el.child(sentinel))
                .into_any_element()
        };

        let header_button = |id: &'static str, icon: Icon, label: String| {
            Button::new(id).small().outline().icon(icon).label(label)
        };

        let body = div()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .child(
                div()
                    .px_1()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.muted_foreground)
                            .child(t("settings.history.title").to_uppercase()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                header_button(
                                    "transcribe-file",
                                    svg(icons::FILE_PLUS),
                                    t("settings.history.transcribeFile"),
                                )
                                .on_click(|_, _, cx| pick_and_transcribe_files(cx)),
                            )
                            .child(
                                header_button(
                                    "open-recordings",
                                    Icon::new(IconName::FolderOpen),
                                    t("settings.history.openFolder"),
                                )
                                .on_click(|_, _, cx| open_recordings_folder(cx)),
                            ),
                    ),
            )
            .child(
                div()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.background)
                    .child(content),
            );

        // Files dropped on History are transcribed into it (React
        // `FileDropOverlay`, which covered the whole window).
        let overlay = div()
            .id("history-drop-overlay")
            .absolute()
            .inset_0()
            .p_3()
            .opacity(0.)
            .drag_over::<ExternalPaths>(|style, _, _, _| style.opacity(1.))
            .on_drop(|paths: &ExternalPaths, _, cx: &mut App| {
                transcribe_files(paths.paths().to_vec(), cx);
            })
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .rounded(px(12.))
                    .border_2()
                    .border_dashed()
                    .border_color(theme.primary)
                    .bg(theme.background.opacity(0.85))
                    .child(
                        div()
                            .text_base()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(t("settings.history.dropTitle")),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(t("settings.history.dropDescription")),
                    ),
            );

        div()
            .relative()
            .w_full()
            .min_h(px(400.))
            .child(body)
            .child(overlay)
    }
}

fn open_recordings_folder(cx: &mut App) {
    crate::ui::spawn_backend(
        cx,
        |app| crate::commands::open_recordings_folder(app.clone()),
        |res, _| {
            if let Err(e) = res {
                log::error!("Failed to open recordings folder: {e}");
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_timestamp_falls_back_to_raw() {
        assert_eq!(format_date_time(i64::MAX, "en"), i64::MAX.to_string());
    }

    #[test]
    fn english_dates_use_long_month() {
        let s = format_date_time(1_700_000_000, "en");
        assert!(s.contains("2023"), "{s}");
        assert!(s.chars().next().unwrap().is_alphabetic(), "{s}");
    }

    #[test]
    fn overflow_heuristic() {
        assert!(!likely_overflows("short"));
        assert!(likely_overflows("a\nb\nc\nd\ne"));
        assert!(likely_overflows(&"word ".repeat(100)));
    }
}
