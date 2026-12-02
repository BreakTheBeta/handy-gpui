//! About section (React `components/settings/about/AboutSettings.tsx`, plus
//! the `AppLanguageSelector`, `ThemeSelector`, `ShowWhatsNewOnUpdate` and
//! `AppDataDirectory` rows it renders).

use gpui::{div, prelude::*, AnyElement, App, Context, IntoElement, Subscription, Window};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::switch::Switch;
use gpui_component::{ActiveTheme as _, Sizable as _};

use super::debug::controls::{
    dir_content, new_select, select, stacked_row, sync_select, DirState, Opt, SelectEntity,
};
use super::debug::log_directory_row;
use crate::runtime::opener::OpenerExt as _;
use crate::settings::{AppSettings, Theme};
use crate::ui::i18n::{self, t};
use crate::ui::state::AppState;
use crate::ui::widgets::{setting_row, settings_group};

const DONATE_URL: &str = "https://handy.computer/donate";
const SOURCE_URL: &str = "https://github.com/cjpais/Handy";
/// The Tauri updater plugin is gone; "check for updates" opens the fork's
/// releases page instead.
const RELEASES_URL: &str = "https://github.com/BreakTheBeta/handy-gpui/releases";

/// (code, English name, native name), in React `languages.ts` priority order.
const LANGUAGE_METADATA: &[(&str, &str, &str)] = &[
    ("en", "English", "English"),
    ("zh", "Simplified Chinese", "简体中文"),
    ("zh-TW", "Traditional Chinese", "繁體中文"),
    ("es", "Spanish", "Español"),
    ("fr", "French", "Français"),
    ("de", "German", "Deutsch"),
    ("ja", "Japanese", "日本語"),
    ("ko", "Korean", "한국어"),
    ("vi", "Vietnamese", "Tiếng Việt"),
    ("pl", "Polish", "Polski"),
    ("it", "Italian", "Italiano"),
    ("ru", "Russian", "Русский"),
    ("uk", "Ukrainian", "Українська"),
    ("pt", "Portuguese", "Português"),
    ("cs", "Czech", "Čeština"),
    ("tr", "Turkish", "Türkçe"),
    ("ar", "Arabic", "العربية"),
    ("he", "Hebrew", "עברית"),
    ("sv", "Swedish", "Svenska"),
    ("bg", "Bulgarian", "Български"),
    ("nl", "Dutch", "Nederlands"),
    ("ne", "Nepali", "नेपाली"),
    ("hi", "Hindi", "हिन्दी"),
    ("da", "Danish", "Dansk"),
    ("ca", "Catalan", "Català"),
    ("id", "Indonesian", "Bahasa Indonesia"),
    ("th", "Thai", "ไทย"),
    ("hu", "Hungarian", "Magyar"),
    ("hy", "Armenian", "Հայերեն"),
];

/// Shipped locales as dropdown options: known ones by priority, then any
/// locale without metadata alphabetically (React `SUPPORTED_LANGUAGES`).
pub fn language_options() -> Vec<Opt> {
    let shipped = i18n::available();
    let mut opts: Vec<Opt> = LANGUAGE_METADATA
        .iter()
        .filter(|(code, _, _)| shipped.contains(code))
        .map(|(code, name, native)| Opt::new(*code, format!("{native} ({name})")))
        .collect();
    let mut rest: Vec<&str> = shipped
        .into_iter()
        .filter(|c| !LANGUAGE_METADATA.iter().any(|(m, _, _)| m == c))
        .collect();
    rest.sort();
    opts.extend(rest.into_iter().map(|c| Opt::new(c, c)));
    opts
}

fn theme_value(theme: Theme) -> &'static str {
    match theme {
        Theme::System => "system",
        Theme::Light => "light",
        Theme::Dark => "dark",
    }
}

fn open_url(cx: &mut App, url: &'static str) {
    crate::ui::spawn_backend(
        cx,
        move |app| app.opener().open_url(url, None::<String>),
        move |res, _| {
            if let Err(e) = res {
                log::error!("Failed to open {url}: {e}");
            }
        },
    );
}

pub struct AboutSettings {
    language: SelectEntity,
    theme: SelectEntity,
    app_dir: DirState,
    log_dir: DirState,
    _subs: Vec<Subscription>,
}

impl AboutSettings {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let s = AppState::settings(cx);
        let mut subs = Vec::new();

        let (language, sub) = new_select(
            language_options(),
            Some(i18n::resolve(&s.app_language)),
            window,
            cx,
            |_, value, _, cx| {
                let code = value.to_string();
                i18n::set_locale(&code);
                AppState::apply(cx, move |app| {
                    crate::shortcut::change_app_language_setting(app.clone(), code)
                });
                cx.refresh_windows();
            },
        );
        subs.push(sub);

