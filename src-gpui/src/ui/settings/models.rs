//! The Models page: React `components/settings/models/*` (ModelsSettings,
//! ModelRow, Legend, RetiredModelsNotice, modelEntries) on the shared table
//! in [`crate::ui::models::table`].

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{
    deferred, div, prelude::*, px, AnyElement, App, Context, ElementId, Entity, EventEmitter,
    FontWeight, IntoElement, KeyDownEvent, SharedString, Subscription, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
    notification::Notification,
    tooltip::Tooltip,
    ActiveTheme as _, Disableable as _, Icon, IconName, Root, Sizable as _, WindowExt as _,
};

use crate::commands::models as cmd;
use crate::managers::model::{ModelManager, RetiredModel};
use crate::settings::TranscribeAcceleratorSetting;
use crate::ui::i18n::{t, t_with};
use crate::ui::models::catalog::{self, CatalogModel, Grading, MachineTier, GRADE_CEILINGS};
use crate::ui::models::store::{repo_id_of, DownloadState, ModelStore, ModelStoreEvent};
use crate::ui::models::table::{
    self, download_mark, format_model_size, grade_chip, ink, note, radio_mark, section_label,
    speed_bars, t_plural, Capability, Filters, ModelKind, RowDownload, RowProps, TableModel,
    TableSection,
};
use crate::ui::settings::Section;
use crate::ui::state::AppState;
use crate::ui::{spawn_backend, spawn_backend_async};

/// Past this many models on disk, the rest fold under "Show N more".
const YOURS_LIMIT: usize = 5;

/// Events for the main window.
#[derive(Clone, Debug)]
pub enum ModelsSettingsEvent {
    /// "Change languages": the spoken languages live in General. The page
    /// also switches the main window to General itself (see
    /// [`ModelsSettings::change_languages`]), so handling this is optional.
    ChangeLanguages,
}

/// Where a model is: in use, on disk, on its way, or only in the catalog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Active,
    Loading,
    Ready,
    Downloading,
    Checking,
    Remote,
}

/// The page's model lists (React `Lists`).
struct Lists {
    yours: Vec<TableModel>,
    fits: Vec<TableModel>,
    partial: Vec<TableModel>,
    untested: Vec<TableModel>,
}

