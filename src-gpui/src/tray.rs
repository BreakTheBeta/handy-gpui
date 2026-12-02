//! System tray icon and menu.
//!
//! The tray is driven by a single *desired state* snapshot ([`TrayDesired`])
//! that callers update through [`set_tray_state`], [`refresh_tray_icon`] and
//! [`update_tray_menu`]. Every such call just records intent and schedules a
//! single applier on the tray thread, which diffs the desired snapshot against
//! what is currently displayed and touches the native tray only for the parts
//! that actually changed. Requests that arrive while an apply is pending are
//! coalesced into it, so bursts of state changes never queue up native work.
//!
//! Why: native tray updates are the lever we control for the macOS tray
//! disappearance bug (tauri-apps/tauri#12060, Handy #1948). Rebuilding the
//! full menu several times per recording cycle from several threads could
//! interleave and leave a stale menu behind.
//!
//! The native side lives in [`native`]:
//! * macOS: `tray-icon` (NSStatusItem + `muda` menu) on the GPUI main thread.
//!   The applier runs through [`AppHandle::dispatch`].
//! * Linux: `ksni` (StatusNotifierItem over D-Bus, no GTK loop). The applier
//!   runs on a dedicated tray thread, because ksni's blocking handle must not
//!   be driven from inside a tokio runtime and shouldn't stall the UI thread.
//!
//! The menu is described once, platform-neutrally, by [`build_menu`] (a list
//! of [`MenuEntry`]), and each backend renders that list. Menu clicks from
//! either backend arrive at [`handle_menu_event`].
//!
//! Exception: [`set_tray_visibility`] and [`recreate_tray_icon`] call the
//! native tray directly (on the same tray thread, so they serialize with the
//! applier). Visibility never participates in the icon/menu diff. Re-showing
//! a hidden tray relies on the backend recreating it from the last applied
//! icon/menu/tooltip, so those must only ever be set through the applier.

mod menu;
#[cfg_attr(target_os = "macos", path = "tray/macos.rs")]
#[cfg_attr(target_os = "linux", path = "tray/linux.rs")]
#[cfg_attr(
    not(any(target_os = "macos", target_os = "linux")),
    path = "tray/unsupported.rs"
)]
mod native;

use crate::managers::history::{HistoryEntry, HistoryManager};
use crate::managers::model::{ModelInfo, ModelManager};
use crate::managers::transcription::TranscriptionManager;
use crate::notices::{self, NoticeCode};
use crate::runtime::clipboard::ClipboardExt;
use crate::runtime::image::Image;
use crate::runtime::{AppHandle, BaseDirectory, Emitter};
use crate::settings;
use log::{debug, error, info, trace, warn};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use menu::build_menu;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayIconState {
    Idle,
    Recording,
    Transcribing,
}

impl TrayIconState {
    /// Recording and Transcribing share the same menu ("Cancel" instead of the
    /// model submenu), so only the idle/busy distinction matters for the menu.
    fn is_busy(self) -> bool {
        self != TrayIconState::Idle
    }
}

/// Everything the tray *menu* (and tooltip) depends on. When two snapshots
/// compare equal the menu is not rebuilt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MenuInputs {
    pub busy: bool,
    /// A background transcription holds the model, so it can't be switched
    /// or unloaded.
    pub models_locked: bool,
    /// macOS Secure Input is blocking keyboard shortcuts.
    pub secure_input: bool,
    /// The notice to show as a menu line.
    pub notice: Option<NoticeCode>,
    pub model_loaded: bool,
    pub selected_model: String,
    /// `(id, name)` of downloaded models, sorted by name.
    pub downloaded_models: Vec<(String, String)>,
    pub locale: String,
    pub update_checks_enabled: bool,
    /// The language submenu, when the selected model has languages to pick.
    pub language: Option<LanguageMenu>,
}

/// What the language submenu shows: `(code, name)` entries, with codes as
/// language identities, the spelling `selected_language` is saved in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LanguageMenu {
    /// The checked entry: `auto` or a code.
    pub active: String,
    /// Auto works for this model and these languages. When it doesn't, or
    /// needs the detector download, it's shown greyed out, as in settings.
    pub auto_enabled: bool,
    /// The person's spoken languages the model hears, in their order, plus
    /// the active language when it isn't one of them.
    pub main: Vec<(String, String)>,
    /// The model's other languages, by name, in an "Other Languages" submenu.
    pub others: Vec<(String, String)>,
}

