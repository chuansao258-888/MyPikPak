//! LUP-B01 / LUP-B02 / LUP-B03 / LUP-B05 / LUP-B06 / LUP-B07: host pump that
//! drains upload admission, quota, refusal and periodic/final summary events
//! into `uploads.log` on the existing 2 s `start_diag_pump` cadence.
//!
//! No new poller is spawned; nothing is written while no upload runs.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use mypikpak_core::{
    sync::lock,
    transfers::{
        UploadCountersSnapshot, drain_upload_admission_diag, drain_upload_folder_stopped_diag,
        join_bounded_tokens, select_bounded_items, upload_counters_snapshot,
    },
};
use mypikpak_provider_pikpak::upload_diag::{
    StageStats, UploadWindowSnapshot, drain_quota_lines, drain_refusal_lines, has_window_activity,
    take_window,
};

use crate::limits::{DIAG_MAX_MESSAGE_BYTES, UPLOAD_SUMMARY_INTERVAL};
use crate::platform::diag::{DiagEvent, LogLevel, log_upload_event};

const QUOTA_EVENT_PREFIX_BYTES: usize = "op=upload.quota code=ok headers=".len();
const SUMMARY_EVENT_PREFIX_BASE: usize = "op=upload.summary code=".len();

/// Rendered upload summary payload for one 60 s window or end-of-run flush.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UploadSummary {
    pub(crate) is_final: bool,
    pub(crate) elapsed_ms: u64,
    pub(crate) queued: usize,
    pub(crate) active: usize,
    pub(crate) done: u64,
    pub(crate) failed: u64,
    pub(crate) bytes: u64,
    pub(crate) refusals: u64,
    pub(crate) retries: u64,
    pub(crate) wait_ms: u64,
    pub(crate) stages: StageStats,
}

pub(crate) struct UploadDiagTracker {
    running: bool,
    window_started: Option<Instant>,
    baseline_done: u64,
    baseline_failed: u64,
    baseline_bytes: u64,
    baseline_retries: u64,
    baseline_wait_ms: u64,
    summary_interval: Duration,
}

impl Default for UploadDiagTracker {
    fn default() -> Self {
        Self::new(UPLOAD_SUMMARY_INTERVAL)
    }
}

impl UploadDiagTracker {
    pub(crate) fn new(summary_interval: Duration) -> Self {
        Self {
            running: false,
            window_started: None,
            baseline_done: 0,
            baseline_failed: 0,
            baseline_bytes: 0,
            baseline_retries: 0,
            baseline_wait_ms: 0,
            summary_interval,
        }
    }

    pub(crate) fn tick(
        &mut self,
        now: Instant,
        counters: UploadCountersSnapshot,
        provider_active: bool,
        take_provider: impl FnOnce() -> UploadWindowSnapshot,
    ) -> Option<UploadSummary> {
        self.tick_inner(now, counters, provider_active, false, take_provider)
    }

    /// LUP-B01: flushes any active or un-emitted upload window as `code=final`
    /// on application exit; stays silent when no upload ran.
    pub(crate) fn flush_on_exit(
        &mut self,
        now: Instant,
        counters: UploadCountersSnapshot,
        provider_active: bool,
        take_provider: impl FnOnce() -> UploadWindowSnapshot,
    ) -> Option<UploadSummary> {
        self.tick_inner(now, counters, provider_active, true, take_provider)
    }

