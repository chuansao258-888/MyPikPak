//! VWR-B13 (PERF-V1 Phase 0): debug-only switch-timeline state machine.
//!
//! One open attempt per window: `playback_switch_start` (the step/select IPC
//! ingress) opens an attempt and `playback_switch_return` closes it. Core
//! milestones route to the window's current open attempt; native marks are
//! attributed by player instance id, bound in the controller right before
//! `loadfile`, so an old or failed candidate's events never join the new
//! attempt's timeline. Two overlapping switch IPCs for one window flag both
//! attempts `overlapped=1` so downstream statistics exclude them. Lines share
//! the cold-open timeline's ring and `t_ms` is relative to `switch_ipc_start`.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use super::playback_timeline::{emit, offset_ms};

struct Attempt {
    request: u64,
    window: String,
    origin: Instant,
    /// Player instance bound for this switch, replaced on a same-generation
    /// retry so the failed candidate's marks are dropped (VWR-B13).
    instance: Option<u64>,
    /// Instance whose first `PLAYBACK_RESTART` already emitted `first_frame`.
    first_frame_for: Option<u64>,
    closed: bool,
    overlapped: bool,
}

impl Attempt {
    fn line(&self, mark: &str, at: Instant, source: Option<&str>) -> String {
        let t_ms = offset_ms(at, self.origin);
        let mut out = format!(
            "mypikpak-diag op=playback_timeline mark={mark} t_ms={t_ms} switch={} window={}",
            self.request, self.window
        );
        if let Some(source) = source {
            out.push_str(" source=");
            out.push_str(source);
        }
        if self.overlapped {
            out.push_str(" overlapped=1");
        }
        out
    }
}

struct SwitchTimeline {
    next_request: u64,
    /// Window label -> id of its newest attempt (open or closed-but-current).
    current: HashMap<String, u64>,
    attempts: HashMap<u64, Attempt>,
}

impl SwitchTimeline {
    fn new() -> Self {
        Self {
            next_request: 1,
            current: HashMap::new(),
            attempts: HashMap::new(),
        }
    }
}

static SWITCH: std::sync::LazyLock<Mutex<SwitchTimeline>> =
    std::sync::LazyLock::new(|| Mutex::new(SwitchTimeline::new()));

fn state() -> MutexGuard<'static, SwitchTimeline> {
    mypikpak_core::sync::lock(&SWITCH)
}

/// Opens a new attempt for `window` and returns its internal request id.
pub fn playback_switch_start(window: &str) -> u64 {
    let now = crate::platform::clock::monotonic_now();
    let mut guard = state();
    let request = guard.next_request;
    guard.next_request += 1;
    let mut lines = Vec::new();
    let mut overlapped = false;
    if let Some(prior) = guard.current.insert(window.to_owned(), request)
        && let Some(mut prev) = guard.attempts.remove(&prior)
        && !prev.closed
    {
        prev.overlapped = true;
        overlapped = true;
        lines.push(prev.line("switch_overlapped", now, None));
    }
    let attempt = Attempt {
        request,
        window: window.to_owned(),
        origin: now,
        instance: None,
        first_frame_for: None,
        closed: false,
        overlapped,
    };
    lines.push(attempt.line("switch_ipc_start", now, None));
    guard.attempts.insert(request, attempt);
    emit(lines);
    request
}

/// Binds the player instance that is about to receive this switch's
/// `loadfile`; a rebind (same-generation retry after a failed candidate)
/// replaces the previous instance so its marks are dropped.
pub fn playback_switch_bind(window: &str, instance: u64) {
    let mut guard = state();
    let Some(&request) = guard.current.get(window) else {
        return;
    };
    if let Some(attempt) = guard.attempts.get_mut(&request)
        && !attempt.closed
    {
        attempt.instance = Some(instance);
    }
}

/// Closes the attempt owned by the returning switch IPC. Marks that arrive
/// later for the same (still-current) attempt are still printed; a stale
/// request id only drops its own record.
pub fn playback_switch_return(window: &str, request: u64) {
    let now = crate::platform::clock::monotonic_now();
    let mut guard = state();
    if guard
        .current
        .get(window)
        .is_none_or(|&current| current != request)
    {
        guard.attempts.remove(&request);
        return;
    }
    let Some(attempt) = guard.attempts.get_mut(&request) else {
        return;
    };
    if attempt.closed {
        return;
    }
    emit([attempt.line("switch_ipc_return", now, None)]);
    attempt.closed = true;
}

/// Routes a native mark (loadfile_sent / file_loaded / first_frame) to the
/// attempt bound to `instance`; unbound or superseded instances are dropped.
/// `first_frame` fires once per attempt and bound instance.
pub fn playback_switch_native_mark(instance: u64, mark: &str) {
    let now = crate::platform::clock::monotonic_now();
    let mut guard = state();
    let Some(attempt) = guard
        .attempts
        .values_mut()
        .find(|attempt| attempt.instance == Some(instance))
    else {
        return;
    };
    if mark == "first_frame" {
        if attempt.first_frame_for == Some(instance) {
            return;
        }
        attempt.first_frame_for = Some(instance);
    }
    emit([attempt.line(mark, now, None)]);
}

fn core_mark(window: &str, mark: &str, source: Option<&str>) {
    let now = crate::platform::clock::monotonic_now();
    let guard = state();
    let Some(&request) = guard.current.get(window) else {
        return;
    };
    let Some(attempt) = guard.attempts.get(&request) else {
        return;
    };
    if attempt.closed && !matches!(mark, "switch_old_released" | "subtitle_auto_done") {
        return;
    }
    emit([attempt.line(mark, now, source)]);
}

/// Test/support reset paired with `reset_timeline` in the parent module.
pub fn reset() {
    *state() = SwitchTimeline::new();
}

/// Unique per `Player` instance so native events can be attributed to the
/// switch attempt that bound them (VWR-B13). Release ids are inert (the
/// facades drop every mark anyway).
pub fn next_instance_id() -> u64 {
    static NEXT_INSTANCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT_INSTANCE.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
}

/// Core-facing port implementation; releases compile to the no-op twin in the
/// parent module.
pub struct PlaybackSwitchDiag;

impl mypikpak_core::playback::PlaybackDiag for PlaybackSwitchDiag {
    fn switch_resolve_done(&self, window: &str, source: &'static str) {
        core_mark(window, "switch_resolve_done", Some(source));
    }
    fn switch_started(&self, window: &str) {
        core_mark(window, "switch_started", None);
    }
    fn switch_committed(&self, window: &str) {
        core_mark(window, "switch_committed", None);
    }
    fn switch_old_released(&self, window: &str) {
        core_mark(window, "switch_old_released", None);
    }
    fn subtitle_auto_done(&self, key: &mypikpak_domain::playback::SessionKey) {
        if key.generation == 1 {
            super::playback_timeline_mark("subtitle_auto_done");
        } else {
            core_mark(&key.window_label.0, "subtitle_auto_done", None);
        }
    }
    fn controller_release_outcome(&self, outcome: &'static str) {
        emit([format!(
            "mypikpak-diag op=playback_controller_release outcome={outcome}"
        )]);
    }
    // reuse-ignore: debug twin of PlaybackSwitchDiag; the release impl lives in timeline.rs
    fn subtitle_choice_refused(&self, kind: &str) {
        // Kind only: never a name or an id.
        crate::platform::diag::record_detail("playback.subtitle_choice", "store_refused", kind);
    }
}
