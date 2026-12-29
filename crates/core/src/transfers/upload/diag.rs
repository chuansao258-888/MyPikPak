//! LUP-B01 / LUP-B04 / LUP-B05: upload-only runtime counters and redacted
//! admission diagnostics exposed to the provider and desktop host without any
//! file I/O in core (mirrors `storage-sqlite::drain_writer_watch`).

use std::sync::{
    OnceLock,
    atomic::{AtomicU64, AtomicUsize, Ordering},
};

use crate::shared::bounded_ring::BoundedRing;

#[derive(Default)]
struct UploadCounters {
    queued: AtomicUsize,
    active: AtomicUsize,
    done: AtomicU64,
    failed: AtomicU64,
    bytes: AtomicU64,
    retries: AtomicU64,
    wait_ms: AtomicU64,
}

static COUNTERS: OnceLock<UploadCounters> = OnceLock::new();
static ADMISSION_RING: BoundedRing = BoundedRing::new(crate::limits::UPLOAD_ADMISSION_DIAG_CAP);
static FOLDER_STOPPED_RING: BoundedRing =
    BoundedRing::new(crate::limits::UPLOAD_ADMISSION_DIAG_CAP);

fn counters() -> &'static UploadCounters {
    COUNTERS.get_or_init(UploadCounters::default)
}

/// Process-wide snapshot of upload-only counters (downloads are never included).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UploadCountersSnapshot {
    pub queued: usize,
    pub active: usize,
    pub done: u64,
    pub failed: u64,
    pub bytes: u64,
    pub retries: u64,
    pub wait_ms: u64,
}

impl UploadCountersSnapshot {
    /// Currently open uploads (`queued + active`), used by LUP-B04 to decide
    /// whether per-file stage lines are emitted.
    pub fn open(self) -> usize {
        self.queued.saturating_add(self.active)
    }
}

/// Metrics of one upload drop or picker admission (LUP-B05).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UploadAdmissionMetrics {
    pub folders: usize,
    pub files: usize,
    pub bytes: u64,
    pub scan_ms: u64,
    pub db_ms: u64,
    pub engine_ms: u64,
}

/// Reads the current upload-only counters without touching the transfer actor.
pub fn upload_counters_snapshot() -> UploadCountersSnapshot {
    let state = counters();
    UploadCountersSnapshot {
        queued: state.queued.load(Ordering::Relaxed),
        active: state.active.load(Ordering::Relaxed),
        done: state.done.load(Ordering::Relaxed),
        failed: state.failed.load(Ordering::Relaxed),
        bytes: state.bytes.load(Ordering::Relaxed),
        retries: state.retries.load(Ordering::Relaxed),
        wait_ms: state.wait_ms.load(Ordering::Relaxed),
    }
}

/// Takes and returns all buffered upload admission lines (LUP-B05).
// reuse-ignore: upload admission ring drain in core; mirrors storage-sqlite writer_watch::drain without coupling crates
pub fn drain_upload_admission_diag() -> Vec<String> {
    ADMISSION_RING.drain()
}

/// Takes and returns all buffered folder-stop reasons (LC-118 R4).
// reuse-ignore: upload folder-stop ring drain in core; mirrors drain_upload_admission_diag
pub fn drain_upload_folder_stopped_diag() -> Vec<String> {
    FOLDER_STOPPED_RING.drain()
}

/// Test-only seam allowing provider tests to exercise the LUP-B04 open-count gate
/// without standing up 200+ full transfer tasks.
#[doc(hidden)]
pub fn set_upload_open_counts_for_test(queued: usize, active: usize) {
    set_upload_open_counts(queued, active);
}

pub(in crate::transfers) fn set_upload_open_counts(queued: usize, active: usize) {
    let state = counters();
    state.queued.store(queued, Ordering::Relaxed);
    state.active.store(active, Ordering::Relaxed);
}

pub(in crate::transfers) fn record_upload_done() {
    counters().done.fetch_add(1, Ordering::Relaxed);
}

pub(in crate::transfers) fn record_upload_failed() {
    counters().failed.fetch_add(1, Ordering::Relaxed);
}

pub(in crate::transfers) fn record_upload_bytes(delta: u64) {
    if delta > 0 {
        counters().bytes.fetch_add(delta, Ordering::Relaxed);
    }
}

pub(in crate::transfers) fn record_upload_retry() {
    counters().retries.fetch_add(1, Ordering::Relaxed);
}

pub(in crate::transfers) fn record_upload_wait_ms(ms: u64) {
    if ms > 0 {
        counters().wait_ms.fetch_add(ms, Ordering::Relaxed);
    }
}

