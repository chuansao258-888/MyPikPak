//! LUP-B01 / LUP-B02 / LUP-B03: fixed-memory upload stage histograms, validated
//! `ratelimit-*` quota header tracker, and rate-limited refusal recorder.
//!
//! Every structure here uses fixed-size arrays or a small capped map so a run
//! of one million files never grows memory. Only counts, durations, status
//! codes, safe server codes, and validated `ratelimit-*` headers are stored —
//! never file names, paths, ids, urls, keys, tokens, sessions or accounts.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use mypikpak_core::{bounded_ring::BoundedRing, sync::lock, transfers::upload_counters_snapshot};

use crate::api_diag::safe_server_code;
use crate::platform::clock::monotonic_now;
use crate::transport::classify::is_upload_refusal_status;
use crate::transport::tuning::{
    UPLOAD_DIAG_RING_CAP, UPLOAD_LATENCY_BUCKET_BOUNDS_MS, UPLOAD_QUOTA_FIELD_MAX_CHARS,
    UPLOAD_QUOTA_HEADER_CAP, UPLOAD_QUOTA_INTERVAL, UPLOAD_QUOTA_LINE_MAX_BYTES,
    UPLOAD_REFUSAL_MAX_PER_MIN, UPLOAD_REFUSAL_WINDOW, UPLOAD_STAGE_COUNT,
};

/// Outcome classification fed into the per-stage accumulator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StageOutcome {
    Ok,
    /// Normal polling wait (e.g. `poll` returning pending), not an error retry.
    PollPending,
    Retry,
    Fail,
}

/// Fixed-bucket latency histogram for one upload stage (zero heap allocations).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageHistogram {
    pub count: u64,
    pub failures: u64,
    pub retries: u64,
    pub max_ms: u64,
    buckets: [u64; UPLOAD_LATENCY_BUCKET_BOUNDS_MS.len()],
}

impl Default for StageHistogram {
    fn default() -> Self {
        Self {
            count: 0,
            failures: 0,
            retries: 0,
            max_ms: 0,
            buckets: [0; UPLOAD_LATENCY_BUCKET_BOUNDS_MS.len()],
        }
    }
}

impl StageHistogram {
    pub(crate) fn record(&mut self, elapsed_ms: u64, outcome: StageOutcome) {
        self.count = self.count.saturating_add(1);
        if elapsed_ms > self.max_ms {
            self.max_ms = elapsed_ms;
        }
        match outcome {
            StageOutcome::Fail => self.failures = self.failures.saturating_add(1),
            StageOutcome::Retry => self.retries = self.retries.saturating_add(1),
            StageOutcome::Ok | StageOutcome::PollPending => {}
        }
        for (bound, bucket) in UPLOAD_LATENCY_BUCKET_BOUNDS_MS
            .iter()
            .zip(self.buckets.iter_mut())
        {
            if elapsed_ms <= *bound {
                *bucket = bucket.saturating_add(1);
                break;
            }
        }
    }

    pub fn median_ms(&self) -> u64 {
        self.percentile_ms(50)
    }

    pub fn p90_ms(&self) -> u64 {
        self.percentile_ms(90)
    }

    pub fn max_ms(&self) -> u64 {
        self.max_ms
    }

    fn percentile_ms(&self, percentile: u64) -> u64 {
        if self.count == 0 {
            return 0;
        }
        let target_rank = self.count.saturating_mul(percentile).div_ceil(100).max(1);
        let mut cumulative = 0_u64;
        for (bound, bucket) in UPLOAD_LATENCY_BUCKET_BOUNDS_MS
            .iter()
            .zip(self.buckets.iter())
        {
            cumulative = cumulative.saturating_add(*bucket);
            if cumulative >= target_rank {
                return (*bound).min(self.max_ms);
            }
        }
        self.max_ms
    }
}

/// Histograms for every upload stage in one summary window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StageStats {
    pub probe: StageHistogram,
    pub put: StageHistogram,
    pub part: StageHistogram,
    pub complete: StageHistogram,
    pub poll: StageHistogram,
    pub receipt: StageHistogram,
}

impl StageStats {
    fn for_stage_mut(&mut self, stage: &str) -> Option<&mut StageHistogram> {
        match stage {
            "probe" => Some(&mut self.probe),
            "put" => Some(&mut self.put),
            "part" => Some(&mut self.part),
            "complete" => Some(&mut self.complete),
            "poll" => Some(&mut self.poll),
            "receipt" => Some(&mut self.receipt),
            _ => None,
        }
    }

