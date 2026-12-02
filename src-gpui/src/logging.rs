//! Logging (replaces tauri-plugin-log): console, a rotating file, and the
//! debug panel's live viewer via the `log://log` event.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Mutex;

use crate::runtime::{AppHandle, Emitter};
use crate::{level_filter_from_u8, FILE_LOG_LEVEL, WEBVIEW_LOG_STREAMING};

const MAX_FILE_SIZE: u64 = 500_000;

struct Logger {
    console: env_filter::Filter,
    to_stderr: bool,
    file: Mutex<Option<(PathBuf, File)>>,
    app: AppHandle,
}

/// Payload of `log://log`, as tauri-plugin-log sent it (level 1=trace..5=error).
#[derive(Clone, serde::Serialize)]
struct LogRecordPayload {
    level: u8,
    message: String,
}

fn level_number(level: log::Level) -> u8 {
    match level {
        log::Level::Trace => 1,
        log::Level::Debug => 2,
        log::Level::Info => 3,
        log::Level::Warn => 4,
        log::Level::Error => 5,
    }
}

impl log::Log for Logger {
    fn enabled(&self, _metadata: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        let file_level = level_filter_from_u8(FILE_LOG_LEVEL.load(Ordering::Relaxed));
        let line = format!(
            "[{}][{}][{}] {}",
            chrono::Local::now().format("%Y-%m-%d][%H:%M:%S"),
            record.target(),
            record.level(),
            record.args()
        );

        if self.console.matches(record) {
            if self.to_stderr {
                eprintln!("{line}");
            } else {
                println!("{line}");
            }
        }

        if record.level() <= file_level {
            if let Ok(mut guard) = self.file.lock() {
                if let Some((path, file)) = guard.as_mut() {
                    let _ = writeln!(file, "{line}");
                    if file
                        .metadata()
                        .map(|m| m.len() > MAX_FILE_SIZE)
                        .unwrap_or(false)
                    {
                        // KeepOne: move the full file aside, start fresh.
                        let old = path.with_extension("log.old");
                        let _ = std::fs::rename(&*path, old);
                        if let Ok(f) = OpenOptions::new().create(true).append(true).open(&*path) {
                            *file = f;
                        }
                    }
                }
            }
        }

        // Skip our own event-bus target to avoid feedback loops.
        if WEBVIEW_LOG_STREAMING.load(Ordering::Relaxed)
            && record.level() <= file_level
            && !record.target().starts_with("handy_app_lib::runtime")
        {
            let _ = self.app.emit(
                "log://log",
                LogRecordPayload {
                    level: level_number(record.level()),
                    message: format!("[{}] {}", record.target(), record.args()),
                },
            );
        }
    }

    fn flush(&self) {
        if let Ok(mut guard) = self.file.lock() {
            if let Some((_, f)) = guard.as_mut() {
                let _ = f.flush();
            }
        }
    }
}

pub fn init(app: &AppHandle, console: env_filter::Filter, headless: bool) {
    let dir = crate::portable::app_log_dir(app).ok();
    let file = dir.and_then(|dir| {
        std::fs::create_dir_all(&dir).ok()?;
        let path = dir.join("handy.log");
        let f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok()?;
        Some((path, f))
    });
    let logger = Logger {
        console,
        to_stderr: headless,
        file: Mutex::new(file),
        app: app.clone(),
    };
    if log::set_boxed_logger(Box::new(logger)).is_ok() {
        log::set_max_level(log::LevelFilter::Trace);
    }
}