/// Complete description of what the tray should look like.
#[derive(Clone, Debug, PartialEq, Eq)]
struct TrayDesired {
    icon_path: &'static str,
    menu: MenuInputs,
}

struct TrayInner {
    /// Intent set by [`set_tray_state`].
    icon_state: TrayIconState,
    /// Latest computed snapshot, waiting to be (or just) applied.
    desired: Option<TrayDesired>,
    /// Icon the native tray currently shows. Only updated when setting it
    /// succeeds, so a failed update is retried on the next sync.
    applied_icon: Option<&'static str>,
    /// Inputs the native menu was last successfully built from. The tooltip
    /// is derived from the same inputs and set alongside the menu.
    applied_menu: Option<MenuInputs>,
    /// An apply is scheduled on the tray thread.
    pending: bool,
    /// Decoded icons (RGBA) by resource path so the tray thread never touches
    /// disk.
    icons: HashMap<&'static str, Image<'static>>,
    /// Handed out to each sync request in trigger order, so a slow request
    /// can't overwrite the snapshot of one that was triggered after it.
    next_seq: u64,
    /// Sequence number of the request that produced `desired`.
    desired_seq: u64,
}

/// Managed state owning the tray's desired/applied snapshots.
pub struct TrayState(Mutex<TrayInner>);

impl TrayState {
    pub fn new() -> Self {
        Self(Mutex::new(TrayInner {
            icon_state: TrayIconState::Idle,
            desired: None,
            applied_icon: None,
            applied_menu: None,
            pending: false,
            icons: HashMap::new(),
            next_seq: 0,
            desired_seq: 0,
        }))
    }

    fn lock(&self) -> MutexGuard<'_, TrayInner> {
        self.0.lock().unwrap_or_else(|poisoned| {
            warn!("Tray state mutex was poisoned, recovering");
            poisoned.into_inner()
        })
    }
}

impl Default for TrayState {
    fn default() -> Self {
        Self::new()
    }
}

/// The native tray exists (set by [`init`]). Before that, sync requests only
/// record intent.
static TRAY_BUILT: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug, PartialEq)]
pub enum AppTheme {
    Dark,
    Light,
    Colored, // Pink/colored theme for Linux
}

/// System appearance cached from the main thread: 0 = dark, 1 = light.
/// Other threads can't ask GPUI, so the main thread keeps this current
/// (see `native::watch_appearance`).
static SYSTEM_APPEARANCE: AtomicU8 = AtomicU8::new(0);

/// Record the system appearance. Returns true when it changed.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn set_system_appearance(light: bool) -> bool {
    SYSTEM_APPEARANCE.swap(u8::from(light), Ordering::Relaxed) != u8::from(light)
}

/// Gets the current app theme, with Linux defaulting to Colored theme.
pub fn get_current_theme(_app: &AppHandle) -> AppTheme {
    if cfg!(target_os = "linux") {
        // On Linux, always use the colored theme
        AppTheme::Colored
    } else if SYSTEM_APPEARANCE.load(Ordering::Relaxed) == 1 {
        AppTheme::Light
    } else {
        AppTheme::Dark
    }
}

