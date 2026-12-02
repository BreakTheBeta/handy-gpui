# Handy (GPUI)

**A free, open source, offline speech-to-text app — rebuilt natively in Rust with [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui).**

This is a fork of [cjpais/Handy](https://github.com/cjpais/Handy). Upstream is a
Tauri app (Rust backend + React webview). This fork keeps Handy's Rust backend
and replaces the webview with a GPUI front end, for faster startup and lower
overhead: no browser engine, no IPC bridge, one native process.

Targets: **macOS** and **Linux** (X11 and Wayland).

## How it works

1. **Press** a keyboard shortcut (hold to talk, or tap to toggle)
2. **Speak**
3. **Release** — Handy transcribes locally (Whisper, Parakeet and more via transcribe.cpp)
4. **Get** the text pasted into whatever app you're using

Everything runs on your machine. Silence is filtered with Silero VAD; GPU
acceleration is used when available (Metal on Apple Silicon, Vulkan on Linux).

## Build and run

Requirements: Rust (the toolchain pinned in `src-gpui/rust-toolchain.toml` is
installed automatically by rustup) and CMake. Linux also needs the X11/Wayland,
ALSA and Vulkan development packages (see `.github/workflows/ci.yml`).

```sh
cd src-gpui
CMAKE_POLICY_VERSION_MINIMUM=3.5 cargo run            # debug build
CMAKE_POLICY_VERSION_MINIMUM=3.5 cargo test --lib     # unit tests
```

GPUI's Metal shaders compile at launch by default (the `runtime-shaders`
feature) so you don't need Xcode's Metal Toolchain. For release builds install
it (`xcodebuild -downloadComponent MetalToolchain`) and build with
`--no-default-features` for precompiled shaders.

Data lives under `com.breakthebeta.rusty-hand` (e.g.
`~/Library/Application Support/com.breakthebeta.rusty-hand`), separate from upstream
Handy. Set `HANDY_SHARE_TAURI_DATA=1` to reuse an installed upstream Handy's
data and downloaded models (don't run both at once).

## CLI

```sh
rusty-hand --toggle-transcription    # toggle recording in the running instance
rusty-hand --toggle-post-process     # toggle recording with post-processing
rusty-hand --cancel                  # cancel the current operation
rusty-hand --start-hidden            # start without the settings window
rusty-hand --no-tray                 # start without the tray icon
rusty-hand --debug                   # debug mode with verbose logging
rusty-hand --transcribe-file a.wav   # headless one-shot transcription (see --help)
```

Debug mode in the app: `Cmd+Shift+D` (macOS) / `Ctrl+Shift+D` (Linux).

### Transcription hook

Put an executable at `hooks/transcription` in the app data folder. Handy writes
the text to its stdin (after any LLM post-processing) and pastes its stdout. If
the hook fails or takes longer than 30 seconds, the original text is pasted.

## Repository layout

```
src-gpui/
  src/runtime/   small Tauri replacement: AppHandle, events, paths, store…
  src/ui/        GPUI front end (settings window, overlay, onboarding)
  src/managers/  audio, models, transcription, history (from upstream)
  locales/       UI translations (i18next JSON)
  resources/     sounds, tray icons, bundled models
```

See [src-gpui/PORTING.md](src-gpui/PORTING.md) for architecture notes and
[CONTRIBUTING_TRANSLATIONS.md](CONTRIBUTING_TRANSLATIONS.md) for translations.

## License

MIT — see [LICENSE](LICENSE). Handy was created by
[CJ Pais](https://github.com/cjpais) and contributors; this fork keeps their
backend and translations.
