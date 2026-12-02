//! The searchable, sectioned model table shared by the Models page (and,
//! later, onboarding's Show all): React `components/shared/modelTable/*`
//! (ModelTable, ModelTableRow, columns, capabilities, rubric, tableModel) and
//! the small shared pieces it draws with (GradeChip, SpeedBars, Tag).
//!
//! Plain divs on flex rows with fixed column widths reproduce the React CSS
//! grid. The list scrolls with the settings page rather than in its own
//! panel, so React's overlay `ScrollThumb` and the sticky section name that
//! follows scrolling have no counterpart: the head shows the first section's
//! name and later sections get a divider label, as React does at rest.

use gpui::{
    div, prelude::*, px, AnyElement, App, ElementId, FontWeight, Hsla, IntoElement, Pixels,
    SharedString, Window,
};
use gpui_component::{
    progress::ProgressCircle, tooltip::Tooltip, ActiveTheme as _, Icon, IconName, Sizable as _,
};
use std::rc::Rc;

use once_cell::sync::Lazy;
use regex::Regex;

use crate::managers::model::ModelInfo;
use crate::ui::i18n::{t, t_with};
use crate::ui::models::catalog::{self, CatalogModel, GradeLetter, Grading};
use crate::ui::models::store::{is_legacy_model, repo_id_of};

// ───────────────────────── table model ─────────────────────────

/// Curated (onboarding offers it), catalog (untested), custom or legacy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelKind {
    Curated,
    Catalog,
    Custom,
    Legacy,
}

impl ModelKind {
    /// "Yours" order: curated and catalog first, custom, then old downloads.
    pub fn order(self) -> u8 {
        match self {
            ModelKind::Curated | ModelKind::Catalog => 0,
            ModelKind::Custom => 1,
            ModelKind::Legacy => 2,
        }
    }
}

/// A model as the table shows it (React `TableModel`).
#[derive(Clone, Debug)]
pub struct TableModel {
    pub id: String,
    pub name: String,
    pub description: String,
    pub languages: Vec<String>,
    pub streaming: bool,
    pub translate: bool,
    pub size_mb: f64,
    pub quant: Option<String>,
    pub kind: ModelKind,
    /// Its catalog entry, which grades it; none for custom and legacy.
    pub model: Option<&'static CatalogModel>,
}

/// `t` that reports a missing key instead of echoing it.
fn t_opt(key: &str) -> Option<String> {
    let s = t(key);
    (s != key && !s.is_empty()).then_some(s)
}

/// The translated name for a model (React `getTranslatedModelName`).
pub fn model_name(info: &ModelInfo) -> String {
    t_opt(&format!("onboarding.models.{}.name", info.id)).unwrap_or_else(|| info.name.clone())
}

/// The translated description (React `getTranslatedModelDescription`).
pub fn model_description(info: &ModelInfo) -> String {
    if info.is_custom {
        return t("onboarding.customModelDescription");
    }
    t_opt(&format!("onboarding.models.{}.description", info.id))
        .unwrap_or_else(|| info.description.clone())
}

/// A GGUF quantization label from a filename, if present (e.g. "Q8_0").
fn quant_of(filename: &str) -> Option<String> {
    static RE: Lazy<Regex> = Lazy::new(|| {
        Regex::new(r"(?i)[._-](IQ\d+_\w+|Q\d+(?:_\w+)?|F16|BF16|F32)\.gguf$").unwrap()
    });
    RE.captures(filename).map(|c| c[1].to_uppercase())
}

/// An app model as the table shows it, joined to its catalog entry by repo.
pub fn to_table_model(info: &ModelInfo) -> TableModel {
    let model = if info.is_custom {
        None
    } else {
        repo_id_of(info).and_then(catalog::by_repository)
    };
    TableModel {
        id: info.id.clone(),
        name: model_name(info),
        description: model_description(info),
        languages: info.supported_languages.clone(),
        streaming: info.supports_streaming,
        translate: info.supports_translation,
        size_mb: info.size_mb as f64,
        quant: quant_of(&info.filename).or_else(|| model.map(|m| m.quant.clone())),
        kind: if info.is_custom {
            ModelKind::Custom
        } else if is_legacy_model(info) {
            ModelKind::Legacy
        } else if model.is_some_and(|m| m.curated) {
            ModelKind::Curated
        } else {
            ModelKind::Catalog
        },
        model,
    }
}