/// Gets the appropriate icon path for the given theme and state.
///
/// `badge` marks the idle icon while something needs attention (a notice, or
/// macOS Secure Input). Busy states keep their normal icons. The menu line says
/// what's wrong, so the badge doesn't vary by level.
pub fn get_icon_path(theme: AppTheme, state: TrayIconState, badge: bool) -> &'static str {
    if badge && state == TrayIconState::Idle {
        return match theme {
            AppTheme::Dark => "resources/tray_idle_warning.png",
            AppTheme::Light => "resources/tray_idle_warning_dark.png",
            AppTheme::Colored => "resources/handy_warning.png",
        };
    }
    match (theme, state) {
        // Dark theme uses light icons
        (AppTheme::Dark, TrayIconState::Idle) => "resources/tray_idle.png",
        (AppTheme::Dark, TrayIconState::Recording) => "resources/tray_recording.png",
        (AppTheme::Dark, TrayIconState::Transcribing) => "resources/tray_transcribing.png",
        // Light theme uses dark icons
        (AppTheme::Light, TrayIconState::Idle) => "resources/tray_idle_dark.png",
        (AppTheme::Light, TrayIconState::Recording) => "resources/tray_recording_dark.png",
        (AppTheme::Light, TrayIconState::Transcribing) => "resources/tray_transcribing_dark.png",
        // Colored theme uses pink icons (for Linux)
        (AppTheme::Colored, TrayIconState::Idle) => "resources/handy.png",
        (AppTheme::Colored, TrayIconState::Recording) => "resources/recording.png",
        (AppTheme::Colored, TrayIconState::Transcribing) => "resources/transcribing.png",
    }
}

/// Whether the tray should be shown: the `show_tray_icon` setting and no
/// `--no-tray` flag.
fn tray_wanted(app: &AppHandle) -> bool {
    let no_tray = app
        .try_state::<crate::cli::CliArgs>()
        .map(|args| args.no_tray)
        .unwrap_or(false);
    !no_tray && settings::get_settings(app).show_tray_icon
}

/// Build the native tray and start routing its menu events. Called once on
/// the main thread during startup, after `TrayState` is managed.
///
/// The tray is created hidden when the `show_tray_icon` setting is off or
/// `--no-tray` was passed, so it never flashes; [`set_tray_visibility`] shows
/// it later if the setting is turned on.
pub fn init(app: &AppHandle) {
    if TRAY_BUILT.load(Ordering::SeqCst) {
        return;
    }
    let visible = tray_wanted(app);

    let initial_path = get_icon_path(get_current_theme(app), TrayIconState::Idle, false);
    let initial_icon = match load_tray_icon(
        app.path()
            .resolve(initial_path, BaseDirectory::Resource)
            .map_err(|e| e.to_string()),
    ) {
        Ok(image) => {
            if let Some(state) = app.try_state::<TrayState>() {
                let mut inner = state.lock();
                inner.icons.insert(initial_path, image.clone());
                inner.applied_icon = Some(initial_path);
            }
            Some(image)
        }
        Err(err) => {
            error!("Failed to load tray icon '{initial_path}': {err}");
            None
        }
    };

    match native::create(app, initial_icon, &tray_tooltip(), visible) {
        Ok(()) => {
            TRAY_BUILT.store(true, Ordering::SeqCst);
            info!("Tray created (visible: {visible})");
        }
        Err(err) => {
            error!("Failed to create tray icon: {err}");
            if let Some(state) = app.try_state::<TrayState>() {
                state.lock().applied_icon = None;
            }
        }
    }
}

/// Sets the recording state shown by the tray (icon + Cancel/model menu).
pub fn set_tray_state(app: &AppHandle, state: TrayIconState) {
    sync_tray_with(app, |inner| inner.icon_state = state);
}

/// Whether a dictation is recording, transcribing or delivering. Every start,
/// finish and cancel sets the tray state, so it's the record of that.
pub fn dictation_in_progress(app: &AppHandle) -> bool {
    app.try_state::<TrayState>()
        .is_some_and(|state| state.lock().icon_state.is_busy())
}

/// Re-syncs the tray after something other than the recording state changed
/// (theme, Secure Input warning, notices). The recording state itself is
/// preserved.
pub fn refresh_tray_icon(app: &AppHandle) {
    sync_tray(app);
}

/// Re-syncs the tray after something the menu depends on changed (model
/// list/selection/loaded state, language, settings).
pub fn update_tray_menu(app: &AppHandle) {
    sync_tray(app);
}

/// Rebuild the menu even if nothing it shows changed: clicking a check item
/// toggles it natively, so re-picking the active one would leave it unchecked.
pub fn rebuild_tray_menu(app: &AppHandle) {
    sync_tray_with(app, |inner| inner.applied_menu = None);
}