    /// Fixed-order iterator over all six upload stages for summary formatting.
    pub fn stages(&self) -> [(&'static str, &StageHistogram); UPLOAD_STAGE_COUNT] {
        [
            ("probe", &self.probe),
            ("put", &self.put),
            ("part", &self.part),
            ("complete", &self.complete),
            ("poll", &self.poll),
            ("receipt", &self.receipt),
        ]
    }

    pub fn total_count(&self) -> u64 {
        self.stages()
            .into_iter()
            .fold(0_u64, |sum, (_, hist)| sum.saturating_add(hist.count))
    }
}

/// Drained per-window upload statistics handed to the desktop summary writer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UploadWindowSnapshot {
    pub stages: StageStats,
    pub refusals: u64,
    pub retries: u64,
    pub wait_ms: u64,
}

impl UploadWindowSnapshot {
    pub fn has_activity(&self) -> bool {
        self.stages.total_count() > 0 || self.refusals > 0 || self.retries > 0 || self.wait_ms > 0
    }
}

/// One validated `ratelimit-*` header entry kept in the quota tracker.
#[derive(Clone, Debug, PartialEq, Eq)]
struct QuotaEntry {
    last: String,
    min_numeric: Option<u64>,
}

/// LUP-B02: tracks validated `ratelimit-*` headers, emitting immediately when a
/// limit changes and otherwise at most once per 60 s with the smallest rest seen.
pub(crate) struct QuotaTracker {
    headers: BTreeMap<String, QuotaEntry>,
    emitted_values: BTreeMap<String, String>,
    last_emitted: Option<Instant>,
    dirty: bool,
    interval: Duration,
}

impl Default for QuotaTracker {
    fn default() -> Self {
        Self::new(UPLOAD_QUOTA_INTERVAL)
    }
}

impl QuotaTracker {
    pub(crate) fn new(interval: Duration) -> Self {
        Self {
            headers: BTreeMap::new(),
            emitted_values: BTreeMap::new(),
            last_emitted: None,
            dirty: false,
            interval,
        }
    }

    pub(crate) fn observe<'a>(
        &mut self,
        now: Instant,
        headers: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Option<String> {
        let mut saw_valid = false;
        let mut limit_changed = false;
        for (raw_name, raw_value) in headers {
            let Some((name, value)) = validate_ratelimit_header(raw_name, raw_value) else {
                continue;
            };
            let is_known = self.headers.contains_key(&name);
            if !is_known && self.headers.len() >= UPLOAD_QUOTA_HEADER_CAP {
                continue;
            }
            saw_valid = true;
            let emitted_before = self.emitted_values.get(&name).map(String::as_str);
            if emitted_before.is_none()
                || (!is_dynamic_quota_header(&name) && emitted_before != Some(value.as_str()))
            {
                limit_changed = true;
            }
            let numeric = parse_leading_u64(&value);
            let entry = self.headers.entry(name).or_insert_with(|| QuotaEntry {
                last: value.clone(),
                min_numeric: numeric,
            });
            entry.last = value;
            if let Some(n) = numeric {
                entry.min_numeric = Some(entry.min_numeric.map_or(n, |cur| cur.min(n)));
            }
        }
        if !saw_valid {
            return None;
        }
        self.dirty = true;
        let interval_due = self
            .last_emitted
            .is_none_or(|prev| now.saturating_duration_since(prev) >= self.interval);
        if limit_changed || interval_due {
            Some(self.emit_line(now))
        } else {
            None
        }
    }

    pub(crate) fn flush_due(&mut self, now: Instant) -> Option<String> {
        if !self.dirty {
            return None;
        }
        let interval_due = self
            .last_emitted
            .is_none_or(|prev| now.saturating_duration_since(prev) >= self.interval);
        if interval_due {
            Some(self.emit_line(now))
        } else {
            None
        }
    }

