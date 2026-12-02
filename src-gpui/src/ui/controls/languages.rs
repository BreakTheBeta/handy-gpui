//! Spoken-language settings: Preferred Languages, the model's Language
//! picker (with Auto and the language detector), Limit Auto to My Languages,
//! and the model settings card that hosts the picker.
//!
//! The webview named languages with `Intl.DisplayNames`; GPUI has no `Intl`,
//! so names come from ISO 639 (English) and endonyms from [`ENDONYMS`].

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Entity, Focusable as _, Global, IntoElement,
    SharedString, Subscription, WeakEntity, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
    popover::Popover,
    switch::Switch,
    tooltip::Tooltip,
    ActiveTheme as _, Icon, IconName, Sizable as _,
};
use once_cell::sync::Lazy;

use super::{info_tooltip, reset_button, row, set, Row};
use crate::language_detection::policy::AutoUnavailableReason;
use crate::language_detection::LanguageStatus;
use crate::managers::model::{ModelInfo, ModelManager, LANGUAGE_DETECTOR_ID};
use crate::settings::{AppSettings, LanguageDetectionMode};
use crate::ui::events::{EventHub, EventPayload};
use crate::ui::i18n::{t, t_with};
use crate::ui::state::AppState;
use crate::ui::widgets::settings_group;

// ───────────────────────── language data ─────────────────────────

/// Each catalog language in itself, capitalized as a heading.
const ENDONYMS: &[(&str, &str)] = &[
    ("af", "Afrikaans"),
    ("am", "አማርኛ"),
    ("ar", "العربية"),
    ("as", "অসমীয়া"),
    ("az", "Azərbaycan"),
    ("ba", "Башҡорт"),
    ("be", "Беларуская"),
    ("bg", "Български"),
    ("bn", "বাংলা"),
    ("bo", "བོད་སྐད་"),
    ("br", "Brezhoneg"),
    ("bs", "Bosanski"),
    ("ca", "Català"),
    ("cs", "Čeština"),
    ("cy", "Cymraeg"),
    ("da", "Dansk"),
    ("de", "Deutsch"),
    ("el", "Ελληνικά"),
    ("en", "English"),
    ("es", "Español"),
    ("et", "Eesti"),
    ("eu", "Euskara"),
    ("fa", "فارسی"),
    ("fi", "Suomi"),
    ("fil", "Filipino"),
    ("fo", "Føroyskt"),
    ("fr", "Français"),
    ("ga", "Gaeilge"),
    ("gl", "Galego"),
    ("gu", "ગુજરાતી"),
    ("ha", "Hausa"),
    ("haw", "ʻŌlelo Hawaiʻi"),
    ("he", "עברית"),
    ("hi", "हिन्दी"),
    ("hr", "Hrvatski"),
    ("ht", "Kreyòl ayisyen"),
    ("hu", "Magyar"),
    ("hy", "Հայերեն"),
    ("id", "Indonesia"),
    ("is", "Íslenska"),
    ("it", "Italiano"),
    ("ja", "日本語"),
    ("jv", "Jawa"),
    ("ka", "ქართული"),
    ("kk", "Қазақ тілі"),
    ("km", "ខ្មែរ"),
    ("kn", "ಕನ್ನಡ"),
    ("ko", "한국어"),
    ("la", "Latina"),
    ("lb", "Lëtzebuergesch"),
    ("ln", "Lingála"),
    ("lo", "ລາວ"),
    ("lt", "Lietuvių"),
    ("lv", "Latviešu"),
    ("mg", "Malagasy"),
    ("mi", "Māori"),
    ("mk", "Македонски"),
    ("ml", "മലയാളം"),
    ("mn", "Монгол"),
    ("mr", "मराठी"),
    ("ms", "Melayu"),
    ("mt", "Malti"),
    ("my", "မြန်မာ"),
    ("nb", "Norsk bokmål"),
    ("ne", "नेपाली"),
    ("nl", "Nederlands"),
    ("nn", "Norsk nynorsk"),
    ("oc", "Occitan"),
    ("pa", "ਪੰਜਾਬੀ"),
    ("pl", "Polski"),
    ("ps", "پښتو"),
    ("pt", "Português"),
    ("ro", "Română"),
    ("ru", "Русский"),
    ("sa", "संस्कृत भाषा"),
    ("sd", "سنڌي"),
    ("si", "සිංහල"),
    ("sk", "Slovenčina"),
    ("sl", "Slovenščina"),
    ("sn", "ChiShona"),
    ("so", "Soomaali"),
    ("sq", "Shqip"),
    ("sr", "Српски"),
    ("su", "Basa Sunda"),
    ("sv", "Svenska"),
    ("sw", "Kiswahili"),
    ("ta", "தமிழ்"),
    ("te", "తెలుగు"),
    ("tg", "Тоҷикӣ"),
    ("th", "ไทย"),
    ("tk", "Türkmen dili"),
    ("tr", "Türkçe"),
    ("tt", "Татар"),
    ("uk", "Українська"),
    ("ur", "اردو"),
    ("uz", "Oʻzbek"),
    ("vi", "Tiếng Việt"),
    ("yi", "ייִדיש"),
    ("yo", "Èdè Yorùbá"),
    ("yue", "粵語"),
    ("zh", "中文"),
];

