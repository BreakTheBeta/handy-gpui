//! In-process event bus replacing Tauri's IPC events.
//!
//! Backend code emits `(name, payload)` exactly as before. Two kinds of
//! consumers receive it:
//! * backend listeners registered with [`Listener::listen`], called inline on
//!   the emitting thread;
//! * the GPUI app, which drains [`Bus::subscribe`] on the main thread and
//!   routes payloads to views (see `ui::events`).
//!
//! Payloads travel as `serde_json::Value`, so the UI can deserialize them into
//! the same structs the backend serialized.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;

use super::{AppHandle, Result};

/// One emitted event.
#[derive(Clone, Debug)]
pub struct EventPayload {
    pub name: Arc<str>,
    pub payload: serde_json::Value,
}

impl EventPayload {
    /// Tauri compatibility: the payload as a JSON string.
    pub fn payload(&self) -> String {
        self.payload.to_string()
    }

    pub fn parse<T: serde::de::DeserializeOwned>(&self) -> Option<T> {
        serde_json::from_value(self.payload.clone()).ok()
    }
}

pub type EventId = u64;

type Callback = Arc<dyn Fn(EventPayload) + Send + Sync>;

#[derive(Default)]
pub struct Bus {
    next_id: AtomicU64,
    listeners: Mutex<Vec<(EventId, String, Callback)>>,
    subscribers: Mutex<Vec<flume::Sender<EventPayload>>>,
}

impl Bus {
    pub fn emit(&self, name: &str, payload: serde_json::Value) {
        let event = EventPayload {
            name: Arc::from(name),
            payload,
        };
        let callbacks: Vec<Callback> = self
            .listeners
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, n, _)| n == name)
            .map(|(_, _, cb)| cb.clone())
            .collect();
        for cb in callbacks {
            cb(event.clone());
        }
        self.subscribers
            .lock()
            .unwrap()
            .retain(|tx| tx.send(event.clone()).is_ok());
    }

    /// Receive every event. Used by the UI.
    pub fn subscribe(&self) -> flume::Receiver<EventPayload> {
        let (tx, rx) = flume::unbounded();
        self.subscribers.lock().unwrap().push(tx);
        rx
    }

    fn listen(&self, name: &str, cb: Callback) -> EventId {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.listeners
            .lock()
            .unwrap()
            .push((id, name.to_string(), cb));
        id
    }

    fn unlisten(&self, id: EventId) {
        self.listeners.lock().unwrap().retain(|(i, _, _)| *i != id);
    }
}

/// Tauri's `Emitter`.
pub trait Emitter {
    fn emit<S: Serialize + Clone>(&self, event: &str, payload: S) -> Result<()>;

    /// Tauri sent to one window; every view here shares the bus.
    fn emit_to<S: Serialize + Clone>(&self, _target: &str, event: &str, payload: S) -> Result<()> {
        self.emit(event, payload)
    }
}

impl Emitter for AppHandle {
    fn emit<S: Serialize + Clone>(&self, event: &str, payload: S) -> Result<()> {
        let value =
            serde_json::to_value(payload).map_err(|e| super::Error::Other(e.to_string()))?;
        self.bus().emit(event, value);
        Ok(())
    }
}

/// Tauri's `Listener`.
pub trait Listener {
    fn listen<F: Fn(EventPayload) + Send + Sync + 'static>(
        &self,
        event: &str,
        handler: F,
    ) -> EventId;
    fn unlisten(&self, id: EventId);
}

impl Listener for AppHandle {
    fn listen<F: Fn(EventPayload) + Send + Sync + 'static>(
        &self,
        event: &str,
        handler: F,
    ) -> EventId {
        self.bus().listen(event, Arc::new(handler))
    }

    fn unlisten(&self, id: EventId) {
        self.bus().unlisten(id)
    }
}

/// tauri-specta's typed `Event`: a serializable struct with a fixed name.
/// Implement with [`impl_event!`](crate::impl_event).
pub trait Event: Serialize + Clone {
    const NAME: &'static str;

    fn emit(&self, app: &AppHandle) -> Result<()> {
        app.emit(Self::NAME, self.clone())
    }
}

/// `impl_event!(MyEvent, "my-event")` — tauri-specta named events in
/// kebab-case of the type name; keep those names so payload contracts match.
#[macro_export]
macro_rules! impl_event {
    ($ty:ty, $name:literal) => {
        impl $crate::runtime::Event for $ty {
            const NAME: &'static str = $name;
        }
    };
}