    // reuse-ignore: collects the headers and calls join_bounded_tokens for the text
    fn emit_line(&mut self, now: Instant) -> String {
        let mut entries = Vec::with_capacity(self.headers.len());
        let mut min_remaining: Option<u64> = None;
        for (name, entry) in &self.headers {
            if is_remaining_quota_header(name)
                && let Some(n) = entry.min_numeric
            {
                min_remaining = Some(min_remaining.map_or(n, |cur| cur.min(n)));
            }
            entries.push(format!("{name}={}", entry.last));
        }
        let leading = min_remaining.map(|min_rest| format!("min_rest={min_rest}"));
        let line = mypikpak_core::transfers::join_bounded_tokens(
            leading.as_deref(),
            entries,
            UPLOAD_QUOTA_LINE_MAX_BYTES,
        );
        self.emitted_values.clear();
        for (name, entry) in &mut self.headers {
            self.emitted_values.insert(name.clone(), entry.last.clone());
            entry.min_numeric = None;
        }
        self.last_emitted = Some(now);
        self.dirty = false;
        line
    }
}

/// LUP-B03: sliding 60 s cap (10 lines/min) for individual refusal lines.
pub(crate) struct RefusalLimiter {
    recent: [Option<Instant>; UPLOAD_REFUSAL_MAX_PER_MIN],
    cursor: usize,
    window: Duration,
}

impl Default for RefusalLimiter {
    fn default() -> Self {
        Self::new(UPLOAD_REFUSAL_WINDOW)
    }
}

impl RefusalLimiter {
    pub(crate) fn new(window: Duration) -> Self {
        Self {
            recent: [None; UPLOAD_REFUSAL_MAX_PER_MIN],
            cursor: 0,
            window,
        }
    }

    /// Returns `true` when an individual refusal line may be emitted at `now`.
    pub(crate) fn allow(&mut self, now: Instant) -> bool {
        let active_in_window = self
            .recent
            .iter()
            .filter(|slot| slot.is_some_and(|at| now.saturating_duration_since(at) < self.window))
            .count();
        if active_in_window >= self.recent.len() {
            return false;
        }
        if let Some(slot) = self.recent.get_mut(self.cursor) {
            *slot = Some(now);
        }
        self.cursor = (self.cursor + 1) % self.recent.len();
        true
    }
}

/// One refusal payload (already redacted and bounded) drained by the desktop host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadRefusalEvent {
    pub stage: &'static str,
    pub status: u16,
    pub server_code: String,
    pub retry_after: String,
    pub active: usize,
    pub queued: usize,
}

impl UploadRefusalEvent {
    pub fn render_line(&self) -> String {
        format!(
            "stage={} status={} server_code={} retry_after={} active={} queued={}",
            self.stage, self.status, self.server_code, self.retry_after, self.active, self.queued,
        )
    }
}

/// LUP-B03 / LUP-B22: sanitized refusal metadata carried on the error of a
/// single failed upload call (never in a shared global slot).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefusalMeta {
    pub status: u16,
    pub code: Option<String>,
    pub retry_after_ms: Option<u64>,
}

impl RefusalMeta {
    /// Single constructor: normalizes the server code through
    /// [`safe_server_code`] and drops empty codes.
    pub fn new(status: u16, code: Option<&str>, retry_after_ms: Option<u64>) -> Self {
        let code = code.map(safe_server_code).filter(|value| !value.is_empty());
        Self {
            status,
            code,
            retry_after_ms,
        }
    }

    /// Constructs [`RefusalMeta`] only for upload refusal statuses
    /// (429, 403, or 5xx).
    pub fn from_response(
        status: u16,
        code: Option<&str>,
        retry_after_ms: Option<u64>,
    ) -> Option<Self> {
        is_upload_refusal_status(status).then(|| Self::new(status, code, retry_after_ms))
    }
}

#[derive(Default)]
struct UploadStatsState {
    window: UploadWindowSnapshot,
    quota: QuotaTracker,
    refusals: RefusalLimiter,
}

/// Drop guard that bills accumulated retry sleep (ms) to the upload stats
/// accumulator when a resend loop exits on any path.
#[derive(Default)]
pub(crate) struct SleptGuard {
    ms: u64,
}

impl SleptGuard {
    pub(crate) fn add(&mut self, ms: u64) {
        self.ms = self.ms.saturating_add(ms);
    }
}

impl Drop for SleptGuard {
    fn drop(&mut self) {
        record_wait_ms(self.ms);
    }
}

static STATE: OnceLock<Mutex<UploadStatsState>> = OnceLock::new();
static QUOTA_RING: BoundedRing = BoundedRing::new(UPLOAD_DIAG_RING_CAP);
static REFUSAL_RING: BoundedRing = BoundedRing::new(UPLOAD_DIAG_RING_CAP);