/// What people might type that isn't the endonym or the name.
const ALIASES: &[(&str, &[&str])] = &[
    (
        "zh",
        &[
            "chinese",
            "mandarin",
            "putonghua",
            "guoyu",
            "普通话",
            "國語",
            "汉语",
            "華語",
            "中文",
        ],
    ),
    ("yue", &["cantonese", "广东话", "廣東話", "粤语", "粵語"]),
    ("fa", &["farsi"]),
    ("fil", &["tagalog", "pilipino"]),
    ("nb", &["norwegian", "bokmål", "bokmal"]),
    ("ms", &["malaysian", "melayu"]),
    ("id", &["indonesian", "bahasa"]),
    ("he", &["ivrit"]),
    ("hi", &["hindustani"]),
    ("ja", &["nihongo"]),
    ("ko", &["hangul", "hangugeo"]),
];

/// One spoken language: its identity code and its name in itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Language {
    pub code: String,
    pub native: String,
}

/// The language identity for any spelling (`en-US`, `jw`, `no`).
pub fn identity(code: &str) -> String {
    crate::catalog::language_identity(code)
}

/// A language's name in the UI. (English: see the module docs.)
pub fn language_name(code: &str) -> String {
    crate::languages::language_name(code)
}

/// Languages' names as a list ("English, Chinese").
pub fn language_list(codes: &[String]) -> String {
    codes
        .iter()
        .map(|c| language_name(c))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The language for any code a model or setting uses.
pub fn get_language(code: &str) -> Language {
    let code = identity(code);
    let native = ENDONYMS
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, n)| n.to_string())
        .unwrap_or_else(|| language_name(&code));
    Language { code, native }
}

/// Catalog languages, most supported first, then by English name
/// (React `LANGUAGES`).
pub static LANGUAGES: Lazy<Vec<Language>> = Lazy::new(|| {
    let mut support: HashMap<String, usize> = HashMap::new();
    for model in crate::catalog::CATALOG.iter() {
        let mut seen: Vec<String> = Vec::new();
        for code in model.caps.languages.iter().flatten().map(|l| identity(l)) {
            if !seen.contains(&code) {
                *support.entry(code.clone()).or_default() += 1;
                seen.push(code);
            }
        }
    }
    let mut codes: Vec<(String, usize)> = support.into_iter().collect();
    codes.sort_by(|(a, an), (b, bn)| {
        bn.cmp(an)
            .then_with(|| language_name(a).cmp(&language_name(b)))
    });
    codes
        .into_iter()
        .map(|(code, _)| get_language(&code))
        .collect()
});

/// A model's languages, deduped, in catalog order; unknown codes go last.
pub fn languages_of(codes: &[String]) -> Vec<Language> {
    let mut ids: Vec<String> = Vec::new();
    for code in codes.iter().map(|c| identity(c)) {
        if !ids.contains(&code) {
            ids.push(code);
        }
    }
    let rank = |c: &str| {
        LANGUAGES
            .iter()
            .position(|l| l.code == c)
            .unwrap_or(usize::MAX)
    };
    ids.sort_by(|a, b| {
        rank(a)
            .cmp(&rank(b))
            .then_with(|| language_name(a).cmp(&language_name(b)))
    });
    ids.iter().map(|c| get_language(c)).collect()
}

/// Languages matching a query; a prefix match on any name beats a substring.
pub fn search_languages(query: &str, languages: &[Language]) -> Vec<Language> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return languages.to_vec();
    }
    let mut hits: Vec<(u8, &Language)> = Vec::new();
    for l in languages {
        let mut names = vec![
            l.native.to_lowercase(),
            language_name(&l.code).to_lowercase(),
            l.code.clone(),
        ];
        if let Some((_, aliases)) = ALIASES.iter().find(|(c, _)| *c == l.code) {
            names.extend(aliases.iter().map(|a| a.to_lowercase()));
        }
        let prefix = names.iter().any(|n| n.starts_with(&q));
        if prefix || names.iter().any(|n| n.contains(&q)) {
            hits.push((if prefix { 0 } else { 1 }, l));
        }
    }
    hits.sort_by_key(|(rank, _)| *rank);
    hits.into_iter().map(|(_, l)| l.clone()).collect()
}

pub fn is_chinese(code: &str) -> bool {
    code == "zh" || code == "yue"
}

// ───────────────────────── language detector ─────────────────────────

/// The language detector's download state, shared everywhere it's offered
/// (React `useLanguageDetector`).
pub struct LanguageDetector {
    pub downloaded: Option<bool>,
    starting: bool,
    progress: Option<f64>,
    _subscription: Subscription,
}

struct GlobalDetector(Entity<LanguageDetector>);
impl Global for GlobalDetector {}

