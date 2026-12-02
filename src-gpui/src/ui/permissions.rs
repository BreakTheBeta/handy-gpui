//! Microphone and Accessibility permissions (React `usePermissions.ts`, which
//! used `tauri-plugin-macos-permissions`).
//!
//! * [`accessibility_granted`] / [`request_accessibility`]: macOS
//!   `AXIsProcessTrusted[WithOptions]`.
//! * [`microphone_granted`] / [`request_microphone`]: macOS
//!   `AVCaptureDevice authorizationStatusForMediaType:` /
//!   `requestAccessForMediaType:completionHandler:`.
//! * Linux (and anything else): nothing to ask for, everything is granted —
//!   the React hook treated every non-macOS, non-Windows platform the same.
//!
//! [`Permissions`] is the hook itself: the first check, requests, polling
//! until granted, and the "waiting" state with its recheck.

use std::time::{Duration, Instant};

use gpui::{App, AppContext as _, Context, Entity};

use crate::ui::i18n::t;

/// Which permission UI a platform gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionPlatform {
    Macos,
    Windows,
    Other,
}

pub fn platform() -> PermissionPlatform {
    if cfg!(target_os = "macos") {
        PermissionPlatform::Macos
    } else if cfg!(target_os = "windows") {
        PermissionPlatform::Windows
    } else {
        PermissionPlatform::Other
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::c_void;

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::Bool;
    use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};
    use objc2_foundation::{NSDictionary, NSNumber, NSString};

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> bool;
        fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
    }

    pub fn accessibility() -> bool {
        unsafe { AXIsProcessTrusted() }
    }

    /// Shows macOS's "would like to control this computer" prompt (or adds
    /// Handy to the Accessibility list) and returns the current answer.
    pub fn request_accessibility() -> bool {
        // kAXTrustedCheckOptionPrompt; NSDictionary is toll-free bridged to CFDictionary.
        let key = NSString::from_str("AXTrustedCheckOptionPrompt");
        let value = NSNumber::new_bool(true);
        let options: Retained<NSDictionary<NSString, NSNumber>> =
            NSDictionary::from_slices(&[&*key], &[&*value]);
        unsafe { AXIsProcessTrustedWithOptions(Retained::as_ptr(&options) as *const c_void) }
    }

    pub fn microphone() -> bool {
        let Some(audio) = (unsafe { AVMediaTypeAudio }) else {
            return false;
        };
        let status = unsafe { AVCaptureDevice::authorizationStatusForMediaType(audio) };
        status == AVAuthorizationStatus::Authorized
    }

    /// Prompts once; after a denial only System Settings can allow it.
    pub fn request_microphone() {
        let Some(audio) = (unsafe { AVMediaTypeAudio }) else {
            return;
        };
        let handler = RcBlock::new(|granted: Bool| {
            log::info!("Microphone permission answered: {}", granted.as_bool());
        });
        unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(audio, &handler) };
    }
}

/// Whether Handy may listen to the keyboard and type (macOS Accessibility).
pub fn accessibility_granted() -> bool {
    #[cfg(target_os = "macos")]
    return mac::accessibility();
    #[cfg(not(target_os = "macos"))]
    true
}

