//! Screen 3: pick one of three suggested models, or Show all (React
//! `screens/Model.tsx`). The full list is a plain searchable list rather than
//! the Models page's table (which another port owns).

use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Hsla, IntoElement, SharedString, Window,
};
use gpui_component::{input::Input, radio::Radio, ActiveTheme as _, Icon, IconName, Sizable as _};

use super::super::catalog::{
    grade_for, overall_grade, CatalogModel, GradeLetter, ModelCatalog, ModelRow, PickRole,
};
use super::super::flow::OnboardingFlow;
use super::super::models::{self, DownloadState};
use super::super::shell::{self, header, language_name, Shell};
use crate::ui::i18n::{t, t_with};

/// The wait cutoffs, in seconds: four bars under 2s, three under 3.5s, ...
const SPEED_CUTOFFS: [f64; 4] = [2.0, 3.5, 7.5, 20.0];

pub fn speed_level(wait: Option<f64>) -> usize {
    wait.map(|w| SPEED_CUTOFFS.iter().filter(|c| w < **c).count())
        .unwrap_or(0)
}

pub fn speed_words(wait: Option<f64>) -> String {
    match wait {
        None => t("modelTable.speedUntested"),
        Some(_) => t(&format!("modelTable.speedWords.{}", speed_level(wait))),
    }
}

fn grade_color(letter: GradeLetter, cx: &App) -> Hsla {
    let theme = cx.theme();
    match letter {
        GradeLetter::A => theme.success,
        GradeLetter::B => theme.info,
        GradeLetter::C => theme.warning,
        GradeLetter::D | GradeLetter::F => theme.danger,
        GradeLetter::None => theme.muted_foreground,
    }
}

fn grade_chip(label: &str, letter: GradeLetter, cx: &App) -> AnyElement {
    let color = grade_color(letter, cx);
    div()
        .min_w(px(26.))
        .px_1()
        .rounded(px(4.))
        .border_1()
        .border_color(color)
        .text_color(color)
        .text_xs()
        .font_weight(gpui::FontWeight::BOLD)
        .text_center()
        .child(label.to_string())
        .into_any_element()
}

fn speed_bars(level: usize, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .flex()
        .items_end()
        .gap(px(2.))
        .children((0..4).map(|i| {
            div()
                .w(px(4.))
                .h(px([5., 8., 11., 14.][i]))
                .rounded(px(1.))
                .bg(if i < level {
                    theme.foreground
                } else {
                    theme.border
                })
        }))
        .into_any_element()
}

fn tag(text: String, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .px_1p5()
        .rounded(px(4.))
        .bg(theme.secondary)
        .text_xs()
        .text_color(theme.muted_foreground)
        .child(text)
        .into_any_element()
}

/// What a model can do besides transcribe.
fn capability_tags(m: &CatalogModel, cx: &App) -> Vec<AnyElement> {
    let mut tags = Vec::new();
    if m.capabilities.streaming {
        tags.push(tag(t("modelTable.tags.preview"), cx));
    }
    if m.capabilities.translate {
        tags.push(tag(t("modelTable.tags.translate"), cx));
    }
    tags
}

fn role_key(role: Option<PickRole>) -> &'static str {
    role.map(|r| r.key()).unwrap_or("fromAll")
}

