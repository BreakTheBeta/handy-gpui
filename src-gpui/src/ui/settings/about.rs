//! PORT IN PROGRESS: src/components/settings/about/AboutSettings.tsx

use gpui::{div, prelude::*, Context, IntoElement, Window};

use crate::ui::i18n::t;

pub struct AboutSettings;

impl AboutSettings {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self
    }
}

impl Render for AboutSettings {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().child(t("sidebar.about"))
    }
}