pub struct ModelsSettings {
    store: Entity<ModelStore>,
    search: Entity<InputState>,
    filters: Filters,
    /// "Show N more" pressed.
    more: bool,
    /// The row highlighted by ↑↓ from the search.
    highlighted: Option<String>,
    /// Row ids in display order, for ↑↓.
    visible: Vec<String>,
    /// Loading into memory after it was picked.
    switching: Option<String>,
    /// A download that becomes the model in use when it's done.
    target: Option<String>,
    /// A download started elsewhere this page is waiting on for `target`.
    awaiting: Option<String>,
    /// The row asking "Delete …?".
    asking: Option<String>,
    /// Pressed while locked: this row says why nothing happened.
    told: Option<String>,
    legend_open: bool,
    retired: Vec<RetiredModel>,
    retired_deleting: bool,
    /// Notifications raised off the window, shown on the next render.
    pending_notices: Vec<Notification>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ModelsSettingsEvent> for ModelsSettings {}

impl ModelsSettings {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = ModelStore::global(cx);
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t("modelTable.search")));
        let subscriptions = vec![
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.observe(&AppState::global(cx), |_, _, cx| cx.notify()),
            cx.subscribe_in(&store, window, Self::on_store_event),
            cx.subscribe(&search, |this, input, ev: &InputEvent, cx| {
                if let InputEvent::Change = ev {
                    this.filters.query = input.read(cx).value().to_string();
                    this.highlighted = None;
                    cx.notify();
                }
            }),
        ];
        let mut this = Self {
            store,
            search,
            filters: Filters::default(),
            more: false,
            highlighted: None,
            visible: Vec::new(),
            switching: None,
            target: None,
            awaiting: None,
            asking: None,
            told: None,
            legend_open: false,
            retired: Vec::new(),
            retired_deleting: false,
            pending_notices: Vec::new(),
            _subscriptions: subscriptions,
        };
        this.load_retired(cx);
        this
    }

    fn on_store_event(
        &mut self,
        _: &Entity<ModelStore>,
        ev: &ModelStoreEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ev {
            ModelStoreEvent::DownloadFailed { model_id, error } => {
                if self.target.as_deref() == Some(model_id) {
                    self.target = None;
                }
                if self.awaiting.as_deref() == Some(model_id) {
                    self.awaiting = None;
                }
                window.push_notification(
                    Notification::error(error.clone())
                        .title(t("errors.modelDownloadFailed"))
                        .id1::<ModelsSettings>(SharedString::from(model_id.clone())),
                    cx,
                );
            }
            ModelStoreEvent::Error(error) => {
                window.push_notification(Notification::error(error.clone()), cx);
            }
            ModelStoreEvent::DownloadComplete(id) => {
                if self.awaiting.as_deref() == Some(id) {
                    self.awaiting = None;
                    if self.target.as_deref() == Some(id) {
                        self.select(id.clone(), cx);
                    }
                }
            }
            ModelStoreEvent::ModelState(_) => {}
        }
        cx.notify();
    }

    // ───────────────────────── actions ─────────────────────────

    fn locked(&self, cx: &App) -> bool {
        self.store.read(cx).models_locked()
    }

    fn place(&self, id: &str, cx: &App) -> Place {
        if self.switching.as_deref() == Some(id) {
            return Place::Loading;
        }
        let store = self.store.read(cx);
        match store.download_state(id) {
            DownloadState::Checking => Place::Checking,
            DownloadState::Downloading { .. } => Place::Downloading,
            // A stale selection must never make a missing model look in use.
            DownloadState::None => Place::Remote,
            DownloadState::Ready if store.current_model == id => Place::Active,
            DownloadState::Ready => Place::Ready,
        }
    }

    fn select(&mut self, id: String, cx: &mut Context<Self>) {
        // A file is transcribing, so the model in use can't change.
        if self.locked(cx) {
            self.target = None;
            return;
        }
        self.switching = Some(id.clone());
        self.target = None;
        let this = cx.entity();
        self.store.update(cx, |store, cx| {
            store.select_model(id.clone(), cx, move |_, cx| {
                this.update(cx, |s, cx| {
                    if s.switching.as_deref() == Some(id.as_str()) {
                        s.switching = None;
                    }
                    cx.notify();
                })
            })
        });
        cx.notify();
    }

    /// Use a model, downloading it first if needed. The last one pressed wins.
    fn pick_model(&mut self, id: String, cx: &mut Context<Self>) {
        let (on_disk, in_flight) = {
            let store = self.store.read(cx);
            (store.is_on_disk(&id), store.downloading.contains(&id))
        };
        if on_disk {
            self.select(id, cx);
            return;
        }
        // Locked: download it, but don't promise to switch to it.
        if !self.locked(cx) {
            self.target = Some(id.clone());
        }
        if in_flight {
            self.awaiting = Some(id);
        } else {
            let this = cx.entity();
            self.store.update(cx, |store, cx| {
                store.download_model(id.clone(), cx, move |ok, cx| {
                    this.update(cx, |s, cx| {
                        if ok && s.target.as_deref() == Some(id.as_str()) {
                            s.select(id, cx);
                        }
                    })
                })
            });
        }
        cx.notify();
    }

    fn cancel_download(&mut self, id: String, cx: &mut Context<Self>) {
        if self.target.as_deref() == Some(id.as_str()) {
            self.target = None;
        }
        self.store.update(cx, |s, cx| s.cancel_download(id, cx));
        cx.notify();
    }

    /// Row pressed (React `ModelRow.act`).
    fn activate(&mut self, id: String, cx: &mut Context<Self>) {
        let place = self.place(&id, cx);
        if self.asking.is_some() || place == Place::Active || place == Place::Loading {
            return;
        }
        if self.locked(cx) && place == Place::Ready {
            self.told = Some(id);
            cx.notify();
            return;
        }
        self.pick_model(id, cx);
    }

    /// Go to General, where the languages are changed.
    fn change_languages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(ModelsSettingsEvent::ChangeLanguages);
        let main = window.root::<Root>().flatten().and_then(|root| {
            root.read(cx)
                .view()
                .clone()
                .downcast::<crate::ui::main_window::MainWindow>()
                .ok()
        });
        if let Some(main) = main {
            main.update(cx, |mw, cx| mw.select(Section::General, cx));
        }
    }

    fn load_retired(&mut self, cx: &mut Context<Self>) {
        let this = cx.entity();
        spawn_backend(
            cx,
            |app| cmd::get_retired_models(app.state::<Arc<ModelManager>>()),
            move |retired, cx| {
                this.update(cx, |s, cx| {
                    s.retired = retired;
                    cx.notify();
                })
            },
        );
    }

    /// Delete every retired model but the active one (React
    /// `RetiredModelsNotice.handleDelete`).
    fn delete_retired(&mut self, cx: &mut Context<Self>) {
        let current = self.store.read(cx).current_model.clone();
        let ids: Vec<String> = self
            .retired
            .iter()
            .filter(|m| m.id != current)
            .map(|m| m.id.clone())
            .collect();
        self.retired_deleting = true;
        cx.notify();
        let this = cx.entity();
        spawn_backend_async(
            cx,
            move |app| async move {
                let mut failed = 0;
                for id in &ids {
                    if let Err(e) =
                        cmd::delete_retired_model(app.state::<Arc<ModelManager>>(), id.clone())
                            .await
                    {
                        log::warn!("Failed to delete retired model {id}: {e}");
                        failed += 1;
                    }
                }
                (
                    failed,
                    cmd::get_retired_models(app.state::<Arc<ModelManager>>()),
                )
            },
            move |(failed, retired), cx| {
                this.update(cx, |s, cx| {
                    s.retired = retired;
                    s.retired_deleting = false;
                    if failed > 0 {
                        s.pending_notices.push(Notification::error(t(
                            "settings.models.retiredNotice.deleteFailed",
                        )));
                    }
                    cx.notify();
                })
            },
        );
    }

    // ───────────────────────── data ─────────────────────────

    /// The grading, the fit rank of each model, and the page's lists (React
    /// `useModelEntries` + `useModelCatalog`).
    fn entries(&self, cx: &App) -> (Grading, Lists) {
        let settings = AppState::settings(cx);
        let store = self.store.read(cx);
        let langs = if settings.spoken_languages.is_empty() {
            crate::system_languages::suggestion().languages
        } else {
            settings.spoken_languages.clone()
        };
        let tier = if store.has_gpu
            && settings.transcribe_accelerator != TranscribeAcceleratorSetting::Cpu
        {
            MachineTier::Accelerated
        } else {
            MachineTier::Cpu
        };

        // Curated models the app can download, joined by repo.
        let repos: std::collections::HashSet<&str> = store
            .models
            .iter()
            .filter(|i| !i.is_custom)
            .filter_map(repo_id_of)
            .collect();
        let offered_fn = |m: &CatalogModel| repos.contains(m.repository.as_str());
        let offered: Vec<&'static CatalogModel> = store
            .models
            .iter()
            .filter(|i| !i.is_custom)
            .filter_map(repo_id_of)
            .filter_map(catalog::by_repository)
            .filter(|m| m.curated)
            .fold(Vec::new(), |mut acc, m| {
                if !acc.iter().any(|x: &&CatalogModel| x.id == m.id) {
                    acc.push(m);
                }
                acc
            });
        let picks = catalog::picks_for(&langs, offered_fn);
        let fit = catalog::fit_order(&langs, tier, &offered, &picks);
        let grading = Grading::new(langs, tier, &picks);

        let rank_of = |e: &TableModel| -> f64 {
            match e.model {
                Some(m) => fit.get(&m.id).map(|r| *r as f64).unwrap_or_else(|| {
                    1000.0
                        + grading.missing(Some(m)).len() as f64 * 100.0
                        + catalog::average_error(m, &grading.langs).unwrap_or(99.0)
                }),
                None => 10_000.0,
            }
        };

        let entries: Vec<TableModel> = store
            .models
            .iter()
            // Old .bin downloads only while they're still on disk.
            .filter(|i| !crate::ui::models::store::is_legacy_model(i) || i.is_downloaded)
            .map(table::to_table_model)
            .collect();
        let on_disk: HashMap<&str, bool> = store
            .models
            .iter()
            .map(|i| (i.id.as_str(), i.is_downloaded))
            .collect();
        let is_on_disk = |e: &TableModel| on_disk.get(e.id.as_str()).copied().unwrap_or(false);
        let by_fit = |a: &TableModel, b: &TableModel| rank_of(a).total_cmp(&rank_of(b));
        let current = &store.current_model;

        let mut yours: Vec<TableModel> =
            entries.iter().filter(|e| is_on_disk(e)).cloned().collect();
        yours.sort_by(|a, b| {
            (b.id == *current)
                .cmp(&(a.id == *current))
                .then(a.kind.order().cmp(&b.kind.order()))
                .then_with(|| by_fit(a, b))
        });
        let rest: Vec<TableModel> = entries.iter().filter(|e| !is_on_disk(e)).cloned().collect();
        let mut curated: Vec<TableModel> = rest
            .iter()
            .filter(|e| e.kind == ModelKind::Curated)
            .cloned()
            .collect();
        curated.sort_by(by_fit);
        let (fits, partial): (Vec<_>, Vec<_>) = curated
            .into_iter()
            .partition(|e| grading.missing(e.model).is_empty());
        let mut untested: Vec<TableModel> = rest
            .into_iter()
            .filter(|e| e.kind != ModelKind::Curated)
            .collect();
        untested.sort_by(by_fit);
        (
            grading,
            Lists {
                yours,
                fits,
                partial,
                untested,
            },
        )
    }

    // ───────────────────────── rendering ─────────────────────────

    /// A Models page row: the shared table row plus use, stop and delete
    /// (React `ModelRow`).
    fn model_row(
        &self,
        entry: TableModel,
        grading: &Grading,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = ink(cx);
        let id = entry.id.clone();
        let place = self.place(&id, cx);
        let locked = self.locked(cx);
        let target = self.target.as_deref() == Some(id.as_str());
        let percent = self.store.read(cx).percent(&id);
        let asking = self.asking.as_deref() == Some(id.as_str());
        let told = self.told.as_deref() == Some(id.as_str()) && locked;
        let on_disk = matches!(place, Place::Active | Place::Ready | Place::Loading);
        let on = place == Place::Active;
        // While History transcribes, the model in use can't change or go away.
        let deletable = on_disk && !(locked && on);
        let inert = locked && place == Place::Ready;
        let size = format_model_size(entry.size_mb);
        let download = match place {
            Place::Downloading => Some(RowDownload::Downloading { percent }),
            Place::Checking => Some(RowDownload::Checking),
            _ => None,
        };

        let mark = match place {
            Place::Active => radio_mark(true, cx),
            Place::Ready => radio_mark(false, cx),
            Place::Loading => Icon::new(IconName::LoaderCircle)
                .size(px(18.))
                .text_color(c.ink3)
                .into_any_element(),
            Place::Remote => download_mark(cx),
            _ => div().into_any_element(),
        };

        // Page-only states; the table handles downloads, custom and old models.
        let line: Option<AnyElement> = if asking {
            let key = if on {
                "settings.models.deleteAskActive"
            } else {
                "settings.models.deleteAsk"
            };
            Some(
                div()
                    .text_color(c.text)
                    .child(t_with(key, &[("name", &entry.name), ("size", &size)]))
                    .into_any_element(),
            )
        } else if (locked && on) || (told && inert) {
            Some(
                div()
                    .child(t("modelSelector.lockedWhileTranscribing"))
                    .into_any_element(),
            )
        } else if place == Place::Loading {
            Some(div().child(t("settings.models.loading")).into_any_element())
        } else if place == Place::Downloading && target && !locked {
            Some(
                div()
                    .child(t_with(
                        "settings.models.downloadingThenUse",
                        &[
                            ("percent", &(percent.round() as i64).to_string()),
                            ("total", &size),
                        ],
                    ))
                    .into_any_element(),
            )
        } else {
            None
        };

        let slot_button = |name: &str, icon: IconName, label: String| {
            div()
                .id(ElementId::Name(format!("{name}-{id}").into()))
                .size(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7.))
                .cursor_pointer()
                .text_color(c.ink3)
                .hover(move |s| s.bg(c.line).text_color(c.text))
                .tooltip(move |w, cx| Tooltip::new(label.clone()).build(w, cx))
                .child(Icon::new(icon).size(px(14.)))
        };
        let slot: Option<AnyElement> = if download.is_some() {
            let label = t_with("settings.models.cancelDownload", &[("name", &entry.name)]);
            let id2 = id.clone();
            Some(
                slot_button("cancel", IconName::Close, label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.cancel_download(id2.clone(), cx);
                    }))
                    .into_any_element(),
            )
        } else if deletable {
            let label = t_with("settings.models.deleteModel", &[("name", &entry.name)]);
            let id2 = id.clone();
            Some(
                slot_button("delete", IconName::Delete, label)
                    .opacity(0.6)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.asking = Some(id2.clone());
                        cx.notify();
                    }))
                    .into_any_element(),
            )
        } else if locked && on {
            // Where the trash was: the reason it's gone.
            Some(
                Icon::new(IconName::Ban)
                    .size(px(13.))
                    .text_color(c.ink3)
                    .into_any_element(),
            )
        } else {
            None
        };

        let tail: Option<AnyElement> = asking.then(|| {
            let id_del = id.clone();
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_end()
                .gap(px(6.))
                .child(
                    Button::new(SharedString::from(format!("ask-cancel-{id}")))
                        .label(t("settings.models.cancel"))
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.asking = None;
                            cx.notify();
                        })),
                )
                .child(
                    Button::new(SharedString::from(format!("ask-delete-{id}")))
                        .label(t("common.delete"))
                        .danger()
                        .small()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.asking = None;
                            let id = id_del.clone();
                            this.store.update(cx, |s, cx| s.delete_model(id, cx));
                            cx.notify();
                        })),
                )
                .into_any_element()
        });

        let this = cx.entity();
        let id_act = id.clone();
        let debug = AppState::settings(cx).debug_mode;
        table::row(
            RowProps {
                selected: on,
                mark,
                download,
                line,
                slot,
                tail,
                hint: (place == Place::Remote).then(|| t("settings.models.download")),
                inert,
                on_disk,
                highlighted: self.highlighted.as_deref() == Some(id.as_str()),
                debug,
                on_activate: Box::new(move |_, cx| {
                    let id = id_act.clone();
                    this.update(cx, |s, cx| s.activate(id, cx));
                }),
                entry,
            },
            grading,
            true,
            cx,
        )
    }

    /// The "?" in the column heads: the full grade and speed scale (React `Legend`).
    fn legend(&self, tier: MachineTier, cx: &mut Context<Self>) -> AnyElement {
        let c = ink(cx);
        let open = self.legend_open;
        let label = t("settings.models.legend.open");
        let button = div()
            .id("legend-button")
            .size(px(22.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .text_color(if open { c.text } else { c.ink3 })
            .when(open, |d| d.bg(c.line))
            .hover(move |s| s.bg(c.wash).text_color(c.text))
            .tooltip({
                let label = label.clone();
                move |w, cx| Tooltip::new(label.clone()).build(w, cx)
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.legend_open = !this.legend_open;
                cx.notify();
            }))
            .child(Icon::new(IconName::Info).size(px(15.)));
        let n = |x: f64| {
            if x.fract() == 0.0 {
                format!("{x:.0}")
            } else {
                format!("{x:.1}")
            }
        };
        let key = |k: &str| format!("modelTable.rubric.{k}");
        let grade_band = |i: usize| -> String {
            if i == 4 {
                return t_with(&key("over"), &[("min", &n(GRADE_CEILINGS[3].1))]);
            }
            if i == 0 {
                return t_with(&key("under"), &[("max", &n(GRADE_CEILINGS[0].1))]);
            }
            t_with(
                &key("between"),
                &[
                    ("min", &n(GRADE_CEILINGS[i - 1].1)),
                    ("max", &n(GRADE_CEILINGS[i].1)),
                ],
            )
        };
        let cuts = catalog::SPEED_CUTOFFS;
        let speed_band = |level: usize| -> String {
            let i = cuts.len() - level;
            if i >= cuts.len() {
                return t_with(&key("overSeconds"), &[("min", &n(cuts[cuts.len() - 1]))]);
            }
            if i == 0 {
                return t_with(&key("underSeconds"), &[("max", &n(cuts[0]))]);
            }
            t_with(
                &key("betweenSeconds"),
                &[("min", &n(cuts[i - 1])), ("max", &n(cuts[i]))],
            )
        };
        let pair_grid = |items: Vec<(AnyElement, String)>| {
            div()
                .mt(px(8.))
                .flex()
                .flex_wrap()
                .gap_y(px(5.))
                .children(items.into_iter().map(|(el, band)| {
                    div()
                        .w_1_2()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().w(px(30.)).flex().justify_center().child(el))
                        .child(div().text_color(c.ink2).child(band))
                }))
        };
        let letters = [
            catalog::GradeLetter::A,
            catalog::GradeLetter::B,
            catalog::GradeLetter::C,
            catalog::GradeLetter::D,
            catalog::GradeLetter::F,
        ];
        let grades = letters
            .iter()
            .enumerate()
            .map(|(i, l)| {
                (
                    grade_chip(*l, l.as_str(), false, cx).into_any_element(),
                    grade_band(i),
                )
            })
            .collect();
        let speeds = [4usize, 3, 2, 1]
            .into_iter()
            .map(|lvl| (speed_bars(lvl, cx).into_any_element(), speed_band(lvl)))
            .collect();
        let tier_key = match tier {
            MachineTier::Accelerated => "accelerated",
            MachineTier::Cpu => "cpu",
        };
        let panel = open.then(|| {
            deferred(
                div()
                    .id("legend-panel")
                    .absolute()
                    .right_0()
                    .top(px(28.))
                    .w(px(330.))
                    .p(px(14.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(c.line_strong)
                    .bg(c.background)
                    .shadow_lg()
                    .text_xs()
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        this.legend_open = false;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("modelTable.accuracy")),
                    )
                    .child(
                        div()
                            .mt(px(2.))
                            .text_color(c.ink2)
                            .child(t("settings.models.legend.accuracyNote")),
                    )
                    .child(pair_grid(grades))
                    .child(
                        div()
                            .mt(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("modelTable.speed")),
                    )
                    .child(
                        div()
                            .mt(px(2.))
                            .text_color(c.ink2)
                            .child(t(&format!("settings.models.legend.speedNote.{tier_key}"))),
                    )
                    .child(pair_grid(speeds))
                    .child(
                        div()
                            .mt(px(10.))
                            .pt(px(8.))
                            .border_t_1()
                            .border_color(c.line)
                            .text_color(c.ink3)
                            .child(t("settings.models.legend.marks")),
                    ),
            )
            .with_priority(1)
        });
        div()
            .relative()
            .child(button)
            .children(panel)
            .into_any_element()
    }

    /// Look for model files added outside Handy.
    fn rescan_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = ink(cx);
        let rescanning = self.store.read(cx).rescanning;
        let label = t("settings.models.rescan.tooltip");
        div()
            .id("rescan")
            .ml(px(6.))
            .size(px(22.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .text_color(c.ink3)
            .when(!rescanning, |d| {
                d.cursor_pointer()
                    .hover(move |s| s.bg(c.wash).text_color(c.text))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.store.update(cx, |s, cx| s.rescan(cx));
                    }))
            })
            .tooltip(move |w, cx| Tooltip::new(label.clone()).build(w, cx))
            .child(
                Icon::new(if rescanning {
                    IconName::LoaderCircle
                } else {
                    IconName::RefreshCw
                })
                .size(px(12.)),
            )
            .into_any_element()
    }

    fn retired_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let current = self.store.read(cx).current_model.clone();
        let retired: Vec<&RetiredModel> = self.retired.iter().filter(|m| m.id != current).collect();
        if retired.is_empty() {
            return None;
        }
        let theme = cx.theme().clone();
        let c = ink(cx);
        let size = format_model_size(retired.iter().map(|m| m.size_mb as f64).sum());
        Some(
            div()
                .mx(px(12.))
                .mb(px(16.))
                .flex()
                .items_center()
                .gap_3()
                .rounded(px(8.))
                .bg(theme.warning.opacity(0.12))
                .px_3()
                .py(px(10.))
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .size(px(20.))
                        .text_color(theme.warning),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .child(t("settings.models.retiredNotice.title")),
                        )
                        .child(div().text_color(c.ink2).child(t_with(
                            "settings.models.retiredNotice.description",
                            &[("size", &size)],
                        ))),
                )
                .child(
                    Button::new("delete-retired")
                        .warning()
                        .icon(if self.retired_deleting {
                            IconName::LoaderCircle
                        } else {
                            IconName::Delete
                        })
                        .label(t("settings.models.retiredNotice.delete"))
                        .disabled(self.retired_deleting)
                        .on_click(cx.listener(|this, _, _, cx| this.delete_retired(cx))),
                )
                .into_any_element(),
        )
    }

    /// The search and its filters.
    fn search_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = ink(cx);
        let filters = Capability::ALL.iter().map(|cap| {
            let cap = *cap;
            let on = self.filters.on(cap);
            let title = t(&format!("modelTable.tags.{}Title", cap.key()));
            div()
                .id(ElementId::Name(format!("filter-{}", cap.key()).into()))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .h(px(26.))
                .px(px(8.))
                .rounded(px(7.))
                .cursor_pointer()
                .whitespace_nowrap()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .when(on, |d| d.bg(c.line).text_color(c.text))
                .when(!on, |d| {
                    d.text_color(c.ink3)
                        .hover(move |s| s.bg(c.wash).text_color(c.text))
                })
                .tooltip(move |w, cx| Tooltip::new(title.clone()).build(w, cx))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.filters.toggle(cap);
                    this.highlighted = None;
                    cx.notify();
                }))
                .child(Icon::new(cap.icon()).size(px(14.)))
                .child(t(&format!("modelTable.tags.{}", cap.key())))
        });
        div()
            .flex_none()
            .border_b_1()
            .border_color(c.line)
            .px(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(46.))
                    .gap(px(4.))
                    .pl(px(14.))
                    .pr(px(4.))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                div()
                                    .w(px(18.))
                                    .flex()
                                    .justify_center()
                                    .text_color(c.ink3)
                                    .child(Icon::new(IconName::Search).size(px(15.))),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .min_w_0()
                                    .capture_key_down(cx.listener(Self::on_search_key))
                                    .child(Input::new(&self.search).appearance(false)),
                            ),
                    )
                    .child(div().mr(px(2.)).h(px(16.)).w(px(1.)).flex_none().bg(c.line))
                    .children(filters),
            )
            .into_any_element()
    }

    /// ↑↓ move the highlight, Enter presses it, Escape clears the search.
    fn on_search_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev.keystroke.key.as_str() {
            "down" | "up" => {
                cx.stop_propagation();
                let d: isize = if ev.keystroke.key == "down" { 1 } else { -1 };
                if self.visible.is_empty() {
                    return;
                }
                let current = self.store.read(cx).current_model.clone();
                let i = self
                    .highlighted
                    .as_ref()
                    .and_then(|h| self.visible.iter().position(|v| v == h))
                    .or_else(|| self.visible.iter().position(|v| *v == current));
                let last = self.visible.len() as isize - 1;
                let next = match i {
                    None if d > 0 => 0,
                    None => last,
                    Some(i) => (i as isize + d).clamp(0, last),
                };
                self.highlighted = Some(self.visible[next as usize].clone());
                cx.notify();
            }
            "enter" if self.highlighted.is_some() => {
                cx.stop_propagation();
                if let Some(id) = self.highlighted.clone() {
                    self.activate(id, cx);
                }
            }
            "escape" if !self.filters.query.is_empty() => {
                cx.stop_propagation();
                self.search.update(cx, |s, cx| s.set_value("", window, cx));
                self.filters.query.clear();
                self.highlighted = None;
                cx.notify();
            }
            _ => {}
        }
    }
}

