//! PORT IN PROGRESS: src/components/settings/models/ModelsSettings.tsx

use gpui::{div, prelude::*, Context, IntoElement, Window};

use crate::ui::i18n::t;

pub struct ModelsSettings;

impl ModelsSettings {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self
    }
}

impl Render for ModelsSettings {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().child(t("sidebar.models"))
    }
}