impl OnboardingFlow {
    pub(in super::super) fn render_model(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let catalog = self.catalog(cx);
        let langs = catalog.langs.clone();
        let Some(pick) = catalog
            .picks
            .iter()
            .find(|p| p.role == PickRole::Pick)
            .or(catalog.picks.first())
            .cloned()
        else {
            return Shell {
                progress: self.progress(cx),
                on_back: Some(shell::handler(cx.listener(|this, _, _, cx| this.back(cx)))),
                ..Default::default()
            }
            .render(div(), cx);
        };
        let selected_id = self
            .p
            .model_id
            .clone()
            .or(self.p.download_id.clone())
            .unwrap_or(pick.model.id.clone());
        // A model picked from the full list stays as a fourth card unless a pick.
        let extra_id = if !catalog.is_pick(&selected_id) {
            Some(selected_id.clone())
        } else {
            self.p
                .extra_model_id
                .clone()
                .filter(|e| !catalog.is_pick(e))
        };
        if extra_id != self.p.extra_model_id {
            let e = extra_id.clone();
            self.p.extra_model_id = e;
        }
        let selected = catalog.by_id(&selected_id).unwrap_or(pick.model);

        // The download.
        let loading = self.p.download_id.as_deref().and_then(|d| catalog.by_id(d));
        let loading_state = self.download_state(&catalog, loading, cx);
        let download_line = |id: &str| -> Option<AnyElement> {
            if self.p.download_id.as_deref() != Some(id) {
                return None;
            }
            let (left, right, value) = match &loading_state {
                DownloadState::Failed => {
                    return Some(
                        div()
                            .mt_2()
                            .text_xs()
                            .text_color(theme.warning)
                            .child(t("onboarding.download.failed"))
                            .into_any_element(),
                    )
                }
                DownloadState::Checking => (t("onboarding.download.checking"), None, 1.0),
                DownloadState::Downloading {
                    progress,
                    eta_seconds,
                    downloaded,
                    total,
                    bytes_per_sec,
                } => {
                    let size_mb = loading
                        .and_then(|m| catalog.info_for(m))
                        .map(|i| i.size_mb as f64);
                    let total_s = if *total > 0 {
                        models::format_bytes(*total)
                    } else {
                        models::format_size_mb(size_mb.unwrap_or(0.0))
                    };
                    let left = t_with(
                        "onboarding.download.cardProgress",
                        &[
                            ("percent", &models::percent(*progress).to_string()),
                            ("done", &models::format_bytes(*downloaded)),
                            ("total", &total_s),
                        ],
                    );
                    let speed = models::speed(*bytes_per_sec);
                    let time = models::time_left(*eta_seconds);
                    let right = match (speed, time) {
                        (Some(s), Some(tm)) => Some(t_with(
                            "onboarding.download.speedLeft",
                            &[("speed", &s), ("time", &tm)],
                        )),
                        (Some(s), None) => Some(s),
                        (None, Some(tm)) => {
                            Some(t_with("onboarding.download.timeLeft", &[("time", &tm)]))
                        }
                        _ => None,
                    };
                    (left, right, *progress)
                }
                _ => return None,
            };
            Some(
                div()
                    .mt_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        gpui_component::progress::Progress::new(SharedString::from(format!(
                            "dl-{id}"
                        )))
                        .value((value * 100.0) as f32),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(left)
                            .children(right),
                    )
                    .into_any_element(),
            )
        };

        let size_of = |m: &CatalogModel| {
            models::format_size_mb(catalog.info_for(m).map(|i| i.size_mb as f64).unwrap_or(0.0))
        };

