//! The tray menu, described once and rendered by each native backend.

use super::{version_label, LanguageMenu, MenuInputs};
use crate::tray_i18n::{get_tray_translations, TrayStrings};

/// Keyboard shortcut shown next to a menu item. Backends that can display
/// accelerators (macOS) render it; others ignore it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Accel {
    Settings,
    Quit,
}

impl Accel {
    /// In the `muda` accelerator syntax.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn as_str(self) -> &'static str {
        match (self, cfg!(target_os = "macos")) {
            (Accel::Settings, true) => "Cmd+,",
            (Accel::Quit, true) => "Cmd+Q",
            (Accel::Settings, false) => "Ctrl+,",
            (Accel::Quit, false) => "Ctrl+Q",
        }
    }
}

/// One tray menu entry. Clicks report `id` to `tray::handle_menu_event`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MenuEntry {
    Item {
        id: String,
        label: String,
        enabled: bool,
        accel: Option<Accel>,
    },
    Check {
        id: String,
        label: String,
        enabled: bool,
        checked: bool,
    },
    Submenu {
        id: String,
        label: String,
        enabled: bool,
        items: Vec<MenuEntry>,
    },
    Separator,
}

impl MenuEntry {
    fn item(id: &str, label: impl Into<String>, enabled: bool) -> Self {
        MenuEntry::Item {
            id: id.to_string(),
            label: label.into(),
            enabled,
            accel: None,
        }
    }

    #[cfg(test)]
    pub fn id(&self) -> Option<&str> {
        match self {
            MenuEntry::Item { id, .. }
            | MenuEntry::Check { id, .. }
            | MenuEntry::Submenu { id, .. } => Some(id),
            MenuEntry::Separator => None,
        }
    }
}

/// Builds the tray menu and tooltip for the given inputs. Pure: everything
/// it depends on is in `inputs`, plus `update_checks_forced_disabled`
/// (process-constant, see `settings::update_checks_forced_disabled`).
pub(crate) fn build_menu(
    inputs: &MenuInputs,
    update_checks_forced_disabled: bool,
) -> (Vec<MenuEntry>, String) {
    let strings = get_tray_translations(Some(inputs.locale.clone()));

    // Secure Input warning entry (macOS): clicking opens the settings window
    // where the full warning banner explains the situation. Locales that
    // haven't translated the key yet get the English string rather than a
    // blank menu item (build.rs emits "" for missing keys).
    let secure_input_label = inputs.secure_input.then(|| {
        if strings.secure_input_warning.is_empty() {
            get_tray_translations(Some("en".to_string())).secure_input_warning
        } else {
            strings.secure_input_warning.clone()
        }
    });

    // Clicking opens the window, where the footer has the details.
    let notice_line = inputs
        .notice
        .map(|code| MenuEntry::item("notice", code.tray_title(&strings), true));

    let version_label = version_label();
    let version_i = MenuEntry::item("version", version_label.clone(), false);
    let settings_i = MenuEntry::Item {
        id: "settings".into(),
        label: strings.settings.clone(),
        enabled: true,
        accel: Some(Accel::Settings),
    };
    let check_updates_i = MenuEntry::item(
        "check_updates",
        &strings.check_updates,
        inputs.update_checks_enabled,
    );
    let copy_last_transcript_i =
        MenuEntry::item("copy_last_transcript", &strings.copy_last_transcript, true);
    let quit_i = MenuEntry::Item {
        id: "quit".into(),
        label: strings.quit.clone(),
        enabled: true,
        accel: Some(Accel::Quit),
    };
    let sep = || MenuEntry::Separator;

    let mut menu = if inputs.busy {
        vec![
            version_i,
            sep(),
            MenuEntry::item("cancel", &strings.cancel, true),
            sep(),
            copy_last_transcript_i,
            sep(),
            settings_i,
            check_updates_i,
            sep(),
            quit_i,
        ]
    } else {
        // Model submenu — label is the active model name
        let submenu_label = inputs
            .downloaded_models
            .iter()
            .find(|(id, _)| *id == inputs.selected_model)
            .map(|(_, name)| name.clone())
            .unwrap_or_else(|| strings.model.clone());
        let model_submenu = MenuEntry::Submenu {
            id: "model_submenu".into(),
            label: submenu_label,
            enabled: !inputs.models_locked,
            items: inputs
                .downloaded_models
                .iter()
                .map(|(id, name)| MenuEntry::Check {
                    id: format!("model_select:{id}"),
                    label: name.clone(),
                    enabled: true,
                    checked: *id == inputs.selected_model,
                })
                .collect(),
        };
        let unload_model_i = MenuEntry::item(
            "unload_model",
            &strings.unload_model,
            inputs.model_loaded && !inputs.models_locked,
        );

        let mut menu = vec![
            version_i,
            sep(),
            copy_last_transcript_i,
            sep(),
            model_submenu,
            unload_model_i,
            sep(),
            settings_i,
            check_updates_i,
            sep(),
            quit_i,
        ];
        // Right below the model submenu: version, separator, copy, separator, model.
        if let Some(language) = &inputs.language {
            menu.insert(5, language_submenu(&strings, language));
        }
        menu
    };

    // When update checks are forced off (e.g. HANDY_DISABLE_UPDATER, set by
    // the Nix package), the item is dropped from the menu rather than shown
    // disabled — it can never do anything in that case. A manually-disabled
    // toggle in Debug Settings keeps the greyed-out behavior via the enabled
    // flag.
    if update_checks_forced_disabled {
        menu.retain(|entry| !matches!(entry, MenuEntry::Item { id, .. } if id == "check_updates"));
    }

    // Both layouts start with [version, separator, ...]; slot the warnings in
    // right below the version line so they're the first actionable thing seen.
    let mut tooltip = version_label;
    let mut position = 2;
    if let Some(label) = secure_input_label {
        tooltip = format!("{tooltip} — {label}");
        menu.insert(
            position,
            MenuEntry::item("secure_input_warning", label, true),
        );
        position += 1;
    }
    if let Some(notice) = notice_line {
        menu.insert(position, notice);
        position += 1;
    }
    if position > 2 {
        menu.insert(position, sep());
    }

    (menu, tooltip)
}

