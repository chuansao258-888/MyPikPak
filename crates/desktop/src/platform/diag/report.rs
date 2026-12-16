use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};

use super::event::{DiagEvent, log_event};
use super::file_log::LogLevel;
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
    let level = if code == "ok" {
        LogLevel::Debug
    } else {
        LogLevel::Warn
    };
    log_event(
        level,
        "ipc",
        &DiagEvent {
            op: operation,
            code,
            elapsed_ms: Some(elapsed_ms),
            fields: &[],
        },
    );
}

pub fn record_detail(operation: &str, code: &str, detail: &str) {
    let level = if code == "ok" {
        LogLevel::Info
    } else {
        LogLevel::Warn
    };
    log_event(
        level,
        "diag",
        &DiagEvent {
            op: operation,
            code,
            elapsed_ms: None,
            fields: &[("detail", detail)],
        },
    );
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
