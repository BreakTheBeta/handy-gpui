//! "Your models need an update" (React `ModelMigration.tsx`): a returning
//! user's selected model is a retired (ONNX) model still on disk. Download
//! the replacements, switch to the one for the model in use, then remove the
//! old files — an old file goes only after its replacement is in use, so a
//! failure never leaves someone with neither.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{
    div, prelude::*, px, AnyElement, Context, Entity, EventEmitter, IntoElement, SharedString,
    Window,
};
use gpui_component::{
    button::Button, checkbox::Checkbox, progress::ProgressCircle, spinner::Spinner,
    ActiveTheme as _, Icon, IconName, Sizable as _,
};

use super::catalog::repo_id_of;
use super::models::{self, Models};
use super::shell::{self, header, Shell};
use crate::managers::model::{ModelInfo, ModelManager, RetiredModel};
use crate::ui::i18n::{t, t_with};

pub enum MigrationEvent {
    Complete,
    /// To the model picker (nothing ticked, or the update failed).
    ChooseAnother,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Choose,
    Migrating,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Done,
    Failed,
}

#[derive(Clone, Copy, PartialEq)]
enum RowState {
    Idle,
    Ready,
    Failed,
    Percent(f64),
}

pub struct ModelMigration {
    in_use: String,
    models: Entity<Models>,
    /// Read once: deleting old files takes them off disk, and rows must not
    /// vanish mid-flow.
    snapshot: Option<Vec<RetiredModel>>,
    phase: Phase,
    picked: HashSet<String>,
    outcomes: HashMap<String, Outcome>,
    finalizing: HashSet<String>,
    wrapping_up: bool,
}

impl EventEmitter<MigrationEvent> for ModelMigration {}

impl ModelMigration {
    pub fn new(in_use: String, cx: &mut Context<Self>) -> Self {
        let models = Models::global(cx);
        cx.observe(&models, |this, _, cx| {
            this.effects(cx);
            cx.notify();
        })
        .detach();
        let this = cx.entity();
        let lead = in_use.clone();
        crate::ui::spawn_backend(
            cx,
            |app| {
                app.try_state::<Arc<ModelManager>>()
                    .map(|mm| mm.get_retired_models())
            },
            move |retired, cx| {
                this.update(cx, |m, cx| match retired {
                    Some(mut retired) => {
                        // The model in use always leads the list.
                        retired.sort_by_key(|r| r.id != lead);
                        m.snapshot = Some(retired);
                        m.picked = HashSet::from([lead]);
                        cx.notify();
                    }
                    None => {
                        log::error!("Failed to list retired models");
                        cx.emit(MigrationEvent::ChooseAnother);
                    }
                })
            },
        );
        Self {
            in_use,
            models,
            snapshot: None,
            phase: Phase::Choose,
            picked: HashSet::new(),
            outcomes: HashMap::new(),
            finalizing: HashSet::new(),
            wrapping_up: false,
        }
    }

    /// Each retired model with the catalog model that replaces it (by repo).
    fn rows(&self, cx: &gpui::App) -> Vec<(RetiredModel, ModelInfo)> {
        let infos = &self.models.read(cx).infos;
        self.snapshot
            .iter()
            .flatten()
            .filter_map(|r| {
                infos
                    .iter()
                    .find(|m| repo_id_of(m) == Some(r.replacement_repo.as_str()))
                    .map(|m| (r.clone(), m.clone()))
            })
            .collect()
    }

    fn chosen(&self, cx: &gpui::App) -> Vec<(RetiredModel, ModelInfo)> {
        self.rows(cx)
            .into_iter()
            .filter(|(r, _)| self.picked.contains(&r.id))
            .collect()
    }

    /// The replacement that becomes the selected model.
    fn target_id(&self, cx: &gpui::App) -> Option<String> {
        let chosen = self.chosen(cx);
        chosen
            .iter()
            .find(|(r, _)| r.id == self.in_use)
            .or(chosen.first())
            .map(|(r, _)| r.id.clone())
    }

