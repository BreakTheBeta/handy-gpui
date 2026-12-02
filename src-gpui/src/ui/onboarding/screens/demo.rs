//! Screen 4: how the shortcut works (React `screens/Demo.tsx`). The React
//! screen animates a laptop; this port shows the same sentence for hold and
//! tap in turn, a drawn note with the sample line, and the shortcut.

use gpui::{div, prelude::*, px, AnyElement, Context, IntoElement};
use gpui_component::ActiveTheme as _;

use super::super::flow::{is_chinese, OnboardingFlow, Way};
use super::super::models::DownloadState;
use super::super::shell::{self, header, keycaps, main_block, numbered_parts, Shell};
use super::super::store::ScriptChoice;
use super::download_status::download_status;
use crate::ui::i18n::t;

const SAMPLES: &[(&str, &str)] = &[
    ("es", "Oye, ¿podemos mover la revisión de diseño de mañana a las tres? Quiero un poco más de tiempo para terminar las maquetas."),
    ("fr", "Est-ce qu'on peut décaler la revue de design de demain à quinze heures ? J'aimerais un peu plus de temps pour finir les maquettes."),
    ("de", "Können wir die Design-Besprechung morgen auf drei Uhr verschieben? Ich brauche noch etwas Zeit für die Entwürfe."),
    ("ja", "明日のデザインレビューを三時に変更できますか？モックアップを仕上げる時間が少し欲しいです。"),
    ("ko", "내일 디자인 리뷰를 세 시로 옮길 수 있을까요? 시안을 마무리할 시간이 조금 더 필요해요."),
    ("zh-Hans", "我们明天的设计评审能改到三点吗？我想多一点时间把原型做完。"),
    ("zh-Hant", "我們明天的設計評審能改到三點嗎？我想多一點時間把原型做完。"),
    ("zh-HK", "我哋聽日嘅設計評審可唔可以改到三點？我想多啲時間做完個原型。"),
    ("pt", "Podemos mudar a revisão de design de amanhã para as três? Quero um pouco mais de tempo para terminar os protótipos."),
    ("ru", "Можем перенести завтрашний дизайн-ревью на три часа? Хочу ещё немного времени, чтобы доделать макеты."),
    ("it", "Possiamo spostare la revisione del design di domani alle tre? Vorrei un po' più di tempo per finire i prototipi."),
];

/// Hold uses the first spoken language, tap the second; no sample falls back
/// to English (React `demoLine`). Sample speech, not UI copy.
pub fn demo_line(languages: &[String], script: ScriptChoice, way: Way) -> String {
    let i = if way == Way::Hold { 0 } else { 1 };
    let en = ["en".to_string()];
    let langs = if languages.is_empty() {
        &en[..]
    } else {
        languages
    };
    let language = &langs[i % langs.len()];
    let key = if is_chinese(language) {
        script.id()
    } else {
        language.as_str()
    };
    let Some((_, sample)) = SAMPLES.iter().find(|(k, _)| *k == key) else {
        return if way == Way::Hold {
            "Yes! Running ten minutes late, save me a seat.".into()
        } else {
            "Picnic in the park on Saturday, then dinner at Rosa's. Bring the blue blanket and the good speaker.".into()
        };
    };
    let mut sentences: Vec<String> = Vec::new();
    let mut current = String::new();
    for ch in sample.chars() {
        current.push(ch);
        if matches!(ch, '?' | '？' | '。' | '！' | '!' | '.') {
            sentences.push(current.trim().to_string());
            current.clear();
        }
    }
    if !current.trim().is_empty() {
        sentences.push(current.trim().to_string());
    }
    sentences[i % sentences.len()].clone()
}

impl OnboardingFlow {
    pub(in super::super) fn render_demo(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let way = self.demo_way;
        let shortcut = crate::ui::state::AppState::settings(cx)
            .bindings
            .get("transcribe")
            .map(|b| b.current_binding.clone())
            .unwrap_or_default();
        let catalog = self.catalog(cx);
        let downloaded = self.downloaded(&catalog);
        let state = if self.preview {
            DownloadState::Ready
        } else {
            self.download_state(&catalog, downloaded, cx)
        };
        let ready = state == DownloadState::Ready;
        let failed = state == DownloadState::Failed;

        let sentence = numbered_parts(&t(match way {
            Way::Hold => "onboarding.demo.hold",
            Way::Tap => "onboarding.demo.tap",
        }));
        let sub = div()
            .mt_1()
            .flex()
            .flex_wrap()
            .justify_center()
            .gap_1()
            .children(sentence.into_iter().map(|s| div().child(s)))
            .into_any_element();
        let head = header(t("onboarding.demo.title"), Some(sub), cx);

        let app_title = t(match way {
            Way::Hold => "onboarding.demo.apps.messages",
            Way::Tap => "onboarding.demo.apps.notes",
        });
        let line = demo_line(&self.p.languages, self.p.script, way);
        let screen = div()
            .w(px(440.))
            .mx_auto()
            .rounded(px(12.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.secondary)
            .p_3()
            .child(
                div()
                    .rounded(px(8.))
                    .bg(theme.background)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .px_3()
                            .py_1p5()
                            .border_b_1()
                            .border_color(theme.border)
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(app_title),
                    )
                    .child(
                        div()
                            .p_3()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .text_sm()
                            .child(match way {
                                Way::Hold => div()
                                    .self_start()
                                    .px_3()
                                    .py_1p5()
                                    .rounded(px(12.))
                                    .bg(theme.secondary)
                                    .child(t("onboarding.demo.chat")),
                                Way::Tap => div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(t("onboarding.demo.noteTitle")),
                            })
                            .child(
                                div()
                                    .when(way == Way::Hold, |el| {
                                        el.self_end()
                                            .px_3()
                                            .py_1p5()
                                            .rounded(px(12.))
                                            .bg(theme.primary)
                                            .text_color(theme.primary_foreground)
                                    })
                                    .child(line),
                            ),
                    ),
            );
        let keys = div()
            .mt(px(26.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(14.))
            .text_sm()
            .child(
                div()
                    .text_color(theme.muted_foreground)
                    .child(t("onboarding.demo.yourShortcut")),
            )
            .child(keycaps(&shortcut, false, cx));
        let content = div().flex().flex_col().child(screen).child(keys);

        let primary = if failed {
            shell::primary(
                "demo-retry",
                t("onboarding.download.retryDownload"),
                false,
                cx.listener(|this, _, _, cx| this.retry_download(cx)),
            )
        } else {
            shell::primary(
                "demo-try",
                t("onboarding.demo.tryIt"),
                !ready,
                cx.listener(|this, _, _, cx| this.next(cx)),
            )
        };
        Shell {
            progress: self.progress(cx),
            on_back: Some(shell::handler(cx.listener(|this, _, _, cx| this.back(cx)))),
            hint: download_status(self, &catalog, downloaded, cx),
            primary: Some(primary),
            ..Default::default()
        }
        .render(main_block(head, content), cx)
    }
}
