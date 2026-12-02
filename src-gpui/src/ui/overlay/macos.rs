//! AppKit tweaks GPUI's `WindowKind::PopUp` doesn't cover, plus native
//! show/hide/move (GPUI has no API to hide or move a window).
//!
//! GPUI's PopUp already gives a non-activating `NSPanel` at
//! `NSPopUpMenuWindowLevel` that joins all Spaces and fullscreen Spaces. On top
//! of that the overlay needs to:
//! * never become key: GPUI's panel class says yes to `canBecomeKeyWindow`,
//!   so a click on the cancel button would steal keyboard focus from the app
//!   being dictated into (see [`refuse_key_status`]).
//! * have no shadow, and sit at status level like the Tauri panel.
//! * appear in Mission Control/Exposé never, and stay put (`Stationary`).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

use objc2::ffi::NSInteger;
use objc2::runtime::{AnyClass, AnyObject, Bool, Sel};
use objc2::{class, msg_send, sel};
use objc2_app_kit::{NSScreen, NSWindowCollectionBehavior};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use super::placement::{flip_y, Monitor, Rect};

/// `NSWindow*` of the overlay, kept as an address (the window is never closed
/// on macOS, so it outlives every use).
#[derive(Clone, Copy, Debug)]
pub struct NativeWindow(usize);

impl NativeWindow {
    fn ptr(self) -> *mut AnyObject {
        self.0 as *mut AnyObject
    }
}

/// The overlay's `NSWindow*`, which must never become key or main.
static OVERLAY_WINDOW: AtomicUsize = AtomicUsize::new(0);
/// GPUI's original `canBecomeKeyWindow` / `canBecomeMainWindow` IMPs.
static ORIGINAL_IMPS: OnceLock<(usize, usize)> = OnceLock::new();

type BoolImp = unsafe extern "C-unwind" fn(&AnyObject, Sel) -> Bool;

fn call_original(this: &AnyObject, sel: Sel, imp: usize) -> Bool {
    if imp == 0 {
        return Bool::YES;
    }
    // SAFETY: `imp` is the IMP we replaced, with this exact signature.
    unsafe { std::mem::transmute::<usize, BoolImp>(imp)(this, sel) }
}

extern "C-unwind" fn can_become_key(this: &AnyObject, sel: Sel) -> Bool {
    if this as *const AnyObject as usize == OVERLAY_WINDOW.load(Ordering::Relaxed) {
        return Bool::NO;
    }
    call_original(this, sel, ORIGINAL_IMPS.get().map_or(0, |i| i.0))
}

extern "C-unwind" fn can_become_main(this: &AnyObject, sel: Sel) -> Bool {
    if this as *const AnyObject as usize == OVERLAY_WINDOW.load(Ordering::Relaxed) {
        return Bool::NO;
    }
    call_original(this, sel, ORIGINAL_IMPS.get().map_or(0, |i| i.1))
}

/// GPUI's panel class answers YES to `canBecomeKeyWindow`, so a click on the
/// cancel button would make the overlay key and take keyboard focus from the
/// app being dictated into. Swapping the window's class breaks AppKit's KVO
/// bookkeeping, so the panel class's methods are wrapped instead, answering
/// NO for the overlay only and deferring to GPUI for every other panel.
fn refuse_key_status(window: &AnyObject) {
    OVERLAY_WINDOW.store(window as *const AnyObject as usize, Ordering::Relaxed);
    ORIGINAL_IMPS.get_or_init(|| {
        let Some(panel) = AnyClass::get(c"GPUIPanel") else {
            log::warn!("Recording overlay: GPUIPanel class not found; it may take focus");
            return (0, 0);
        };
        let swap = |sel: Sel, imp: BoolImp| -> usize {
            match panel.instance_method(sel) {
                // SAFETY: same signature as the method being replaced.
                Some(m) => unsafe {
                    m.set_implementation(std::mem::transmute::<BoolImp, objc2::runtime::Imp>(imp))
                        as usize
                },
                None => 0,
            }
        };
        (
            swap(sel!(canBecomeKeyWindow), can_become_key),
            swap(sel!(canBecomeMainWindow), can_become_main),
        )
    });
}

