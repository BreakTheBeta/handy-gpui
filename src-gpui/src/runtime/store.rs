//! tauri-plugin-store replacement: a JSON object persisted to a file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{Map, Value};

use super::{AppHandle, BaseDirectory, Result};

pub struct Store {
    path: PathBuf,
    data: Mutex<Map<String, Value>>,
}

impl Store {
    fn load(path: PathBuf) -> Store {
        let data = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| match v {
                Value::Object(m) => Some(m),
                _ => None,
            })
            .unwrap_or_default();
        Store {
            path,
            data: Mutex::new(data),
        }
    }

    pub fn get(&self, key: impl AsRef<str>) -> Option<Value> {
        self.data.lock().unwrap().get(key.as_ref()).cloned()
    }

    pub fn has(&self, key: impl AsRef<str>) -> bool {
        self.data.lock().unwrap().contains_key(key.as_ref())
    }

    /// Set and persist immediately (the plugin's autosave, without the debounce).
    pub fn set(&self, key: impl Into<String>, value: Value) {
        self.data.lock().unwrap().insert(key.into(), value);
        if let Err(e) = self.save() {
            log::error!("Failed to save store {}: {e}", self.path.display());
        }
    }

    pub fn delete(&self, key: impl AsRef<str>) -> bool {
        let removed = self.data.lock().unwrap().remove(key.as_ref()).is_some();
        let _ = self.save();
        removed
    }

    pub fn save(&self) -> Result<()> {
        let json = serde_json::to_string_pretty(&Value::Object(self.data.lock().unwrap().clone()))
            .map_err(|e| super::Error::Other(e.to_string()))?;
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}

#[derive(Default)]
struct Stores(Mutex<HashMap<PathBuf, Arc<Store>>>);

pub trait StoreExt {
    fn store(&self, path: impl AsRef<Path>) -> Result<Arc<Store>>;
}

impl StoreExt for AppHandle {
    fn store(&self, path: impl AsRef<Path>) -> Result<Arc<Store>> {
        self.manage(Stores::default());
        let full = if path.as_ref().is_absolute() {
            path.as_ref().to_path_buf()
        } else {
            self.path().resolve(path, BaseDirectory::AppData)?
        };
        let stores = self.state::<Stores>();
        let mut map = stores.inner().0.lock().unwrap();
        Ok(map
            .entry(full.clone())
            .or_insert_with(|| Arc::new(Store::load(full)))
            .clone())
    }
}
