//! Settings sections (React `components/settings/*`). One file per section;
//! each is an independent view so sections can be ported separately.

pub mod about;
pub mod advanced;
pub mod debug;
pub mod general;
pub mod history;
pub mod models;
pub mod post_processing;

use gpui::{AnyView, AppContext as _, Context, Window};
use gpui_component::IconName;

use crate::settings::AppSettings;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    General,
    History,
    Models,
    Advanced,
    PostProcessing,
    Debug,
    About,
}

impl Section {
    pub const ALL: [Section; 7] = [
        Section::General,
        Section::History,
        Section::Models,
        Section::Advanced,
        Section::PostProcessing,
        Section::Debug,
        Section::About,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Section::General => "general",
            Section::History => "history",
            Section::Models => "models",
            Section::Advanced => "advanced",
            Section::PostProcessing => "postprocessing",
            Section::Debug => "debug",
            Section::About => "about",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Section::General => "sidebar.general",
            Section::History => "sidebar.history",
            Section::Models => "sidebar.models",
            Section::Advanced => "sidebar.advanced",
            Section::PostProcessing => "sidebar.postProcessing",
            Section::Debug => "sidebar.debug",
            Section::About => "sidebar.about",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Section::General => IconName::Settings,
            Section::History => IconName::Inbox,
            Section::Models => IconName::LayoutDashboard,
            Section::Advanced => IconName::Settings2,
            Section::PostProcessing => IconName::Star,
            Section::Debug => IconName::SquareTerminal,
            Section::About => IconName::Info,
        }
    }

    pub fn enabled(self, s: &AppSettings) -> bool {
        match self {
            Section::PostProcessing => s.post_process_enabled,
            Section::Debug => s.debug_mode,
            _ => true,
        }
    }
}

/// One live view per section, created up front so switching is instant and
/// section state (scroll, inputs) survives navigation.
pub struct SectionViews {
    general: AnyView,
    history: AnyView,
    models: AnyView,
    advanced: AnyView,
    post_processing: AnyView,
    debug: AnyView,
    about: AnyView,
}

impl SectionViews {
    pub fn new<T: 'static>(window: &mut Window, cx: &mut Context<T>) -> Self {
        Self {
            general: cx
                .new(|cx| general::GeneralSettings::new(window, cx))
                .into(),
            history: cx
                .new(|cx| history::HistorySettings::new(window, cx))
                .into(),
            models: cx.new(|cx| models::ModelsSettings::new(window, cx)).into(),
            advanced: cx
                .new(|cx| advanced::AdvancedSettings::new(window, cx))
                .into(),
            post_processing: cx
                .new(|cx| post_processing::PostProcessingSettings::new(window, cx))
                .into(),
            debug: cx.new(|cx| debug::DebugSettings::new(window, cx)).into(),
            about: cx.new(|cx| about::AboutSettings::new(window, cx)).into(),
        }
    }

    pub fn view(&self, section: Section) -> AnyView {
        match section {
            Section::General => self.general.clone(),
            Section::History => self.history.clone(),
            Section::Models => self.models.clone(),
            Section::Advanced => self.advanced.clone(),
            Section::PostProcessing => self.post_processing.clone(),
            Section::Debug => self.debug.clone(),
            Section::About => self.about.clone(),
        }
    }
}
