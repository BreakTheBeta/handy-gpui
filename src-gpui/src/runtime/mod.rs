//! The small runtime that replaces Tauri.
//!
//! The backend was written against Tauri's `AppHandle`: managed state,
//! events, path resolution, the store/clipboard/opener plugins and
//! `run_on_main_thread`. This module keeps that surface (same method names) so
//! the backend modules port with an import change, while the UI is GPUI.
//!
//! `AppHandle` is `Send + Sync + Clone` and usable from any thread. Work that
//! must touch GPUI (windows, tray, overlay) is queued to the main thread with
//! [`AppHandle::dispatch`], which hands the closure `&mut gpui::App`.

pub mod async_runtime;
pub mod clipboard;
pub mod events;
pub mod image;
pub mod opener;
pub mod path;
pub mod store;

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::marker::PhantomData;
use std::ops::Deref;
use std::sync::{Arc, OnceLock, RwLock};

pub use events::{Emitter, Event, EventPayload, Listener};
pub use path::BaseDirectory;

/// Errors from runtime calls. Mirrors the handful of `tauri::Error` cases the
/// backend inspects.
#[derive(Debug)]
pub enum Error {
    UnknownPath,
    Io(std::io::Error),
    Other(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::UnknownPath => write!(f, "unknown path"),
            Error::Io(e) => write!(f, "{e}"),
            Error::Other(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<String> for Error {
    fn from(s: String) -> Self {
        Error::Other(s)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// A closure queued for the GPUI main thread.
pub type MainThreadTask = Box<dyn FnOnce(&mut gpui::App) + Send + 'static>;

struct Inner {
    states: RwLock<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
    events: events::Bus,
    main_tx: flume::Sender<MainThreadTask>,
    main_rx: flume::Receiver<MainThreadTask>,
    exit_code: RwLock<Option<i32>>,
}

/// Process-wide handle to the app. Cheap to clone.
#[derive(Clone)]
pub struct AppHandle {
    inner: Arc<Inner>,
}

static GLOBAL: OnceLock<AppHandle> = OnceLock::new();

impl AppHandle {
    /// Create the one handle for this process. Panics if called twice.
    pub fn init() -> AppHandle {
        let (main_tx, main_rx) = flume::unbounded();
        let handle = AppHandle {
            inner: Arc::new(Inner {
                states: RwLock::new(HashMap::new()),
                events: events::Bus::default(),
                main_tx,
                main_rx,
                exit_code: RwLock::new(None),
            }),
        };
        GLOBAL
            .set(handle.clone())
            .unwrap_or_else(|_| panic!("AppHandle::init called twice"));
        handle
    }

    /// The handle created by [`AppHandle::init`].
    pub fn global() -> &'static AppHandle {
        GLOBAL.get().expect("AppHandle::init has not run")
    }

    /// Tauri compatibility: `app.handle()` on an `App`.
    pub fn handle(&self) -> &AppHandle {
        self
    }

    // ---- managed state --------------------------------------------------

    /// Register a value. Like Tauri, the first value for a type wins and
    /// later calls return `false`.
    pub fn manage<T: Send + Sync + 'static>(&self, value: T) -> bool {
        let mut states = self.inner.states.write().unwrap();
        let id = TypeId::of::<T>();
        if states.contains_key(&id) {
            return false;
        }
        states.insert(id, Arc::new(value));
        true
    }

    /// Fetch managed state. Panics when the type was never managed, as Tauri does.
    pub fn state<T: Send + Sync + 'static>(&self) -> State<'_, T> {
        self.try_state::<T>().unwrap_or_else(|| {
            panic!(
                "state() called before manage() for {}",
                std::any::type_name::<T>()
            )
        })
    }

    pub fn try_state<T: Send + Sync + 'static>(&self) -> Option<State<'_, T>> {
        let states = self.inner.states.read().unwrap();
        let value = states.get(&TypeId::of::<T>())?.clone();
        let value = value.downcast::<T>().ok()?;
        Some(State(value, PhantomData))
    }

    // ---- main thread ------------------------------------------------------

    /// Queue `f` to run on the GPUI main thread with access to the app.
    pub fn dispatch(&self, f: impl FnOnce(&mut gpui::App) + Send + 'static) {
        let _ = self.inner.main_tx.send(Box::new(f));
    }

    /// Tauri compatibility: run a closure on the main thread.
    pub fn run_on_main_thread(&self, f: impl FnOnce() + Send + 'static) -> Result<()> {
        self.dispatch(move |_| f());
        Ok(())
    }

    /// The receiving side drained by the GPUI app (see `app::install`).
    pub fn main_thread_receiver(&self) -> flume::Receiver<MainThreadTask> {
        self.inner.main_rx.clone()
    }

    // ---- lifecycle ----------------------------------------------------------

    /// Quit the app with `code`.
    pub fn exit(&self, code: i32) {
        *self.inner.exit_code.write().unwrap() = Some(code);
        self.dispatch(|cx| cx.quit());
    }

    pub fn exit_code(&self) -> i32 {
        self.inner.exit_code.read().unwrap().unwrap_or(0)
    }

    /// Relaunch the current executable with the same arguments, then exit.
    pub fn restart(&self) -> ! {
        if let Ok(exe) = std::env::current_exe() {
            let args: Vec<String> = std::env::args().skip(1).collect();
            let _ = std::process::Command::new(exe).args(args).spawn();
        }
        std::process::exit(0);
    }

    pub fn path(&self) -> path::PathResolver {
        path::PathResolver
    }

    pub(crate) fn bus(&self) -> &events::Bus {
        &self.inner.events
    }
}

/// Borrowed managed state, as in Tauri. Derefs to `T`.
pub struct State<'a, T: Send + Sync + 'static>(Arc<T>, PhantomData<&'a ()>);

impl<'a, T: Send + Sync + 'static> State<'a, T> {
    pub fn inner(&self) -> &T {
        &self.0
    }
}

impl<T: Send + Sync + 'static> Deref for State<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: Send + Sync + 'static> Clone for State<'_, T> {
    fn clone(&self) -> Self {
        State(self.0.clone(), PhantomData)
    }
}

/// Tauri compatibility: the trait that brought `state`/`manage` into scope.
/// Methods are inherent on `AppHandle`, so this is only a marker import.
pub trait Manager {}
impl Manager for AppHandle {}