/// React `formatModelSize`.
pub fn format_model_size(size_mb: f64) -> String {
    if !size_mb.is_finite() || size_mb <= 0.0 {
        return "Unknown size".into();
    }
    if size_mb >= 1024.0 {
        let gb = size_mb / 1024.0;
        return if gb >= 10.0 {
            format!("{gb:.0} GB")
        } else {
            format!("{gb:.1} GB")
        };
    }
    if size_mb >= 100.0 {
        format!("{size_mb:.0} MB")
    } else {
        format!("{size_mb:.1} MB")
    }
}

/// A language's display name. React uses `Intl.DisplayNames` in the UI
/// language; the GPUI build has only the English names the tray uses.
pub fn language_name(code: &str) -> String {
    crate::languages::language_name(code)
}

/// "English, French and German" (React `Intl.ListFormat`, English only).
fn language_list(codes: &[String]) -> String {
    let names: Vec<String> = codes.iter().map(|c| language_name(c)).collect();
    match names.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// i18next-style plural: `{key}_one` / `{key}_other` with `{{count}}`.
pub fn t_plural(key: &str, count: usize) -> String {
    let n = count.to_string();
    let suffix = if count == 1 { "one" } else { "other" };
    let text = t_with(&format!("{key}_{suffix}"), &[("count", &n)]);
    if text.starts_with(key) {
        t_with(key, &[("count", &n)])
    } else {
        text
    }
}

// ───────────────────────── filters ─────────────────────────

/// What a model can do besides transcribe (React `capabilities.ts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    Preview,
    Translate,
}

impl Capability {
    pub const ALL: [Capability; 2] = [Capability::Preview, Capability::Translate];

    pub fn key(self) -> &'static str {
        match self {
            Capability::Preview => "preview",
            Capability::Translate => "translate",
        }
    }

    /// The bundled default icon set lacks Lucide's `radio` and `languages`.
    pub fn icon(self) -> IconName {
        match self {
            Capability::Preview => IconName::Mic,
            Capability::Translate => IconName::Globe,
        }
    }

    pub fn has(self, e: &TableModel) -> bool {
        match self {
            Capability::Preview => e.streaming,
            Capability::Translate => e.translate,
        }
    }
}

/// The search, and per capability whether only models with it are kept.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filters {
    pub query: String,
    pub preview: bool,
    pub translate: bool,
}

impl Filters {
    pub fn on(&self, c: Capability) -> bool {
        match c {
            Capability::Preview => self.preview,
            Capability::Translate => self.translate,
        }
    }

    pub fn toggle(&mut self, c: Capability) {
        match c {
            Capability::Preview => self.preview = !self.preview,
            Capability::Translate => self.translate = !self.translate,
        }
    }

    pub fn searching(&self) -> bool {
        !self.query.trim().is_empty() || Capability::ALL.iter().any(|c| self.on(*c))
    }

    /// Whether a model is kept by the search and filters.
    pub fn matches(&self, e: &TableModel) -> bool {
        if Capability::ALL.iter().any(|c| self.on(*c) && !c.has(e)) {
            return false;
        }
        let q = self.query.trim().to_lowercase();
        if q.is_empty() {
            return true;
        }
        let mut hay = vec![e.name.clone(), e.description.clone()];
        hay.extend(
            Capability::ALL
                .iter()
                .filter(|c| c.has(e))
                .map(|c| t(&format!("modelTable.tags.{}", c.key()))),
        );
        hay.extend(e.languages.iter().map(|l| language_name(l)));
        let hay = hay.join(" ").to_lowercase();
        q.split_whitespace().all(|w| hay.contains(w))
    }
}

// ───────────────────────── columns ─────────────────────────

const MAX_COLUMNS: usize = 5;
const MAX_ROOMY: usize = 3;

fn each_language(langs: &[String]) -> bool {
    langs.len() <= MAX_COLUMNS
}

fn dense(langs: &[String]) -> bool {
    langs.len() > MAX_ROOMY && langs.len() <= MAX_COLUMNS
}