impl Render for ModelsSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for note in self.pending_notices.drain(..) {
            window.push_notification(note, cx);
        }
        if !self.locked(cx) {
            self.told = None;
        }
        let c = ink(cx);
        if self.store.read(cx).loading {
            return div()
                .w_full()
                .flex()
                .justify_center()
                .py_16()
                .child(
                    Icon::new(IconName::LoaderCircle)
                        .size(px(32.))
                        .text_color(c.accent),
                )
                .into_any_element();
        }

        let (grading, lists) = self.entries(cx);
        let searching = self.filters.searching();
        let keep = |xs: &[TableModel], f: &Filters| -> Vec<TableModel> {
            xs.iter().filter(|e| f.matches(e)).cloned().collect()
        };
        let filters = self.filters.clone();

        // Sections as (key, label, rows, note, after) before rendering rows.
        type Plan = (
            &'static str,
            AnyElement,
            Vec<TableModel>,
            Option<String>,
            Option<AnyElement>,
        );
        let mut plan: Vec<Plan> = Vec::new();
        if searching {
            plan.push((
                "yours",
                section_label(t("settings.models.sections.yours"), cx),
                keep(&lists.yours, &filters),
                None,
                None,
            ));
            plan.push((
                "fits",
                section_label(t("settings.models.sections.fits"), cx),
                keep(&lists.fits, &filters),
                None,
                None,
            ));
            plan.push((
                "partial",
                section_label(t("modelTable.missingLanguage"), cx),
                keep(&lists.partial, &filters),
                None,
                None,
            ));
            let untested = if filters.query.trim().is_empty() {
                Vec::new()
            } else {
                keep(&lists.untested, &filters)
            };
            plan.push((
                "untested",
                section_label(t("settings.models.sections.untested"), cx),
                untested,
                Some(t("settings.models.untestedNote")),
                None,
            ));
        } else {
            let yours_label = div()
                .flex()
                .items_center()
                .child(section_label(t("settings.models.sections.yours"), cx))
                .child(self.rescan_button(cx))
                .into_any_element();
            let yours_rows = if self.more {
                lists.yours.clone()
            } else {
                lists.yours.iter().take(YOURS_LIMIT).cloned().collect()
            };
            let after = if lists.yours.is_empty() {
                Some(note(t("settings.models.emptyYours"), cx))
            } else if lists.yours.len() > YOURS_LIMIT {
                let more = self.more;
                let text = if more {
                    t("settings.models.showFewer")
                } else {
                    t_with(
                        "settings.models.showMore",
                        &[("count", &(lists.yours.len() - YOURS_LIMIT).to_string())],
                    )
                };
                Some(
                    div()
                        .id("show-more")
                        .ml(px(40.))
                        .mt(px(2.))
                        .h(px(28.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(2.))
                        .cursor_pointer()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c.ink2)
                        .hover(move |s| s.text_color(c.text))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.more = !this.more;
                            cx.notify();
                        }))
                        .child(text)
                        .child(
                            Icon::new(if more {
                                IconName::ChevronUp
                            } else {
                                IconName::ChevronDown
                            })
                            .size(px(12.)),
                        )
                        .into_any_element(),
                )
            } else {
                None
            };
            plan.push(("yours", yours_label, yours_rows, None, after));
            plan.push((
                "fits",
                section_label(t("settings.models.sections.fits"), cx),
                lists.fits.clone(),
                None,
                None,
            ));
            plan.push((
                "partial",
                section_label(t("modelTable.missingLanguage"), cx),
                lists.partial.clone(),
                None,
                None,
            ));
        }
        // "Yours" always shows at rest; a search hides empty sections.
        plan.retain(|(key, _, rows, _, _)| !rows.is_empty() || (*key == "yours" && !searching));

        self.visible = plan
            .iter()
            .flat_map(|p| p.2.iter().map(|e| e.id.clone()))
            .collect();
        if let Some(h) = &self.highlighted {
            if !self.visible.contains(h) {
                self.highlighted = None;
            }
        }

        let sections: Vec<TableSection> = plan
            .into_iter()
            .map(|(key, label, rows, note, after)| TableSection {
                key,
                label,
                rows: rows
                    .into_iter()
                    .map(|e| self.model_row(e, &grading, cx))
                    .collect(),
                note,
                after,
            })
            .collect();

        let footer = (!searching && !lists.untested.is_empty()).then(|| {
            note(
                t_plural("settings.models.untestedHidden", lists.untested.len()),
                cx,
            )
        });
        let empty_text = if filters.query.trim().is_empty() {
            t("modelTable.noFilterMatch")
        } else {
            t_with("modelTable.noMatch", &[("query", filters.query.trim())])
        };
        let legend = self.legend(grading.tier, cx);
        let body = table::sections_body(&grading, sections, Some(legend), footer, empty_text, cx);

        div()
            .w_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .mb(px(16.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("settings.models.title")),
                    )
                    .child(
                        div()
                            .id("change-languages")
                            .flex_none()
                            .cursor_pointer()
                            .text_sm()
                            .text_color(c.text)
                            .underline()
                            .on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.change_languages(window, cx)
                                }),
                            )
                            .child(t("settings.models.changeLanguages")),
                    ),
            )
            .children(self.retired_notice(cx))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(c.line)
                    .bg(c.background)
                    .child(self.search_bar(cx))
                    .child(body),
            )
            .into_any_element()
    }
}
