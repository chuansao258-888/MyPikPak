use std::sync::Arc;

use mypikpak_provider_pikpak::{
    ApiHost, ApiRequest, ApiResponse, ApiTransport,
    transport::TransportFuture,
    wire::{ProbeWire, resumable},
};
use serde_json::Value;

use super::verdict;

/// Upload-only diagnostics for `POST /drive/v1/files`. Output is built solely
/// from the numeric status and fixed labels, never from response text.
pub(crate) struct ProbeDiagTransport<T>(pub(crate) Arc<T>);

impl<T: ApiTransport> ApiTransport for ProbeDiagTransport<T> {
    fn send<'a>(&'a self, request: ApiRequest) -> TransportFuture<'a> {
        let is_probe = request.method == "POST"
            && request.host == ApiHost::Drive
            && request.path == "/drive/v1/files"
            && request.segments.is_empty();
        let response = self.0.send(request);
        if !is_probe {
            return response;
        }
        Box::pin(async move {
            let result = response.await;
            match &result {
                Ok(response) => print_probe_diagnostics(response),
                Err(_) => verdict("diag.upload.probe.http", "no-response"),
            }
            result
        })
    }
}

pub(crate) fn field_kind(value: Option<&Value>) -> &'static str {
    match value {
        None => "missing",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "bool",
        Some(Value::Number(_)) => "number",
        Some(Value::String(text)) if text.is_empty() => "empty-string",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    }
}

pub(crate) fn phase_label(value: Option<&Value>) -> &'static str {
    match value.and_then(Value::as_str) {
        Some("PHASE_TYPE_UNKNOW") => "PHASE_TYPE_UNKNOW",
        Some("PHASE_TYPE_PENDING") => "PHASE_TYPE_PENDING",
        Some("PHASE_TYPE_RUNNING") => "PHASE_TYPE_RUNNING",
        Some("PHASE_TYPE_PAUSED") => "PHASE_TYPE_PAUSED",
        Some("PHASE_TYPE_ERROR") => "PHASE_TYPE_ERROR",
        Some("PHASE_TYPE_COMPLETE") => "PHASE_TYPE_COMPLETE",
        Some(_) => "other-string",
        None => field_kind(value),
    }
}

fn error_label(value: Option<&Value>) -> &'static str {
    match value.and_then(Value::as_str) {
        Some("unauthenticated") => "unauthenticated",
        Some("captcha_required") => "captcha_required",
        Some("captcha_invalid") => "captcha_invalid",
        Some("invalid_argument") => "invalid_argument",
        Some("file_not_found") => "file_not_found",
        Some("file_space_not_enough") => "file_space_not_enough",
        Some(_) => "other-string",
        None => field_kind(value),
    }
}

fn print_probe_diagnostics(response: &ApiResponse) {
    let body = &response.body;
    verdict(
        "diag.upload.probe.http",
        &format!(
            "status={} body={} error={}",
            response.status,
            field_kind(Some(body)),
            error_label(body.get("error"))
        ),
    );

    let file = body.get("file");
    verdict(
        "diag.upload.probe.file",
        &format!(
            "file={} phase={} id={} name={}",
            field_kind(file),
            phase_label(file.and_then(|file| file.get("phase"))),
            field_kind(file.and_then(|file| file.get("id"))),
            field_kind(file.and_then(|file| file.get("name")))
        ),
    );

    let resumable_wire = body.get("resumable");
    let params = resumable_wire.and_then(|wire| wire.get("params"));
    verdict(
        "diag.upload.probe.resumable",
        &format!(
            "resumable={} params={}",
            field_kind(resumable_wire),
            field_kind(params)
        ),
    );
    // (field, expected kind): the keys are code-authored; only kinds are read.
    for (key, expected) in [
        ("bucket", "string"),
        ("endpoint", "string"),
        ("cname", "bool-or-string"),
        ("key", "string"),
        ("access_key_id", "string"),
        ("access_key_secret", "string"),
        ("security_token", "string"),
        ("expiration", "optional-string"),
    ] {
        verdict(
            "diag.upload.probe.param",
            &format!(
                "field={key} expected={expected} actual={}",
                field_kind(params.and_then(|params| params.get(key)))
            ),
        );
    }

    let task = body.get("task");
    verdict(
        "diag.upload.probe.task",
        &format!(
            "task={} id={}",
            field_kind(task),
            field_kind(task.and_then(|task| task.get("id")))
        ),
    );

    // The parser's classification of the body, independent of HTTP status.
    let parsed = match resumable::parse_probe(body) {
        Ok(ProbeWire::Instant { .. }) => "instant",
        Ok(ProbeWire::Resumable { .. }) => "resumable",
        Err(_) => "invalid",
    };
    verdict("diag.upload.probe.parse", parsed);
}
