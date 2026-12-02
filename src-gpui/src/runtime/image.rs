//! Tauri's `image::Image`: owned RGBA pixels.

use std::borrow::Cow;

#[derive(Clone, Debug)]
pub struct Image<'a> {
    rgba: Cow<'a, [u8]>,
    width: u32,
    height: u32,
}

impl<'a> Image<'a> {
    pub fn new(rgba: &'a [u8], width: u32, height: u32) -> Self {
        Self {
            rgba: Cow::Borrowed(rgba),
            width,
            height,
        }
    }

    pub fn new_owned(rgba: Vec<u8>, width: u32, height: u32) -> Image<'static> {
        Image {
            rgba: Cow::Owned(rgba),
            width,
            height,
        }
    }

    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn to_owned(&self) -> Image<'static> {
        Image::new_owned(self.rgba.to_vec(), self.width, self.height)
    }

    /// Decode a PNG file.
    pub fn from_path(path: impl AsRef<std::path::Path>) -> Result<Image<'static>, String> {
        let img = image::open(path).map_err(|e| e.to_string())?.into_rgba8();
        let (w, h) = img.dimensions();
        Ok(Image::new_owned(img.into_raw(), w, h))
    }
}
