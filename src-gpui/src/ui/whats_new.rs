//! "New in Handy vX" after an update (React `components/whats-new/*`). The
//! release notes are the same markdown files, embedded at build time:
//! `0.10.1.md` shows everywhere, `0.10.1.linux.md` only on Linux, after the
//! shared note.

use gpui::{div, prelude::*, px, App, Window};
use gpui_component::{text::TextView, WindowExt as _};

use crate::ui::i18n::t_with;
use crate::ui::state::AppState;

/// (file name, markdown) for every release note.
const NOTES: &[(&str, &str)] = &[
    ("0.9.0.md", include_str!("../../release-notes/0.9.0.md")),
    ("0.9.7.md", include_str!("../../release-notes/0.9.7.md")),
    ("0.10.0.md", include_str!("../../release-notes/0.10.0.md")),
    (
        "0.10.1.linux.md",
        include_str!("../../release-notes/0.10.1.linux.md"),
    ),
];

#[derive(Clone, Debug, PartialEq)]
pub struct ReleaseNote {
    pub version: String,
    pub markdown: String,
}

fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let mut parts = v.split(|c: char| !c.is_ascii_digit());
    let a = parts.next()?.parse().ok()?;
    let b = parts.next()?.parse().ok()?;
    let c = parts.next()?.parse().ok()?;
    Some((a, b, c))
}

fn platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    }
}

/// The notes this platform shows, by version.
fn notes_for_platform() -> Vec<ReleaseNote> {
    let mut versions: Vec<String> = Vec::new();
    for (file, _) in NOTES {
        let version = file.split(".md").next().unwrap_or("");
        let version = version
            .trim_end_matches(".linux")
            .trim_end_matches(".macos")
            .trim_end_matches(".windows")
            .to_string();
        if !versions.contains(&version) {
            versions.push(version);
        }
    }
    versions
        .into_iter()
        .filter_map(|version| {
            let shared = NOTES
                .iter()
                .find(|(f, _)| *f == format!("{version}.md"))
                .map(|n| n.1);
            let own = NOTES
                .iter()
                .find(|(f, _)| *f == format!("{version}.{}.md", platform()))
                .map(|n| n.1);
            let sections: Vec<&str> = [shared, own]
                .into_iter()
                .flatten()
                .filter(|s| !s.trim().is_empty())
                .collect();
            (!sections.is_empty()).then(|| ReleaseNote {
                version,
                markdown: sections.join("\n\n"),
            })
        })
        .collect()
}

/// The newest note at or before `current` and after `last_seen`.
pub fn find_release_note_to_show(current: &str, last_seen: &str) -> Option<ReleaseNote> {
    let cur = parse_version(current)?;
    let seen = parse_version(last_seen);
    notes_for_platform()
        .into_iter()
        .filter(|n| parse_version(&n.version).is_some_and(|v| v <= cur))
        .filter(|n| seen.is_none_or(|s| parse_version(&n.version).is_some_and(|v| v > s)))
        .max_by_key(|n| parse_version(&n.version))
}

/// React `WhatsNewGate`: open the dialog when there's a note to show. Call
/// from the main window's render; `shown` remembers what was opened.
pub fn gate(shown: &mut Option<String>, window: &mut Window, cx: &mut App) {
    let settings = AppState::settings(cx);
    if !settings.show_whats_new_on_update {
        return;
    }
    let Some(note) = find_release_note_to_show(
        env!("CARGO_PKG_VERSION"),
        &settings.whats_new_last_seen_version,
    ) else {
        return;
    };
    if shown.as_deref() == Some(note.version.as_str()) {
        return;
    }
    *shown = Some(note.version.clone());
    open_note(note, window, cx);
}

/// Show the newest bundled note regardless of what was seen (Debug preview).
pub fn preview_latest(window: &mut Window, cx: &mut App) {
    if let Some(note) = find_release_note_to_show(env!("CARGO_PKG_VERSION"), "") {
        open_note(note, window, cx);
    }
}

fn open_note(note: ReleaseNote, window: &mut Window, cx: &mut App) {
    let version = note.version.clone();
    let markdown = note.markdown.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let dismissed = version.clone();
        dialog
            .title(t_with("whatsNew.title", &[("version", &version)]))
            .w(px(560.))
            .child(
                div()
                    .id("whats-new-body")
                    .max_h(px(420.))
                    .overflow_y_scroll()
                    .child(TextView::markdown("whats-new-md", markdown.clone())),
            )
            .on_close(move |_, _, cx| {
                let v = dismissed.clone();
                AppState::apply(cx, move |app| {
                    crate::shortcut::change_whats_new_last_seen_version_setting(app.clone(), v)
                });
            })
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_newest_unseen_note() {
        let note = find_release_note_to_show("0.10.2", "0.9.7").unwrap();
        let newest = if cfg!(target_os = "linux") {
            "0.10.1"
        } else {
            "0.10.0"
        };
        assert_eq!(note.version, newest);
        assert!(find_release_note_to_show("0.9.0", "0.9.0").is_none());
    }
}