fn state() -> &'static Mutex<UploadStatsState> {
    STATE.get_or_init(|| Mutex::new(UploadStatsState::default()))
}

/// Validates a `ratelimit-*` header name and value per LUP-B02: ASCII letters,
/// digits and `-_=;,. ` up to 64 characters. Returns the lowercased name and
/// trimmed value, or `None` if the header is unrelated or invalid.
pub(crate) fn validate_ratelimit_header(name: &str, value: &str) -> Option<(String, String)> {
    let trimmed_name = name.trim();
    if trimmed_name.len() < 10 || !trimmed_name.as_bytes()[..10].eq_ignore_ascii_case(b"ratelimit-")
    {
        return None;
    }
    if trimmed_name.len() > UPLOAD_QUOTA_FIELD_MAX_CHARS
        || !trimmed_name.chars().all(is_allowed_quota_char)
    {
        return None;
    }
    let trimmed_value = value.trim();
    if trimmed_value.is_empty()
        || trimmed_value.len() > UPLOAD_QUOTA_FIELD_MAX_CHARS
        || !trimmed_value.chars().all(is_allowed_quota_char)
    {
        return None;
    }
    Some((trimmed_name.to_ascii_lowercase(), trimmed_value.to_owned()))
}

fn is_allowed_quota_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '=' | ';' | ',' | '.' | ' ')
}

pub(super) fn is_remaining_quota_header(lower_name: &str) -> bool {
    lower_name.contains("remaining") || lower_name.contains("rest") || lower_name.contains("left")
}

fn is_dynamic_quota_header(lower_name: &str) -> bool {
    is_remaining_quota_header(lower_name)
        || lower_name.contains("reset")
        || lower_name.contains("used")
}

pub(super) fn parse_leading_u64(value: &str) -> Option<u64> {
    let trimmed = value.trim();
    let digits_end = trimmed
        .find(|ch: char| !ch.is_ascii_digit())
        .unwrap_or(trimmed.len());
    if digits_end == 0 {
        return None;
    }
    let rest = &trimmed[digits_end..];
    if !rest.is_empty() && !rest.starts_with([';', ',', ' ']) {
        return None;
    }
    trimmed[..digits_end].parse::<u64>().ok()
}

pub(crate) fn record_stage(stage: &'static str, elapsed_ms: u64, outcome: StageOutcome) {
    let mut guard = lock(state());
    if let Some(hist) = guard.window.stages.for_stage_mut(stage) {
        hist.record(elapsed_ms, outcome);
    }
    if outcome == StageOutcome::Retry {
        guard.window.retries = guard.window.retries.saturating_add(1);
    }
}

pub(crate) fn record_wait_ms(ms: u64) {
    if ms == 0 {
        return;
    }
    let mut guard = lock(state());
    guard.window.wait_ms = guard.window.wait_ms.saturating_add(ms);
}

/// Observes `ratelimit-*` headers from an upload response (create, PUT, or
/// refused answer). Non-matching or invalid headers are ignored.
pub(crate) fn observe_quota_headers<'a>(headers: impl IntoIterator<Item = (&'a str, &'a str)>) {
    let now = monotonic_now();
    let emitted = {
        let mut guard = lock(state());
        guard.quota.observe(now, headers)
    };
    if let Some(line) = emitted {
        QUOTA_RING.record(line);
    }
}

/// Records an upload refusal (429, 403, or 5xx) in the summary counter and,
/// while under the 10/min cap, emits one redacted refusal line (LUP-B03).
pub(crate) fn record_refusal(stage: &'static str, meta: &RefusalMeta) {
    if !is_upload_refusal_status(meta.status) {
        return;
    }
    let now = monotonic_now();
    let counters = upload_counters_snapshot();
    record_refusal_at(now, stage, meta, counters.active, counters.queued);
}

fn format_refusal_event(
    stage: &'static str,
    meta: &RefusalMeta,
    active: usize,
    queued: usize,
) -> UploadRefusalEvent {
    let clean_code = meta
        .code
        .as_deref()
        .map(safe_server_code)
        .filter(|code| !code.is_empty())
        .unwrap_or_else(|| "-".to_owned());
    let retry_after = meta
        .retry_after_ms
        .map(|ms| (ms / 1_000).to_string())
        .unwrap_or_else(|| "-".to_owned());
    UploadRefusalEvent {
        stage,
        status: meta.status,
        server_code: clean_code,
        retry_after,
        active,
        queued,
    }
}