    /// Downloaded and verified: safe to switch to and to drop the old.
    fn replacement_ready(&self, info: &ModelInfo, cx: &gpui::App) -> bool {
        let m = self.models.read(cx);
        m.info(&info.id).is_some_and(|i| i.is_downloaded)
            && !m.is_downloading(&info.id)
            && !m.is_verifying(&info.id)
    }

    fn row_state(&self, retired: &RetiredModel, info: &ModelInfo, cx: &gpui::App) -> RowState {
        if !self.picked.contains(&retired.id) || self.phase == Phase::Choose {
            return RowState::Idle;
        }
        match self.outcomes.get(&retired.id) {
            Some(Outcome::Done) => return RowState::Ready,
            Some(Outcome::Failed) => return RowState::Failed,
            None => {}
        }
        let m = self.models.read(cx);
        if m.is_downloading(&info.id) {
            return RowState::Percent(m.progress_of(&info.id).map(|p| p.percentage).unwrap_or(0.0));
        }
        RowState::Percent(100.0)
    }

    fn download(&mut self, retired_id: String, info_id: String, cx: &mut Context<Self>) {
        self.outcomes.remove(&retired_id);
        let this = cx.entity().downgrade();
        self.models.update(cx, |m, cx| {
            m.download(info_id, cx, move |ok, cx| {
                if !ok {
                    let _ = this.update(cx, |mm, cx| {
                        mm.outcomes.insert(retired_id, Outcome::Failed);
                        cx.notify();
                    });
                }
            })
        });
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        self.phase = Phase::Migrating;
        // All at once; ready-made replacements are picked up by effects.
        for (r, info) in self.chosen(cx) {
            if !info.is_downloaded {
                self.download(r.id, info.id, cx);
            }
        }
        self.effects(cx);
        cx.notify();
    }

    fn retry(&mut self, retired: RetiredModel, info: ModelInfo, cx: &mut Context<Self>) {
        self.outcomes.remove(&retired.id);
        self.finalizing.remove(&retired.id);
        // A replacement that downloaded but couldn't be selected only needs
        // the finalize step again.
        if !self.replacement_ready(&info, cx) {
            self.download(retired.id, info.id, cx);
        }
        self.effects(cx);
        cx.notify();
    }

    fn effects(&mut self, cx: &mut Context<Self>) {
        if self.phase != Phase::Migrating {
            return;
        }
        let target = self.target_id(cx);
        let chosen = self.chosen(cx);
        // Each ready replacement: switch to it if it's the target, then delete
        // its old version.
        for (r, info) in &chosen {
            if self.finalizing.contains(&r.id)
                || self.outcomes.get(&r.id) == Some(&Outcome::Failed)
                || !self.replacement_ready(info, cx)
            {
                continue;
            }
            self.finalizing.insert(r.id.clone());
            let retired_id = r.id.clone();
            let this = cx.entity().downgrade();
            let delete_old = move |this: gpui::WeakEntity<Self>, cx: &mut gpui::App| {
                let id = retired_id.clone();
                crate::ui::spawn_backend(
                    cx,
                    move |app| {
                        if let Some(mm) = app.try_state::<Arc<ModelManager>>() {
                            if let Err(e) = mm.delete_retired_model(&id) {
                                log::warn!("Failed to delete retired model {id}: {e}");
                            }
                        }
                    },
                    move |_, cx| {
                        let _ = this.update(cx, |m, cx| {
                            m.outcomes.insert(retired_id, Outcome::Done);
                            m.wrap_up(cx);
                            cx.notify();
                        });
                    },
                );
            };
            if target.as_deref() == Some(r.id.as_str()) {
                let rid = r.id.clone();
                self.models.update(cx, |m, cx| {
                    m.select(info.id.clone(), cx, move |ok, cx| {
                        if ok {
                            delete_old(this, cx);
                        } else {
                            crate::ui::notices::notify(cx, t("onboarding.errors.selectModel"));
                            let _ = this.update(cx, |m, cx| {
                                m.finalizing.remove(&rid);
                                m.outcomes.insert(rid, Outcome::Failed);
                                cx.notify();
                            });
                        }
                    })
                });
            } else {
                delete_old(this, cx);
            }
        }
        self.wrap_up(cx);
    }