    fn tick_inner(
        &mut self,
        now: Instant,
        counters: UploadCountersSnapshot,
        provider_active: bool,
        force_final: bool,
        take_provider: impl FnOnce() -> UploadWindowSnapshot,
    ) -> Option<UploadSummary> {
        let open = counters.open();
        let has_delta = counters.done != self.baseline_done
            || counters.failed != self.baseline_failed
            || counters.bytes != self.baseline_bytes
            || counters.retries != self.baseline_retries
            || counters.wait_ms != self.baseline_wait_ms
            || provider_active;

        if open > 0 && !force_final {
            if !self.running {
                self.running = true;
                self.window_started = Some(now);
                return None;
            }
            let started = self.window_started.get_or_insert(now);
            let elapsed = now.saturating_duration_since(*started);
            if elapsed < self.summary_interval {
                return None;
            }
            let elapsed_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
            let provider = take_provider();
            let summary = self.build_summary(false, elapsed_ms, counters, provider);
            self.window_started = Some(now);
            self.record_baseline(counters);
            return Some(summary);
        }

        if !self.running && !has_delta && !(force_final && open > 0) {
            return None;
        }
        let elapsed_ms = self.window_started.map_or(0, |started| {
            u64::try_from(now.saturating_duration_since(started).as_millis()).unwrap_or(u64::MAX)
        });
        let provider = take_provider();
        let summary = self.build_summary(true, elapsed_ms, counters, provider);
        self.running = false;
        self.window_started = None;
        self.record_baseline(counters);
        Some(summary)
    }

    fn build_summary(
        &self,
        is_final: bool,
        elapsed_ms: u64,
        counters: UploadCountersSnapshot,
        provider: UploadWindowSnapshot,
    ) -> UploadSummary {
        let done = counters.done.saturating_sub(self.baseline_done);
        let failed = counters.failed.saturating_sub(self.baseline_failed);
        let bytes = counters.bytes.saturating_sub(self.baseline_bytes);
        let core_retries = counters.retries.saturating_sub(self.baseline_retries);
        let core_wait_ms = counters.wait_ms.saturating_sub(self.baseline_wait_ms);
        UploadSummary {
            is_final,
            elapsed_ms,
            queued: counters.queued,
            active: counters.active,
            done,
            failed,
            bytes,
            refusals: provider.refusals,
            retries: provider.retries.saturating_add(core_retries),
            wait_ms: provider.wait_ms.saturating_add(core_wait_ms),
            stages: provider.stages,
        }
    }

    fn record_baseline(&mut self, counters: UploadCountersSnapshot) {
        self.baseline_done = counters.done;
        self.baseline_failed = counters.failed;
        self.baseline_bytes = counters.bytes;
        self.baseline_retries = counters.retries;
        self.baseline_wait_ms = counters.wait_ms;
    }
}

static TRACKER: OnceLock<Mutex<UploadDiagTracker>> = OnceLock::new();

fn tracker() -> &'static Mutex<UploadDiagTracker> {
    TRACKER.get_or_init(|| Mutex::new(UploadDiagTracker::default()))
}

/// Called every 2 s by `wiring::start_diag_pump`. Always runs regardless of
/// `debug_enabled` (LUP-B07), and writes nothing while no upload is active.
pub(crate) fn pump() {
    pump_with_mode(
        crate::platform::clock::monotonic_now(),
        false,
        log_upload_event,
    );
}

/// Called once on application exit so the last upload window and `code=final`
/// are written before shutdown completes (LUP-B01 / LUP-B06).
pub(crate) fn pump_on_exit() {
    pump_with_mode(
        crate::platform::clock::monotonic_now(),
        true,
        log_upload_event,
    );
}

