//! macOS tray: an `NSStatusItem` via `tray-icon`, menu via its `muda`
//! re-export. Everything here runs on the GPUI (AppKit) main thread; the
//! tray objects are `!Send`, so they live in a main-thread `thread_local`.

use std::cell::RefCell;
use std::time::Duration;

use log::{debug, warn};
use tray_icon::menu::{
    accelerator::Accelerator, CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem,
    PredefinedMenuItem, Submenu,
};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use super::menu::MenuEntry;
use crate::runtime::image::Image;
use crate::runtime::AppHandle;

thread_local! {
    static TRAY: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
}

/// How often the main thread re-reads the system appearance. There's no
/// window-independent appearance observer in GPUI and Handy often runs with
/// no window open, so poll; the call is a cheap property read.
const APPEARANCE_POLL: Duration = Duration::from_secs(2);

/// Run `f` on the tray thread: the GPUI main thread.
pub(super) fn post(app: &AppHandle, f: impl FnOnce(&AppHandle) + Send + 'static) {
    app.dispatch(move |_cx| f(AppHandle::global()));
}

pub(super) fn create(
    app: &AppHandle,
    icon: Option<Image<'static>>,
    tooltip: &str,
    visible: bool,
) -> Result<(), String> {
    // Menu clicks arrive on the main thread; the handler takes it from there.
    MenuEvent::set_event_handler(Some(|event: MenuEvent| {
        super::handle_menu_event(event.id.0);
    }));

    let mut builder = TrayIconBuilder::new()
        .with_id("handy")
        .with_tooltip(tooltip)
        .with_icon_as_template(true)
        .with_menu_on_left_click(true);
    if let Some(image) = icon {
        builder = builder.with_icon(to_icon(&image)?);
    }
    let tray = builder.build().map_err(|e| e.to_string())?;
    if !visible {
        // Same main-thread turn as the build, so nothing is ever drawn.
        tray.set_visible(false).map_err(|e| e.to_string())?;
    }
    TRAY.with(|t| *t.borrow_mut() = Some(tray));

    watch_appearance(app);
    Ok(())
}

pub(super) fn set_icon(image: &Image<'static>) -> Result<(), String> {
    let icon = to_icon(image)?;
    with_tray(|tray| {
        tray.set_icon_with_as_template(Some(icon), true)
            .map_err(|e| e.to_string())
    })
}

pub(super) fn set_menu(entries: &[MenuEntry], tooltip: &str) -> Result<(), String> {
    let menu = Menu::new();
    for entry in entries {
        append(&menu, entry)?;
    }
    with_tray(|tray| {
        tray.set_menu(Some(Box::new(menu)));
        // Best-effort: logged, not retried. The tooltip is cosmetic; gating
        // the menu on it would re-run the full rebuild on every sync.
        if let Err(err) = tray.set_tooltip(Some(tooltip)) {
            warn!("Failed to set tray tooltip: {err}");
        }
        Ok(())
    })
}

pub(super) fn set_visible(visible: bool) -> Result<(), String> {
    with_tray(|tray| tray.set_visible(visible).map_err(|e| e.to_string()))
}

fn with_tray(f: impl FnOnce(&TrayIcon) -> Result<(), String>) -> Result<(), String> {
    TRAY.with(|t| match t.borrow().as_ref() {
        Some(tray) => f(tray),
        None => Err("tray icon not created".into()),
    })
}

fn to_icon(image: &Image<'_>) -> Result<Icon, String> {
    Icon::from_rgba(image.rgba().to_vec(), image.width(), image.height()).map_err(|e| e.to_string())
}

/// Anything `muda` menus can hold items in.
trait Container {
    fn add(&self, item: &dyn IsMenuItem) -> tray_icon::menu::Result<()>;
}

impl Container for Menu {
    fn add(&self, item: &dyn IsMenuItem) -> tray_icon::menu::Result<()> {
        self.append(item)
    }
}

impl Container for Submenu {
    fn add(&self, item: &dyn IsMenuItem) -> tray_icon::menu::Result<()> {
        self.append(item)
    }
}

fn append(parent: &impl Container, entry: &MenuEntry) -> Result<(), String> {
    let result = match entry {
        MenuEntry::Item {
            id,
            label,
            enabled,
            accel,
        } => {
            let accelerator = accel.and_then(|a| a.as_str().parse::<Accelerator>().ok());
            parent.add(&MenuItem::with_id(
                id.as_str(),
                label,
                *enabled,
                accelerator,
            ))
        }
        MenuEntry::Check {
            id,
            label,
            enabled,
            checked,
        } => parent.add(&CheckMenuItem::with_id(
            id.as_str(),
            label,
            *enabled,
            *checked,
            None,
        )),
        MenuEntry::Submenu {
            id,
            label,
            enabled,
            items,
        } => {
            let submenu = Submenu::with_id(id.as_str(), label, *enabled);
            for item in items {
                append(&submenu, item)?;
            }
            parent.add(&submenu)
        }
        MenuEntry::Separator => parent.add(&PredefinedMenuItem::separator()),
    };
    result.map_err(|e| e.to_string())
}

/// Keep the cached system appearance current, re-syncing the tray when it
/// changes (the icon set follows light/dark).
fn watch_appearance(app: &AppHandle) {
    let app = app.clone();
    app.clone().dispatch(move |cx| {
        update_appearance(&app, cx.window_appearance());
        cx.spawn(async move |cx| loop {
            cx.background_executor().timer(APPEARANCE_POLL).await;
            let appearance = cx.update(|cx| cx.window_appearance());
            update_appearance(&app, appearance);
        })
        .detach();
    });
}

fn update_appearance(app: &AppHandle, appearance: gpui::WindowAppearance) {
    let light = matches!(
        appearance,
        gpui::WindowAppearance::Light | gpui::WindowAppearance::VibrantLight
    );
    if super::set_system_appearance(light) {
        debug!("System appearance changed (light: {light}); refreshing tray");
        // The sync computes its snapshot from manager state; keep that off
        // the main thread.
        let app = app.clone();
        std::thread::spawn(move || super::refresh_tray_icon(&app));
    }
}