/// (grade column width, speed, size, gap) for the grade/speed/size columns.
fn column_widths(langs: &[String]) -> (Pixels, Pixels, Pixels, Pixels) {
    if !each_language(langs) {
        (px(44.), px(40.), px(52.), px(6.))
    } else if dense(langs) {
        (px(26.), px(36.), px(50.), px(3.))
    } else {
        (px(32.), px(40.), px(52.), px(6.))
    }
}

/// Colors the React design tokens map to.
pub struct Ink {
    pub text: Hsla,
    pub ink2: Hsla,
    pub ink3: Hsla,
    pub line: Hsla,
    pub line_strong: Hsla,
    pub wash: Hsla,
    pub background: Hsla,
    pub accent: Hsla,
}

pub fn ink(cx: &App) -> Ink {
    let theme = cx.theme();
    Ink {
        text: theme.foreground,
        ink2: theme.foreground.opacity(0.72),
        ink3: theme.muted_foreground,
        line: theme.border,
        line_strong: theme.input,
        wash: theme.muted,
        background: theme.background,
        accent: theme.primary,
    }
}

/// Small caps label used by column heads and section names (`CODE_CLASS`).
pub fn code_label(text: impl Into<SharedString>, cx: &App) -> gpui::Div {
    div()
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
        .line_height(px(14.))
        .text_color(ink(cx).ink3)
        .child(text.into().to_uppercase())
}

fn cell(width: Pixels) -> gpui::Div {
    div()
        .w(width)
        .flex_none()
        .flex()
        .justify_center()
        .items_center()
}

/// The column heads (EN ES … SPEED SIZE).
pub fn codes(langs: &[String], cx: &App) -> AnyElement {
    let (grade_w, speed_w, size_w, gap) = column_widths(langs);
    let mut row = div().flex().items_center().gap(gap);
    if each_language(langs) {
        for l in langs {
            let name = language_name(l);
            row = row.child(
                cell(grade_w).child(
                    div()
                        .id(ElementId::Name(format!("code-{l}").into()))
                        .tooltip(move |w, cx| Tooltip::new(name.clone()).build(w, cx))
                        .child(code_label(l.clone(), cx)),
                ),
            );
        }
    } else {
        row = row.child(cell(grade_w).child(code_label(t("modelTable.allLanguages"), cx)));
    }
    row.child(cell(speed_w).child(code_label(t("modelTable.speed"), cx)))
        .child(cell(size_w).child(code_label(t("modelTable.size"), cx)))
        .into_any_element()
}

// ───────────────────────── chips, bars, tags ─────────────────────────

/// A model's accuracy grade for one language (React `GradeChip`).
pub fn grade_chip(letter: GradeLetter, label: &str, dense: bool, cx: &App) -> gpui::Div {
    let c = ink(cx);
    let base = div()
        .flex()
        .items_center()
        .justify_center()
        .h(px(22.))
        .rounded(px(6.))
        .border_1()
        .border_color(gpui::transparent_black())
        .when(dense, |d| d.min_w(px(24.)).px(px(3.)).text_size(px(10.5)))
        .when(!dense, |d| d.min_w(px(30.)).px(px(5.)).text_size(px(12.)))
        .font_weight(FontWeight::BOLD)
        .text_color(c.text);
    match letter {
        GradeLetter::A => base.bg(c.text).text_color(c.background),
        GradeLetter::B => base.bg(c.line),
        GradeLetter::C => base.border_color(c.ink3),
        GradeLetter::D => base.border_color(c.ink3).border_dashed(),
        GradeLetter::F => base,
        GradeLetter::None => base.text_color(c.ink3).font_weight(FontWeight::MEDIUM),
    }
    .child(label.to_string())
}

/// Four bars filled up to the model's speed level (React `SpeedBars`).
pub fn speed_bars(level: usize, cx: &App) -> gpui::Div {
    let c = ink(cx);
    div().flex().items_end().gap(px(2.)).h(px(14.)).children(
        [5., 8., 11., 14.].into_iter().enumerate().map(|(i, h)| {
            div()
                .w(px(4.))
                .h(px(h))
                .rounded(px(1.))
                .bg(if i < level { c.ink2 } else { c.line })
        }),
    )
}