fn pump_with_mode(
    now: Instant,
    force_final: bool,
    mut emit: impl FnMut(LogLevel, &str, &DiagEvent<'_>),
) {
    for raw in drain_upload_admission_diag() {
        emit_kv_event(
            LogLevel::Info,
            "upload.admission",
            "ok",
            false,
            &raw,
            &mut emit,
        );
    }
    for raw in drain_upload_folder_stopped_diag() {
        let code = raw
            .strip_prefix("op=upload.folder_stopped code=")
            .unwrap_or(&raw);
        emit(
            LogLevel::Warn,
            "upload",
            &DiagEvent {
                op: "upload.folder_stopped",
                code,
                elapsed_ms: None,
                fields: &[],
            },
        );
    }
    for raw in drain_quota_lines() {
        emit_quota_line(&raw, &mut emit);
    }
    for raw in drain_refusal_lines() {
        emit_kv_event(
            LogLevel::Warn,
            "upload.refusal",
            "refused",
            true,
            &raw,
            &mut emit,
        );
    }
    let counters = upload_counters_snapshot();
    let provider_active = has_window_activity();
    let summary = {
        let mut guard = lock(tracker());
        if force_final {
            guard.flush_on_exit(now, counters, provider_active, take_window)
        } else {
            guard.tick(now, counters, provider_active, take_window)
        }
    };
    if let Some(summary) = summary {
        emit_summary(&summary, &mut emit);
    }
}

// reuse-ignore: emits always-on upload admission/refusal events into uploads.log; timeline::emit is debug-build playback parsing only
fn emit_kv_event(
    level: LogLevel,
    op: &'static str,
    default_code: &'static str,
    use_status_as_code: bool,
    raw: &str,
    emit: &mut impl FnMut(LogLevel, &str, &DiagEvent<'_>),
) {
    let fields: Vec<(&str, &str)> = raw
        .split_whitespace()
        .filter_map(|token| token.split_once('='))
        .collect();
    let code = if use_status_as_code {
        fields
            .iter()
            .find(|(key, _)| *key == "status")
            .map_or(default_code, |(_, value)| *value)
    } else {
        default_code
    };
    emit(
        level,
        "upload",
        &DiagEvent {
            op,
            code,
            elapsed_ms: None,
            fields: &fields,
        },
    );
}

// reuse-ignore: one quota line cut to the log limit; timeline emit parses playback marks
fn emit_quota_line(raw: &str, emit: &mut impl FnMut(LogLevel, &str, &DiagEvent<'_>)) {
    let max_payload = DIAG_MAX_MESSAGE_BYTES.saturating_sub(QUOTA_EVENT_PREFIX_BYTES);
    let bounded_owned;
    let payload = if raw.len() <= max_payload {
        raw
    } else {
        let mut min_rest: Option<&str> = None;
        let mut entries = Vec::new();
        for token in raw.split_whitespace() {
            if token.starts_with("min_rest=") && min_rest.is_none() {
                min_rest = Some(token);
            } else {
                entries.push(token);
            }
        }
        bounded_owned = join_bounded_tokens(min_rest, entries, max_payload);
        bounded_owned.as_str()
    };
    emit(
        LogLevel::Info,
        "upload",
        &DiagEvent {
            op: "upload.quota",
            code: "ok",
            elapsed_ms: None,
            fields: &[("headers", payload)],
        },
    );
}

pub(crate) fn emit_summary(
    summary: &UploadSummary,
    emit: &mut impl FnMut(LogLevel, &str, &DiagEvent<'_>),
) {
    let seconds = summary.elapsed_ms / 1_000;
    let files_per_min = if summary.elapsed_ms == 0 {
        "0.0".to_owned()
    } else {
        format!(
            "{:.1}",
            (summary.done as f64) * 60_000.0 / (summary.elapsed_ms as f64)
        )
    };
    let wait_s = format!("{:.1}", (summary.wait_ms as f64) / 1_000.0);
    let mut owned: Vec<(String, String)> = vec![
        ("seconds".to_owned(), seconds.to_string()),
        ("queued".to_owned(), summary.queued.to_string()),
        ("active".to_owned(), summary.active.to_string()),
        ("done".to_owned(), summary.done.to_string()),
        ("failed".to_owned(), summary.failed.to_string()),
        ("bytes".to_owned(), summary.bytes.to_string()),
        ("files_per_min".to_owned(), files_per_min),
        ("refusals".to_owned(), summary.refusals.to_string()),
        ("retries".to_owned(), summary.retries.to_string()),
        ("wait_s".to_owned(), wait_s),
    ];
    for (stage_name, hist) in summary.stages.stages() {
        if hist.count > 0 {
            owned.push((
                format!("{stage_name}_ms"),
                format!(
                    "{}/{}/{}/{}",
                    hist.count,
                    hist.median_ms(),
                    hist.p90_ms(),
                    hist.max_ms()
                ),
            ));
        }
    }
    let code = if summary.is_final { "final" } else { "ok" };
    let (mut bounded, omitted) = select_bounded_items(
        SUMMARY_EVENT_PREFIX_BASE + code.len(),
        DIAG_MAX_MESSAGE_BYTES,
        owned,
        |(key, value)| key.len() + 1 + value.len(),
    );
    if omitted > 0 {
        bounded.push(("more".to_owned(), omitted.to_string()));
    }
    let refs: Vec<(&str, &str)> = bounded
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    emit(
        LogLevel::Info,
        "upload",
        &DiagEvent {
            op: "upload.summary",
            code,
            elapsed_ms: None,
            fields: &refs,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::clock::monotonic_now;

    #[test]
    fn lup_b01_summary_emits_every_60s_and_final_on_end_and_silent_when_idle() {
        let t0 = monotonic_now();
        let mut tracker = UploadDiagTracker::new(Duration::from_secs(60));
        let idle = UploadCountersSnapshot::default();

        // Completely idle: nothing emitted.
        assert!(
            tracker
                .tick(t0, idle, false, UploadWindowSnapshot::default)
                .is_none()
        );
        assert!(
            tracker
                .tick(
                    t0 + Duration::from_secs(120),
                    idle,
                    false,
                    UploadWindowSnapshot::default
                )
                .is_none()
        );

        // Upload run starts at t0 + 122 s.
        let t_start = t0 + Duration::from_secs(122);
        let running_start = UploadCountersSnapshot {
            queued: 95,
            active: 5,
            done: 0,
            failed: 0,
            bytes: 0,
            retries: 0,
            wait_ms: 0,
        };
        assert!(
            tracker
                .tick(t_start, running_start, false, UploadWindowSnapshot::default)
                .is_none()
        );

        // At +58 s, still below the 60 s window.
        let running_mid = UploadCountersSnapshot {
            queued: 50,
            active: 5,
            done: 45,
            failed: 1,
            bytes: 23_000_000,
            retries: 1,
            wait_ms: 2_000,
        };
        assert!(
            tracker
                .tick(
                    t_start + Duration::from_secs(58),
                    running_mid,
                    true,
                    UploadWindowSnapshot::default
                )
                .is_none()
        );

        // At +60 s, periodic summary emits with full metrics.
        let running_60 = UploadCountersSnapshot {
            queued: 35,
            active: 5,
            done: 60,
            failed: 1,
            bytes: 30_000_000,
            retries: 1,
            wait_ms: 2_500,
        };
        let window_60 = tracker
            .tick(t_start + Duration::from_secs(60), running_60, true, || {
                UploadWindowSnapshot {
                    stages: StageStats::default(),
                    refusals: 2,
                    retries: 3,
                    wait_ms: 1_500,
                }
            })
            .expect("60 s summary emitted");
        assert!(!window_60.is_final);
        assert_eq!(window_60.elapsed_ms, 60_000);
        assert_eq!(window_60.queued, 35);
        assert_eq!(window_60.active, 5);
        assert_eq!(window_60.done, 60);
        assert_eq!(window_60.failed, 1);
        assert_eq!(window_60.bytes, 30_000_000);
        assert_eq!(window_60.refusals, 2);
        assert_eq!(window_60.retries, 4);
        assert_eq!(window_60.wait_ms, 4_000);

        let mut rendered = Vec::new();
        emit_summary(&window_60, &mut |level, target, event| {
            rendered.push((level, target.to_owned(), event.render()));
        });
        assert_eq!(rendered.len(), 1);
        assert_eq!(rendered[0].0, LogLevel::Info);
        assert_eq!(rendered[0].1, "upload");
        let line = &rendered[0].2;
        for expected in [
            "op=upload.summary",
            "code=ok",
            "seconds=60",
            "queued=35",
            "active=5",
            "done=60",
            "failed=1",
            "bytes=30000000",
            "files_per_min=60.0",
            "refusals=2",
            "retries=4",
            "wait_s=4.0",
        ] {
            assert!(line.contains(expected), "missing {expected}: {line}");
        }

        // Last upload ends 15 s later: final summary emits immediately.
        let finished = UploadCountersSnapshot {
            queued: 0,
            active: 0,
            done: 100,
            failed: 1,
            bytes: 50_000_000,
            retries: 1,
            wait_ms: 2_500,
        };
        let final_summary = tracker
            .tick(
                t_start + Duration::from_secs(75),
                finished,
                false,
                UploadWindowSnapshot::default,
            )
            .expect("final summary when last upload ends");
        assert!(final_summary.is_final);
        assert_eq!(final_summary.elapsed_ms, 15_000);
        assert_eq!(final_summary.queued, 0);
        assert_eq!(final_summary.active, 0);
        assert_eq!(final_summary.done, 40);
        assert_eq!(final_summary.failed, 0);
        assert_eq!(final_summary.bytes, 20_000_000);

        // Subsequent idle ticks emit nothing.
        assert!(
            tracker
                .tick(
                    t_start + Duration::from_secs(140),
                    finished,
                    false,
                    UploadWindowSnapshot::default
                )
                .is_none()
        );
    }

    #[test]
    fn lup_b07_levels_are_info_for_summary_quota_admission_and_warn_for_refusal() {
        let mut events = Vec::new();
        let mut collect = |level: LogLevel, target: &str, event: &DiagEvent<'_>| {
            events.push((level, target.to_owned(), event.render()));
        };
        emit_kv_event(
            LogLevel::Info,
            "upload.admission",
            "ok",
            false,
            "folders=2 files=10 bytes=4096 scan_ms=5 db_ms=3 engine_ms=1",
            &mut collect,
        );
        emit_quota_line("min_rest=999 ratelimit-quota-day-upload=1000", &mut collect);
        emit_kv_event(
            LogLevel::Warn,
            "upload.refusal",
            "refused",
            true,
            "stage=probe status=429 server_code=rate_limited retry_after=5 active=2 queued=10",
            &mut collect,
        );
        emit_summary(
            &UploadSummary {
                is_final: true,
                elapsed_ms: 10_000,
                queued: 0,
                active: 0,
                done: 10,
                failed: 0,
                bytes: 4_096,
                refusals: 1,
                retries: 1,
                wait_ms: 5_000,
                stages: StageStats::default(),
            },
            &mut collect,
        );
        assert_eq!(events.len(), 4);
        assert_eq!(events[0].0, LogLevel::Info);
        assert!(events[0].2.starts_with("op=upload.admission code=ok "));
        assert_eq!(events[1].0, LogLevel::Info);
        assert!(events[1].2.starts_with("op=upload.quota code=ok "));
        assert_eq!(events[2].0, LogLevel::Warn);
        assert!(events[2].2.starts_with("op=upload.refusal code=429 "));
        assert_eq!(events[3].0, LogLevel::Info);
        assert!(events[3].2.starts_with("op=upload.summary code=final "));
    }

    #[test]
    fn lup_b01_flush_on_exit_writes_final_window_and_stays_silent_when_idle() {
        let t0 = monotonic_now();
        let mut tracker = UploadDiagTracker::new(Duration::from_secs(60));
        let idle = UploadCountersSnapshot::default();
        assert!(
            tracker
                .flush_on_exit(t0, idle, false, UploadWindowSnapshot::default)
                .is_none(),
            "idle exit must not emit a summary"
        );

        let active = UploadCountersSnapshot {
            queued: 4,
            active: 2,
            done: 1,
            failed: 0,
            bytes: 1_024,
            retries: 0,
            wait_ms: 0,
        };
        assert!(
            tracker
                .tick(t0, active, false, UploadWindowSnapshot::default)
                .is_none()
        );
        let final_window = tracker
            .flush_on_exit(
                t0 + Duration::from_secs(12),
                UploadCountersSnapshot {
                    queued: 3,
                    active: 2,
                    done: 2,
                    failed: 0,
                    bytes: 4_096,
                    retries: 1,
                    wait_ms: 500,
                },
                true,
                UploadWindowSnapshot::default,
            )
            .expect("exit during active run must flush final summary");
        assert!(final_window.is_final);
        assert_eq!(final_window.elapsed_ms, 12_000);
        assert_eq!(final_window.done, 2);
        assert_eq!(final_window.bytes, 4_096);
    }

    #[test]
    fn lup_b02_quota_32_max_length_headers_and_summary_respect_diag_max_message_bytes() {
        // 32 headers of max length (64-char name + 64-char value) with min_rest.
        let mut raw_parts = Vec::with_capacity(33);
        for index in 0..32_usize {
            let prefix = format!("ratelimit-quota-{index:02}-");
            let name = format!("{prefix}{}", "x".repeat(64 - prefix.len()));
            let value = "9".repeat(64);
            raw_parts.push(format!("{name}={value}"));
        }
        raw_parts.push("min_rest=17".to_owned());
        let huge_raw = raw_parts.join(" ");

        let mut quota_lines = Vec::new();
        emit_quota_line(&huge_raw, &mut |_, _, event| {
            quota_lines.push(event.render());
        });
        assert_eq!(quota_lines.len(), 1);
        let qline = &quota_lines[0];
        assert!(
            qline.len() <= DIAG_MAX_MESSAGE_BYTES,
            "quota line {} exceeded {}: {qline}",
            qline.len(),
            DIAG_MAX_MESSAGE_BYTES
        );
        assert!(
            qline.starts_with("op=upload.quota code=ok headers=min_rest=17 "),
            "min_rest must come first: {qline}"
        );
        assert!(
            qline.contains(" more="),
            "omitted headers must be counted with more=<N>: {qline}"
        );
        assert_eq!(
            crate::platform::diag::sanitize_log_text(qline),
            *qline,
            "bounded quota line must not be truncated by sanitize_log_text"
        );

        // Oversized summary (all 6 stages with maximum u64 metrics) stays <= DIAG_MAX_MESSAGE_BYTES.
        let mut stages = StageStats::default();
        for hist in [
            &mut stages.probe,
            &mut stages.put,
            &mut stages.part,
            &mut stages.complete,
            &mut stages.poll,
            &mut stages.receipt,
        ] {
            hist.count = u64::MAX;
            hist.max_ms = u64::MAX;
        }
        let oversized = UploadSummary {
            is_final: true,
            elapsed_ms: u64::MAX,
            queued: usize::MAX,
            active: usize::MAX,
            done: u64::MAX,
            failed: u64::MAX,
            bytes: u64::MAX,
            refusals: u64::MAX,
            retries: u64::MAX,
            wait_ms: u64::MAX,
            stages,
        };
        let mut summary_lines = Vec::new();
        emit_summary(&oversized, &mut |_, _, event| {
            summary_lines.push(event.render());
        });
        assert_eq!(summary_lines.len(), 1);
        let sline = &summary_lines[0];
        assert!(
            sline.len() <= DIAG_MAX_MESSAGE_BYTES,
            "summary line {} exceeded {}: {sline}",
            sline.len(),
            DIAG_MAX_MESSAGE_BYTES
        );
        assert!(
            sline.contains(" more="),
            "omitted summary fields must be counted with more=<N>: {sline}"
        );
        assert_eq!(
            crate::platform::diag::sanitize_log_text(sline),
            *sline,
            "bounded summary line must not be truncated by sanitize_log_text"
        );
    }
}