/// Records the current desired tray state and schedules one apply on the tray
/// thread (or lets an already-pending apply pick it up). Never blocks on the
/// main thread.
///
/// The snapshot (settings, model list, loaded state) is computed on the
/// *calling* thread on purpose: the applier must not take manager locks that
/// a worker may hold across slow work (see #1716).
pub fn sync_tray(app: &AppHandle) {
    sync_tray_with(app, |_| {});
}

fn sync_tray_with(app: &AppHandle, update: impl FnOnce(&mut TrayInner)) {
    let Some(state) = app.try_state::<TrayState>() else {
        return;
    };

    // Record intent and claim a sequence number in one critical section, so
    // sequence order == the order in which state changes were requested.
    let (seq, icon_state) = {
        let mut inner = state.lock();
        update(&mut inner);
        inner.next_seq += 1;
        (inner.next_seq, inner.icon_state)
    };

    // Tray not built yet (early secure-input monitor callbacks). The intent
    // is kept and picked up by the first sync after the tray exists.
    if !TRAY_BUILT.load(Ordering::SeqCst) {
        return;
    }

    let desired = compute_desired(app, icon_state);

    // Decode the icon off the tray thread, once per path, outside the lock.
    let needs_icon = !state.lock().icons.contains_key(desired.icon_path);
    let loaded_icon = if needs_icon {
        match load_tray_icon(
            app.path()
                .resolve(desired.icon_path, BaseDirectory::Resource)
                .map_err(|e| e.to_string()),
        ) {
            Ok(image) => Some(image),
            Err(err) => {
                error!("Failed to load tray icon '{}': {err}", desired.icon_path);
                None
            }
        }
    } else {
        None
    };

    let schedule = {
        let mut inner = state.lock();
        if let Some(image) = loaded_icon {
            inner.icons.insert(desired.icon_path, image);
        }
        if seq < inner.desired_seq {
            // A request triggered after this one already stored its snapshot
            // (and scheduled an apply). Ours is stale; drop it.
            trace!(
                "tray sync: request {seq} superseded by {}",
                inner.desired_seq
            );
            return;
        }
        inner.desired = Some(desired);
        inner.desired_seq = seq;
        // If an apply is already pending it will read the snapshot we just
        // stored; otherwise schedule one.
        !std::mem::replace(&mut inner.pending, true)
    };

    if schedule {
        native::post(app, apply_pending);
    } else {
        trace!("tray sync: apply already pending");
    }
}

fn compute_desired(app: &AppHandle, icon_state: TrayIconState) -> TrayDesired {
    let settings = settings::get_settings(app);
    let theme = get_current_theme(app);
    let secure_input = crate::secure_input::tray_warning_active(app);
    let notice = notices::tray_headline(app);
    let badge = secure_input || notice.is_some();
    let tm = app.state::<Arc<TranscriptionManager>>();
    let model_loaded = tm.is_model_loaded();
    let models_locked = tm.job_active();

    let model_manager = app.state::<Arc<ModelManager>>();
    let mut downloaded_models: Vec<(String, String)> = model_manager
        .get_available_models()
        .into_iter()
        .filter(|m| m.is_downloaded)
        .map(|m| (m.id, m.name))
        .collect();
    downloaded_models.sort_by(|a, b| a.1.cmp(&b.1));
    // The busy menu has no language submenu, so skip the detector lookup (a
    // disk probe) on the dictation path. Going idle rebuilds it fresh.
    let language = if icon_state.is_busy() {
        None
    } else {
        model_manager
            .get_model_info(&settings.selected_model)
            .and_then(|model| {
                language_menu(
                    &settings,
                    &model,
                    model_manager.language_detector_path().is_some(),
                )
            })
    };

    TrayDesired {
        icon_path: get_icon_path(theme, icon_state, badge),
        menu: MenuInputs {
            busy: icon_state.is_busy(),
            models_locked,
            secure_input,
            notice: notice.map(|notice| notice.code),
            model_loaded,
            selected_model: settings.selected_model,
            downloaded_models,
            locale: settings.app_language,
            update_checks_enabled: settings.update_checks_enabled,
            language,
        },
    }
}

