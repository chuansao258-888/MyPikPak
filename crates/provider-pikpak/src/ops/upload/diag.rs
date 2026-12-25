//! TRF-U07 / LUP-B01 / LUP-B03 / LUP-B04: upload stage diagnostics.
//!
//! Feeds the fixed-memory window accumulator on every stage completion, records
//! server refusals (429 / 403 / 5xx), and gates per-file `[upload]` lines at
//! the source so a large run does not flood `api_diag`'s ring.
//!
//! Format: `[upload] stage=probe|put|part|complete|poll|receipt status=<http
//! status or error code> attempt=<n> elapsed_ms=<n> outcome=<ok|retry|fail>`.
//! SECURITY (same discipline as `api_diag`): only codes, counters and
//! durations are written — never keys, tokens, names, paths or ids.

use mypikpak_core::transfers::{state::stable_code, upload_counters_snapshot};
use mypikpak_domain::error::DomainError;

use crate::api_diag;
use crate::ops::upload::stats::{self, RefusalMeta, StageOutcome};
use crate::transport::ObjectError;
use crate::transport::tuning::{UPLOAD_PER_FILE_LOG_MAX_OPEN, UPLOAD_SLOW_STAGE_MS};

/// LUP-B04: decide at the source whether to emit a per-file `[upload]` line.
/// Emits only while at most 200 uploads are open, or when the step failed, or
/// when it took 2 s or longer; otherwise the summary accumulator counts it.
pub(crate) fn should_emit_per_file_line(
    open_uploads: usize,
    failed: bool,
    elapsed_ms: u64,
) -> bool {
    open_uploads <= UPLOAD_PER_FILE_LOG_MAX_OPEN || failed || elapsed_ms >= UPLOAD_SLOW_STAGE_MS
}

pub(crate) struct UploadStage {
    stage: &'static str,
    attempt: u32,
    started: std::time::Instant,
}

impl UploadStage {
    pub(crate) fn new(stage: &'static str, attempt: u32) -> Self {
        Self {
            stage,
            attempt,
            started: crate::platform::clock::monotonic_now(),
        }
    }

    pub(crate) fn done(self, status: &str, outcome: &'static str) {
        let stage_outcome = match outcome {
            "ok" => StageOutcome::Ok,
            "fail" => StageOutcome::Fail,
            _ => StageOutcome::Retry,
        };
        self.finish(status, outcome, stage_outcome, None);
    }

    pub(crate) fn ok(self) {
        self.finish("ok", "ok", StageOutcome::Ok, None);
    }

    /// Normal poll tick waiting for server processing (not an error retry).
    pub(crate) fn poll_pending(self) {
        self.finish("pending", "retry", StageOutcome::PollPending, None);
    }

    pub(crate) fn retryable_with(
        self,
        error: &DomainError,
        status: Option<u16>,
        server_code: Option<&str>,
        retry_after_ms: Option<u64>,
    ) {
        let refusal =
            status.and_then(|st| RefusalMeta::from_response(st, server_code, retry_after_ms));
        self.finish(&error_tag(error), "retry", StageOutcome::Retry, refusal);
    }

    /// LIB-R1-3: a failed API write names the HTTP status and PikPak's own
    /// `error` code (both already redacted by `ops/client.rs`) so a 4xx that
    /// maps to `invalid_input` still shows the server's reason. Never a name,
    /// id, path or the `error_description` text.
    pub(crate) fn failed_with(
        self,
        error: &DomainError,
        status: Option<u16>,
        server_code: Option<&str>,
        retry_after_ms: Option<u64>,
    ) {
        let refusal =
            status.and_then(|st| RefusalMeta::from_response(st, server_code, retry_after_ms));
        self.finish_detailed(
            &error_tag(error),
            "fail",
            StageOutcome::Fail,
            refusal,
            Some((status, server_code)),
        );
    }

    pub(crate) fn done_with_refusal(
        self,
        status_label: &str,
        outcome: &'static str,
        refusal: Option<RefusalMeta>,
    ) {
        let stage_outcome = match outcome {
            "ok" => StageOutcome::Ok,
            "fail" => StageOutcome::Fail,
            _ => StageOutcome::Retry,
        };
        self.finish(status_label, outcome, stage_outcome, refusal);
    }

    /// Records an OSS object-storage error using the [`RefusalMeta`] carried
    /// directly on [`ObjectError`] (LUP-B03).
    pub(crate) fn object_error(
        self,
        error: &ObjectError,
        status_label: &str,
        outcome: &'static str,
    ) {
        let refusal = match error {
            ObjectError::Refused(meta) => Some(meta.clone()),
            ObjectError::Status(status) => RefusalMeta::from_response(*status, None, None),
            _ => None,
        };
        let stage_outcome = if outcome == "fail" {
            StageOutcome::Fail
        } else {
            StageOutcome::Retry
        };
        self.finish(status_label, outcome, stage_outcome, refusal);
    }

    fn finish(
        self,
        status_label: &str,
        outcome: &'static str,
        stage_outcome: StageOutcome,
        refusal: Option<RefusalMeta>,
    ) {
        self.finish_detailed(status_label, outcome, stage_outcome, refusal, None);
    }

    // reuse-ignore: provider-side UploadStage completion recorder (LUP-B01/B03/B04); desktop upload_diag::tick drives the 60 s summary cadence
    fn finish_detailed(
        self,
        status_label: &str,
        outcome: &'static str,
        stage_outcome: StageOutcome,
        refusal: Option<RefusalMeta>,
        http_fields: Option<(Option<u16>, Option<&str>)>,
    ) {
        let elapsed_ms = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
        stats::record_stage(self.stage, elapsed_ms, stage_outcome);
        if let Some(meta) = refusal {
            stats::record_refusal(self.stage, &meta);
        }
        let open = upload_counters_snapshot().open();
        let failed = stage_outcome == StageOutcome::Fail;
        if !should_emit_per_file_line(open, failed, elapsed_ms) {
            return;
        }
        let mut line = format!(
            "[upload] stage={} status={} attempt={} elapsed_ms={} outcome={}",
            self.stage, status_label, self.attempt, elapsed_ms, outcome
        );
        if let Some((http_status, server_code)) = http_fields {
            if let Some(status) = http_status {
                line.push_str(&format!(" http={status}"));
            }
            if let Some(code) = server_code {
                line.push_str(&format!(
                    " server_code={}",
                    api_diag::safe_server_code(code)
                ));
            }
        }
        api_diag::record(line);
    }
}

/// HTTP status of an accepted `send_write` answer as a compact tag.
pub(crate) fn status_tag(status: u16) -> String {
    status.to_string()
}

pub(crate) fn error_tag(error: &DomainError) -> String {
    stable_code(*error).to_owned()
}

pub(crate) fn object_tag(error: &ObjectError) -> String {
    match error {
        ObjectError::Status(status) => status.to_string(),
        ObjectError::Refused(meta) => meta.status.to_string(),
        ObjectError::NoSuchUpload => "no_such_upload".to_owned(),
        ObjectError::InvalidPartOrder => "invalid_part_order".to_owned(),
        ObjectError::NoResponse => "no_response".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lup_b04_per_file_gate_checks_open_limit_failure_and_slow_threshold() {
        assert!(should_emit_per_file_line(0, false, 10));
        assert!(should_emit_per_file_line(200, false, 10));
        assert!(!should_emit_per_file_line(201, false, 10));
        assert!(!should_emit_per_file_line(201, false, 1_999));
        assert!(should_emit_per_file_line(201, false, 2_000));
        assert!(should_emit_per_file_line(201, true, 10));
    }
}