/// Formats one redacted LUP-B05 admission payload (counts and ms only; never a
/// folder name, file name, path, id or account).
pub(in crate::transfers) fn format_admission_metrics(metrics: UploadAdmissionMetrics) -> String {
    format!(
        "folders={} files={} bytes={} scan_ms={} db_ms={} engine_ms={}",
        metrics.folders,
        metrics.files,
        metrics.bytes,
        metrics.scan_ms,
        metrics.db_ms,
        metrics.engine_ms,
    )
}

pub(in crate::transfers) fn record_upload_admission(metrics: UploadAdmissionMetrics) {
    ADMISSION_RING.record(format_admission_metrics(metrics));
}

/// Formats one redacted LC-118 R4 folder-stop line (reason only; never a
/// folder name, file name, path, id or account).
pub(in crate::transfers) fn format_folder_stopped(reason: &str) -> String {
    format!("op=upload.folder_stopped code={reason}")
}

pub(in crate::transfers) fn record_folder_stopped(reason: &str) {
    FOLDER_STOPPED_RING.record(format_folder_stopped(reason));
}

/// LUP-B01 / LUP-B02: keeps the longest subset of items whose serialized bytes
/// fit within `max_bytes` starting from `base_len` (counting a 1-byte space
/// separator whenever `used > 0`), reserving space for a trailing `more=<N>`
/// marker whenever any item is omitted. Returns `(kept, omitted)`.
pub fn select_bounded_items<T>(
    base_len: usize,
    max_bytes: usize,
    items: Vec<T>,
    item_len: impl Fn(&T) -> usize,
) -> (Vec<T>, usize) {
    let total = items.len();
    let mut kept = Vec::with_capacity(total);
    let mut used = base_len;
    let mut omitted = 0_usize;
    for (index, item) in items.into_iter().enumerate() {
        let sep = usize::from(used > 0);
        let len = item_len(&item);
        let remaining_after = total.saturating_sub(index + 1);
        let worst_more = omitted.saturating_add(remaining_after);
        let reserve = if worst_more > 0 {
            6 + (worst_more.checked_ilog10().unwrap_or(0) as usize) + 1
        } else {
            0
        };
        if used + sep + len + reserve <= max_bytes {
            used += sep + len;
            kept.push(item);
        } else {
            omitted += 1;
        }
    }
    (kept, omitted)
}

/// LUP-B02: renders an optional leading token (such as `min_rest=<n>`) followed
/// by space-separated items within `max_bytes`, appending `more=<N>` for any
/// items that did not fit.
pub fn join_bounded_tokens<S: AsRef<str>>(
    leading: Option<&str>,
    items: Vec<S>,
    max_bytes: usize,
) -> String {
    let mut out = leading.map(str::to_owned).unwrap_or_default();
    let (kept, omitted) =
        select_bounded_items(out.len(), max_bytes, items, |item| item.as_ref().len());
    for item in kept {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(item.as_ref());
    }
    if omitted > 0 {
        let suffix = format!("more={omitted}");
        let sep = usize::from(!out.is_empty());
        if out.len() + sep + suffix.len() <= max_bytes {
            if sep > 0 {
                out.push(' ');
            }
            out.push_str(&suffix);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lup_b05_format_admission_has_only_counts_and_stage_ms() {
        let line = format_admission_metrics(UploadAdmissionMetrics {
            folders: 3,
            files: 2_400,
            bytes: 1_248_000_000,
            scan_ms: 145,
            db_ms: 32,
            engine_ms: 11,
        });
        assert_eq!(
            line,
            "folders=3 files=2400 bytes=1248000000 scan_ms=145 db_ms=32 engine_ms=11"
        );
    }

    #[test]
    fn lup_b04_open_count_sums_queued_and_active_uploads() {
        let snap = UploadCountersSnapshot {
            queued: 195,
            active: 6,
            ..Default::default()
        };
        assert_eq!(snap.open(), 201);
    }

    #[test]
    fn lc118_a_stop_is_written_to_the_upload_log() {
        let line = format_folder_stopped("storage_failed");
        assert_eq!(line, "op=upload.folder_stopped code=storage_failed");
        let _ = drain_upload_folder_stopped_diag();
        record_folder_stopped("storage_failed");
        assert_eq!(
            drain_upload_folder_stopped_diag(),
            vec!["op=upload.folder_stopped code=storage_failed"]
        );
        assert!(drain_upload_folder_stopped_diag().is_empty());
    }
}