/// The language submenu for `model`, mirroring the settings window's picker:
/// what's checked is what transcription will use. `None` when there's
/// nothing to choose between.
fn language_menu(
    settings: &settings::AppSettings,
    model: &ModelInfo,
    detector_ready: bool,
) -> Option<LanguageMenu> {
    use crate::catalog::language_identity;
    use crate::language_detection::LanguageStatus;

    if !model.supports_language_selection {
        return None;
    }

    let (active, auto_enabled) =
        match crate::language_detection::status_for(settings, Some(model), detector_ready) {
            LanguageStatus::Auto => ("auto".to_string(), true),
            LanguageStatus::Selected { language } => (language_identity(&language), true),
            LanguageStatus::DetectorMissing { fallback: language }
            | LanguageStatus::AutoUnavailable { language, .. } => {
                (language_identity(&language), false)
            }
        };

    let mut codes: Vec<String> = Vec::new();
    for code in model
        .supported_languages
        .iter()
        .map(|c| language_identity(c))
    {
        if !codes.contains(&code) {
            codes.push(code);
        }
    }

    let mut main: Vec<String> = Vec::new();
    let spoken = settings
        .spoken_languages
        .iter()
        .map(|c| language_identity(c));
    for code in spoken.chain((active != "auto").then(|| active.clone())) {
        if codes.contains(&code) && !main.contains(&code) {
            main.push(code);
        }
    }

    let named = |code: &String| (code.clone(), crate::languages::language_name(code));
    let mut others: Vec<(String, String)> = codes
        .iter()
        .filter(|code| !main.contains(code))
        .map(named)
        .collect();
    others.sort_by(|a, b| a.1.cmp(&b.1));

    if usize::from(auto_enabled) + main.len() + others.len() < 2 {
        return None;
    }
    Some(LanguageMenu {
        active,
        auto_enabled,
        main: main.iter().map(named).collect(),
        others,
    })
}

/// The single writer to the native tray. Runs on the tray thread (the GPUI
/// main thread on macOS, the ksni tray thread on Linux).
fn apply_pending(app: &AppHandle) {
    let Some(state) = app.try_state::<TrayState>() else {
        return;
    };

    let started = Instant::now();
    let (desired, icon, icon_changed, menu_changed) = {
        let mut inner = state.lock();
        inner.pending = false;
        let Some(desired) = inner.desired.clone() else {
            return;
        };
        let icon_changed = inner.applied_icon != Some(desired.icon_path);
        let menu_changed = inner.applied_menu.as_ref() != Some(&desired.menu);
        if !icon_changed && !menu_changed {
            trace!("tray apply: nothing changed");
            return;
        }
        let icon = inner.icons.get(desired.icon_path).cloned();
        (desired, icon, icon_changed, menu_changed)
    };

    // Each part is recorded as applied only if its native call succeeded, so a
    // transient failure is retried on the next sync instead of being
    // remembered as displayed.
    let mut icon_ok = false;
    if icon_changed {
        match icon {
            Some(image) => match native::set_icon(&image) {
                Ok(()) => icon_ok = true,
                Err(err) => error!("Failed to update tray icon '{}': {err}", desired.icon_path),
            },
            None => error!("Tray icon '{}' is not loaded", desired.icon_path),
        }
    }

    let mut menu_ok = false;
    if menu_changed {
        let (entries, tooltip) =
            build_menu(&desired.menu, settings::update_checks_forced_disabled());
        match native::set_menu(&entries, &tooltip) {
            Ok(()) => menu_ok = true,
            Err(err) => error!("Failed to set tray menu: {err}"),
        }
    }

    {
        let mut inner = state.lock();
        if icon_ok {
            inner.applied_icon = Some(desired.icon_path);
        }
        if menu_ok {
            inner.applied_menu = Some(desired.menu.clone());
        }
    }

    debug!(
        "tray apply: icon={} menu={} busy={} took={:?}",
        if icon_changed {
            desired.icon_path
        } else {
            "unchanged"
        },
        if menu_changed { "rebuilt" } else { "unchanged" },
        desired.menu.busy,
        started.elapsed()
    );
}

fn load_tray_icon(resolved_icon_path: Result<PathBuf, String>) -> Result<Image<'static>, String> {
    let resolved_icon_path = resolved_icon_path?;
    Image::from_path(&resolved_icon_path)
}