fn record_refusal_at(
    now: Instant,
    stage: &'static str,
    meta: &RefusalMeta,
    active: usize,
    queued: usize,
) {
    let allowed = {
        let mut guard = lock(state());
        guard.window.refusals = guard.window.refusals.saturating_add(1);
        guard.refusals.allow(now)
    };
    if allowed {
        let event = format_refusal_event(stage, meta, active, queued);
        REFUSAL_RING.record(event.render_line());
    }
}

/// Takes and resets the current provider upload window statistics (LUP-B01).
pub fn take_window() -> UploadWindowSnapshot {
    let mut guard = lock(state());
    std::mem::take(&mut guard.window)
}

/// Returns whether the provider window currently holds un-drained upload activity.
pub fn has_window_activity() -> bool {
    lock(state()).window.has_activity()
}

/// Flushes any 60 s-due quota line and drains all buffered quota lines (LUP-B02).
pub fn drain_quota_lines() -> Vec<String> {
    let now = monotonic_now();
    let due = {
        let mut guard = lock(state());
        guard.quota.flush_due(now)
    };
    if let Some(line) = due {
        QUOTA_RING.record(line);
    }
    QUOTA_RING.drain()
}

/// Drains all buffered refusal lines (LUP-B03).
pub fn drain_refusal_lines() -> Vec<String> {
    REFUSAL_RING.drain()
}

