//! Single instance over a Unix socket (replaces tauri-plugin-single-instance).
//!
//! The first process binds the socket. A later one connects, sends its
//! arguments as one line, and exits; the first then acts on them.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

use crate::cli::CliArgs;
use crate::runtime::AppHandle;

pub enum Outcome {
    Primary(UnixListener),
    Forwarded,
}

fn socket_path() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    // HANDY_INSTANCE_ID lets several dev builds run side by side.
    let suffix = std::env::var("HANDY_INSTANCE_ID")
        .map(|id| format!("-{id}"))
        .unwrap_or_default();
    base.join(format!("{}{suffix}.sock", crate::runtime::path::IDENTIFIER))
}

pub fn acquire(_args: &CliArgs) -> Outcome {
    let path = socket_path();
    if let Ok(mut stream) = UnixStream::connect(&path) {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let _ = writeln!(
            stream,
            "{}",
            serde_json::to_string(&args).unwrap_or_default()
        );
        return Outcome::Forwarded;
    }
    let _ = std::fs::remove_file(&path);
    match UnixListener::bind(&path) {
        Ok(listener) => Outcome::Primary(listener),
        Err(e) => {
            log::warn!("Single-instance socket unavailable ({e}); continuing without it");
            // Bind a throwaway listener so the caller's type is satisfied.
            let fallback =
                std::env::temp_dir().join(format!("handy-gpui-{}.sock", std::process::id()));
            Outcome::Primary(UnixListener::bind(fallback).expect("bind fallback socket"))
        }
    }
}

pub fn serve(app: AppHandle, listener: UnixListener) {
    std::thread::Builder::new()
        .name("single-instance".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut line = String::new();
                if BufReader::new(stream).read_line(&mut line).is_err() {
                    continue;
                }
                let args: Vec<String> = serde_json::from_str(line.trim()).unwrap_or_default();
                handle_args(&app, &args);
            }
        })
        .expect("spawn single-instance thread");
}

fn handle_args(app: &AppHandle, args: &[String]) {
    if args.iter().any(|a| a == "--toggle-transcription") {
        crate::signal_handle::send_transcription_input(app, "transcribe", "CLI");
    } else if args.iter().any(|a| a == "--toggle-post-process") {
        crate::signal_handle::send_transcription_input(app, "transcribe_with_post_process", "CLI");
    } else if args.iter().any(|a| a == "--cancel") {
        crate::utils::cancel_current_operation(app);
    } else {
        #[cfg(target_os = "macos")]
        crate::tray::recreate_tray_icon(app);
        crate::show_main_window(app);
    }
}
