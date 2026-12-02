//! Backend events, delivered to views on the main thread.
//!
//! ```ignore
//! let hub = EventHub::global(cx);
//! cx.subscribe(&hub, |this, _, ev: &EventPayload, cx| {
//!     if &*ev.name == "model-state-changed" { cx.notify(); }
//! }).detach();
//! ```
//! Event names match the old Tauri ones (see `src/bindings.ts` and `emit(` in
//! the backend); payloads are JSON — use `ev.parse::<T>()`.

use gpui::{App, AppContext as _, Entity, EventEmitter, Global};

pub use crate::runtime::EventPayload;
use crate::runtime::AppHandle;

pub struct EventHub;

impl EventEmitter<EventPayload> for EventHub {}

struct GlobalHub(Entity<EventHub>);
impl Global for GlobalHub {}

impl EventHub {
    pub fn global(cx: &App) -> Entity<EventHub> {
        cx.global::<GlobalHub>().0.clone()
    }
}

pub fn init(cx: &mut App, app: &AppHandle) {
    let hub = cx.new(|_| EventHub);
    cx.set_global(GlobalHub(hub.clone()));
    let rx = app.bus().subscribe();
    cx.spawn(async move |cx| {
        while let Ok(event) = rx.recv_async().await {
            cx.update(|cx| hub.update(cx, |_, cx| cx.emit(event)));
        }
    })
    .detach();
}
