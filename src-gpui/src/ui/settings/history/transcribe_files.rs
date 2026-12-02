//! React `settings/history/transcribeFiles.ts`: add audio/video files to
//! History and queue their transcription, from the file picker or a drop.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{App, AppContext as _, Entity, Global};

use crate::managers::transcription_jobs::TranscriptionJobManager;
use crate::runtime::AppHandle;
use crate::ui::i18n::{t, t_with};
use crate::ui::settings::debug::controls::notify;

/// What the file picker offers. Dropped files of any type are still tried.
pub const MEDIA_EXTENSIONS: &[&str] = &[
    "mp3", "m4a", "aac", "wav", "flac", "ogg", "oga", "opus", "aif", "aiff", "mp4", "m4v", "mov",
    "webm",
];

/// A file being read before it is added to History.
#[derive(Clone)]
pub struct FileRead {
    pub id: u64,
    pub name: String,
}

/// Files being read, newest first. A long file takes a while to read, and
/// History shows these in the meantime (React `useFileReadsStore`).
#[derive(Default)]
pub struct FileReads {
    pub reads: Vec<FileRead>,
    next_id: u64,
}

struct GlobalReads(Entity<FileReads>);
impl Global for GlobalReads {}

impl FileReads {
    pub fn global(cx: &mut App) -> Entity<FileReads> {
        if let Some(g) = cx.try_global::<GlobalReads>() {
            return g.0.clone();
        }
        let e = cx.new(|_| FileReads::default());
        cx.set_global(GlobalReads(e.clone()));
        e
    }
}

pub fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// Adds each file to History and queues it to be transcribed, one after
/// another. Unreadable files get their own notice.
///
/// Usable from anywhere (e.g. a window-wide drop target).
pub fn transcribe_files(paths: Vec<PathBuf>, cx: &mut App) {
    if paths.is_empty() {
        return;
    }
    let reads_entity = FileReads::global(cx);
    let ids: Vec<u64> = reads_entity.update(cx, |r, cx| {
        let new: Vec<FileRead> = paths
            .iter()
            .map(|p| {
                let read = FileRead {
                    id: r.next_id,
                    name: file_name(p),
                };
                r.next_id += 1;
                read
            })
            .collect();
        let ids = new.iter().map(|r| r.id).collect();
        // Reversed: each file lands in History above the one before it.
        let mut reads: Vec<FileRead> = new.into_iter().rev().collect();
        reads.append(&mut r.reads);
        r.reads = reads;
        cx.notify();
        ids
    });

    cx.spawn(async move |cx| {
        for (path, id) in paths.into_iter().zip(ids) {
            let p = path.clone();
            // Its audio is read in full before it appears in History.
            let handle = crate::runtime::async_runtime::spawn(async move {
                let app = AppHandle::global().clone();
                let jobs = app.state::<Arc<TranscriptionJobManager>>();
                crate::commands::history::transcribe_file(jobs, p.to_string_lossy().into_owned())
                    .await
            });
            let result = handle.await.unwrap_or_else(|e| Err(e.to_string()));
            cx.update(|cx| {
                reads_entity.update(cx, |r, cx| {
                    r.reads.retain(|read| read.id != id);
                    cx.notify();
                });
                if let Err(e) = result {
                    log::error!("Failed to transcribe {}: {e}", path.display());
                    notify(
                        cx,
                        t_with(
                            "settings.history.fileUnsupported",
                            &[("name", &file_name(&path))],
                        ),
                        false,
                    );
                }
            });
        }
    })
    .detach();
}

/// Asks for files to transcribe (React `pickAndTranscribeFiles`).
pub fn pick_and_transcribe_files(cx: &mut App) {
    let dialog = rfd::AsyncFileDialog::new()
        .add_filter(t("settings.history.mediaFiles"), MEDIA_EXTENSIONS)
        .pick_files();
    cx.spawn(async move |cx| {
        let Some(files) = dialog.await else {
            return;
        };
        let paths: Vec<PathBuf> = files.into_iter().map(|f| f.path().to_path_buf()).collect();
        cx.update(|cx| transcribe_files(paths, cx));
    })
    .detach();
}