impl LanguageDetector {
    pub fn global(cx: &mut App) -> Entity<Self> {
        if let Some(g) = cx.try_global::<GlobalDetector>() {
            return g.0.clone();
        }
        let hub = EventHub::global(cx);
        let entity = cx.new(|cx: &mut Context<Self>| {
            let subscription = cx.subscribe(&hub, |this, _, ev: &EventPayload, cx| {
                let id = ev.payload["model_id"]
                    .as_str()
                    .or_else(|| ev.payload.as_str())
                    .unwrap_or_default();
                match &*ev.name {
                    "model-download-progress" if id == LANGUAGE_DETECTOR_ID => {
                        this.progress = ev.payload["percentage"].as_f64();
                        cx.notify();
                    }
                    // A model download can bring the detector along.
                    "model-download-complete" => {
                        if id == LANGUAGE_DETECTOR_ID {
                            this.progress = None;
                        }
                        this.refresh(cx);
                    }
                    "model-download-cancelled" | "model-download-failed"
                        if id == LANGUAGE_DETECTOR_ID =>
                    {
                        this.progress = None;
                        cx.notify();
                    }
                    _ => {}
                }
            });
            Self {
                downloaded: None,
                starting: false,
                progress: None,
                _subscription: subscription,
            }
        });
        entity.update(cx, |this, cx| this.refresh(cx));
        cx.set_global(GlobalDetector(entity.clone()));
        entity
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        crate::ui::spawn_backend(
            cx,
            |app| {
                crate::commands::models::is_language_detector_downloaded(
                    app.state::<Arc<ModelManager>>(),
                )
            },
            move |downloaded, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.downloaded = Some(downloaded);
                    cx.notify();
                });
            },
        );
    }

    pub fn downloading(&self) -> bool {
        self.starting || self.progress.is_some()
    }

    pub fn percent(&self) -> u32 {
        self.progress.unwrap_or(0.0).round() as u32
    }

    pub fn download(&mut self, cx: &mut Context<Self>) {
        self.starting = true;
        cx.notify();
        let this = cx.entity().downgrade();
        crate::ui::spawn_backend(
            cx,
            |app| {
                super::block_on(crate::commands::models::download_language_detector(
                    app.clone(),
                    app.state::<Arc<ModelManager>>(),
                ))
            },
            move |result, cx| {
                // Failure notices come from the model-download-failed event.
                if let Err(e) = result {
                    log::error!("Language detector download failed: {e}");
                }
                let _ = this.update(cx, |this, cx| {
                    this.starting = false;
                    this.refresh(cx);
                });
            },
        );
    }

    /// Stops at once in the UI; the next download resumes where this ended.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        self.starting = false;
        self.progress = None;
        cx.notify();
        crate::ui::spawn_backend(
            cx,
            |app| {
                super::block_on(crate::commands::models::cancel_download(
                    app.state::<Arc<ModelManager>>(),
                    LANGUAGE_DETECTOR_ID.to_string(),
                ))
            },
            |result, _| {
                if let Err(e) = result {
                    log::error!("Failed to cancel the language detector download: {e}");
                }
            },
        );
    }
}