    /// Once the target is in use and every other pick finished or failed;
    /// unticked models are removed here.
    fn wrap_up(&mut self, cx: &mut Context<Self>) {
        if self.phase != Phase::Migrating || self.wrapping_up {
            return;
        }
        if let Some(target) = self.target_id(cx) {
            if self.outcomes.get(&target) != Some(&Outcome::Done) {
                return;
            }
        }
        let chosen = self.chosen(cx);
        if !chosen
            .iter()
            .all(|(r, _)| self.outcomes.contains_key(&r.id))
        {
            return;
        }
        self.wrapping_up = true;
        let unpicked: Vec<String> = self
            .rows(cx)
            .into_iter()
            .filter(|(r, _)| !self.picked.contains(&r.id))
            .map(|(r, _)| r.id)
            .collect();
        let this = cx.entity().downgrade();
        crate::ui::spawn_backend(
            cx,
            move |app| {
                if let Some(mm) = app.try_state::<Arc<ModelManager>>() {
                    for id in unpicked {
                        let _ = mm.delete_retired_model(&id);
                    }
                }
            },
            move |_, cx| {
                let _ = this.update(cx, |_, cx| cx.emit(MigrationEvent::Complete));
            },
        );
    }
}

impl Render for ModelMigration {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        if self.snapshot.is_none() {
            return div().size_full().into_any_element();
        }
        let rows = self.rows(cx);
        let chosen = self.chosen(cx);
        let to_download: Vec<&(RetiredModel, ModelInfo)> =
            chosen.iter().filter(|(_, i)| !i.is_downloaded).collect();
        let download_mb: f64 = to_download.iter().map(|(_, i)| i.size_mb as f64).sum();
        let states: Vec<RowState> = rows.iter().map(|(r, i)| self.row_state(r, i, cx)).collect();
        let downloading = rows
            .iter()
            .zip(&states)
            .any(|((r, _), s)| self.picked.contains(&r.id) && matches!(s, RowState::Percent(_)));
        let target = self.target_id(cx);
        let target_failed = target
            .as_ref()
            .is_some_and(|t| self.outcomes.get(t) == Some(&Outcome::Failed));
        let target_row = target
            .as_ref()
            .and_then(|t| chosen.iter().find(|(r, _)| &r.id == t))
            .cloned();
        let loading_target = self.phase == Phase::Migrating
            && !downloading
            && target_row.as_ref().is_some_and(|(r, i)| {
                !self.outcomes.contains_key(&r.id) && self.replacement_ready(i, cx)
            });

        // Combined time left, once every active download has a measured rate.
        let mut rate = 0.0;
        let mut remaining = 0.0;
        let mut measured = true;
        {
            let m = self.models.read(cx);
            for ((r, info), s) in rows.iter().zip(&states) {
                let RowState::Percent(pct) = s else { continue };
                if *pct >= 100.0 || !self.picked.contains(&r.id) {
                    continue;
                }
                let p = m.progress_of(&info.id);
                match p.and_then(|p| p.bytes_per_sec) {
                    Some(r) => rate += r,
                    None => measured = false,
                }
                remaining += match p {
                    Some(p) if p.total > 0 => p.total.saturating_sub(p.downloaded) as f64,
                    _ => info.size_mb as f64 * models::BYTES_PER_MB * (1.0 - pct / 100.0),
                };
            }
        }
        let time_left = models::time_left(
            (measured && rate > 0.0 && remaining > 0.0).then(|| remaining / rate),
        );

        let show_checks = rows.len() > 1;
        let no_way_forward = chosen.is_empty();
        let migrating = self.phase == Phase::Migrating;
        let working = migrating && (downloading || !target_failed);