pub fn tray_tooltip() -> String {
    version_label()
}

pub(crate) fn version_label() -> String {
    if cfg!(debug_assertions) {
        format!("Handy v{} (Dev)", env!("CARGO_PKG_VERSION"))
    } else {
        format!("Handy v{}", env!("CARGO_PKG_VERSION"))
    }
}

/// Handles a click on a tray menu item, by its id. Called by the native
/// backends from their event thread; the work runs on a short-lived thread so
/// neither the UI thread nor the D-Bus service is blocked by settings writes,
/// DB reads or model switches.
pub(crate) fn handle_menu_event(id: String) {
    let app = AppHandle::global().clone();
    let spawned = std::thread::Builder::new()
        .name("tray-menu".into())
        .spawn(move || run_menu_action(&app, &id));
    if let Err(err) = spawned {
        error!("Failed to spawn tray menu handler: {err}");
    }
}

fn run_menu_action(app: &AppHandle, id: &str) {
    debug!("tray menu: {id}");
    match id {
        // The secure-input and notice lines open the window, where the full
        // warning banner / footer explains the situation.
        "settings" | "secure_input_warning" | "notice" => {
            crate::show_main_window(app);
        }
        "check_updates" => {
            let settings = settings::get_settings(app);
            if settings::update_checks_effectively_enabled(&settings) {
                crate::show_main_window(app);
                let _ = app.emit("check-for-updates", ());
            }
        }
        "copy_last_transcript" => {
            copy_last_transcript(app);
        }
        "unload_model" => {
            let transcription_manager = app.state::<Arc<TranscriptionManager>>();
            if !transcription_manager.is_model_loaded() {
                warn!("No model is currently loaded.");
                return;
            }
            if let Err(e) = transcription_manager.ensure_model_unlocked() {
                warn!("{}", e);
                return;
            }
            transcription_manager.request_unload();
            info!("Model unloaded via tray.");
        }
        "cancel" => {
            // Centralized cancellation that handles all operations
            crate::utils::cancel_current_operation(app);
        }
        "quit" => {
            app.exit(0);
        }
        id if id.starts_with("model_select:") => {
            let model_id = id.trim_start_matches("model_select:");
            let current_model = settings::get_settings(app).selected_model;
            if model_id == current_model {
                // Re-picking the active model toggled its check off natively.
                rebuild_tray_menu(app);
                return;
            }
            match crate::commands::models::switch_active_model(app, model_id) {
                Ok(()) => info!("Model switched to {} via tray.", model_id),
                Err(e) => error!("Failed to switch model via tray: {}", e),
            }
            update_tray_menu(app);
        }
        id if id.starts_with("language_select:") => {
            let language = id.trim_start_matches("language_select:").to_string();
            if let Err(e) =
                crate::shortcut::change_selected_language_setting(app.clone(), language.clone())
            {
                error!("Failed to switch language via tray: {}", e);
                return;
            }
            info!("Language switched to {} via tray.", language);
            rebuild_tray_menu(app);
        }
        _ => {}
    }
}

fn last_transcript_text(entry: &HistoryEntry) -> &str {
    entry
        .post_processed_text
        .as_deref()
        .unwrap_or(&entry.transcription_text)
}

/// Shows or hides the tray. Serialized with the applier on the tray thread.
pub fn set_tray_visibility(app: &AppHandle, visible: bool) {
    if !TRAY_BUILT.load(Ordering::SeqCst) {
        return;
    }
    native::post(app, move |_| match native::set_visible(visible) {
        Ok(()) => info!("Tray visibility set to: {}", visible),
        Err(e) => error!("Failed to set tray visibility: {}", e),
    });
}

