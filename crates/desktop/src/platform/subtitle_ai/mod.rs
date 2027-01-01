//! The adapters behind `mypikpak_core::playback::subtitle_ai::ports`: sound,
//! speech, translation, and the parts on disk. SAI-R8: the one function that may
//! log for the AI subtitles is `log_step` in this file; it takes fixed texts and
//! numbers only (`sai_r8_logs_only_through_the_named_function`).
#![cfg(windows)]

pub mod computer;
pub mod fetch;
pub mod graphics;
pub mod hash;
pub mod llama;
pub mod store;
pub mod unpack;
pub mod whisper;

use mypikpak_domain::error::DomainError;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub fn log_step(
    op: &'static str,
    code: &'static str,
    elapsed_ms: Option<u64>,
    count: Option<u64>,
    exit_code: Option<i32>,
) {
    use crate::platform::diag::{DiagEvent, LogLevel, log_event};

    let count = count.map(|count| count.to_string());
    let exit_code = exit_code.map(|code| code.to_string());
    let mut fields: Vec<(&str, &str)> = Vec::new();
    if let Some(count) = count.as_deref() {
        fields.push(("count", count));
    }
    if let Some(exit_code) = exit_code.as_deref() {
        fields.push(("exit_code", exit_code));
    }
    log_event(
        LogLevel::Info,
        "subtitle_ai",
        &DiagEvent {
            op,
            code,
            elapsed_ms,
            fields: &fields,
        },
    );
}

/// Runs file work on the blocking pool. Dropping the future raises the flag, and
/// the work has to stop at its next look.
pub(crate) async fn cancellable<T: Send + 'static>(
    work: impl FnOnce(&AtomicBool) -> Result<T, DomainError> + Send + 'static,
) -> Result<T, DomainError> {
    struct Raise(Arc<AtomicBool>);
    impl Drop for Raise {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }
    let flag = Arc::new(AtomicBool::new(false));
    let _raise = Raise(flag.clone());
    mypikpak_core::tasks::spawn_blocking(move || work(&flag))
        .await
        .unwrap_or(Err(DomainError::StorageFailed))
}

/// Finds an executable by filename anywhere under `dir`.
pub(crate) fn find_exe(dir: &Path, name: &str) -> Option<PathBuf> {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let candidate = current.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
        if let Ok(entries) = std::fs::read_dir(&current) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                }
            }
        }
    }
    None
}