        let choose_another = |label_id: &'static str, cx: &mut Context<Self>| {
            shell::primary(
                label_id,
                t("onboarding.migration.chooseAnother"),
                false,
                cx.listener(|_, _, _, cx| cx.emit(MigrationEvent::ChooseAnother)),
            )
        };
        let primary = if self.phase == Phase::Choose {
            Some(if no_way_forward {
                choose_another("migration-choose", cx)
            } else {
                let label = if !to_download.is_empty() {
                    t_with(
                        "onboarding.migration.download",
                        &[("size", &models::format_size_mb(download_mb))],
                    )
                } else {
                    t("onboarding.migration.continue")
                };
                shell::primary(
                    "migration-start",
                    label,
                    false,
                    cx.listener(|this, _, _, cx| this.start(cx)),
                )
            })
        } else if target_failed && !downloading {
            Some(choose_another("migration-choose", cx))
        } else {
            None
        };
        let hint = working.then(|| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(Spinner::new().small())
                .when_some(
                    loading_target.then_some(target_row.clone()).flatten(),
                    |el, (_, i)| {
                        el.child(t_with("modelSelector.loading", &[("modelName", &i.name)]))
                    },
                )
                .when_some(time_left, |el, tl| {
                    el.child(t_with("onboarding.download.timeLeft", &[("time", &tl)]))
                })
                .into_any_element()
        });
        let left = (self.phase == Phase::Choose && !no_way_forward).then(|| {
            shell::link(
                "migration-choose-link",
                t("onboarding.migration.chooseAnother"),
                theme.muted_foreground,
                cx.listener(|_, _, _, cx| cx.emit(MigrationEvent::ChooseAnother)),
            )
        });

        let list =
            div()
                .w_full()
                .flex()
                .flex_col()
                .rounded(px(12.))
                .border_1()
                .border_color(theme.border)
                .children(rows.iter().zip(states).enumerate().map(
                    |(i, ((retired, info), state))| {
                        let chosen_row = self.picked.contains(&retired.id);
                        let toggleable = show_checks && self.phase == Phase::Choose;
                        let rid = retired.id.clone();
                        let status: AnyElement = if state == RowState::Failed {
                            let (r, inf) = (retired.clone(), info.clone());
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.danger)
                                        .child(t("onboarding.migration.failed")),
                                )
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "retry-{}",
                                        retired.id
                                    )))
                                    .outline()
                                    .small()
                                    .label(t("onboarding.migration.retry"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.retry(r.clone(), inf.clone(), cx)
                                    })),
                                )
                                .into_any_element()
                        } else if state == RowState::Ready || (chosen_row && info.is_downloaded) {
                            Icon::new(IconName::CircleCheck)
                                .small()
                                .text_color(theme.success)
                                .into_any_element()
                        } else if let RowState::Percent(p) = state {
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(format!("{}%", p.floor() as u32)),
                                )
                                .child(
                                    ProgressCircle::new(SharedString::from(format!(
                                        "ring-{}",
                                        retired.id
                                    )))
                                    .value(p as f32)
                                    .small(),
                                )
                                .into_any_element()
                        } else {
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(models::format_size_mb(info.size_mb as f64))
                                .into_any_element()
                        };
                        div()
                            .id(SharedString::from(format!("migrate-{}", retired.id)))
                            .flex()
                            .items_center()
                            .gap_3()
                            .px_4()
                            .py_3()
                            .when(i > 0, |el| el.border_t_1().border_color(theme.border))
                            .when(toggleable, |el| {
                                el.cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if !this.picked.remove(&rid) {
                                            this.picked.insert(rid.clone());
                                        }
                                        cx.notify();
                                    }))
                            })
                            .when(show_checks, |el| {
                                el.child(
                                    Checkbox::new(SharedString::from(format!(
                                        "check-{}",
                                        retired.id
                                    )))
                                    .checked(chosen_row),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child(info.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(t_with(
                                                "onboarding.migration.replaces",
                                                &[("name", &retired.name)],
                                            ))
                                            .child(
                                                div()
                                                    .px_1p5()
                                                    .rounded(px(4.))
                                                    .bg(theme.secondary)
                                                    .child(t("onboarding.migration.oldFormat")),
                                            ),
                                    ),
                            )
                            .child(status)
                    },
                ));

        let head = header(
            t("onboarding.migration.title"),
            Some(
                div()
                    .child(t("onboarding.migration.description"))
                    .into_any_element(),
            ),
            cx,
        );
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .px(px(48.))
            .pt(px(24.))
            .child(head)
            .child(div().h(px(24.)).flex_none())
            .child(list);
        Shell {
            left,
            hint,
            primary,
            ..Default::default()
        }
        .render(body, cx)
    }
}