/// Recovery for the macOS tray-disappearance bug (#1948, tauri-apps/tauri#12060):
/// the `NSStatusItem` can silently vanish with no error surfaced to the app.
/// Hiding and re-showing the tray recreates it with its current icon, menu and
/// tooltip. Called when the user "relaunches" Handy while it is already running
/// (app reopen for Spotlight/Finder/Dock, the single-instance callback for a
/// second process) — the natural "where did my icon go?" moment — so a
/// relaunch brings the icon back without a full quit. No-op elsewhere.
pub fn recreate_tray_icon(app: &AppHandle) {
    if !cfg!(target_os = "macos") || !TRAY_BUILT.load(Ordering::SeqCst) || !tray_wanted(app) {
        return;
    }
    info!("Recreating tray icon on relaunch");
    native::post(app, |_| {
        if let Err(e) = native::set_visible(false).and_then(|_| native::set_visible(true)) {
            error!("Failed to recreate tray icon: {}", e);
        }
    });
}

pub fn copy_last_transcript(app: &AppHandle) {
    let Some(history_manager) = app.try_state::<Arc<HistoryManager>>() else {
        return;
    };
    let entry = match history_manager.get_latest_completed_entry() {
        Ok(Some(entry)) => entry,
        Ok(None) => {
            warn!("No completed transcription history entries available for tray copy.");
            return;
        }
        Err(err) => {
            error!(
                "Failed to fetch last completed transcription entry: {}",
                err
            );
            return;
        }
    };

    let text = last_transcript_text(&entry);
    if text.trim().is_empty() {
        warn!("Last completed transcription is empty; skipping tray copy.");
        return;
    }

    if let Err(err) = app.clipboard().write_text(text) {
        error!("Failed to copy last transcript to clipboard: {}", err);
        return;
    }

    info!("Copied last transcript to clipboard via tray.");
}

#[cfg(test)]
mod tests {
    use super::{
        get_icon_path, language_menu, last_transcript_text, load_tray_icon, AppTheme, MenuInputs,
        TrayDesired, TrayIconState,
    };
    use crate::managers::history::HistoryEntry;
    use crate::managers::model::{ModelInfo, ModelSource};
    use crate::settings::{get_default_settings, AppSettings};

    fn codes(list: &str) -> Vec<String> {
        list.split_whitespace().map(String::from).collect()
    }

    fn model(languages: &str, detects: bool) -> ModelInfo {
        let supported_languages = codes(languages);
        ModelInfo {
            id: "test".to_string(),
            name: "Test".to_string(),
            description: String::new(),
            filename: String::new(),
            source: ModelSource::Url {
                url: String::new(),
                sha256: None,
            },
            size_mb: 0,
            is_downloaded: true,
            is_downloading: false,
            partial_size: 0,
            accuracy_score: 0.0,
            speed_score: 0.0,
            supports_translation: false,
            is_recommended: false,
            supports_language_selection: supported_languages.len() > 1,
            supported_languages,
            is_custom: false,
            supports_streaming: false,
            supports_language_detection: detects,
        }
    }

    fn settings(intent: &str, spoken: &str) -> AppSettings {
        let mut settings = get_default_settings();
        settings.selected_language = intent.to_string();
        settings.spoken_languages = codes(spoken);
        settings
    }

    fn entries(list: &[(String, String)]) -> Vec<&str> {
        list.iter().map(|(code, _)| code.as_str()).collect()
    }

    #[test]
    fn language_menu_leads_with_spoken_languages() {
        let menu = language_menu(
            &settings("auto", "fr en"),
            &model("en de fr ja", true),
            true,
        )
        .expect("menu");
        assert_eq!(menu.active, "auto");
        assert!(menu.auto_enabled);
        assert_eq!(entries(&menu.main), ["fr", "en"]);
        // Others by English name: German, Japanese.
        assert_eq!(entries(&menu.others), ["de", "ja"]);
    }

    #[test]
    fn language_menu_shows_the_active_language_outside_spoken_ones() {
        let menu =
            language_menu(&settings("ja", "en"), &model("en de ja", true), true).expect("menu");
        assert_eq!(menu.active, "ja");
        assert_eq!(entries(&menu.main), ["en", "ja"]);
        assert_eq!(entries(&menu.others), ["de"]);
    }

    #[test]
    fn language_menu_collapses_spellings() {
        let menu = language_menu(&settings("auto", "no"), &model("en-US nb no", true), true)
            .expect("menu");
        assert_eq!(entries(&menu.main), ["nb"]);
        assert_eq!(entries(&menu.others), ["en"]);
    }