/// The detector file's size, as the React app shows it ("12 MB").
pub fn detector_size() -> String {
    let Some(file) = crate::catalog::LANGUAGE_DETECTOR.as_ref() else {
        return "Unknown size".into();
    };
    let mb = file.size_bytes as f64 / (1024.0 * 1024.0);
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

/// The end of a row whose choice downloads the detector: its size, then its
/// progress (React `LanguageDetectorDownload`).
fn detector_download(
    id: &str,
    detector: &Entity<LanguageDetector>,
    hint: Option<String>,
    with_cancel: bool,
    cx: &App,
) -> AnyElement {
    let d = detector.read(cx);
    let muted = cx.theme().muted_foreground;
    let downloading = d.downloading();
    let state = if downloading {
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .text_xs()
            .text_color(muted)
            .child(gpui_component::spinner::Spinner::new().xsmall())
            .child(format!("{}%", d.percent()))
    } else {
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .text_xs()
            .text_color(muted)
            .child(detector_size())
            .child(
                Icon::new(IconName::ArrowDown)
                    .size_3()
                    .text_color(cx.theme().primary),
            )
    };
    let state = match hint {
        Some(hint) => div()
            .id(SharedString::from(format!("{id}-hint")))
            .child(state)
            .tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
            .into_any_element(),
        None => state.into_any_element(),
    };
    let detector = detector.clone();
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(state)
        .when(downloading && with_cancel, |el| {
            el.child(
                Button::new(SharedString::from(format!("{id}-cancel")))
                    .icon(IconName::Close)
                    .ghost()
                    .xsmall()
                    .tooltip(t("settings.general.language.stopDetectorDownload"))
                    .on_click(move |_, _, cx| detector.update(cx, |d, cx| d.cancel(cx))),
            )
        })
        .into_any_element()
}

/// React `LanguageDetection`: use the detector for every model, so Auto
/// only picks from the preferred languages.
pub fn language_detection(s: &AppSettings, detector: &Entity<LanguageDetector>, cx: &App) -> Row {
    let d = detector.read(cx);
    let missing = d.downloaded == Some(false);
    let downloading = d.downloading();
    // Without the detector nothing is limited, so it shows off unless the
    // detector is on its way.
    let checked =
        s.language_detection == LanguageDetectionMode::Always && (!missing || downloading);
    let label = t("settings.advanced.languageDetection.title");
    let hint = t(if downloading {
        "settings.advanced.languageDetection.downloadingHint"
    } else {
        "settings.advanced.languageDetection.downloadHint"
    });
    let on_detector = detector.clone();
    row(
        "language-detection",
        label.clone(),
        t("settings.advanced.languageDetection.description"),
    )
    .control(
        div()
            .flex()
            .items_center()
            .gap_3()
            .when(missing, |el| {
                el.child(detector_download(
                    "language-detection",
                    detector,
                    Some(hint),
                    false,
                    cx,
                ))
            })
            .child(
                Switch::new("language-detection-switch")
                    .checked(checked)
                    .accessibility_label(label)
                    .on_click(move |on, _, cx| {
                        let on = *on;
                        // Turning it off mid-download is how it's stopped.
                        if !on && on_detector.read(cx).downloading() {
                            on_detector.update(cx, |d, cx| d.cancel(cx));
                        }
                        let mode = if on {
                            LanguageDetectionMode::Always
                        } else {
                            LanguageDetectionMode::WhenNeeded
                        };
                        set(
                            cx,
                            move |s| s.language_detection = mode,
                            move |app| {
                                crate::shortcut::change_language_detection_setting(
                                    app.clone(),
                                    mode,
                                )
                            },
                        );
                        // Turning it on is the consent to fetch the detector.
                        if on && on_detector.read(cx).downloaded == Some(false) {
                            on_detector.update(cx, |d, cx| d.download(cx));
                        }
                    }),
            ),
    )
}

// ───────────────────────── preferred languages ─────────────────────────

/// How many chips show before "+N".
const MAX_CHIPS: usize = 3;

/// React `PreferredLanguages`: edits `spoken_languages`. Chips for the first
/// few, "+N" for the rest, and + opens a searchable menu that adds and
/// removes. At least one language stays once there is one.
pub struct PreferredLanguages {
    open: bool,
    /// The picked languages when the menu opened: they lead, and stay put
    /// while toggled.
    pinned: Vec<String>,
    search: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl PreferredLanguages {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("languagePicker.search")));
        let state = AppState::global(cx);
        let subscriptions = vec![
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &search,
                window,
                |this, search, ev: &InputEvent, window, cx| {
                    match ev {
                        InputEvent::Change => cx.notify(),
                        // Enter adds the first match.
                        InputEvent::PressEnter { .. } => {
                            let query = search.read(cx).value().to_string();
                            if query.trim().is_empty() {
                                return;
                            }
                            let languages = AppState::settings(cx).spoken_languages;
                            if let Some(first) = this
                                .matches(&query, &languages)
                                .into_iter()
                                .find(|l| !languages.contains(&l.code))
                            {
                                this.toggle(&first.code, window, cx);
                            }
                        }
                        _ => {}
                    }
                },
            ),
        ];
        Self {
            open: false,
            pinned: Vec::new(),
            search,
            _subscriptions: subscriptions,
        }
    }

    /// Nothing picked yet (onboarded before this setting): suggest their language.
    fn suggestion(languages: &[String]) -> Option<String> {
        if languages.is_empty() {
            crate::system_languages::suggestion()
                .languages
                .into_iter()
                .next()
        } else {
            None
        }
    }

    fn matches(&self, query: &str, languages: &[String]) -> Vec<Language> {
        let found = search_languages(query, &LANGUAGES);
        match Self::suggestion(languages) {
            Some(s) if query.trim().is_empty() => {
                let (lead, rest): (Vec<_>, Vec<_>) = found.into_iter().partition(|l| l.code == s);
                lead.into_iter().chain(rest).collect()
            }
            _ => found,
        }
    }

    fn toggle(&mut self, code: &str, window: &mut Window, cx: &mut Context<Self>) {
        let languages = AppState::settings(cx).spoken_languages;
        let next: Vec<String> = if languages.iter().any(|c| c == code) {
            languages.iter().filter(|c| *c != code).cloned().collect()
        } else {
            languages
                .iter()
                .cloned()
                .chain([code.to_string()])
                .collect()
        };
        if next.is_empty() {
            return;
        }
        set(
            cx,
            {
                let next = next.clone();
                move |s| s.spoken_languages = next
            },
            move |app| crate::shortcut::change_spoken_languages_setting(app.clone(), next),
        );
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    fn set_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open = open;
        if open {
            self.pinned = AppState::settings(cx).spoken_languages;
        } else {
            self.search.update(cx, |s, cx| s.set_value("", window, cx));
        }
        cx.notify();
    }

    fn menu(this: &WeakEntity<Self>, cx: &mut App) -> AnyElement {
        let Some(view) = this.upgrade() else {
            return div().into_any_element();
        };
        let me = view.read(cx);
        let query = me.search.read(cx).value().to_string();
        let languages = AppState::settings(cx).spoken_languages;
        let matches = me.matches(&query, &languages);
        let removable = languages.len() > 1;
        let suggestion = Self::suggestion(&languages);
        // Picked ones in the chips' order, then the rest in search order.
        let mut rows: Vec<Language> = me
            .pinned
            .iter()
            .filter_map(|code| matches.iter().find(|l| &l.code == code).cloned())
            .collect();
        rows.extend(
            matches
                .iter()
                .filter(|l| !me.pinned.contains(&l.code))
                .cloned(),
        );
        let first_addable = rows
            .iter()
            .find(|l| !languages.contains(&l.code))
            .map(|l| l.code.clone());
        let highlight_first = !query.trim().is_empty() || suggestion.is_some();
        let theme = cx.theme().clone();
        let search = me.search.clone();

        div()
            .w(px(248.))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .pb_1()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        Icon::new(IconName::Search)
                            .size_3p5()
                            .text_color(theme.muted_foreground),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&search).appearance(false).small()),
                    ),
            )
            .child(
                div()
                    .id("preferred-languages-list")
                    .max_h(px(224.))
                    .overflow_y_scroll()
                    .pt_1()
                    .children(rows.iter().map(|l| {
                        let picked = languages.contains(&l.code);
                        let locked = picked && !removable;
                        let highlighted =
                            highlight_first && first_addable.as_deref() == Some(l.code.as_str());
                        let name = language_name(&l.code);
                        let code = l.code.clone();
                        let this = this.clone();
                        div()
                            .id(SharedString::from(format!("preferred-{}", l.code)))
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_2()
                            .py_1p5()
                            .rounded(px(6.))
                            .text_sm()
                            .when(highlighted, |el| el.bg(theme.secondary))
                            .when(!locked, |el| {
                                el.cursor_pointer()
                                    .hover(|el| el.bg(theme.secondary))
                                    .on_click(move |_, window, cx| {
                                        let _ = this
                                            .update(cx, |this, cx| this.toggle(&code, window, cx));
                                    })
                            })
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .when(picked, |el| el.font_weight(gpui::FontWeight::SEMIBOLD))
                                    .child(l.native.clone()),
                            )
                            .when(l.native != name, |el| {
                                el.child(
                                    div()
                                        .truncate()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(name),
                                )
                            })
                            .child(
                                div()
                                    .ml_auto()
                                    .w_4()
                                    .flex_shrink_0()
                                    .text_color(if locked {
                                        theme.muted_foreground
                                    } else {
                                        theme.foreground
                                    })
                                    .when(picked, |el| {
                                        el.child(Icon::new(IconName::Check).size_4())
                                    }),
                            )
                    }))
                    .when(rows.is_empty(), |el| {
                        el.child(
                            div()
                                .px_2()
                                .py_3()
                                .text_center()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(t_with(
                                    "settings.general.preferredLanguages.noMatch",
                                    &[("query", query.trim())],
                                )),
                        )
                    }),
            )
            .into_any_element()
    }
}

