# AGENTS.md

Guidance for AI coding assistants working in this repository.

Handy (GPUI fork) is a Rust-only desktop speech-to-text app. All code lives in
`src-gpui/`. Read [src-gpui/PORTING.md](src-gpui/PORTING.md) before changing
anything: it explains the runtime layer that replaced Tauri, how the UI calls
backend functions, events, i18n and threading rules.

## Commands

Run from `src-gpui/`:

```sh
CMAKE_POLICY_VERSION_MINIMUM=3.5 cargo check
CMAKE_POLICY_VERSION_MINIMUM=3.5 cargo clippy --all-targets
CMAKE_POLICY_VERSION_MINIMUM=3.5 cargo test --lib
CMAKE_POLICY_VERSION_MINIMUM=3.5 cargo run
cargo fmt
```

## Rules

- Platforms: macOS and Linux. Windows code may remain behind `cfg(windows)`
  but is not built.
- Never block the GPUI main thread on backend work; use `ui::spawn_backend*`.
- Every user-visible string goes through `ui::i18n::t` with a key in
  `src-gpui/locales/en/translation.json`.
- Debug builds must not change system state (login items, permissions) unless
  explicitly asked; autostart is skipped in debug builds.
- Upstream reference for behaviour: https://github.com/cjpais/Handy
