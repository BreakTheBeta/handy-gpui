//! Screen 1: greeting, spoken languages, and Chinese script (React
//! `screens/Welcome.tsx`, `AppLanguageMenu.tsx`, `shared/LanguagePicker.tsx`).

use gpui::{div, prelude::*, px, AnyElement, App, Context, IntoElement, SharedString, Window};
use gpui_component::{input::Input, radio::Radio, ActiveTheme as _, Icon, IconName, Sizable as _};

use super::super::catalog::{is_weak_language, spoken_languages};
use super::super::flow::{is_chinese, OnboardingFlow};
use super::super::shell::{self, header, language_list, language_name, Shell};
use super::super::store::ScriptChoice;
use crate::ui::i18n::{t, t_with};

use crate::ui::i18n::APP_LANGUAGES as UI_LANGUAGES;

/// What people might type that isn't the name or code.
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

/// Languages matching a query; a prefix match beats a substring.
pub fn search_languages(query: &str) -> Vec<String> {
    let q = query.trim().to_lowercase();
    let all = spoken_languages();
    if q.is_empty() {
        return all.to_vec();
    }
    let mut hits: Vec<(u8, String)> = Vec::new();
    for code in all {
        let mut names = vec![language_name(code).to_lowercase(), code.to_lowercase()];
        if let Some((_, a)) = ALIASES.iter().find(|(c, _)| c == code) {
            names.extend(a.iter().map(|s| s.to_lowercase()));
        }
        let prefix = names.iter().any(|n| n.starts_with(&q));
        if prefix || names.iter().any(|n| n.contains(&q)) {
            hits.push((if prefix { 0 } else { 1 }, code.clone()));
        }
    }
    hits.sort_by_key(|h| h.0);
    hits.into_iter().map(|h| h.1).collect()
}

impl OnboardingFlow {
    /// Matching languages not yet picked.
    pub(in super::super) fn language_matches(&self, cx: &App) -> Vec<String> {
        let query = self.lang_input.read(cx).value().to_string();
        search_languages(&query)
            .into_iter()
            .filter(|c| !self.p.languages.contains(c))
            .collect()
    }