/// Resets process-wide upload diagnostic state for deterministic tests.
#[doc(hidden)]
pub fn reset_for_test() {
    *lock(state()) = UploadStatsState::default();
    let _ = QUOTA_RING.drain();
    let _ = REFUSAL_RING.drain();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lup_b01_histogram_tracks_count_median_p90_max_in_fixed_memory() {
        // Fixed size regardless of sample count (no Vec growth).
        assert!(
            std::mem::size_of::<StageHistogram>() <= 512,
            "histogram must stay small and fixed-size: {}",
            std::mem::size_of::<StageHistogram>()
        );
        let mut hist = StageHistogram::default();
        for i in 1_u64..=100 {
            let outcome = if i % 25 == 0 {
                StageOutcome::Fail
            } else if i % 10 == 0 {
                StageOutcome::Retry
            } else {
                StageOutcome::Ok
            };
            hist.record(i * 10, outcome);
        }
        assert_eq!(hist.count, 100);
        assert_eq!(hist.failures, 4);
        assert_eq!(hist.retries, 8);
        assert_eq!(hist.max_ms(), 1_000);
        assert_eq!(hist.median_ms(), 500);
        assert!(
            (800..=1_000).contains(&hist.p90_ms()),
            "p90 expected near 900 ms, got {}",
            hist.p90_ms()
        );

        // Single-sample median/p90 never exceed exact max_ms.
        let mut single = StageHistogram::default();
        single.record(12, StageOutcome::Ok);
        assert_eq!(single.median_ms(), 12);
        assert_eq!(single.p90_ms(), 12);
        assert_eq!(single.max_ms(), 12);
    }

    #[test]
    fn lup_b02_quota_validates_headers_and_emits_on_change_or_60s_with_min_rest() {
        let t0 = monotonic_now();
        let mut tracker = QuotaTracker::new(Duration::from_secs(60));

        // Disallowed chars, non-ratelimit headers, and >64-char values are dropped.
        let long_val = "1".repeat(65);
        assert_eq!(
            tracker.observe(
                t0,
                [
                    ("x-request-id", "secret-id"),
                    ("ratelimit-bad-char", "10?token=abc"),
                    ("ratelimit-newline", "10\n20"),
                    ("ratelimit-too-long", long_val.as_str()),
                    ("ratelimit-empty", "   "),
                ]
            ),
            None
        );

        // First valid observation emits immediately (new headers discovered).
        let first = tracker
            .observe(
                t0,
                [
                    ("RateLimit-Quota-Day-Upload", "1000;w=86400"),
                    ("RateLimit-Remaining-Day-Upload", "995"),
                ],
            )
            .expect("first quota line");
        assert!(first.starts_with("min_rest=995 "), "{first}");
        assert!(
            first.contains("ratelimit-quota-day-upload=1000;w=86400"),
            "{first}"
        );
        assert!(
            first.contains("ratelimit-remaining-day-upload=995"),
            "{first}"
        );

        // Remaining-only drops within 60 s do not emit; smallest rest is kept.
        assert_eq!(
            tracker.observe(
                t0 + Duration::from_secs(10),
                [
                    ("ratelimit-quota-day-upload", "1000;w=86400"),
                    ("ratelimit-remaining-day-upload", "810"),
                ]
            ),
            None
        );
        assert_eq!(
            tracker.observe(
                t0 + Duration::from_secs(30),
                [
                    ("ratelimit-quota-day-upload", "1000;w=86400"),
                    ("ratelimit-remaining-day-upload", "850"),
                ]
            ),
            None
        );
        assert_eq!(tracker.flush_due(t0 + Duration::from_secs(59)), None);

        // At 60 s, one line emits with last value (850) and smallest rest (810).
        let periodic = tracker
            .flush_due(t0 + Duration::from_secs(60))
            .expect("60 s quota line");
        assert!(
            periodic.starts_with("min_rest=810 "),
            "min_rest must lead the quota line: {periodic}"
        );
        assert!(
            periodic.contains("ratelimit-remaining-day-upload=850"),
            "{periodic}"
        );

        // Idle period emits nothing even after another 60 s.
        assert_eq!(tracker.flush_due(t0 + Duration::from_secs(120)), None);

        // Limit change emits immediately without waiting 60 s.
        let changed = tracker
            .observe(
                t0 + Duration::from_secs(65),
                [
                    ("ratelimit-quota-day-upload", "500;w=86400"),
                    ("ratelimit-remaining-day-upload", "499"),
                ],
            )
            .expect("limit change emits immediately");
        assert!(changed.starts_with("min_rest=499 "), "{changed}");
        assert!(
            changed.contains("ratelimit-quota-day-upload=500;w=86400"),
            "{changed}"
        );
    }

    #[test]
    fn lup_b02_quota_min_rest_only_comes_from_rest_headers() {
        let t0 = monotonic_now();
        let mut tracker = QuotaTracker::new(Duration::from_secs(60));

        // Limit and reset headers alone must not produce `min_rest`.
        let limit_only = tracker
            .observe(
                t0,
                [
                    ("ratelimit-quota-day-upload", "1000;w=86400"),
                    ("ratelimit-limit-upload", "500"),
                    ("ratelimit-reset-day-upload", "3600"),
                ],
            )
            .expect("limit headers emit");
        assert!(
            !limit_only.contains("min_rest="),
            "limit/reset headers must never populate min_rest: {limit_only}"
        );
        assert!(
            limit_only.contains("ratelimit-quota-day-upload=1000;w=86400"),
            "{limit_only}"
        );

        // Once a rest/remaining/left header arrives, `min_rest` leads the line.
        let with_rest = tracker
            .observe(
                t0 + Duration::from_secs(5),
                [
                    ("ratelimit-quota-day-upload", "1000;w=86400"),
                    ("ratelimit-remaining-day-upload", "42"),
                ],
            )
            .expect("new remaining header emits");
        assert!(with_rest.starts_with("min_rest=42 "), "{with_rest}");
    }

    #[test]
    fn lc67_used_quota_header_is_dynamic_while_limit_emits_immediately() {
        let t0 = monotonic_now();
        let mut tracker = QuotaTracker::new(Duration::from_secs(60));
        tracker
            .observe(
                t0,
                [
                    ("ratelimit-quota-limit-upload", "1000"),
                    ("ratelimit-quota-reset-upload", "3600"),
                    ("ratelimit-quota-used-upload", "1"),
                ],
            )
            .expect("first quota line");

        assert_eq!(
            tracker.observe(
                t0 + Duration::from_secs(10),
                [
                    ("ratelimit-quota-limit-upload", "1000"),
                    ("ratelimit-quota-reset-upload", "3500"),
                    ("ratelimit-quota-used-upload", "2"),
                ],
            ),
            None,
            "changed dynamic headers wait for the 60 s line"
        );
        assert_eq!(tracker.flush_due(t0 + Duration::from_secs(59)), None);
        let periodic = tracker
            .flush_due(t0 + Duration::from_secs(60))
            .expect("60 s quota line");
        assert!(
            periodic.contains("ratelimit-quota-used-upload=2"),
            "{periodic}"
        );
        assert!(
            periodic.contains("ratelimit-quota-reset-upload=3500"),
            "{periodic}"
        );

        let changed = tracker
            .observe(
                t0 + Duration::from_secs(65),
                [
                    ("ratelimit-quota-limit-upload", "500"),
                    ("ratelimit-quota-reset-upload", "3400"),
                    ("ratelimit-quota-used-upload", "3"),
                ],
            )
            .expect("changed static header emits immediately");
        assert!(
            changed.contains("ratelimit-quota-limit-upload=500"),
            "{changed}"
        );
    }

    #[test]
    fn lup_b02_quota_32_max_length_headers_puts_min_rest_first_and_bounds_line() {
        let t0 = monotonic_now();
        let mut tracker = QuotaTracker::new(Duration::from_secs(60));
        let mut owned = Vec::with_capacity(UPLOAD_QUOTA_HEADER_CAP);
        for index in 0..UPLOAD_QUOTA_HEADER_CAP {
            let prefix = if index == 0 {
                format!("ratelimit-remaining-{index:02}-")
            } else {
                format!("ratelimit-quota-{index:02}-")
            };
            let name = format!(
                "{prefix}{}",
                "a".repeat(UPLOAD_QUOTA_FIELD_MAX_CHARS - prefix.len())
            );
            assert_eq!(name.len(), UPLOAD_QUOTA_FIELD_MAX_CHARS);
            let value_prefix = if index == 0 { "7;w=" } else { "999;w=" };
            let value = format!(
                "{value_prefix}{}",
                "9".repeat(UPLOAD_QUOTA_FIELD_MAX_CHARS - value_prefix.len())
            );
            assert_eq!(value.len(), UPLOAD_QUOTA_FIELD_MAX_CHARS);
            owned.push((name, value));
        }

        let line = tracker
            .observe(t0, owned.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .expect("32 max-length headers emit");
        assert!(
            line.len() <= UPLOAD_QUOTA_LINE_MAX_BYTES,
            "quota payload {} exceeded {}: {line}",
            line.len(),
            UPLOAD_QUOTA_LINE_MAX_BYTES
        );
        assert!(
            line.starts_with("min_rest=7 "),
            "min_rest must be first: {line}"
        );
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let more_token = tokens.last().copied().expect("more token");
        let omitted: usize = more_token
            .strip_prefix("more=")
            .expect("line ends with more=<N>")
            .parse()
            .expect("numeric more count");
        let included_headers = tokens
            .iter()
            .filter(|token| token.starts_with("ratelimit-"))
            .count();
        assert_eq!(
            included_headers + omitted,
            UPLOAD_QUOTA_HEADER_CAP,
            "included ({included_headers}) + omitted ({omitted}) must equal 32: {line}"
        );
        assert!(omitted > 0, "32 max-length headers must omit overflow");
    }

    #[test]
    fn lup_b03_refusal_limiter_caps_at_ten_per_minute_with_explicit_instants() {
        let t0 = monotonic_now();
        let mut limiter = RefusalLimiter::new(Duration::from_secs(60));
        let mut allowed = 0;
        for _ in 0..15 {
            if limiter.allow(t0) {
                allowed += 1;
            }
        }
        assert_eq!(allowed, 10, "at most 10 refusal lines per minute");
        assert!(
            !limiter.allow(t0 + Duration::from_secs(59)),
            "59 s is still inside the 60 s window"
        );
        assert!(
            limiter.allow(t0 + Duration::from_secs(60)),
            "60 s expires the earlier window"
        );

        // Refusal line sanitizes server code and carries Retry-After, active, queued.
        let meta = RefusalMeta::new(429, Some("rate_limited\ninjected secret"), Some(15_000));
        let line = format_refusal_event("probe", &meta, 3, 120).render_line();
        assert!(line.contains("stage=probe"), "{line}");
        assert!(line.contains("status=429"), "{line}");
        assert!(
            line.contains("server_code=rate_limitedinjectedsecret"),
            "{line}"
        );
        assert!(line.contains("retry_after=15"), "{line}");
        assert!(line.contains("active=3"), "{line}");
        assert!(line.contains("queued=120"), "{line}");
        assert!(!line.contains('\n'), "{line}");
    }
}