impl Render for PreferredLanguages {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let languages = AppState::settings(cx).spoken_languages;
        let removable = languages.len() > 1;
        let theme = cx.theme().clone();
        let shown: Vec<String> = languages.iter().take(MAX_CHIPS).cloned().collect();
        let hidden: Vec<String> = languages.iter().skip(MAX_CHIPS).cloned().collect();
        let weak = cx.entity().downgrade();

        let chips = shown.iter().map(|code| {
            let l = get_language(code);
            let chip = div()
                .id(SharedString::from(format!("chip-{code}")))
                .flex()
                .items_center()
                .gap_1()
                .h(px(26.))
                .px_2p5()
                .rounded(px(6.))
                .bg(theme.secondary)
                .text_xs()
                .font_weight(gpui::FontWeight::MEDIUM)
                .whitespace_nowrap()
                .child(l.native.clone());
            if !removable {
                return chip.into_any_element();
            }
            let code = code.clone();
            let label = t_with(
                "languagePicker.remove",
                &[("language", &language_name(&code))],
            );
            let weak = weak.clone();
            chip.pr_1p5()
                .cursor_pointer()
                .hover(|el| el.bg(theme.secondary_hover))
                .child(
                    Icon::new(IconName::Close)
                        .size_3()
                        .text_color(theme.muted_foreground),
                )
                .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                .on_click(move |_, window, cx| {
                    let _ = weak.update(cx, |this, cx| this.toggle(&code, window, cx));
                })
                .into_any_element()
        });

        let more = (!hidden.is_empty()).then(|| {
            let label = language_list(&hidden);
            let weak = weak.clone();
            div()
                .id("chips-more")
                .flex()
                .items_center()
                .h(px(26.))
                .px_2()
                .rounded(px(6.))
                .text_xs()
                .font_weight(gpui::FontWeight::MEDIUM)
                .cursor_pointer()
                .bg(if self.open {
                    theme.border
                } else {
                    theme.secondary
                })
                .hover(|el| el.bg(theme.border))
                .child(format!("+{}", hidden.len()))
                .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                .on_click(move |_, window, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        let open = !this.open;
                        this.set_open(open, window, cx)
                    });
                })
        });

        let add = Button::new("preferred-languages-add")
            .icon(IconName::Plus)
            .ghost()
            .small()
            .when(languages.is_empty(), |b| {
                b.label(t("languagePicker.search"))
            })
            .tooltip(if languages.is_empty() {
                t("languagePicker.search")
            } else {
                t("languagePicker.addAnother")
            });
        let menu_weak = weak.clone();
        let open_weak = weak.clone();
        let popover = Popover::new("preferred-languages-menu")
            .anchor(gpui::Anchor::TopRight)
            .open(self.open)
            .track_focus(&self.search.focus_handle(cx))
            .on_open_change(move |open, window, cx| {
                let _ = open_weak.update(cx, |this, cx| this.set_open(*open, window, cx));
            })
            .trigger(add)
            .content(move |_, _, cx| Self::menu(&menu_weak, cx));

        row(
            "preferred-languages",
            t("settings.general.preferredLanguages.title"),
            t("settings.general.preferredLanguages.description"),
        )
        .grow()
        .control(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .justify_end()
                .gap_1()
                .children(chips)
                .children(more)
                .child(popover),
        )
    }
}

