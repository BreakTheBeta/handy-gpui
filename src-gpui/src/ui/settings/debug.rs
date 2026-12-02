//! PORT IN PROGRESS: src/components/settings/debug/DebugSettings.tsx

use gpui::{div, prelude::*, Context, IntoElement, Window};

use crate::ui::i18n::t;

pub struct DebugSettings;

impl DebugSettings {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self
    }
}

impl Render for DebugSettings {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().child(t("sidebar.debug"))
    }
}
