//! Translations: `locales/*/translation.json` (i18next format, from the React
//! app), embedded at build time, with
//! the same dotted keys and `{{var}}` interpolation.

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

use serde_json::Value;

include!(concat!(env!("OUT_DIR"), "/ui_locales.rs"));

fn parsed() -> &'static HashMap<&'static str, Value> {
    static P: OnceLock<HashMap<&'static str, Value>> = OnceLock::new();
    P.get_or_init(|| {
        UI_LOCALES
            .iter()
            .filter_map(|(name, json)| Some((*name, serde_json::from_str(json).ok()?)))
            .collect()
    })
}

fn current() -> &'static RwLock<String> {
    static C: OnceLock<RwLock<String>> = OnceLock::new();
    C.get_or_init(|| RwLock::new("en".to_string()))
}

/// Locale codes we ship, e.g. `en`, `zh-TW`.
pub fn available() -> Vec<&'static str> {
    UI_LOCALES.iter().map(|(n, _)| *n).collect()
}

/// Pick the closest shipped locale for a tag like `pt-BR` or `zh_Hant_TW`.
pub fn resolve(tag: &str) -> &'static str {
    let tag = tag.replace('_', "-");
    let names = available();
    if let Some(n) = names.iter().find(|n| n.eq_ignore_ascii_case(&tag)) {
        return n;
    }
    let lower = tag.to_lowercase();
    if lower.starts_with("zh")
        && (lower.contains("tw") || lower.contains("hant") || lower.contains("hk"))
    {
        return "zh-TW";
    }
    let base = lower.split('-').next().unwrap_or("en");
    names
        .into_iter()
        .find(|n| n.eq_ignore_ascii_case(base))
        .unwrap_or("en")
}

pub fn set_locale(tag: &str) {
    *current().write().unwrap() = resolve(tag).to_string();
}

pub fn locale() -> String {
    current().read().unwrap().clone()
}

fn lookup<'a>(root: &'a Value, key: &str) -> Option<&'a Value> {
    key.split('.').try_fold(root, |v, part| v.get(part))
}

/// Translate `key`, falling back to English, then to the key itself.
pub fn t(key: &str) -> String {
    t_with(key, &[])
}

/// Translate with `{{name}}` substitutions.
pub fn t_with(key: &str, vars: &[(&str, &str)]) -> String {
    let locale = locale();
    let all = parsed();
    let text = all
        .get(locale.as_str())
        .and_then(|v| lookup(v, key))
        .or_else(|| all.get("en").and_then(|v| lookup(v, key)))
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| key.to_string());
    vars.iter().fold(text, |acc, (k, v)| {
        acc.replace(&format!("{{{{{k}}}}}"), v)
            .replace(&format!("{{{{ {k} }}}}"), v)
    })
}

/// Right-to-left locales.
pub fn is_rtl() -> bool {
    matches!(locale().as_str(), "ar" | "he")
}

/// App UI languages: `(code, English name, native name)`, in menu order.
/// Add a row here when adding `locales/<code>/translation.json`.
pub const APP_LANGUAGES: &[(&str, &str, &str)] = &[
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
