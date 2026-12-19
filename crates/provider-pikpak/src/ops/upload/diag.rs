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
            started: crate::platform::clock::monotonic_now(),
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

    /// LIB-R1-3: a failed API write names the HTTP status and PikPak's own
    /// `error` code (both already redacted by `ops/client.rs`) so a 4xx that
    /// maps to `invalid_input` still shows the server's reason. Never a name,
    /// id, path or the `error_description` text.
    pub(crate) fn failed_with(
        self,
        error: &DomainError,
        status: Option<u16>,
        server_code: Option<&str>,
    ) {
        let mut line = format!(
            "[upload] stage={} status={} attempt={} elapsed_ms={} outcome=fail",
            self.stage,
            error_tag(error),
            self.attempt,
            self.started.elapsed().as_millis(),
        );
        if let Some(status) = status {
            line.push_str(&format!(" http={status}"));
        }
        if let Some(code) = server_code {
            line.push_str(&format!(
                " server_code={}",
                crate::api_diag::safe_server_code(code)
            ));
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
        ObjectError::NoSuchUpload => "no_such_upload".to_owned(),
        ObjectError::InvalidPartOrder => "invalid_part_order".to_owned(),
        ObjectError::NoResponse => "no_response".to_owned(),
    }
}
