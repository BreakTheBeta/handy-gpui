//! Shared model UI: the model store, the grading catalog, the model table and
//! the footer model switcher. Used by `ui::settings::models` (the Models
//! page) and embeddable elsewhere (`ModelSelector` in the footer).

pub mod catalog;
pub mod selector;
pub mod store;
pub mod table;

pub use selector::ModelSelector;
pub use store::{DownloadState, ModelStore, ModelStoreEvent};
