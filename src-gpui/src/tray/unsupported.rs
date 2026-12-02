//! No native tray on this platform (Windows is not built in the GPUI port).
//! The model still runs, so the rest of the app behaves the same.

use super::menu::MenuEntry;
use crate::runtime::image::Image;
use crate::runtime::AppHandle;

pub(super) fn post(app: &AppHandle, f: impl FnOnce(&AppHandle) + Send + 'static) {
    f(app);
}

pub(super) fn create(
    _app: &AppHandle,
    _icon: Option<Image<'static>>,
    _tooltip: &str,
    _visible: bool,
) -> Result<(), String> {
    Err("no system tray on this platform".into())
}

pub(super) fn set_icon(_image: &Image<'static>) -> Result<(), String> {
    Ok(())
}

pub(super) fn set_menu(_entries: &[MenuEntry], _tooltip: &str) -> Result<(), String> {
    Ok(())
}

pub(super) fn set_visible(_visible: bool) -> Result<(), String> {
    Ok(())
}