fn language_submenu(strings: &TrayStrings, menu: &LanguageMenu) -> MenuEntry {
    let active_label = if menu.active == "auto" {
        strings.auto_language.clone()
    } else {
        crate::languages::language_name(&menu.active)
    };
    let item = |code: &str, label: &str, enabled: bool| MenuEntry::Check {
        id: format!("language_select:{code}"),
        label: label.to_string(),
        enabled,
        checked: menu.active == code,
    };

    let mut items = vec![item("auto", &strings.auto_language, menu.auto_enabled)];
    if !menu.main.is_empty() {
        items.push(MenuEntry::Separator);
        for (code, name) in &menu.main {
            items.push(item(code, name, true));
        }
    }
    if !menu.others.is_empty() {
        items.push(MenuEntry::Separator);
        items.push(MenuEntry::Submenu {
            id: "language_others".into(),
            label: strings.other_languages.clone(),
            enabled: true,
            items: menu
                .others
                .iter()
                .map(|(code, name)| item(code, name, true))
                .collect(),
        });
    }
    MenuEntry::Submenu {
        id: "language_submenu".into(),
        label: format!("{} ({})", strings.language, active_label),
        enabled: true,
        items,
    }
}

#[cfg(test)]
mod tests {
    use super::{build_menu, MenuEntry};
    use crate::notices::NoticeCode;
    use crate::tray::tests::inputs;
    use crate::tray::LanguageMenu;

    fn ids(menu: &[MenuEntry]) -> Vec<&str> {
        menu.iter().map(|e| e.id().unwrap_or("-")).collect()
    }

    #[test]
    fn idle_layout() {
        let (menu, tooltip) = build_menu(&inputs(false), false);
        assert_eq!(
            ids(&menu),
            [
                "version",
                "-",
                "copy_last_transcript",
                "-",
                "model_submenu",
                "unload_model",
                "-",
                "settings",
                "check_updates",
                "-",
                "quit"
            ]
        );
        assert!(tooltip.starts_with("Handy v"));
        let MenuEntry::Submenu { label, items, .. } = &menu[4] else {
            panic!("model submenu");
        };
        assert_eq!(label, "Small");
        assert_eq!(
            items[0],
            MenuEntry::Check {
                id: "model_select:small".into(),
                label: "Small".into(),
                enabled: true,
                checked: true
            }
        );
    }

    #[test]
    fn busy_layout_has_cancel() {
        let (menu, _) = build_menu(&inputs(true), false);
        assert_eq!(
            ids(&menu),
            [
                "version",
                "-",
                "cancel",
                "-",
                "copy_last_transcript",
                "-",
                "settings",
                "check_updates",
                "-",
                "quit"
            ]
        );
    }

    #[test]
    fn language_submenu_sits_below_the_model() {
        let mut input = inputs(false);
        input.language = Some(LanguageMenu {
            active: "auto".into(),
            auto_enabled: true,
            main: vec![("en".into(), "English".into())],
            others: vec![("de".into(), "German".into())],
        });
        let (menu, _) = build_menu(&input, false);
        assert_eq!(
            ids(&menu)[4..7],
            ["model_submenu", "language_submenu", "unload_model"]
        );
        let MenuEntry::Submenu { items, .. } = &menu[5] else {
            panic!("language submenu");
        };
        assert_eq!(
            ids(items),
            [
                "language_select:auto",
                "-",
                "language_select:en",
                "-",
                "language_others"
            ]
        );
    }

    #[test]
    fn forced_off_updates_drop_the_item() {
        let (menu, _) = build_menu(&inputs(false), true);
        assert!(!ids(&menu).contains(&"check_updates"));
    }

    #[test]
    fn warnings_go_below_the_version() {
        let mut input = inputs(false);
        input.secure_input = true;
        input.notice = Some(NoticeCode::TranscriptionFailed);
        let (menu, tooltip) = build_menu(&input, false);
        assert_eq!(
            ids(&menu)[..6],
            [
                "version",
                "-",
                "secure_input_warning",
                "notice",
                "-",
                "copy_last_transcript"
            ]
        );
        assert!(tooltip.contains(" — "));
    }
}
