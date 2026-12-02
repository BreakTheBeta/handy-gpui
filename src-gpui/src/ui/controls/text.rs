//! Settings typed into a text field: custom words and the history limit.

use gpui::{div, prelude::*, px, Context, Entity, IntoElement, SharedString, Subscription, Window};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
    ActiveTheme as _, Disableable as _, IconName, Sizable as _,
};

use super::{notify, row, set};
use crate::ui::i18n::{t, t_with};
use crate::ui::state::AppState;

/// The longest custom word accepted.
const MAX_WORD_LEN: usize = 50;

/// What a custom word is saved as: no `<>"'`, single spaces, trimmed.
pub fn normalize_custom_word(word: &str) -> String {
    let cleaned: String = word
        .chars()
        .filter(|c| !matches!(c, '<' | '>' | '"' | '\''))
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// React `CustomWords`: add words the transcriber should prefer; each saved
/// word is a chip that removes it.
pub struct CustomWords {
    input: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl CustomWords {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("settings.advanced.customWords.placeholder"))
        });
        let state = AppState::global(cx);
        let subscriptions = vec![
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &input,
                window,
                |this, _, ev: &InputEvent, window, cx| match ev {
                    InputEvent::PressEnter { .. } => this.add(window, cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            ),
        ];
        Self {
            input,
            _subscriptions: subscriptions,
        }
    }

    fn word(&self, cx: &gpui::App) -> String {
        normalize_custom_word(&self.input.read(cx).value())
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let word = self.word(cx);
        if word.is_empty() || word.chars().count() > MAX_WORD_LEN {
            return;
        }
        let mut words = AppState::settings(cx).custom_words;
        if words.contains(&word) {
            notify(
                window.window_handle(),
                t_with(
                    "settings.advanced.customWords.duplicate",
                    &[("word", &word)],
                ),
                cx,
            );
            return;
        }
        words.push(word);
        save(words, cx);
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
    }
}

fn save(words: Vec<String>, cx: &mut gpui::App) {
    set(
        cx,
        {
            let words = words.clone();
            move |s| s.custom_words = words
        },
        move |app| crate::shortcut::update_custom_words(app.clone(), words),
    );
}

impl Render for CustomWords {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let words = AppState::settings(cx).custom_words;
        let word = self.word(cx);
        let can_add = !word.is_empty() && word.chars().count() <= MAX_WORD_LEN;
        let theme = cx.theme().clone();

        div()
            .flex()
            .flex_col()
            .child(
                row(
                    "custom-words",
                    t("settings.advanced.customWords.title"),
                    t("settings.advanced.customWords.description"),
                )
                .control(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().w(px(160.)).child(Input::new(&self.input).small()))
                        .child(
                            Button::new("custom-words-add")
                                .label(t("settings.advanced.customWords.add"))
                                .primary()
                                .small()
                                .disabled(!can_add)
                                .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
                        ),
                ),
            )
            .when(!words.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .px_4()
                        .py_2()
                        .border_b_1()
                        .border_color(theme.border)
                        .children(words.iter().enumerate().map(|(i, w)| {
                            let remove = w.clone();
                            Button::new(SharedString::from(format!("custom-word-{i}")))
                                .label(w.clone())
                                .icon(IconName::Close)
                                .secondary()
                                .xsmall()
                                .tooltip(t_with(
                                    "settings.advanced.customWords.remove",
                                    &[("word", w)],
                                ))
                                .on_click(move |_, _, cx| {
                                    let words: Vec<String> = AppState::settings(cx)
                                        .custom_words
                                        .into_iter()
                                        .filter(|w| w != &remove)
                                        .collect();
                                    save(words, cx);
                                })
                        })),
                )
            })
    }
}

/// React `HistoryLimit`: how many transcriptions history keeps.
pub struct HistoryLimit {
    input: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl HistoryLimit {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let limit = AppState::settings(cx).history_limit;
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .pattern(regex::Regex::new(r"^\d{0,4}$").expect("valid pattern"))
                .default_value(limit.to_string())
        });
        let subscriptions = vec![cx.subscribe(&input, |_, input, ev: &InputEvent, cx| {
            if !matches!(ev, InputEvent::Change) {
                return;
            }
            let Ok(limit) = input.read(cx).value().trim().parse::<usize>() else {
                return;
            };
            let limit = limit.min(1000);
            if AppState::settings(cx).history_limit == limit {
                return;
            }
            set(
                cx,
                move |s| s.history_limit = limit,
                move |app| {
                    let history =
                        app.state::<std::sync::Arc<crate::managers::history::HistoryManager>>();
                    super::block_on(crate::commands::history::update_history_limit(
                        app.clone(),
                        history,
                        limit,
                    ))
                },
            );
        })];
        Self {
            input,
            _subscriptions: subscriptions,
        }
    }
}

impl Render for HistoryLimit {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        row(
            "history-limit",
            t("settings.debug.historyLimit.title"),
            t("settings.debug.historyLimit.description"),
        )
        .control(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().w(px(80.)).child(Input::new(&self.input).small()))
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().foreground)
                        .child(t("settings.debug.historyLimit.entries")),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::normalize_custom_word;

    #[test]
    fn normalizes_like_react() {
        assert_eq!(normalize_custom_word("  Hello   <World>  "), "Hello World");
        assert_eq!(normalize_custom_word("don't \"x\""), "dont x");
        assert_eq!(normalize_custom_word("   "), "");
    }
}