// ───────────────────────── model language ─────────────────────────

/// React `LanguageSelector`: the language transcription on a model will use
/// (Auto or one language), searchable, with a reset.
pub struct LanguageSelector {
    model_id: String,
    supported: Vec<String>,
    status: Option<LanguageStatus>,
    /// What the status was read for: model, intent, languages, mode.
    status_key: String,
    open: bool,
    search: Entity<InputState>,
    detector: Entity<LanguageDetector>,
    _subscriptions: Vec<Subscription>,
}

impl LanguageSelector {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("settings.general.language.searchPlaceholder"))
        });
        let detector = LanguageDetector::global(cx);
        let state = AppState::global(cx);
        let hub = EventHub::global(cx);
        let subscriptions = vec![
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.observe(&detector, |_, _, cx| cx.notify()),
            // The detector arriving changes what Auto does.
            cx.subscribe(&hub, |this, _, ev: &EventPayload, cx| {
                if &*ev.name == "model-download-complete" {
                    this.status_key.clear();
                    cx.notify();
                }
            }),
            cx.subscribe_in(
                &search,
                window,
                |this, search, ev: &InputEvent, window, cx| {
                    match ev {
                        InputEvent::Change => cx.notify(),
                        // Enter picks the first selectable match.
                        InputEvent::PressEnter { .. } => {
                            let query = search.read(cx).value().to_string();
                            if let Some(first) =
                                this.options(&query, cx).into_iter().find(|o| !o.disabled)
                            {
                                this.select(&first.value, window, cx);
                            }
                        }
                        _ => {}
                    }
                },
            ),
        ];
        Self {
            model_id: String::new(),
            supported: Vec::new(),
            status: None,
            status_key: String::new(),
            open: false,
            search,
            detector,
            _subscriptions: subscriptions,
        }
    }

    pub fn set_model(&mut self, model_id: &str, supported: Vec<String>, cx: &mut Context<Self>) {
        if self.model_id != model_id || self.supported != supported {
            self.model_id = model_id.to_owned();
            self.supported = supported;
            self.status_key.clear();
            cx.notify();
        }
    }

    fn refresh_status(&mut self, s: &AppSettings, cx: &mut Context<Self>) {
        let key = format!(
            "{}|{}|{}|{:?}",
            self.model_id,
            s.selected_language,
            s.spoken_languages.join(","),
            s.language_detection
        );
        if key == self.status_key || self.model_id.is_empty() {
            return;
        }
        self.status_key = key.clone();
        let model_id = self.model_id.clone();
        let this = cx.entity().downgrade();
        crate::ui::spawn_backend(
            cx,
            move |app| {
                crate::commands::transcription::get_language_status(
                    app.clone(),
                    app.state::<Arc<ModelManager>>(),
                    model_id,
                )
            },
            move |status, cx| {
                let _ = this.update(cx, |this, cx| {
                    if this.status_key == key {
                        this.status = Some(status);
                        cx.notify();
                    }
                });
            },
        );
    }

    /// What's shown: what transcription will actually use.
    fn selected(&self, s: &AppSettings) -> String {
        let intent = if s.selected_language.is_empty() {
            "auto"
        } else {
            &s.selected_language
        };
        match &self.status {
            None if intent == "auto" => "auto".into(),
            None => identity(intent),
            Some(LanguageStatus::Auto) => "auto".into(),
            Some(LanguageStatus::DetectorMissing { fallback }) => identity(fallback),
            Some(LanguageStatus::Selected { language })
            | Some(LanguageStatus::AutoUnavailable { language, .. }) => identity(language),
        }
    }

    /// Why Auto can't be picked here, if it can't.
    fn auto_note(&self) -> Option<String> {
        match &self.status {
            Some(LanguageStatus::AutoUnavailable { reason, .. }) => Some(match reason {
                AutoUnavailableReason::OneLanguage => {
                    t("settings.general.language.autoUnavailable.oneLanguage")
                }
                AutoUnavailableReason::Undetectable { languages } => t_with(
                    "settings.general.language.autoUnavailable.undetectable",
                    &[(
                        "languages",
                        &language_list(&languages.iter().map(|l| identity(l)).collect::<Vec<_>>()),
                    )],
                ),
                AutoUnavailableReason::NoMatch => {
                    t("settings.general.language.autoUnavailable.noMatch")
                }
            }),
            Some(LanguageStatus::DetectorMissing { .. }) => {
                Some(t("settings.general.language.detectorMissing"))
            }
            _ => None,
        }
    }

    fn options(&self, query: &str, cx: &App) -> Vec<LanguageOption> {
        let s = AppState::settings(cx);
        let auto_label = t("settings.general.language.auto");
        let note = self.auto_note();
        let mut out = Vec::new();
        if auto_label
            .to_lowercase()
            .contains(&query.trim().to_lowercase())
        {
            out.push(LanguageOption {
                value: "auto".into(),
                label: auto_label,
                disabled: note.is_some(),
                note,
            });
        }
        // The languages they speak lead, in the order they added them.
        let mut all = if self.supported.is_empty() {
            LANGUAGES.clone()
        } else {
            languages_of(&self.supported)
        };
        let rank = |c: &str| {
            s.spoken_languages
                .iter()
                .position(|l| l == c)
                .unwrap_or(usize::MAX)
        };
        all.sort_by_key(|l| rank(&l.code));
        out.extend(
            search_languages(query, &all)
                .into_iter()
                .map(|l| LanguageOption {
                    label: language_name(&l.code),
                    value: l.code,
                    disabled: false,
                    note: None,
                }),
        );
        out
    }

    fn select(&mut self, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        let value = value.to_owned();
        set(
            cx,
            {
                let value = value.clone();
                move |s| s.selected_language = value
            },
            move |app| crate::shortcut::change_selected_language_setting(app.clone(), value),
        );
        self.set_open(false, window, cx);
    }

    fn set_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open = open;
        if !open {
            self.search.update(cx, |s, cx| s.set_value("", window, cx));
        }
        cx.notify();
    }

    fn menu(this: &WeakEntity<Self>, cx: &mut App) -> AnyElement {
        let Some(view) = this.upgrade() else {
            return div().into_any_element();
        };
        let me = view.read(cx);
        let s = AppState::settings(cx);
        let query = me.search.read(cx).value().to_string();
        let options = me.options(&query, cx);
        let selected = me.selected(&s);
        let detector_missing = matches!(me.status, Some(LanguageStatus::DetectorMissing { .. }));
        let detector = me.detector.clone();
        let theme = cx.theme().clone();
        let search = me.search.clone();

        let items = options.into_iter().map(|o| {
            let id = SharedString::from(format!("language-option-{}", o.value));
            let base = div()
                .id(id)
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .px_2()
                .py_1()
                .rounded(px(4.))
                .text_sm();
            if o.value == "auto" && detector_missing {
                // Like a model not downloaded yet: choosing it downloads it.
                let downloading = detector.read(cx).downloading();
                let note = o.note.clone().unwrap_or_default();
                let el = base
                    .text_color(theme.muted_foreground)
                    .child(div().truncate().child(o.label))
                    .child(detector_download(
                        "language-auto",
                        &detector,
                        None,
                        true,
                        cx,
                    ));
                if downloading {
                    return el.into_any_element();
                }
                let detector = detector.clone();
                return el
                    .cursor_pointer()
                    .hover(|el| {
                        el.bg(theme.primary.opacity(0.1))
                            .text_color(theme.foreground)
                    })
                    .tooltip(move |window, cx| {
                        Tooltip::new(format!(
                            "{}\n{}",
                            t("settings.general.language.detectorMissingTitle"),
                            note
                        ))
                        .build(window, cx)
                    })
                    .on_click(move |_, _, cx| detector.update(cx, |d, cx| d.download(cx)))
                    .into_any_element();
            }
            if o.disabled {
                return base
                    .text_color(theme.muted_foreground)
                    .child(div().truncate().child(o.label))
                    .when_some(o.note, |el, note| {
                        el.child(info_tooltip(
                            "language-auto-note",
                            format!(
                                "{}\n{}",
                                t("settings.general.language.autoUnavailable.title"),
                                note
                            ),
                            cx,
                        ))
                    })
                    .into_any_element();
            }
            let is_selected = o.value == selected;
            let value = o.value.clone();
            let this = this.clone();
            base.cursor_pointer()
                .when(is_selected, |el| {
                    el.bg(theme.primary.opacity(0.2))
                        .text_color(theme.primary)
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                })
                .when(!is_selected, |el| {
                    el.hover(|el| el.bg(theme.primary.opacity(0.1)))
                })
                .child(div().truncate().child(o.label))
                .on_click(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| this.select(&value, window, cx));
                })
                .into_any_element()
        });
        let items: Vec<AnyElement> = items.collect();

        div()
            .w(px(240.))
            .flex()
            .flex_col()
            .gap_1()
            .child(Input::new(&search).small())
            .child(
                div()
                    .id("language-options")
                    .max_h(px(192.))
                    .overflow_y_scroll()
                    .when(items.is_empty(), |el| {
                        el.child(
                            div()
                                .px_2()
                                .py_2()
                                .text_sm()
                                .text_center()
                                .text_color(theme.muted_foreground)
                                .child(t("settings.general.language.noResults")),
                        )
                    })
                    .children(items),
            )
            .into_any_element()
    }
}

