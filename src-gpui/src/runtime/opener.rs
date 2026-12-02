//! tauri-plugin-opener replacement over the `open` crate.

use super::{AppHandle, Error, Result};

pub struct Opener;

impl Opener {
    pub fn open_url(&self, url: impl AsRef<str>, _with: Option<impl Into<String>>) -> Result<()> {
        open::that_detached(url.as_ref()).map_err(|e| Error::Other(e.to_string()))
    }

    pub fn open_path(&self, path: impl AsRef<str>, _with: Option<impl Into<String>>) -> Result<()> {
        open::that_detached(path.as_ref()).map_err(|e| Error::Other(e.to_string()))
    }

    pub fn reveal_item_in_dir(&self, path: impl AsRef<std::path::Path>) -> Result<()> {
        let path = path.as_ref();
        #[cfg(target_os = "macos")]
        {
            std::process::Command::new("open")
                .arg("-R")
                .arg(path)
                .spawn()
                .map(|_| ())
                .map_err(Error::Io)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let dir = if path.is_dir() {
                path
            } else {
                path.parent().unwrap_or(path)
            };
            open::that_detached(dir).map_err(|e| Error::Other(e.to_string()))
        }
    }
}

pub trait OpenerExt {
    fn opener(&self) -> Opener;
}

impl OpenerExt for AppHandle {
    fn opener(&self) -> Opener {
        Opener
    }
}
