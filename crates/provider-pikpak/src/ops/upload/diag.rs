//! TRF-U07: one redacted diagnostic line per upload stage.
//!
//! Format: `[upload] stage=probe|put|part|complete|poll|receipt status=<http
//! status or error code> attempt=<n> elapsed_ms=<n> outcome=<ok|retry|fail>`.
//! SECURITY (same discipline as `api_diag`): only codes, counters and
//! durations are written — never keys, tokens, names, paths or ids.

use mypikpak_core::transfers::state::stable_code;
use mypikpak_domain::error::DomainError;

use crate::api_diag;
use crate::transport::ObjectError;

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
            started: std::time::Instant::now(),
        }
    }

    pub(crate) fn done(self, status: &str, outcome: &'static str) {
        api_diag::record(format!(
            "[upload] stage={} status={} attempt={} elapsed_ms={} outcome={}",
            self.stage,
            status,
            self.attempt,
            self.started.elapsed().as_millis(),
            outcome
        ));
    }

    pub(crate) fn ok(self) {
        self.done("ok", "ok");
    }

    pub(crate) fn retryable(self, error: &DomainError) {
        self.done(&error_tag(error), "retry");
    }

    pub(crate) fn failed(self, error: &DomainError) {
        self.done(&error_tag(error), "fail");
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
        ObjectError::NoSuchUpload => "no_such_upload".to_owned(),
        ObjectError::InvalidPartOrder => "invalid_part_order".to_owned(),
        ObjectError::NoResponse => "no_response".to_owned(),
    }
}
