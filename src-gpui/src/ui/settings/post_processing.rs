//! PORT IN PROGRESS: src/components/settings/post-processing/PostProcessingSettings.tsx

use gpui::{div, prelude::*, Context, IntoElement, Window};

use crate::ui::i18n::t;

pub struct PostProcessingSettings;

impl PostProcessingSettings {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self
    }
}

impl Render for PostProcessingSettings {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().child(t("sidebar.post_processing"))
    }
}
