use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};

use super::file_log::{LogLevel, log_line};
use crate::ipc::error::IpcError;

const OPERATIONS: [&str; 10] = [
    "transfer.pick_directory",
    "transfer.enqueue_download",
    "transfer.get_snapshot",
    "transfer.subscribe",
    "transfer.pause",
    "transfer.resume",
    "transfer.retry",
    "transfer.cancel",
    "transfer.remove",
    "transfer.reveal",
];

static COUNTS: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];

/// Stable event codes, counts and durations only; never paths or URLs.
pub fn record(operation: &str, code: &str, elapsed_ms: u64) {
    if let Some(index) = OPERATIONS.iter().position(|op| *op == operation) {
        COUNTS[index].fetch_add(1, Ordering::Relaxed);
    }
    if code == "ok" {
        log_line(
            LogLevel::Debug,
            "ipc",
            &format!("op={operation} code=ok elapsed_ms={elapsed_ms}"),
        );
    } else {
        log_line(
            LogLevel::Warn,
            "ipc",
            &format!("op={operation} code={code} elapsed_ms={elapsed_ms}"),
        );
    }
    if cfg!(debug_assertions) {
        eprintln!("mypikpak-diag op={operation} code={code} elapsed_ms={elapsed_ms}");
    }
}

pub fn record_detail(operation: &str, code: &str, detail: &str) {
    let level = if code == "ok" {
        LogLevel::Info
    } else {
        LogLevel::Warn
    };
    log_line(
        level,
        "diag",
        &format!("op={operation} code={code} detail={detail}"),
    );
    if cfg!(debug_assertions) {
        eprintln!("mypikpak-diag op={operation} code={code} detail={detail}");
    }
}

pub fn count(operation: &str) -> u64 {
    OPERATIONS
        .iter()
        .position(|op| *op == operation)
        .map(|index| COUNTS[index].load(Ordering::Relaxed))
        .unwrap_or(0)
}

pub fn report<T>(operation: &'static str, started: Instant, result: &Result<T, IpcError>) {
    let code = match result {
        Ok(_) => "ok",
        Err(error) => error.code,
    };
    record(operation, code, started.elapsed().as_millis() as u64);
}
