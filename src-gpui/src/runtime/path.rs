//! Tauri's path resolver, for the directories Handy uses.
//!
//! Data lives under its own identifier (`com.breakthebeta.rusty-hand`) so the port
//! never touches an installed Tauri Handy's settings or history. Set
//! `HANDY_SHARE_TAURI_DATA=1` to use the Tauri app's directory instead (shares
//! downloaded models; do not run both apps at once).

use std::path::{Path, PathBuf};

use super::{Error, Result};

pub const IDENTIFIER: &str = "com.breakthebeta.rusty-hand";
const TAURI_IDENTIFIER: &str = "com.pais.handy";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BaseDirectory {
    Resource,
    AppData,
    AppConfig,
    AppLog,
}

pub struct PathResolver;

fn identifier() -> &'static str {
    if crate::utils::env_flag_enabled("HANDY_SHARE_TAURI_DATA") {
        TAURI_IDENTIFIER
    } else {
        IDENTIFIER
    }
}

impl PathResolver {
    pub fn app_data_dir(&self) -> Result<PathBuf> {
        Ok(dirs::data_dir()
            .ok_or(Error::UnknownPath)?
            .join(identifier()))
    }

    pub fn app_config_dir(&self) -> Result<PathBuf> {
        Ok(dirs::config_dir()
            .ok_or(Error::UnknownPath)?
            .join(identifier()))
    }

    pub fn app_local_data_dir(&self) -> Result<PathBuf> {
        Ok(dirs::data_local_dir()
            .ok_or(Error::UnknownPath)?
            .join(identifier()))
    }

    pub fn app_cache_dir(&self) -> Result<PathBuf> {
        Ok(dirs::cache_dir()
            .ok_or(Error::UnknownPath)?
            .join(identifier()))
    }

    pub fn app_log_dir(&self) -> Result<PathBuf> {
        #[cfg(target_os = "macos")]
        {
            Ok(dirs::home_dir()
                .ok_or(Error::UnknownPath)?
                .join("Library/Logs")
                .join(identifier()))
        }
        #[cfg(not(target_os = "macos"))]
        {
            Ok(self.app_data_dir()?.join("logs"))
        }
    }

    /// The directory that contains `resources/`.
    ///
    /// Order: `HANDY_RESOURCE_DIR`; a macOS bundle's `Contents/Resources`;
    /// Linux packages' `/usr/lib/handy-gpui`; the crate dir (`src-gpui/`) for
    /// `cargo run`.
    pub fn resource_dir(&self) -> Result<PathBuf> {
        if let Some(dir) = std::env::var_os("HANDY_RESOURCE_DIR") {
            return Ok(PathBuf::from(dir));
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(exe_dir) = exe.parent() {
                let candidates = [
                    exe_dir.join("../Resources"),
                    exe_dir.join("../lib/rusty-hand"),
                    exe_dir.to_path_buf(),
                ];
                for c in candidates {
                    if c.join("resources").is_dir() {
                        return Ok(c);
                    }
                }
            }
        }
        let dev = Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf();
        if dev.join("resources").is_dir() {
            return Ok(dev);
        }
        Err(Error::UnknownPath)
    }

    pub fn resolve(&self, path: impl AsRef<Path>, base: BaseDirectory) -> Result<PathBuf> {
        let root = match base {
            BaseDirectory::Resource => self.resource_dir()?,
            BaseDirectory::AppData => match crate::portable::data_dir() {
                Some(dir) => dir.clone(),
                None => self.app_data_dir()?,
            },
            BaseDirectory::AppConfig => self.app_config_dir()?,
            BaseDirectory::AppLog => self.app_log_dir()?,
        };
        Ok(root.join(path))
    }
}
