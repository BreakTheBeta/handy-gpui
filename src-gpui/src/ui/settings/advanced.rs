//! PORT IN PROGRESS: src/components/settings/advanced/AdvancedSettings.tsx

use gpui::{div, prelude::*, Context, IntoElement, Window};

use crate::ui::i18n::t;

pub struct AdvancedSettings;

impl AdvancedSettings {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self
    }
}

impl Render for AdvancedSettings {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().child(t("sidebar.advanced"))
    }
}
