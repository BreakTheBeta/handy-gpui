//! Global-shortcut implementation ("tauri" in settings, kept for
//! compatibility) over the `global-hotkey` crate, which is what
//! tauri-plugin-global-shortcut wrapped.
//!
//! `GlobalHotKeyManager` must live on the main thread (Carbon on macOS), so
//! it is kept in a thread-local there; calls from other threads hop over with
//! `AppHandle::dispatch` and wait for the result.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use crate::runtime::AppHandle;
use global_hotkey::hotkey::HotKey as Shortcut;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use log::{debug, error, warn};

use crate::settings::{self, ShortcutBinding};

use super::handler::handle_shortcut_event;

thread_local! {
    static MANAGER: RefCell<Option<GlobalHotKeyManager>> = const { RefCell::new(None) };
}

/// hotkey id -> (binding id, shortcut string)
fn bindings() -> &'static Mutex<HashMap<u32, (String, String)>> {
    static B: OnceLock<Mutex<HashMap<u32, (String, String)>>> = OnceLock::new();
    B.get_or_init(Default::default)
}

fn is_main_thread() -> bool {
    std::thread::current().name() == Some("main")
}

/// Run `f` with the main-thread manager, creating it (and the event handler)
/// on first use.
fn with_manager<R: Send + 'static>(
    app: &AppHandle,
    f: impl FnOnce(&GlobalHotKeyManager) -> R + Send + 'static,
) -> Result<R, String> {
    let app_for_handler = app.clone();
    let run = move || -> Result<R, String> {
        MANAGER.with(|cell| {
            let mut slot = cell.borrow_mut();
            if slot.is_none() {
                let manager = GlobalHotKeyManager::new().map_err(|e| e.to_string())?;
                GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
                    let entry = bindings().lock().unwrap().get(&event.id).cloned();
                    if let Some((binding_id, shortcut_string)) = entry {
                        let is_pressed = event.state == HotKeyState::Pressed;
                        debug!(
                            "tauri global-shortcut event: binding={}, shortcut={}, state={:?}",
                            binding_id, shortcut_string, event.state
                        );
                        handle_shortcut_event(
                            &app_for_handler,
                            &binding_id,
                            &shortcut_string,
                            is_pressed,
                        );
                    }
                }));
                *slot = Some(manager);
            }
            Ok(f(slot.as_ref().unwrap()))
        })
    };
    if is_main_thread() {
        return run();
    }
    let (tx, rx) = std::sync::mpsc::channel();
    app.dispatch(move |_| {
        let _ = tx.send(run());
    });
    rx.recv()
        .map_err(|_| "main thread did not answer".to_string())?
}

/// Initialize shortcuts using Tauri's global-shortcut plugin
pub fn init_shortcuts(app: &AppHandle) {
    let default_bindings = settings::get_default_settings().bindings;
    let user_settings = settings::load_or_create_app_settings(app);

    // Register all default shortcuts, applying user customizations
    for (id, default_binding) in default_bindings {
        if id == "cancel" {
            continue; // Skip cancel shortcut, it will be registered dynamically
        }
        // Skip post-processing shortcut when the feature is disabled
        if id == "transcribe_with_post_process" && !user_settings.post_process_enabled {
            continue;
        }
        let binding = user_settings
            .bindings
            .get(&id)
            .cloned()
            .unwrap_or(default_binding);

        if let Err(e) = register_shortcut(app, binding) {
            error!("Failed to register shortcut {} during init: {}", id, e);
        }
    }
}