struct LanguageOption {
    value: String,
    label: String,
    disabled: bool,
    note: Option<String>,
}

impl Render for LanguageSelector {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = AppState::settings(cx);
        self.refresh_status(&s, cx);
        let selected = self.selected(&s);
        let selected_name = if selected == "auto" {
            t("settings.general.language.auto")
        } else {
            language_name(&selected)
        };
        let title = t("settings.general.language.title");
        let weak = cx.entity().downgrade();
        let menu_weak = weak.clone();

        let trigger = Button::new("language-select")
            .label(selected_name)
            .outline()
            .small()
            .dropdown_caret(true)
            .min_w(px(200.));
        let popover = Popover::new("language-menu")
            .anchor(gpui::Anchor::TopRight)
            .open(self.open)
            .track_focus(&self.search.focus_handle(cx))
            .on_open_change(move |open, window, cx| {
                let _ = weak.update(cx, |this, cx| this.set_open(*open, window, cx));
            })
            .trigger(trigger)
            .content(move |_, _, cx| Self::menu(&menu_weak, cx));

        row(
            "language",
            title.clone(),
            t("settings.general.language.description"),
        )
        .control(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(popover)
                .child(reset_button(
                    "language-reset",
                    t_with("common.resetSetting", &[("setting", &title)]),
                    false,
                    |_, cx| {
                        let language = super::defaults().selected_language;
                        set(
                            cx,
                            {
                                let language = language.clone();
                                move |s| s.selected_language = language
                            },
                            move |app| {
                                crate::shortcut::change_selected_language_setting(
                                    app.clone(),
                                    language,
                                )
                            },
                        );
                    },
                )),
        )
    }
}

