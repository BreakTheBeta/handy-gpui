//! Light/dark theme, following the `theme` setting.

use gpui::App;
use gpui_component::{Theme as UiTheme, ThemeMode};

use crate::settings::Theme;

pub fn apply(cx: &mut App, theme: Theme) {
    match theme {
        Theme::System => UiTheme::sync_system_appearance(None, cx),
        Theme::Light => UiTheme::change(ThemeMode::Light, None, cx),
        Theme::Dark => UiTheme::change(ThemeMode::Dark, None, cx),
    }
    cx.refresh_windows();
}
