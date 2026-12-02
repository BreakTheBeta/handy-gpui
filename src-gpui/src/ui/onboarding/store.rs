//! What the flow remembers between screens, and across a relaunch (React
//! `onboardingStore.ts`). The webview kept it in localStorage
//! (`handy.onboarding`); here it is `onboarding.json` in the app data dir.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::runtime::AppHandle;
use crate::settings::ChineseScript;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    Welcome,
    Permissions,
    Model,
    Demo,
    Try,
    Done,
}

pub const STEP_ORDER: [Step; 6] = [
    Step::Welcome,
    Step::Permissions,
    Step::Model,
    Step::Demo,
    Step::Try,
    Step::Done,
];

impl Step {
    /// `settings.debug.onboardingPreview.screens.*` key part.
    pub fn id(self) -> &'static str {
        match self {
            Step::Welcome => "welcome",
            Step::Permissions => "permissions",
            Step::Model => "model",
            Step::Demo => "demo",
            Step::Try => "try",
            Step::Done => "done",
        }
    }
}

/// The Chinese characters Handy writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScriptChoice {
    #[serde(rename = "zh-Hans")]
    Hans,
    #[serde(rename = "zh-Hant")]
    Hant,
    #[serde(rename = "zh-HK")]
    Hk,
}

impl ScriptChoice {
    pub const ALL: [ScriptChoice; 3] = [ScriptChoice::Hans, ScriptChoice::Hant, ScriptChoice::Hk];

    pub fn id(self) -> &'static str {
        match self {
            ScriptChoice::Hans => "zh-Hans",
            ScriptChoice::Hant => "zh-Hant",
            ScriptChoice::Hk => "zh-HK",
        }
    }

    /// The script's own name, not translated.
    pub fn native(self) -> &'static str {
        match self {
            ScriptChoice::Hans => "简体",
            ScriptChoice::Hant | ScriptChoice::Hk => "繁體",
        }
    }

    /// The backend's chinese_script value.
    pub fn setting(self) -> ChineseScript {
        match self {
            ScriptChoice::Hans => ChineseScript::Simplified,
            ScriptChoice::Hant => ChineseScript::TraditionalTw,
            ScriptChoice::Hk => ChineseScript::TraditionalHk,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lessons {
    pub hold: bool,
    pub tap: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Progress {
    pub step: Step,
    /// Spoken languages (codes), in the order they were picked.
    pub languages: Vec<String>,
    pub script: ScriptChoice,
    /// The selected model (catalog id); None means the recommendation.
    pub model_id: Option<String>,
    /// A model picked from the full list: it stays on Model as a fourth row.
    pub extra_model_id: Option<String>,
    /// The model being downloaded, or already on disk (catalog id).
    pub download_id: Option<String>,
    /// Back after the Accessibility relaunch: Permissions says so.
    pub welcome_back: bool,
    pub lessons: Lessons,
    /// Set when All set's panel jumps back to a screen; continuing returns here.
    pub return_to: Option<Step>,
    /// Start Handy at login: set on All set, saved when they finish.
    pub at_login: bool,
}

impl Default for Progress {
    fn default() -> Self {
        Self::fresh()
    }
}

impl Progress {
    pub fn fresh() -> Self {
        let suggestion = crate::system_languages::suggestion();
        let languages = if suggestion.languages.is_empty() {
            vec!["en".to_string()]
        } else {
            suggestion.languages
        };
        let script = match suggestion.chinese_script {
            Some(ChineseScript::TraditionalTw) => ScriptChoice::Hant,
            Some(ChineseScript::TraditionalHk) => ScriptChoice::Hk,
            _ => ScriptChoice::Hans,
        };
        Self {
            step: Step::Welcome,
            languages,
            script,
            model_id: None,
            extra_model_id: None,
            download_id: None,
            welcome_back: false,
            lessons: Lessons::default(),
            return_to: None,
            at_login: true,
        }
    }

    fn path(app: &AppHandle) -> Option<PathBuf> {
        crate::portable::app_data_dir(app)
            .ok()
            .map(|d| d.join("onboarding.json"))
    }

    /// Saved progress; anything malformed starts fresh. (Field-by-field
    /// fallback comes from `#[serde(default)]`.)
    pub fn load(app: &AppHandle) -> Self {
        let Some(path) = Self::path(app) else {
            return Self::fresh();
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::fresh();
        };
        let value: serde_json::Value = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(_) => return Self::fresh(),
        };
        // Drop fields that don't parse rather than losing everything.
        let mut base = serde_json::to_value(Self::fresh()).unwrap_or_default();
        if let (Some(base), Some(saved)) = (base.as_object_mut(), value.as_object()) {
            for (k, v) in saved {
                let mut trial = base.clone();
                trial.insert(k.clone(), v.clone());
                if serde_json::from_value::<Progress>(serde_json::Value::Object(trial)).is_ok() {
                    base.insert(k.clone(), v.clone());
                }
            }
        }
        serde_json::from_value(base).unwrap_or_else(|_| Self::fresh())
    }

    pub fn save(&self, app: &AppHandle) {
        let Some(path) = Self::path(app) else { return };
        match serde_json::to_string(self) {
            Ok(text) => {
                if let Err(e) = std::fs::write(&path, text) {
                    log::warn!("Failed to save onboarding progress: {e}");
                }
            }
            Err(e) => log::warn!("Failed to serialize onboarding progress: {e}"),
        }
    }

    /// Forget the flow (it's done, or starting over).
    pub fn clear(app: &AppHandle) {
        if let Some(path) = Self::path(app) {
            let _ = std::fs::remove_file(path);
        }
    }
}
