# Porting Handy from Tauri to GPUI

`src-gpui/` is the GPUI build of Handy. The React front end has been removed
from this repo; its reference lives upstream at
https://github.com/cjpais/Handy/tree/main/src. `src-tauri/` is the Tauri
backend kept as a reference (and for `resources/`) — read it, never edit it.
Translations live in `src-gpui/locales/`, release notes in
`src-gpui/release-notes/`. Targets:
macOS and Linux (X11 + Wayland). Windows code may stay behind `cfg(windows)`
but is not built or maintained here.

## Build

```sh
cd src-gpui
CMAKE_POLICY_VERSION_MINIMUM=3.5 cargo check     # fast loop
CMAKE_POLICY_VERSION_MINIMUM=3.5 cargo build && ./target/debug/handy
CMAKE_POLICY_VERSION_MINIMUM=3.5 cargo test --lib
```

Agents working in parallel worktrees share one target dir
(`CARGO_TARGET_DIR=/Users/will/Projects/handy-gpui/src-gpui/target`), so
copy the binary right after building before running it, and run with
`HANDY_INSTANCE_ID=<your-name>` so single-instance doesn't forward your launch
to someone else's running app. Always kill what you launch.

`rust-toolchain.toml` pins Rust 1.100 (gpui-pre needs it). The default
`runtime-shaders` feature avoids needing Xcode's Metal Toolchain.

## Architecture

* `src/runtime/` replaces Tauri. `AppHandle` is a global, `Send + Sync`
  handle with Tauri's surface: `manage`/`state`/`try_state`, `emit` /
  `listen` (in-process bus), `path()`, `store()`, `clipboard()`, `opener()`,
  `run_on_main_thread`. Plus `dispatch(|cx: &mut gpui::App| ..)` to run
  GPUI work on the main thread from any thread. `AppHandle::global()` gets it
  anywhere.
* Backend modules (`managers/`, `commands/`, `shortcut/`, `settings.rs`,
  `actions.rs`, ...) are the Tauri backend with imports swapped. The former
  `#[tauri::command]` functions in `commands/*` and `shortcut/mod.rs` are now
  plain functions: **the UI calls them directly**, exactly where React called
  `commands.xxx()` from `src/bindings.ts` (camelCase → snake_case). Args that
  were `State<'_, T>` take `app.state::<T>()`.
* Events: the backend still `emit`s the same event names. Views subscribe via
  `ui::events::EventHub::global(cx)` and `ev.parse::<T>()`. Find names with
  `rg 'emit\(|impl_event!' src`.
* `src/ui/` is the front end (gpui-component 0.12, gpui-pre 0.3.15):
  * `ui::state::AppState` — settings snapshot entity; `AppState::apply(cx, |app| ...)`
    runs a backend setter off-thread then reloads and notifies observers.
  * `ui::spawn_backend` / `spawn_backend_async` — call any blocking/async
    backend function off the main thread and get the result back on it.
  * `ui::i18n::t("key.path")` / `t_with(key, &[("var", "x")])` — the React
    i18next JSON (`src-gpui/locales/*/translation.json`), same keys as React. Use it for
    every user-visible string; do not hardcode English.
  * `ui::widgets` — `settings_group`, `setting_row` (React `SettingsGroup`,
    `SettingContainer`).
  * gpui-component widgets: `Switch`, `Button`, `Select`, `Slider`, `Input`,
    `Dialog`, `Notification`, `Tooltip`, `Kbd`, `Progress`, `Tab`, ... Read
    their source under `~/.cargo/registry/src/*/gpui-component-0.12.0/src/`.
    GPUI itself: `~/.cargo/registry/src/*/gpui-pre-0.3.15/` (examples/ too).

## Rules for port work

* Parity with the React UI and Tauri behaviour is the goal: same settings,
  same strings, same states (loading/error/empty), same backend calls.
* Never block the main thread on backend work: model loads, downloads,
  device enumeration, DB queries and file IO go through `spawn_backend*`.
* Keep to the files you own. If you truly need a change in a shared file
  (`ui/mod.rs`, `ui/state.rs`, `ui/widgets.rs`, `ui/settings/mod.rs`,
  `runtime/*`, `lib.rs`), keep it small and additive and say so in your report.
* No screen capture is available to agents; verify with `cargo check`,
  `cargo clippy`, unit tests, and by running the binary and reading the log.