        // The selected model's card.
        let full_card = |row: &ModelRow,
                         role: Option<PickRole>,
                         cx: &mut Context<Self>|
         -> AnyElement {
            let m = row.model;
            let line = if role.is_none() {
                m.description.clone()
            } else {
                t(&format!("onboarding.model.lines.{}", role_key(role)))
            };
            let grades = langs.iter().map(|l| {
                let g = grade_for(m, l);
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(grade_chip(&g.label, g.letter, cx))
                    .child(div().text_sm().child(if langs.len() > 5 {
                        l.to_uppercase()
                    } else {
                        language_name(l)
                    }))
            });
            div()
                .id(SharedString::from(format!("card-{}", m.id)))
                .w_full()
                .flex()
                .flex_col()
                .rounded(px(12.))
                .border_2()
                .border_color(theme.primary)
                .px_5()
                .py_4()
                .text_sm()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2p5()
                        .child(Radio::new(SharedString::from(format!("r-{}", m.id))).checked(true))
                        .child(div().text_base().font_weight(gpui::FontWeight::BOLD).child(
                            t(&format!("modelTable.roles.{}", role_key(role))).to_uppercase(),
                        ))
                        .children(capability_tags(m, cx))
                        .child(
                            div()
                                .ml_auto()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(size_of(m)),
                        ),
                )
                .child(
                    div()
                        .mt_1()
                        .text_lg()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme.muted_foreground)
                        .child(m.name.clone()),
                )
                .child(
                    div()
                        .mt_0p5()
                        .text_color(theme.muted_foreground)
                        .child(line),
                )
                .child(
                    div()
                        .mt_2p5()
                        .flex()
                        .gap_3()
                        .child(
                            div()
                                .w(px(84.))
                                .text_color(theme.muted_foreground)
                                .child(t("modelTable.accuracy")),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_x_4()
                                .gap_y_1()
                                .children(grades),
                        ),
                )
                .child(
                    div()
                        .mt_2()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .w(px(84.))
                                .text_color(theme.muted_foreground)
                                .child(t("modelTable.speed")),
                        )
                        .child(speed_bars(speed_level(row.wait), cx))
                        .child(speed_words(row.wait)),
                )
                .children(download_line(&m.id))
                .into_any_element()
        };

        // A pick that isn't selected: one line with its overall grade.
        let small_card = |row: &ModelRow,
                          role: Option<PickRole>,
                          cx: &mut Context<Self>|
         -> AnyElement {
            let m = row.model;
            let overall = overall_grade(m, &langs);
            let id = m.id.clone();
            let words = if role.is_none() {
                m.name.clone()
            } else {
                format!(
                    "{} · {}",
                    m.name,
                    t(&format!("onboarding.model.shorts.{}", role_key(role)))
                )
            };
            div()
                .id(SharedString::from(format!("card-{}", m.id)))
                .w_full()
                .flex()
                .flex_col()
                .rounded(px(10.))
                .border_1()
                .border_color(theme.border)
                .px_5()
                .py_2()
                .cursor_pointer()
                .hover(|el| el.bg(theme.secondary))
                .text_sm()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set(|p| p.model_id = Some(id.clone()), cx)
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2p5()
                        .child(Radio::new(SharedString::from(format!("r-{}", m.id))).checked(false))
                        .child(div().text_xs().font_weight(gpui::FontWeight::BOLD).child(
                            t(&format!("modelTable.roles.{}", role_key(role))).to_uppercase(),
                        ))
                        .children(capability_tags(m, cx))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_color(theme.muted_foreground)
                                .when(!row.missing.is_empty(), |el| el.opacity(0.6))
                                .child(words),
                        )
                        .child(grade_chip(&overall.label, overall.letter, cx))
                        .child(speed_bars(speed_level(row.wait), cx))
                        .child(
                            div()
                                .min_w(px(50.))
                                .text_right()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(size_of(m)),
                        ),
                )
                .children(
                    (self.p.download_id.as_deref() == Some(&m.id)
                        && matches!(
                            loading_state,
                            DownloadState::Downloading { .. } | DownloadState::Checking
                        ))
                    .then(|| {
                        let v = match loading_state {
                            DownloadState::Downloading { progress, .. } => progress,
                            _ => 1.0,
                        };
                        div().mt_1().child(
                            gpui_component::progress::Progress::new(SharedString::from(format!(
                                "thin-{}",
                                m.id
                            )))
                            .value((v * 100.0) as f32),
                        )
                    }),
                )
                .into_any_element()
        };

        // The footer.
        let selected_state = self.download_state(&catalog, Some(selected), cx);
        let continuing = selected_state == DownloadState::Ready
            || (self.p.download_id.as_deref() == Some(&selected_id)
                && selected_state != DownloadState::Failed);
        // Switching mid-download pauses it (the partial stays on disk).
        let switching = match (&loading, &loading_state) {
            (Some(l), DownloadState::Downloading { progress, .. }) if l.id != selected_id => {
                Some((l.name.clone(), models::percent(*progress)))
            }
            _ => None,
        };
        let label = if continuing {
            t("onboarding.shell.continue")
        } else {
            t_with(
                if switching.is_some() {
                    "onboarding.model.downloadInstead"
                } else {
                    "onboarding.model.download"
                },
                &[("size", &size_of(selected))],
            )
        };
        let choose_id = selected_id.clone();
        let primary = shell::primary(
            "model-primary",
            label,
            false,
            cx.listener(move |this, _, _, cx| this.choose_model(choose_id.clone(), cx)),
        );
        let hint: Option<AnyElement> = if let Some((name, percent)) = switching {
            Some(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme.foreground)
                            .child(t_with(
                                "onboarding.model.pauses",
                                &[("name", &name), ("percent", &percent.to_string())],
                            )),
                    )
                    .child(div().text_xs().child(t("onboarding.model.resumeLater")))
                    .into_any_element(),
            )
        } else if continuing {
            None
        } else {
            Some(div().child(t("onboarding.model.hint")).into_any_element())
        };

        let head = header(
            t("onboarding.model.title"),
            Some(
                div()
                    .child(t("onboarding.model.subtitle"))
                    .into_any_element(),
            ),
            cx,
        );

        if !self.show_all {
            let extra = extra_id
                .as_deref()
                .and_then(|id| catalog.row_for(id))
                .cloned();
            let mut items: Vec<AnyElement> = Vec::new();
            for p in catalog.picks.clone() {
                let Some(row) = catalog.row_for(&p.model.id).cloned() else {
                    continue;
                };
                if p.model.id == selected_id {
                    items.push(full_card(&row, Some(p.role), cx));
                } else {
                    items.push(small_card(&row, Some(p.role), cx));
                }
            }
            if let Some(row) = extra {
                if row.model.id == selected_id {
                    items.push(full_card(&row, None, cx));
                } else {
                    items.push(small_card(&row, None, cx));
                }
            }
            let show_all = div()
                .id("show-all")
                .mt_2()
                .h(px(38.))
                .flex()
                .items_center()
                .gap_2()
                .px_5()
                .rounded(px(10.))
                .border_1()
                .border_dashed()
                .border_color(theme.border)
                .cursor_pointer()
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme.muted_foreground)
                .hover(|el| el.bg(theme.secondary).text_color(theme.foreground))
                .child(t_with(
                    "onboarding.model.showAll",
                    &[("count", &catalog.offered.len().to_string())],
                ))
                .child(Icon::new(IconName::ChevronRight).xsmall())
                .on_click(cx.listener(|this, _, window, cx| {
                    this.show_all = true;
                    this.model_input.update(cx, |s, cx| s.focus(window, cx));
                    cx.notify();
                }));
            let body = div()
                .size_full()
                .flex()
                .flex_col()
                .justify_center()
                .px(px(48.))
                .child(head)
                .child(div().h(px(24.)).flex_none())
                .child(div().flex().flex_col().gap_2().children(items))
                .child(show_all);
            let on_back = match self.p.return_to {
                Some(to) => shell::handler(cx.listener(move |this, _, _, cx| this.go(to, cx))),
                None => shell::handler(cx.listener(|this, _, _, cx| this.back(cx))),
            };
            return Shell {
                progress: self.progress(cx),
                on_back: Some(on_back),
                hint,
                primary: Some(primary),
                ..Default::default()
            }
            .render(body, cx);
        }

        // Every model: picks, then the rest by value; models missing a language last.
        let query = self.model_input.read(cx).value().to_lowercase();
        let matches = |r: &ModelRow| {
            query.is_empty()
                || r.model.name.to_lowercase().contains(&query)
                || r.model.id.to_lowercase().contains(&query)
        };
        let fits: Vec<ModelRow> = catalog
            .groups
            .picks
            .iter()
            .chain(&catalog.groups.others)
            .filter(|r| matches(r))
            .cloned()
            .collect();
        let partial: Vec<ModelRow> = catalog
            .groups
            .partial
            .iter()
            .filter(|r| matches(r))
            .cloned()
            .collect();
        let section =
            |label: String, rows: Vec<ModelRow>, cx: &mut Context<Self>| -> Option<AnyElement> {
                if rows.is_empty() {
                    return None;
                }
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .px_3()
                                .py_1()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme.muted_foreground)
                                .child(label.to_uppercase()),
                        )
                        .children(
                            rows.into_iter()
                                .map(|r| table_row(self, &catalog, &langs, &r, &selected_id, cx)),
                        )
                        .into_any_element(),
                )
            };
        let fits_section = section(t("onboarding.model.model"), fits, cx);
        let partial_section = section(t("modelTable.missingLanguage"), partial, cx);
        let empty = fits_section.is_none() && partial_section.is_none();
        let list = div()
            .id("all-models")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .rounded(px(10.))
            .border_1()
            .border_color(theme.border)
            .children(fits_section)
            .children(partial_section)
            .when(empty, |el| {
                el.child(
                    div()
                        .p_6()
                        .text_center()
                        .text_color(theme.muted_foreground)
                        .child(t_with("modelTable.noMatch", &[("query", &query)])),
                )
            });
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .px(px(48.))
            .child(head)
            .child(div().h(px(16.)).flex_none())
            .child(Input::new(&self.model_input).prefix(Icon::new(IconName::Search).small()))
            .child(div().h(px(8.)).flex_none())
            .child(list);
        Shell {
            progress: self.progress(cx),
            on_back: Some(shell::handler(cx.listener(|this, _, window, cx| {
                this.show_all = false;
                this.model_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                cx.notify();
            }))),
            hint,
            primary: Some(primary),
            ..Default::default()
        }
        .render(body, cx)
    }
}