// ───────────────────────── model settings card ─────────────────────────

/// React `ModelSettingsCard`: the current model's Language and Translate to
/// English, when it has either.
pub struct ModelSettingsCard {
    model: Option<ModelInfo>,
    /// The model id `model` was loaded for.
    loaded_for: Option<String>,
    language: Entity<LanguageSelector>,
    _subscriptions: Vec<Subscription>,
}

impl ModelSettingsCard {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let language = cx.new(|cx| LanguageSelector::new(window, cx));
        let state = AppState::global(cx);
        let hub = EventHub::global(cx);
        let subscriptions = vec![
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.subscribe(&hub, |this, _, ev: &EventPayload, cx| {
                if matches!(
                    &*ev.name,
                    "model-state-changed" | "model-download-complete" | "model-deleted"
                ) {
                    this.loaded_for = None;
                    cx.notify();
                }
            }),
        ];
        Self {
            model: None,
            loaded_for: None,
            language,
            _subscriptions: subscriptions,
        }
    }

    fn load(&mut self, model_id: String, cx: &mut Context<Self>) {
        self.loaded_for = Some(model_id.clone());
        let this = cx.entity().downgrade();
        let id = model_id.clone();
        crate::ui::spawn_backend(
            cx,
            move |app| app.state::<Arc<ModelManager>>().get_model_info(&id),
            move |info, cx| {
                let _ = this.update(cx, |this, cx| {
                    if this.loaded_for.as_deref() != Some(model_id.as_str()) {
                        return;
                    }
                    if let Some(info) = &info {
                        let languages = info.supported_languages.clone();
                        this.language
                            .update(cx, |l, cx| l.set_model(&info.id, languages, cx));
                    }
                    this.model = info;
                    cx.notify();
                });
            },
        );
    }
}

impl Render for ModelSettingsCard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = AppState::settings(cx);
        if s.selected_model.is_empty() {
            return div().into_any_element();
        }
        if self.loaded_for.as_deref() != Some(s.selected_model.as_str()) {
            self.load(s.selected_model.clone(), cx);
        }
        let Some(model) = self.model.as_ref().filter(|m| m.id == s.selected_model) else {
            return div().into_any_element();
        };
        let show_language = model.supports_language_selection;
        let translation = model.supports_translation;
        if !show_language && !translation {
            return div().into_any_element();
        }
        let mut rows = Vec::new();
        if show_language {
            rows.push(self.language.clone().into_any_element());
        }
        if translation {
            rows.push(super::toggles::translate_to_english(&s).into_any_element());
        }
        settings_group(
            Some(t_with("settings.modelSettings.title", &[("model", &model.name)]).into()),
            rows,
            cx,
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalog_language_has_an_endonym() {
        let missing: Vec<&str> = LANGUAGES
            .iter()
            .filter(|l| !ENDONYMS.iter().any(|(c, _)| *c == l.code))
            .map(|l| l.code.as_str())
            .collect();
        assert!(missing.is_empty(), "no endonym for {missing:?}");
    }

    #[test]
    fn search_prefers_prefix_and_knows_aliases() {
        let found = search_languages("mandarin", &LANGUAGES);
        assert_eq!(found.first().map(|l| l.code.as_str()), Some("zh"));
        let found = search_languages("deu", &LANGUAGES);
        assert_eq!(found.first().map(|l| l.code.as_str()), Some("de"));
        assert_eq!(search_languages("", &LANGUAGES).len(), LANGUAGES.len());
    }
}
