//! Linux tray: a StatusNotifierItem over D-Bus via `ksni` (blocking API).
//! No GTK main loop is involved.
//!
//! All native work runs on one dedicated `handy-tray` thread, which owns the
//! ksni handle. That serializes the applier with visibility changes, and keeps
//! ksni's `block_on` off the GPUI main thread and out of tokio worker threads
//! (where a nested `block_on` would panic).
//!
//! Hiding the tray shuts the SNI service down (hosts treat a `Passive` status
//! inconsistently); showing it again spawns a fresh service from the last
//! applied icon, menu and tooltip.

use std::cell::RefCell;
use std::sync::mpsc;
use std::sync::OnceLock;

use ksni::blocking::{Handle, TrayMethods};
use log::{debug, error, warn};

use super::menu::MenuEntry;
use crate::runtime::image::Image;
use crate::runtime::AppHandle;

type Job = Box<dyn FnOnce(&AppHandle) + Send + 'static>;

static JOBS: OnceLock<mpsc::Sender<Job>> = OnceLock::new();

thread_local! {
    /// Only ever touched on the `handy-tray` thread.
    static NATIVE: RefCell<Native> = RefCell::new(Native::default());
}

#[derive(Default)]
struct Native {
    /// What the tray shows; the source a re-shown tray is spawned from.
    model: HandyTray,
    handle: Option<Handle<HandyTray>>,
    visible: bool,
}

#[derive(Clone, Default)]
struct HandyTray {
    icon: Vec<ksni::Icon>,
    tooltip: String,
    menu: Vec<MenuEntry>,
}

impl ksni::Tray for HandyTray {
    // Left click opens the menu, as the AppIndicator tray did.
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        "handy".into()
    }

    fn title(&self) -> String {
        "Handy".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icon.clone()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: self.tooltip.clone(),
            ..Default::default()
        }
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        self.menu.iter().map(to_ksni).collect()
    }

    fn watcher_offline(&self, reason: ksni::OfflineReason) -> bool {
        // Keep the service: the tray reappears when a host (re)starts.
        warn!("StatusNotifierWatcher offline ({reason:?}); waiting for it to return");
        true
    }
}

fn to_ksni(entry: &MenuEntry) -> ksni::MenuItem<HandyTray> {
    use ksni::menu::{CheckmarkItem, StandardItem, SubMenu};
    match entry {
        MenuEntry::Item {
            id, label, enabled, ..
        } => {
            let id = id.clone();
            StandardItem {
                label: label.clone(),
                enabled: *enabled,
                activate: Box::new(move |_: &mut HandyTray| super::handle_menu_event(id.clone())),
                ..Default::default()
            }
            .into()
        }
        MenuEntry::Check {
            id,
            label,
            enabled,
            checked,
        } => {
            let id = id.clone();
            CheckmarkItem {
                label: label.clone(),
                enabled: *enabled,
                checked: *checked,
                activate: Box::new(move |_: &mut HandyTray| super::handle_menu_event(id.clone())),
                ..Default::default()
            }
            .into()
        }
        MenuEntry::Submenu {
            label,
            enabled,
            items,
            ..
        } => SubMenu {
            label: label.clone(),
            enabled: *enabled,
            submenu: items.iter().map(to_ksni).collect(),
            ..Default::default()
        }
        .into(),
        MenuEntry::Separator => ksni::MenuItem::Separator,
    }
}

/// SNI pixmaps are ARGB32 in network byte order; ours are RGBA.
fn to_pixmap(image: &Image<'_>) -> ksni::Icon {
    let data = image
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[3], p[0], p[1], p[2]])
        .collect();
    ksni::Icon {
        width: image.width() as i32,
        height: image.height() as i32,
        data,
    }
}

/// Run `f` on the `handy-tray` thread, starting it on first use.
pub(super) fn post(_app: &AppHandle, f: impl FnOnce(&AppHandle) + Send + 'static) {
    let tx = JOBS.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        let spawned = std::thread::Builder::new()
            .name("handy-tray".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    job(AppHandle::global());
                }
            });
        if let Err(err) = spawned {
            error!("Failed to start the tray thread: {err}");
        }
        tx
    });
    if tx.send(Box::new(f)).is_err() {
        error!("Tray thread is gone; dropping tray update");
        if let Some(state) = AppHandle::global().try_state::<super::TrayState>() {
            state.lock().pending = false;
        }
    }
}

pub(super) fn create(
    app: &AppHandle,
    icon: Option<Image<'static>>,
    tooltip: &str,
    visible: bool,
) -> Result<(), String> {
    let tooltip = tooltip.to_string();
    post(app, move |_| {
        NATIVE.with(|n| {
            let mut n = n.borrow_mut();
            n.model.icon = icon.as_ref().map(to_pixmap).into_iter().collect();
            n.model.tooltip = tooltip;
        });
        if visible {
            if let Err(err) = set_visible(true) {
                error!("Failed to start the tray: {err}");
            }
        }
    });
    Ok(())
}

/// Apply `f` to the model and, when the service is running, to its copy.
fn update(f: impl Fn(&mut HandyTray)) -> Result<(), String> {
    NATIVE.with(|n| {
        let mut n = n.borrow_mut();
        f(&mut n.model);
        let Some(handle) = &n.handle else {
            return Ok(());
        };
        if handle.update(|tray| f(tray)).is_some() {
            return Ok(());
        }
        // The service died (e.g. the D-Bus connection dropped). Respawn it
        // from the model if the tray should be visible.
        n.handle = None;
        if n.visible {
            n.handle = Some(spawn(&n.model)?);
        }
        Ok(())
    })
}

pub(super) fn set_icon(image: &Image<'static>) -> Result<(), String> {
    let pixmap = to_pixmap(image);
    update(|tray| tray.icon = vec![pixmap.clone()])
}

pub(super) fn set_menu(entries: &[MenuEntry], tooltip: &str) -> Result<(), String> {
    update(|tray| {
        tray.menu = entries.to_vec();
        tray.tooltip = tooltip.to_string();
    })
}

pub(super) fn set_visible(visible: bool) -> Result<(), String> {
    NATIVE.with(|n| {
        let mut n = n.borrow_mut();
        n.visible = visible;
        if visible {
            if n.handle.as_ref().is_none_or(|h| h.is_closed()) {
                n.handle = Some(spawn(&n.model)?);
            }
        } else if let Some(handle) = n.handle.take() {
            handle.shutdown().wait();
            debug!("Tray service stopped");
        }
        Ok(())
    })
}

fn spawn(model: &HandyTray) -> Result<Handle<HandyTray>, String> {
    let handle = model
        .clone()
        // Register even if no host is running yet; it shows up when one starts.
        .assume_sni_available(true)
        .spawn()
        .map_err(|e| e.to_string())?;
    debug!("Tray service started");
    Ok(handle)
}

#[cfg(test)]
mod tests {
    use super::to_pixmap;
    use crate::runtime::image::Image;

    #[test]
    fn pixmaps_are_argb() {
        let image = Image::new_owned(vec![1, 2, 3, 4, 5, 6, 7, 8], 2, 1);
        let icon = to_pixmap(&image);
        assert_eq!((icon.width, icon.height), (2, 1));
        assert_eq!(icon.data, [4, 1, 2, 3, 8, 5, 6, 7]);
    }
}