/// One row of the full list (React `ModelTableRow`, simplified).
fn table_row(
    flow: &OnboardingFlow,
    catalog: &ModelCatalog,
    langs: &[String],
    row: &ModelRow,
    selected_id: &str,
    cx: &mut Context<OnboardingFlow>,
) -> AnyElement {
    let theme = cx.theme().clone();
    let m = row.model;
    let on = m.id == selected_id;
    let id = m.id.clone();
    let size = models::format_size_mb(catalog.info_for(m).map(|i| i.size_mb as f64).unwrap_or(0.0));
    let state = flow.download_state(catalog, Some(m), cx);
    let downloading = flow.p.download_id.as_deref() == Some(&m.id)
        && matches!(
            state,
            DownloadState::Downloading { .. } | DownloadState::Checking
        );
    let download_words = match state {
        DownloadState::Downloading { progress, .. } => t_with(
            "modelSelector.downloading",
            &[("percentage", &models::percent(progress).to_string())],
        ),
        _ => t("onboarding.download.checking"),
    };
    div()
        .id(SharedString::from(format!("row-{}", m.id)))
        .flex()
        .items_center()
        .gap_2p5()
        .px_3()
        .py_1p5()
        .border_t_1()
        .border_color(theme.border)
        .cursor_pointer()
        .when(on, |el| el.bg(theme.secondary))
        .hover(|el| el.bg(theme.secondary))
        .text_sm()
        .on_click(
            cx.listener(move |this, _, _, cx| this.set(|p| p.model_id = Some(id.clone()), cx)),
        )
        .child(Radio::new(SharedString::from(format!("rr-{}", m.id))).checked(on))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(m.name.clone()),
                )
                .when(downloading, |el| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(download_words),
                    )
                }),
        )
        .children(capability_tags(m, cx))
        .children(langs.iter().take(5).map(|l| {
            let g = grade_for(m, l);
            grade_chip(&g.label, g.letter, cx)
        }))
        .child(speed_bars(speed_level(row.wait), cx))
        .child(
            div()
                .min_w(px(56.))
                .text_right()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(size),
        )
        .into_any_element()
}