        let (theme, sub) = new_select(
            ["system", "light", "dark"]
                .iter()
                .map(|v| Opt::new(*v, t(&format!("theme.options.{v}"))))
                .collect(),
            Some(theme_value(s.theme)),
            window,
            cx,
            |_, value, _, cx| {
                let parsed = match value.as_ref() {
                    "light" => Theme::Light,
                    "dark" => Theme::Dark,
                    _ => Theme::System,
                };
                // Apply right away (React `applyTheme`), then persist.
                crate::ui::theme::apply(cx, parsed);
                let value = value.to_string();
                AppState::apply(cx, move |app| {
                    crate::shortcut::change_theme_setting(app.clone(), value)
                });
            },
        );
        subs.push(sub);

        let state = AppState::global(cx);
        subs.push(cx.observe_in(&state, window, |this, state, window, cx| {
            let s: AppSettings = state.read(cx).settings.clone();
            sync_select(&this.language, i18n::resolve(&s.app_language), window, cx);
            sync_select(&this.theme, theme_value(s.theme), window, cx);
            cx.notify();
        }));

        let this = cx.entity().downgrade();
        crate::ui::spawn_backend(
            cx,
            |app| {
                (
                    crate::commands::get_app_dir_path(app.clone()),
                    crate::commands::get_log_dir_path(app.clone()),
                )
            },
            move |(app_dir, log_dir), cx| {
                let _ = this.update(cx, |v, cx| {
                    v.app_dir = app_dir.map_or_else(DirState::Error, DirState::Ready);
                    v.log_dir = log_dir.map_or_else(DirState::Error, DirState::Ready);
                    cx.notify();
                });
            },
        );

        Self {
            language,
            theme,
            app_dir: DirState::Loading,
            log_dir: DirState::Loading,
            _subs: subs,
        }
    }
}

impl Render for AboutSettings {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = AppState::settings(cx);
        let theme = cx.theme().clone();

        let rows: Vec<AnyElement> = vec![
            setting_row(
                t("appLanguage.title"),
                Some(t("appLanguage.description").into()),
                select(&self.language, "app-language"),
                cx,
            ),
            setting_row(
                t("theme.title"),
                Some(t("theme.description").into()),
                select(&self.theme, "app-theme"),
                cx,
            ),
            setting_row(
                t("settings.about.version.title"),
                Some(t("settings.about.version.description").into()),
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_family(theme.mono_font_family.clone())
                            .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
                    )
                    .child(
                        Button::new("check-updates")
                            .small()
                            .ghost()
                            .label(t("footer.checkForUpdates"))
                            .tooltip(RELEASES_URL)
                            .on_click(|_, _, cx| open_url(cx, RELEASES_URL)),
                    ),
                cx,
            ),
            setting_row(
                t("settings.about.whatsNewUpdates.label"),
                Some(t("settings.about.whatsNewUpdates.description").into()),
                Switch::new("show-whats-new")
                    .checked(s.show_whats_new_on_update)
                    .on_click(|v, _, cx| {
                        let v = *v;
                        AppState::apply(cx, move |app| {
                            crate::shortcut::change_show_whats_new_on_update_setting(app.clone(), v)
                        });
                    }),
                cx,
            ),
            setting_row(
                t("settings.about.supportDevelopment.title"),
                Some(t("settings.about.supportDevelopment.description").into()),
                Button::new("donate")
                    .primary()
                    .label(t("settings.about.supportDevelopment.button"))
                    .on_click(|_, _, cx| open_url(cx, DONATE_URL)),
                cx,
            ),
            setting_row(
                t("settings.about.sourceCode.title"),
                Some(t("settings.about.sourceCode.description").into()),
                Button::new("source-code")
                    .outline()
                    .label(t("settings.about.sourceCode.button"))
                    .on_click(|_, _, cx| open_url(cx, SOURCE_URL)),
                cx,
            ),
            stacked_row(
                t("settings.about.appDataDirectory.title"),
                Some(t("settings.about.appDataDirectory.description").into()),
                dir_content(
                    "open-app-data-dir",
                    &self.app_dir,
                    |cx| {
                        crate::ui::spawn_backend(
                            cx,
                            |app| crate::commands::open_app_data_dir(app.clone()),
                            |res, _| {
                                if let Err(e) = res {
                                    log::error!("Failed to open app data directory: {e}");
                                }
                            },
                        )
                    },
                    cx,
                ),
                cx,
            ),
            log_directory_row(&self.log_dir, cx),
        ];

        let acknowledgments = vec![stacked_row(
            t("settings.about.acknowledgments.ggml.title"),
            Some(t("settings.about.acknowledgments.ggml.description").into()),
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(t("settings.about.acknowledgments.ggml.details")),
            cx,
        )];

        div()
            .flex()
            .flex_col()
            .gap_6()
            .w_full()
            .child(settings_group(Some(t("settings.about.title").into()), rows, cx))
            .child(settings_group(
                Some(t("settings.about.acknowledgments.title").into()),
                acknowledgments,
                cx,
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shipped_locale_is_offered_once() {
        let opts = language_options();
        let shipped = i18n::available();
        assert_eq!(opts.len(), shipped.len());
        assert_eq!(opts[0].value.as_ref(), "en");
        assert_eq!(opts[0].label.as_ref(), "English (English)");
    }
}