/// A small rounded word beside a name ("Recommended", "Old format").
pub fn tag(text: impl Into<SharedString>, cx: &App) -> gpui::Div {
    let c = ink(cx);
    div()
        .flex_none()
        .whitespace_nowrap()
        .rounded_full()
        .border_1()
        .border_color(c.line_strong)
        .px(px(7.))
        .text_size(px(10.5))
        .line_height(px(17.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c.ink2)
        .child(text.into())
}

/// Marks something not downloaded yet (React `DownloadMark`).
pub fn download_mark(cx: &App) -> AnyElement {
    let c = ink(cx);
    div()
        .size(px(18.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border(px(1.5))
        .border_dashed()
        .border_color(c.line_strong)
        .text_color(c.ink3)
        .child(Icon::new(IconName::ArrowDown).size(px(11.)))
        .into_any_element()
}

/// A radio mark: filled when in use.
pub fn radio_mark(checked: bool, cx: &App) -> AnyElement {
    let c = ink(cx);
    div()
        .size(px(16.))
        .rounded_full()
        .border(px(1.5))
        .border_color(if checked { c.accent } else { c.line_strong })
        .flex()
        .items_center()
        .justify_center()
        .when(checked, |d| {
            d.child(div().size(px(8.)).rounded_full().bg(c.accent))
        })
        .into_any_element()
}

// ───────────────────────── tooltips ─────────────────────────

type TipFn = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// Give an element a rich tooltip.
pub fn tipped(el: gpui::Stateful<gpui::Div>, tip: TipFn) -> gpui::Stateful<gpui::Div> {
    el.tooltip(move |w, cx| {
        let tip = tip.clone();
        Tooltip::element(move |w, cx| tip(w, cx)).build(w, cx)
    })
}

/// Title, text and an optional name/value breakdown (React `Tooltip` with
/// `title` and `text`).
pub fn tip_body(title: String, text: String, extra: Option<Vec<(String, String)>>) -> TipFn {
    Rc::new(move |_, cx| {
        div()
            .flex()
            .flex_col()
            .max_w(px(280.))
            .gap(px(2.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title.clone()))
            .child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child(text.clone()),
            )
            .when_some(extra.clone(), |d, rows| {
                d.child(
                    div()
                        .mt(px(6.))
                        .flex()
                        .flex_col()
                        .children(rows.into_iter().map(|(name, label)| {
                            div()
                                .flex()
                                .justify_between()
                                .gap(px(16.))
                                .child(name)
                                .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
                        })),
                )
            })
            .into_any_element()
    })
}

/// Tooltip for a grade chip: what the letter means, or why there's no grade
/// (React `GradeTip`).
fn grade_tip(grading: &Grading, model: Option<&CatalogModel>, langs: &[String]) -> TipFn {
    let key = |k: &str| format!("modelTable.rubric.{k}");
    let one = langs.len() == 1;
    let grade = if one {
        grading.grade(model, &langs[0])
    } else {
        grading.overall(model)
    };
    let miss: Vec<String> = langs
        .iter()
        .filter(|l| grading.grade(model, l).unsupported)
        .cloned()
        .collect();
    let text = if model.is_none() {
        t_with(&key("unrated"), &[("language", &language_list(langs))])
    } else if !miss.is_empty() {
        t_with(&key("unsupported"), &[("language", &language_list(&miss))])
    } else if grade.letter == GradeLetter::None {
        t_with(&key("unrated"), &[("language", &language_list(langs))])
    } else {
        t(&key(&format!("meaning.{}", grade.letter.as_str())))
    };
    let title = if one {
        let k = if grade.letter != GradeLetter::None {
            "gradeTitle"
        } else {
            "accuracyTitle"
        };
        t_with(
            &key(k),
            &[
                ("language", &language_name(&langs[0])),
                ("grade", &grade.label),
            ],
        )
    } else {
        let k = if grade.letter != GradeLetter::None {
            "overallTitle"
        } else {
            "overall"
        };
        t_with(&key(k), &[("grade", &grade.label)])
    };
    let breakdown = (!one).then(|| {
        langs
            .iter()
            .map(|l| (language_name(l), grading.grade(model, l).label))
            .collect()
    });
    tip_body(title, text, breakdown)
}

/// Tooltip for the speed bars (React `SpeedTip`).
fn speed_tip(grading: &Grading, model: Option<&CatalogModel>, streaming: bool) -> TipFn {
    let key = |k: &str| format!("modelTable.rubric.{k}");
    let wait = grading.wait(model);
    let level = catalog::speed_level(wait);
    let (title, text) = match wait {
        None => (t("modelTable.speed"), t(&key("untimed"))),
        Some(_) => {
            let meaning = t(&key(&format!("speedMeaning.{level}")));
            (
                t_with(
                    &key("speedTitle"),
                    &[("speed", &t(&key(&format!("speedName.{level}"))))],
                ),
                if streaming {
                    t_with(&key("speedPreview"), &[("meaning", &meaning)])
                } else {
                    meaning
                },
            )
        }
    };
    tip_body(title, text, None)
}

/// A row's grade, speed and size cells (React `Values`).
pub fn values(row_id: &str, grading: &Grading, e: &TableModel, cx: &App) -> AnyElement {
    let langs = &grading.langs;
    let (grade_w, speed_w, size_w, gap) = column_widths(langs);
    let model = e.model;
    let mut row = div().flex().items_center().gap(gap);
    let chip = |id: String, letter, label: String, tip: TipFn| {
        cell(grade_w).child(
            tipped(div().id(ElementId::Name(id.into())), tip).child(grade_chip(
                letter,
                &label,
                dense(langs),
                cx,
            )),
        )
    };
    if each_language(langs) {
        for l in langs {
            let g = grading.grade(model, l);
            let tip = grade_tip(grading, model, std::slice::from_ref(l));
            row = row.child(chip(format!("{row_id}-g-{l}"), g.letter, g.label, tip));
        }
    } else {
        let g = grading.overall(model);
        let tip = grade_tip(grading, model, langs);
        row = row.child(chip(format!("{row_id}-g-all"), g.letter, g.label, tip));
    }
    let speed = speed_tip(grading, model, e.streaming);
    row.child(
        cell(speed_w).child(
            tipped(
                div().id(ElementId::Name(format!("{row_id}-speed").into())),
                speed,
            )
            .h(px(22.))
            .w(px(36.))
            .flex()
            .items_center()
            .justify_center()
            .child(speed_bars(catalog::speed_level(grading.wait(model)), cx).h(px(12.))),
        ),
    )
    .child(
        cell(size_w).child(
            div()
                .whitespace_nowrap()
                .text_xs()
                .text_color(ink(cx).ink3)
                .child(if e.size_mb > 0.0 {
                    format_model_size(e.size_mb)
                } else {
                    "—".into()
                }),
        ),
    )
    .into_any_element()
}

// ───────────────────────── rows ─────────────────────────

/// Download progress on a row: a ring and the second line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RowDownload {
    Downloading { percent: f64 },
    Checking,
}

/// Everything one row shows (React `ModelTableRow` props).
pub struct RowProps {
    pub entry: TableModel,
    /// In use (Models page) or picked to download (onboarding).
    pub selected: bool,
    /// First-column mark; replaced by a ring while downloading.
    pub mark: AnyElement,
    pub download: Option<RowDownload>,
    /// Second line; takes precedence over download progress and description.
    pub line: Option<AnyElement>,
    /// Delete/stop button (Models page).
    pub slot: Option<AnyElement>,
    /// Replaces the columns and slot (the delete confirmation).
    pub tail: Option<AnyElement>,
    pub hint: Option<String>,
    /// Can't be picked right now: no hover, a faded mark. Still clickable.
    pub inert: bool,
    /// Downloaded: never faded for missing your languages.
    pub on_disk: bool,
    /// Highlighted by ↑↓ from the search.
    pub highlighted: bool,
    pub debug: bool,
    pub on_activate: ActivateFn,
}

/// What pressing a row does.
pub type ActivateFn = Box<dyn Fn(&mut Window, &mut App) + 'static>;

/// One model row (React `ModelTableRow`).
pub fn row(props: RowProps, grading: &Grading, actions: bool, cx: &App) -> AnyElement {
    let c = ink(cx);
    let e = &props.entry;
    let role = grading.role_of(e.model);
    let has_tail = props.tail.is_some();
    let dim = !grading.missing(e.model).is_empty() && !has_tail && !props.on_disk;
    let row_id = format!("model-row-{}", e.id);

    let mark: AnyElement = match props.download {
        Some(d) => {
            let (value, checking) = match d {
                RowDownload::Checking => (100.0, true),
                RowDownload::Downloading { percent } => (percent as f32, false),
            };
            div()
                .when(checking, |d| d.opacity(0.6))
                .child(
                    ProgressCircle::new(ElementId::Name(format!("{row_id}-ring").into()))
                        .value(value)
                        .color(c.accent)
                        .small(),
                )
                .into_any_element()
        }
        None => props.mark,
    };

    let line: AnyElement = props.line.unwrap_or_else(|| {
        let text = match props.download {
            Some(RowDownload::Checking) => t("onboarding.download.checking"),
            Some(RowDownload::Downloading { percent }) => t_with(
                "modelTable.downloadingLine",
                &[
                    ("percent", &format!("{}", percent.round() as i64)),
                    ("total", &format_model_size(e.size_mb)),
                ],
            ),
            None => match e.kind {
                ModelKind::Custom => t("modelTable.customLine"),
                ModelKind::Legacy => t("modelTable.legacyLine"),
                _ => e.description.clone(),
            },
        };
        div().child(text).into_any_element()
    });

    let capabilities: Vec<_> = Capability::ALL
        .iter()
        .copied()
        .filter(|cap| cap.has(e))
        .collect();

    let name_line = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .min_w_0()
        .max_w_full()
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .font_weight(FontWeight::SEMIBOLD)
                .when(dim, |d| d.opacity(0.6))
                .child(e.name.clone()),
        )
        .when_some(role.filter(|_| !has_tail), |d, role| {
            d.child(tag(t(&format!("modelTable.roles.{}", role.key())), cx))
        })
        .when(e.kind == ModelKind::Custom, |d| {
            d.child(tag(t("modelSelector.custom"), cx))
        })
        .when(e.kind == ModelKind::Legacy, |d| {
            d.child(tag(t("onboarding.migration.oldFormat"), cx))
        })
        .when(!capabilities.is_empty(), |d| {
            d.child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .text_color(c.ink3)
                    .children(capabilities.iter().map(|cap| {
                        let title = t(&format!("modelTable.tags.{}", cap.key()));
                        let text = t(&format!("modelTable.tags.{}Title", cap.key()));
                        let body = tip_body(title, text, None);
                        tipped(
                            div().id(ElementId::Name(
                                format!("{row_id}-cap-{}", cap.key()).into(),
                            )),
                            body,
                        )
                        .size(px(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Icon::new(cap.icon()).size(px(13.)))
                    })),
            )
        })
        .when_some(e.quant.clone().filter(|_| props.debug), |d, q| {
            d.child(
                div()
                    .flex_none()
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c.ink3)
                    .child(q),
            )
        });

    let text_block = div()
        .flex()
        .flex_col()
        .items_start()
        .flex_1()
        .min_w_0()
        .child(name_line)
        .child(
            div()
                .max_w_full()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_color(c.ink3)
                .when(dim, |d| d.opacity(0.6))
                .child(line),
        );

    let on_activate = props.on_activate;
    let hint = props.hint;
    let selected = props.selected;
    let inert = props.inert;

    div()
        .id(ElementId::Name(row_id.clone().into()))
        .flex()
        .items_center()
        .gap(px(10.))
        .min_h(px(50.))
        .w_full()
        .min_w_0()
        .flex_none()
        .rounded(px(8.))
        .px(px(14.))
        .py(px(9.))
        .text_sm()
        .text_color(c.text)
        .when(has_tail, |d| d.bg(c.wash))
        .when(!has_tail && selected, |d| d.bg(c.line))
        .when(!has_tail && !selected && props.highlighted, |d| {
            d.bg(c.wash)
        })
        .when(!has_tail && !selected && !inert, |d| {
            d.cursor_pointer().hover(move |s| s.bg(c.wash))
        })
        .when_some(hint, |d, hint| {
            d.tooltip(move |w, cx| Tooltip::new(hint.clone()).build(w, cx))
        })
        .on_click(move |_, window, cx| on_activate(window, cx))
        .child(
            div()
                .w(px(18.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .when(inert, |d| d.opacity(0.4))
                .child(mark),
        )
        .child(text_block)
        .when_some(props.tail, |d, tail| d.child(tail))
        .when(!has_tail, |d| {
            d.child(values(&row_id, grading, e, cx)).when(actions, |d| {
                d.child(
                    div()
                        .w(px(24.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .children(props.slot),
                )
            })
        })
        .into_any_element()
}

// ───────────────────────── sections ─────────────────────────

/// One section of rows (React `TableSection`), already rendered.
pub struct TableSection {
    pub key: &'static str,
    /// Section name, with anything that sits beside it (Rescan).
    pub label: AnyElement,
    pub rows: Vec<AnyElement>,
    /// Small print over its rows.
    pub note: Option<String>,
    /// Under its rows (the empty note, Show more).
    pub after: Option<AnyElement>,
}

/// A section's small print, indented to align with the names column.
pub fn note(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    div()
        .pl(px(42.))
        .pr(px(12.))
        .pt(px(2.))
        .pb(px(6.))
        .text_xs()
        .text_color(ink(cx).ink3)
        .child(text.into())
        .into_any_element()
}

/// The table body under the search bar: column heads with the first
/// section's name, then sections, then the footer.
pub fn sections_body(
    grading: &Grading,
    sections: Vec<TableSection>,
    actions_head: Option<AnyElement>,
    footer: Option<AnyElement>,
    empty_text: String,
    cx: &App,
) -> AnyElement {
    let c = ink(cx);
    let empty = !sections.iter().any(|s| !s.rows.is_empty());
    if empty {
        return div()
            .px(px(12.))
            .py(px(28.))
            .text_center()
            .text_xs()
            .text_color(c.ink2)
            .child(empty_text)
            .into_any_element();
    }
    let actions = actions_head.is_some();
    let head_row =
        |label: AnyElement, codes_el: Option<AnyElement>, actions_el: Option<AnyElement>| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .h(px(32.))
                .px(px(14.))
                .child(div().w(px(18.)).flex_none())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .overflow_hidden()
                        .child(label),
                )
                .children(codes_el)
                .when(actions, |d| {
                    d.child(
                        div()
                            .w(px(24.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .children(actions_el),
                    )
                })
        };

    let mut sections = sections.into_iter();
    let first = sections.next();
    let mut body = div().flex().flex_col().px(px(6.)).pb(px(6.));
    let mut head_label = div().into_any_element();
    let mut list = div().flex().flex_col();
    if let Some(s) = first {
        head_label = s.label;
        list = list
            .children(s.note.map(|n| note(n, cx)))
            .child(div().flex().flex_col().gap(px(4.)).children(s.rows))
            .children(s.after);
    }
    for s in sections {
        list = list.child(
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .mx(px(-6.))
                        .mt(px(6.))
                        .border_t_1()
                        .border_color(c.line)
                        .px(px(6.))
                        .child(head_row(s.label, None, None)),
                )
                .children(s.note.map(|n| note(n, cx)))
                .child(div().flex().flex_col().gap(px(4.)).children(s.rows))
                .children(s.after),
        );
    }
    if let Some(footer) = footer {
        list = list.child(
            div()
                .mx(px(-6.))
                .mt(px(6.))
                .border_t_1()
                .border_color(c.line)
                .px(px(6.))
                .pt(px(8.))
                .child(footer),
        );
    }
    body = body
        .child(head_row(
            head_label,
            Some(codes(&grading.langs, cx)),
            actions_head,
        ))
        .child(list);
    body.into_any_element()
}

/// A section label as the table draws it.
pub fn section_label(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    code_label(text, cx).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quant_from_filename() {
        assert_eq!(quant_of("model-Q4_K_M.gguf").as_deref(), Some("Q4_K_M"));
        assert_eq!(quant_of("whisper-small-q8_0.gguf").as_deref(), Some("Q8_0"));
        assert_eq!(quant_of("model.bin"), None);
    }

    #[test]
    fn sizes() {
        assert_eq!(format_model_size(0.0), "Unknown size");
        assert_eq!(format_model_size(50.0), "50.0 MB");
        assert_eq!(format_model_size(640.0), "640 MB");
        assert_eq!(format_model_size(1536.0), "1.5 GB");
    }
}
