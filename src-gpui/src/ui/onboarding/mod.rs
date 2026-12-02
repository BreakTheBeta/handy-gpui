//! First-run onboarding. PORT IN PROGRESS: src/components/onboarding/*

use gpui::{div, prelude::*, App, Context, EventEmitter, IntoElement, Window};

pub struct Onboarding;

/// Emitted when the flow finishes; the main window then shows settings.
pub struct OnboardingDone;

impl EventEmitter<OnboardingDone> for Onboarding {}

impl Onboarding {
    /// Whether the first-run flow should show instead of settings.
    pub fn needed(_cx: &App) -> bool {
        false
    }

    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self
    }
}

impl Render for Onboarding {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}
