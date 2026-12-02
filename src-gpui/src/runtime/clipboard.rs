//! tauri-plugin-clipboard-manager replacement over `arboard`.

use super::{AppHandle, Error, Result};

pub struct Clipboard;

impl Clipboard {
    pub fn read_text(&self) -> Result<String> {
        arboard::Clipboard::new()
            .and_then(|mut c| c.get_text())
            .map_err(|e| Error::Other(e.to_string()))
    }

    pub fn write_text(&self, text: impl Into<String>) -> Result<()> {
        let text: String = text.into();
        arboard::Clipboard::new()
            .and_then(|mut c| c.set_text(text))
            .map_err(|e| Error::Other(e.to_string()))
    }

    pub fn read_image(&self) -> Result<super::image::Image<'static>> {
        let img = arboard::Clipboard::new()
            .and_then(|mut c| c.get_image())
            .map_err(|e| Error::Other(e.to_string()))?;
        Ok(super::image::Image::new_owned(
            img.bytes.into_owned(),
            img.width as u32,
            img.height as u32,
        ))
    }

    pub fn write_image(&self, image: &super::image::Image<'_>) -> Result<()> {
        let data = arboard::ImageData {
            width: image.width() as usize,
            height: image.height() as usize,
            bytes: std::borrow::Cow::Borrowed(image.rgba()),
        };
        arboard::Clipboard::new()
            .and_then(|mut c| c.set_image(data))
            .map_err(|e| Error::Other(e.to_string()))
    }

    pub fn clear(&self) -> Result<()> {
        arboard::Clipboard::new()
            .and_then(|mut c| c.clear())
            .map_err(|e| Error::Other(e.to_string()))
    }
}

pub trait ClipboardExt {
    fn clipboard(&self) -> Clipboard;
}

impl ClipboardExt for AppHandle {
    fn clipboard(&self) -> Clipboard {
        Clipboard
    }
}
