//! Throwaway thumbnail-fetch diagnostics (diag/thumb-fetch).
//!
//! The content plane collapses every `reqwest::Error` into the unit
//! `TransportError`, so the release log can only say `err=NetworkFailed`
//! and cannot tell a connect timeout from a read timeout or a reset. This
//! ring keeps a few redacted lines (CDN host + byte range + reqwest error
//! classification only) that the desktop host drains into the rolling file
//! log right after a failed thumbnail fetch.
//!
//! SECURITY: never store the signed URL here. Only `host` (a public CDN
//! hostname) and the requested byte window are recorded; path and query —
//! the signature — are dropped at the call site.
//!
//! Remove this module once the thumbnail fetch failure is understood.

use std::sync::{Mutex, OnceLock};

const CAP: usize = 64;

fn ring() -> &'static Mutex<std::collections::VecDeque<String>> {
    static RING: OnceLock<Mutex<std::collections::VecDeque<String>>> = OnceLock::new();
    RING.get_or_init(|| Mutex::new(std::collections::VecDeque::new()))
}

/// Records one redacted diagnostic line, keeping the newest `CAP` entries.
pub fn record(line: String) {
    let Ok(mut q) = ring().lock() else {
        return;
    };
    if q.len() == CAP {
        q.pop_front();
    }
    q.push_back(line);
}

/// Takes and returns all buffered lines (the desktop logs them under the
/// `thumb` target so they reach `mypikpak.log`).
pub fn drain() -> Vec<String> {
    let Ok(mut q) = ring().lock() else {
        return Vec::new();
    };
    q.drain(..).collect()
}

/// Classifies a `reqwest::Error` into a stable, non-secret token.
pub fn kind(err: &reqwest::Error) -> &'static str {
    if err.is_connect() {
        "connect"
    } else if err.is_request() {
        "request"
    } else if err.is_body() {
        // Covers read-idle timeouts: a stalled stream surfaces here, not in
        // `is_timeout`, on the content plane (no overall timeout).
        "body"
    } else if err.is_timeout() {
        "timeout"
    } else if err.is_status() {
        "status"
    } else if err.is_decode() {
        "decode"
    } else {
        "other"
    }
}