    #[test]
    fn language_menu_checks_the_fallback_without_the_detector() {
        let menu = language_menu(&settings("auto", "en fr"), &model("en fr de", false), false)
            .expect("menu");
        assert_eq!(menu.active, "en");
        assert!(!menu.auto_enabled);
    }

    #[test]
    fn language_menu_hidden_without_a_choice() {
        assert_eq!(
            language_menu(&settings("auto", "en"), &model("en", false), true),
            None
        );
    }

    fn build_entry(transcription: &str, post_processed: Option<&str>) -> HistoryEntry {
        HistoryEntry {
            id: 1,
            file_name: "handy-1.wav".to_string(),
            timestamp: 0,
            saved: false,
            title: "Recording".to_string(),
            transcription_text: transcription.to_string(),
            post_processed_text: post_processed.map(|text| text.to_string()),
            post_process_prompt: None,
            post_process_requested: false,
            source_name: None,
            language: None,
            language_source: None,
        }
    }

    pub(super) fn inputs(busy: bool) -> MenuInputs {
        MenuInputs {
            busy,
            models_locked: false,
            secure_input: false,
            notice: None,
            model_loaded: true,
            selected_model: "small".to_string(),
            downloaded_models: vec![("small".to_string(), "Small".to_string())],
            locale: "en".to_string(),
            update_checks_enabled: true,
            language: None,
        }
    }

    #[test]
    fn uses_post_processed_text_when_available() {
        let entry = build_entry("raw", Some("processed"));
        assert_eq!(last_transcript_text(&entry), "processed");
    }

    #[test]
    fn falls_back_to_raw_transcription() {
        let entry = build_entry("raw", None);
        assert_eq!(last_transcript_text(&entry), "raw");
    }

    #[test]
    fn tray_icon_resolution_failure_is_returned_instead_of_panicking() {
        assert!(load_tray_icon(Err("unknown path".into())).is_err());
    }

    #[test]
    fn tray_icon_returns_err_when_file_does_not_exist() {
        let dir = tempfile::tempdir().expect("failed to create tempdir");
        let missing = dir.path().join("does_not_exist.png");
        assert!(load_tray_icon(Ok(missing)).is_err());
    }

    #[test]
    fn recording_and_transcribing_share_a_menu() {
        // The icon differs but the menu inputs are identical, so a
        // Recording -> Transcribing transition must not rebuild the menu.
        let recording = TrayDesired {
            icon_path: "resources/tray_recording.png",
            menu: inputs(TrayIconState::Recording.is_busy()),
        };
        let transcribing = TrayDesired {
            icon_path: "resources/tray_transcribing.png",
            menu: inputs(TrayIconState::Transcribing.is_busy()),
        };
        assert_ne!(recording.icon_path, transcribing.icon_path);
        assert_eq!(recording.menu, transcribing.menu);
    }

    #[test]
    fn the_badge_shows_at_idle_only_and_exists() {
        // Resources are shared with the Tauri tree.
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../src-tauri");
        for theme in [AppTheme::Dark, AppTheme::Light, AppTheme::Colored] {
            let badged = get_icon_path(theme.clone(), TrayIconState::Idle, true);
            assert_ne!(
                badged,
                get_icon_path(theme.clone(), TrayIconState::Idle, false)
            );
            assert!(root.join(badged).is_file(), "{badged} is missing");
            assert_eq!(
                get_icon_path(theme.clone(), TrayIconState::Recording, true),
                get_icon_path(theme, TrayIconState::Recording, false)
            );
        }
    }

    #[test]
    fn every_tray_icon_decodes() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../src-tauri");
        for theme in [AppTheme::Dark, AppTheme::Light, AppTheme::Colored] {
            for state in [
                TrayIconState::Idle,
                TrayIconState::Recording,
                TrayIconState::Transcribing,
            ] {
                for badge in [false, true] {
                    let path = get_icon_path(theme.clone(), state, badge);
                    let image = load_tray_icon(Ok(root.join(path))).expect(path);
                    assert!(image.width() > 0 && image.height() > 0);
                }
            }
        }
    }

    #[test]
    fn idle_and_busy_menus_differ() {
        assert_ne!(inputs(false), inputs(true));
    }
}