/// Validate a shortcut string for the Tauri global-shortcut implementation.
/// Tauri requires at least one non-modifier key and doesn't support the fn key.
pub fn validate_shortcut(raw: &str) -> Result<(), String> {
    if raw.trim().is_empty() {
        return Err("Shortcut cannot be empty".into());
    }

    let modifiers = [
        "ctrl", "control", "shift", "alt", "option", "meta", "command", "cmd", "super", "win",
        "windows",
    ];

    // Check for fn key which Tauri doesn't support
    let parts: Vec<String> = raw.split('+').map(|p| p.trim().to_lowercase()).collect();
    for part in &parts {
        if part == "fn" || part == "function" {
            return Err("The 'fn' key is not supported by Tauri global shortcuts".into());
        }
    }

    // Check for at least one non-modifier key
    let has_non_modifier = parts.iter().any(|part| !modifiers.contains(&part.as_str()));

    if !has_non_modifier {
        return Err("Tauri shortcuts must include a main key (letter, number, F-key, etc.) in addition to modifiers".into());
    }

    // The name check above passes side-specific modifiers such as
    // `option_left`, which the handy-keys recorder saves but the accelerator
    // parser rejects. Parse here so a binding carried over from handy-keys is
    // reset to the default instead of failing to register.
    raw.parse::<Shortcut>()
        .map(|_| ())
        .map_err(|e| format!("Failed to parse shortcut '{}': {}", raw, e))
}

/// Register a global shortcut.
pub fn register_shortcut(app: &AppHandle, binding: ShortcutBinding) -> Result<(), String> {
    if let Err(e) = validate_shortcut(&binding.current_binding) {
        warn!(
            "register_tauri_shortcut validation error for binding '{}': {}",
            binding.current_binding, e
        );
        return Err(e);
    }

    let shortcut = binding.current_binding.parse::<Shortcut>().map_err(|e| {
        let msg = format!(
            "Failed to parse shortcut '{}': {}",
            binding.current_binding, e
        );
        error!("register_tauri_shortcut parse error: {}", msg);
        msg
    })?;

    if bindings().lock().unwrap().contains_key(&shortcut.id()) {
        let msg = format!("Shortcut '{}' is already in use", binding.current_binding);
        warn!("register_tauri_shortcut duplicate error: {}", msg);
        return Err(msg);
    }

    let current = binding.current_binding.clone();
    with_manager(app, move |m| {
        m.register(shortcut).map_err(|e| e.to_string())
    })?
    .map_err(|e| {
        let msg = format!("Couldn't register shortcut '{}': {}", current, e);
        error!("register_tauri_shortcut registration error: {}", msg);
        msg
    })?;
    bindings()
        .lock()
        .unwrap()
        .insert(shortcut.id(), (binding.id.clone(), shortcut.into_string()));
    Ok(())
}

/// Unregister a global shortcut.
pub fn unregister_shortcut(app: &AppHandle, binding: ShortcutBinding) -> Result<(), String> {
    let shortcut = binding.current_binding.parse::<Shortcut>().map_err(|e| {
        let msg = format!(
            "Failed to parse shortcut '{}' for unregistration: {}",
            binding.current_binding, e
        );
        error!("unregister_tauri_shortcut parse error: {}", msg);
        msg
    })?;
    bindings().lock().unwrap().remove(&shortcut.id());
    let current = binding.current_binding.clone();
    with_manager(app, move |m| {
        m.unregister(shortcut).map_err(|e| e.to_string())
    })?
    .map_err(|e| {
        let msg = format!("Failed to unregister shortcut '{}': {}", current, e);
        error!("unregister_tauri_shortcut error: {}", msg);
        msg
    })
}

#[cfg(test)]
mod tests {
    use super::validate_shortcut;

    #[test]
    fn rejects_side_specific_modifiers_the_parser_cannot_register() {
        for raw in ["option_left+space", "ctrl_right+space"] {
            assert!(validate_shortcut(raw).is_err(), "{raw} should be rejected");
        }
    }

    #[test]
    fn accepts_the_default_shortcuts() {
        for raw in [
            "option+space",
            "option+shift+space",
            "ctrl+space",
            "ctrl+shift+space",
            "ctrl+alt+space",
            "ctrl+alt+shift+space",
            "alt+space",
            "escape",
        ] {
            assert_eq!(validate_shortcut(raw), Ok(()), "{raw} should be accepted");
        }
    }
}