/// Finds the `NSWindow` behind a GPUI window and applies the overlay tweaks.
pub fn configure(window: &gpui::Window) -> Option<NativeWindow> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return None;
    };
    let view = appkit.ns_view.as_ptr() as *mut AnyObject;
    // SAFETY: main thread; `view` is GPUI's live content view.
    unsafe {
        let ns_window: *mut AnyObject = msg_send![view, window];
        if ns_window.is_null() {
            return None;
        }
        let win = &*ns_window;
        refuse_key_status(win);
        // Titled (GPUI's choice) but with a hidden, transparent titlebar:
        // hide the window buttons it would otherwise draw.
        for button in 0..3usize {
            let b: *mut AnyObject = msg_send![win, standardWindowButton: button];
            if !b.is_null() {
                let _: () = msg_send![b, setHidden: Bool::YES];
            }
        }
        let _: () = msg_send![win, setHasShadow: Bool::NO];
        let _: () = msg_send![win, setHidesOnDeactivate: Bool::NO];
        let _: () = msg_send![win, setFloatingPanel: Bool::YES];
        let _: () = msg_send![win, setBecomesKeyOnlyIfNeeded: Bool::YES];
        let _: () = msg_send![win, setWorksWhenModal: Bool::YES];
        let _: () = msg_send![win, setIgnoresMouseEvents: Bool::NO];
        let behavior = NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::IgnoresCycle;
        let _: () = msg_send![win, setCollectionBehavior: behavior];
        // NSStatusWindowLevel (25), as the Tauri panel used: above the menu
        // bar and fullscreen apps, below the screen saver.
        let _: () = msg_send![win, setLevel: 25 as NSInteger];
        Some(NativeWindow(ns_window as usize))
    }
}

/// Every screen in y-down logical space (origin: primary's top-left).
fn monitors(mtm: MainThreadMarker) -> (Vec<Monitor>, f64) {
    let screens = NSScreen::screens(mtm);
    let primary_height = screens.firstObject().map_or(0.0, |s| s.frame().size.height);
    let to_rect = |r: NSRect| {
        flip_y(
            Rect::new(r.origin.x, r.origin.y, r.size.width, r.size.height),
            primary_height,
        )
    };
    let list = screens
        .iter()
        .enumerate()
        .map(|(i, s)| Monitor {
            frame: to_rect(s.frame()),
            work_area: to_rect(s.visibleFrame()),
            primary: i == 0,
        })
        .collect();
    (list, primary_height)
}

/// The cursor in y-down logical space.
fn cursor(primary_height: f64) -> (f64, f64) {
    // SAFETY: class method with no arguments returning NSPoint.
    let p: NSPoint = unsafe { msg_send![class!(NSEvent), mouseLocation] };
    (p.x, primary_height - p.y)
}

/// Sizes and places the window on the cursor's screen. Returns the y-down
/// frame used, for logging.
pub fn place(
    native: NativeWindow,
    width: f64,
    height: f64,
    position: crate::settings::OverlayPosition,
) -> Option<Rect> {
    let mtm = MainThreadMarker::new()?;
    let (list, primary_height) = monitors(mtm);
    let monitor = super::placement::monitor_with_cursor(&list, Some(cursor(primary_height)))?;
    let (x, y) = super::placement::overlay_origin(&monitor, width, height, position);
    let frame = Rect::new(x, y, width, height);
    let cocoa = flip_y(frame, primary_height);
    let rect = NSRect::new(
        NSPoint::new(cocoa.x, cocoa.y),
        NSSize::new(cocoa.width, cocoa.height),
    );
    // SAFETY: main thread, live window.
    unsafe {
        let _: () = msg_send![native.ptr(), setFrame: rect, display: Bool::YES];
    }
    Some(frame)
}

/// Shows the window without activating Handy or taking key status.
pub fn order_front(native: NativeWindow) {
    // SAFETY: main thread, live window.
    unsafe {
        let _: () = msg_send![native.ptr(), orderFrontRegardless];
    }
}

pub fn order_out(native: NativeWindow) {
    // SAFETY: main thread, live window.
    unsafe {
        let _: () = msg_send![native.ptr(), orderOut: std::ptr::null_mut::<AnyObject>()];
    }
}