/// Whether Handy may use the microphone.
pub fn microphone_granted() -> bool {
    #[cfg(target_os = "macos")]
    return mac::microphone();
    #[cfg(target_os = "windows")]
    {
        let status = crate::commands::audio::get_windows_microphone_permission_status();
        return !status.supported || status.overall_access != "denied";
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    true
}

pub fn request_accessibility() {
    #[cfg(target_os = "macos")]
    let _ = mac::request_accessibility();
}

pub fn request_microphone() {
    #[cfg(target_os = "macos")]
    mac::request_microphone();
}

/// `[accessibility, microphone]`, as the React `readMac` returned them.
pub fn read() -> (bool, bool) {
    (accessibility_granted(), microphone_granted())
}

/// Whether a returning user must see the permissions screen first. Mirrors
/// App.tsx: only macOS (both) and Windows (microphone denied) are checked.
pub fn returning_user_needs_permissions() -> bool {
    match platform() {
        PermissionPlatform::Macos => {
            let (acc, mic) = read();
            !acc || !mic
        }
        PermissionPlatform::Windows => !microphone_granted(),
        PermissionPlatform::Other => false,
    }
}

/// Initialize input and global shortcuts. Done once permissions are in
/// (App.tsx after onboarding, `usePermissions` right after Accessibility).
/// Both backend calls are idempotent; runs off the main thread.
pub fn initialize_input(cx: &mut App) {
    crate::ui::spawn_backend(
        cx,
        |app| {
            let enigo = crate::commands::initialize_enigo(app.clone());
            let shortcuts = crate::commands::initialize_shortcuts(app.clone());
            (enigo, shortcuts)
        },
        |(enigo, shortcuts), _| {
            if let Err(e) = enigo {
                log::warn!("Failed to initialize Enigo: {e}");
            }
            if let Err(e) = shortcuts {
                log::warn!("Failed to initialize shortcuts: {e}");
            }
        },
    );
}

/// Just the global shortcuts (React Demo's `initializeShortcuts`).
pub fn initialize_shortcuts(cx: &mut App) {
    crate::ui::spawn_backend(
        cx,
        |app| crate::commands::initialize_shortcuts(app.clone()),
        |r, _| {
            if let Err(e) = r {
                log::warn!("Failed to initialize shortcuts: {e}");
            }
        },
    );
}

/* ---------------- the hook ---------------- */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionStatus {
    Checking,
    Needed,
    Waiting,
    Granted,
}

/// No answer seen this long after asking: offer the button again.
const WAITING_TIMEOUT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_secs(1);

/// React `usePermissions`: check, request, then poll until granted.
pub struct Permissions {
    pub platform: PermissionPlatform,
    pub microphone: PermissionStatus,
    pub accessibility: PermissionStatus,
    /// Something still needed allowing at the first check.
    pub needed: bool,
    /// Asked once already: asking again opens the OS settings instead.
    pub microphone_asked: bool,
    preview: bool,
    polling: bool,
    waiting_since: Option<Instant>,
    /// Handy's window was in front at the last poll.
    was_active: bool,
    /// Recheck a waiting microphone row 1s after its prompt if Handy kept focus.
    mic_prompt_check: Option<Instant>,
}

impl Permissions {
    pub fn new(preview: bool, cx: &mut Context<Self>) -> Self {
        let os = platform();
        let mut this = Self {
            platform: os,
            microphone: PermissionStatus::Checking,
            accessibility: PermissionStatus::Checking,
            needed: false,
            microphone_asked: false,
            preview,
            polling: false,
            waiting_since: None,
            was_active: true,
            mic_prompt_check: None,
        };
        if preview {
            this.accessibility = if os == PermissionPlatform::Macos {
                PermissionStatus::Needed
            } else {
                PermissionStatus::Granted
            };
            this.microphone = if os == PermissionPlatform::Other {
                PermissionStatus::Granted
            } else {
                PermissionStatus::Needed
            };
            this.needed = os != PermissionPlatform::Other;
            return this;
        }
        if os == PermissionPlatform::Other {
            this.accessibility = PermissionStatus::Granted;
            this.microphone = PermissionStatus::Granted;
            return this;
        }
        // The first check: decides whether the Permissions screen is in the flow.
        let entity = cx.entity();
        crate::ui::spawn_backend(
            cx,
            |_| read(),
            move |(acc, mic), cx| {
                if acc {
                    initialize_input(cx);
                }
                entity.update(cx, |p, cx| {
                    p.accessibility = if acc {
                        PermissionStatus::Granted
                    } else {
                        PermissionStatus::Needed
                    };
                    p.microphone = if mic {
                        PermissionStatus::Granted
                    } else {
                        PermissionStatus::Needed
                    };
                    if p.platform == PermissionPlatform::Windows {
                        p.accessibility = PermissionStatus::Granted;
                    }
                    p.needed = !p.all_granted();
                    cx.notify();
                });
            },
        );
        this
    }

    pub fn create(preview: bool, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self::new(preview, cx))
    }

    pub fn checked(&self) -> bool {
        self.microphone != PermissionStatus::Checking
            && self.accessibility != PermissionStatus::Checking
    }

    pub fn all_granted(&self) -> bool {
        match self.platform {
            PermissionPlatform::Macos => {
                self.accessibility == PermissionStatus::Granted
                    && self.microphone == PermissionStatus::Granted
            }
            PermissionPlatform::Windows => self.microphone == PermissionStatus::Granted,
            PermissionPlatform::Other => true,
        }
    }

    fn waiting(&self) -> bool {
        self.microphone == PermissionStatus::Waiting
            || self.accessibility == PermissionStatus::Waiting
    }

    pub fn request_accessibility(&mut self, cx: &mut Context<Self>) {
        if self.preview {
            return;
        }
        crate::ui::spawn_backend(cx, |_| request_accessibility(), |_, _| {});
        self.accessibility = PermissionStatus::Waiting;
        self.waiting_since = Some(Instant::now());
        self.start_polling(cx);
        cx.notify();
    }

    pub fn request_microphone(&mut self, cx: &mut Context<Self>) {
        if self.preview {
            return;
        }
        // macOS prompts once; after that, only System Settings can allow it.
        if self.platform == PermissionPlatform::Windows || self.microphone_asked {
            crate::ui::spawn_backend(
                cx,
                |_| crate::commands::audio::open_microphone_privacy_settings(),
                |r, cx| {
                    if let Err(e) = r {
                        log::error!("Failed to open microphone settings: {e}");
                        crate::ui::notices::notify(
                            cx,
                            t("onboarding.permissions.errors.requestFailed"),
                        );
                    }
                },
            );
        } else {
            // The prompt must come from the main thread's run loop on macOS.
            request_microphone();
            // A prompt takes focus from Handy; still in front a moment later
            // means there was none (denied before), so go back to asking.
            self.mic_prompt_check = Some(Instant::now() + Duration::from_secs(1));
        }
        self.microphone_asked = true;
        self.microphone = PermissionStatus::Waiting;
        self.waiting_since = Some(Instant::now());
        self.start_polling(cx);
        cx.notify();
    }

    fn start_polling(&mut self, cx: &mut Context<Self>) {
        if self.polling {
            return;
        }
        self.polling = true;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(POLL).await;
            let (acc, mic) = cx.background_spawn(async { read() }).await;
            let keep = this
                .update(cx, |p, cx| p.poll(acc, mic, cx))
                .unwrap_or(false);
            if !keep {
                break;
            }
        })
        .detach();
    }

    /// One poll: promote granted rows; recheck waiting ones when Handy comes
    /// back to the front or the wait times out. False stops polling.
    fn poll(&mut self, acc: bool, mic: bool, cx: &mut Context<Self>) -> bool {
        if acc && self.accessibility != PermissionStatus::Granted {
            self.accessibility = PermissionStatus::Granted;
            initialize_input(cx);
        }
        if mic {
            self.microphone = PermissionStatus::Granted;
        }
        let active = cx.active_window().is_some();
        let regained = active && !self.was_active;
        self.was_active = active;
        let timed_out = active
            && self
                .waiting_since
                .is_some_and(|since| since.elapsed() >= WAITING_TIMEOUT);
        let prompt_skipped = active && self.mic_prompt_check.is_some_and(|at| Instant::now() >= at);
        if prompt_skipped {
            self.mic_prompt_check = None;
        }
        if self.waiting() && (regained || timed_out || prompt_skipped) {
            if self.accessibility == PermissionStatus::Waiting && !acc {
                self.accessibility = PermissionStatus::Needed;
            }
            if self.microphone == PermissionStatus::Waiting && !mic {
                self.microphone = PermissionStatus::Needed;
            }
            self.waiting_since = None;
        }
        cx.notify();
        let done = match self.platform {
            PermissionPlatform::Macos => acc && mic,
            PermissionPlatform::Windows => mic,
            PermissionPlatform::Other => true,
        };
        if done {
            self.polling = false;
        }
        !done
    }
}