    fn app_language_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let current = crate::ui::i18n::locale();
        let native = UI_LANGUAGES
            .iter()
            .find(|(c, _, _)| *c == current)
            .map(|(_, _, n)| *n)
            .unwrap_or("English");
        let label = shell::strip_tags(&t_with(
            "onboarding.welcome.menusIn",
            &[("language", native)],
        ));
        let open = self.lang_menu_open;
        let trigger = div()
            .id("app-language")
            .flex()
            .items_center()
            .gap_1p5()
            .px_2()
            .py_1()
            .rounded(px(8.))
            .cursor_pointer()
            .text_sm()
            .text_color(if open {
                theme.foreground
            } else {
                theme.muted_foreground
            })
            .when(open, |el| el.bg(theme.secondary))
            .hover(|el| el.bg(theme.secondary))
            .child(Icon::new(IconName::Globe).small())
            .child(label)
            .child(
                Icon::new(if open {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                })
                .xsmall(),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.lang_menu_open = !this.lang_menu_open;
                cx.notify();
            }));
        let list =
            open.then(|| {
                div()
                    .id("app-language-list")
                    .absolute()
                    .top(px(34.))
                    .right_0()
                    .w(px(208.))
                    .max_h(px(372.))
                    .overflow_y_scroll()
                    .p(px(5.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.background)
                    .shadow_lg()
                    .occlude()
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        this.lang_menu_open = false;
                        cx.notify();
                    }))
                    .children(UI_LANGUAGES.iter().map(|(code, _, name)| {
                        let selected = *code == current;
                        let code = code.to_string();
                        div()
                            .id(SharedString::from(format!("ui-lang-{code}")))
                            .flex()
                            .items_center()
                            .gap_2()
                            .h(px(34.))
                            .px_2()
                            .rounded(px(8.))
                            .cursor_pointer()
                            .text_sm()
                            .hover(|el| el.bg(theme.secondary))
                            .child(div().w(px(18.)).children(selected.then(|| {
                                Icon::new(IconName::Check).small().text_color(theme.primary)
                            })))
                            .child(
                                div()
                                    .when(selected, |el| el.font_weight(gpui::FontWeight::SEMIBOLD))
                                    .child(*name),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if code != crate::ui::i18n::locale() {
                                    this.change_ui_language(&code, cx);
                                } else {
                                    this.lang_menu_open = false;
                                    cx.notify();
                                }
                            }))
                    }))
            });
        div()
            .relative()
            .child(trigger)
            .children(list)
            .into_any_element()
    }

    pub(in super::super) fn render_welcome(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let languages = self.p.languages.clone();
        let chinese: Vec<String> = languages
            .iter()
            .filter(|l| is_chinese(l))
            .cloned()
            .collect();
        let weak: Vec<String> = languages
            .iter()
            .filter(|l| is_weak_language(l))
            .cloned()
            .collect();
        let hint = if languages.is_empty() {
            t("onboarding.welcome.hint.pickOne")
        } else if !weak.is_empty() {
            let key = if weak.len() == 1 {
                "onboarding.welcome.hint.weak_one"
            } else {
                "onboarding.welcome.hint.weak_other"
            };
            t_with(
                key,
                &[
                    ("languages", &language_list(&weak)),
                    ("count", &weak.len().to_string()),
                ],
            )
        } else {
            String::new()
        };

        // The search field holds the picked languages as chips.
        let chips = languages.iter().map(|code| {
            let c = code.clone();
            div()
                .id(SharedString::from(format!("chip-{code}")))
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .py_0p5()
                .rounded(px(6.))
                .bg(theme.secondary)
                .text_sm()
                .cursor_pointer()
                .child(language_name(code))
                .child(Icon::new(IconName::Close).xsmall())
                .on_click(
                    cx.listener(move |this, _, window, cx| this.toggle_language(&c, window, cx)),
                )
        });
        let search = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .p_2()
            .border_b_1()
            .border_color(theme.border)
            .children(chips)
            .child(
                div()
                    .flex_1()
                    .min_w(px(120.))
                    .child(Input::new(&self.lang_input).appearance(false)),
            );
        let matches = self.language_matches(cx);
        let query = self.lang_input.read(cx).value().to_string();
        let options: AnyElement = if matches.is_empty() {
            div()
                .p_6()
                .text_center()
                .text_color(theme.muted_foreground)
                .child(t_with("onboarding.welcome.noMatch", &[("query", &query)]))
                .into_any_element()
        } else {
            div()
                .grid()
                .grid_cols(3)
                .gap(px(2.))
                .p(px(6.))
                .children(matches.into_iter().map(|code| {
                    let c = code.clone();
                    div()
                        .id(SharedString::from(format!("lang-{code}")))
                        .px_2()
                        .py_1()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .text_sm()
                        .hover(|el| el.bg(theme.secondary))
                        .child(language_name(&code))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.toggle_language(&c, window, cx)
                        }))
                }))
                .into_any_element()
        };

        let script_picker = (!chinese.is_empty()).then(|| {
            let current = self.p.script;
            div()
                .w_full()
                .pt_3()
                .child(
                    div()
                        .mb_2()
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(t_with(
                            "onboarding.welcome.chinese.question",
                            &[("languages", &language_list(&chinese))],
                        )),
                )
                .child(div().flex().flex_wrap().gap_2().children(
                    ScriptChoice::ALL.into_iter().map(|s| {
                        Radio::new(SharedString::from(format!("script-{}", s.id())))
                            .checked(current == s)
                            .label(format!(
                                "{} {}",
                                s.native(),
                                t(&format!("onboarding.welcome.chinese.{}", s.id()))
                            ))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.set(|p| p.script = s, cx)),
                            )
                    }),
                ))
        });

        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .px(px(48.))
            .pt(px(6.))
            .pb(px(4.))
            .child(
                div()
                    .mb(px(10.))
                    .text_size(px(30.))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(theme.primary)
                    .child("Handy"),
            )
            .child(header(
                t("onboarding.welcome.title"),
                Some(
                    div()
                        .child(t("onboarding.welcome.subtitle"))
                        .into_any_element(),
                ),
                cx,
            ))
            .child(
                div()
                    .mt(px(20.))
                    .w_full()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(theme.border)
                    .child(search)
                    .child(
                        div()
                            .id("language-options")
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(options),
                    ),
            )
            .children(script_picker);

        let no_languages = languages.is_empty();
        Shell {
            progress: self.progress(cx),
            pill: Some(self.app_language_menu(cx)),
            hint: (!hint.is_empty()).then(|| div().child(hint).into_any_element()),
            hint_warning: !weak.is_empty(),
            primary: Some(shell::primary(
                "welcome-continue",
                t("onboarding.shell.continue"),
                no_languages,
                cx.listener(|this, _, _, cx| {
                    this.save_languages(cx);
                    this.onward(cx);
                }),
            )),
            ..Default::default()
        }
        .render(body, cx)
    }
}
