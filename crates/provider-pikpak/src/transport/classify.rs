//! Provider HTTP response classification (BE-R1).
//!
//! Builds a [`mypikpak_domain::http::ErrorSignal`] from every reason field of a
//! provider response (`error`, `error_code`, `error_description`, `message`,
//! `error_details`, `details`, nested `data`) and maps
//! [`mypikpak_domain::http::classify_http`] to [`DomainError`] in one function,
//! [`map_signal`].

use mypikpak_core::transfers::UploadAnswer;
use mypikpak_domain::{
    error::DomainError,
    http::{ErrorSignal, HttpClass, classify_http, mentions_captcha},
};
use serde_json::Value;

use crate::wire::WireError;

/// Caller-supplied terminal mapping fed by the shared HTTP class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorPolicy {
    /// Provider API reads/writes (`wire::map_error` table).
    Api,
    /// Login endpoints: rejected credentials → `AuthDenied`.
    Login,
    /// Token refresh: transient statuses keep the session (`NetworkFailed`).
    Refresh,
    /// Device authorization start: failures → `LaunchFailed`.
    DeviceStart,
    /// OAuth token exchange: non-2xx → `AuthDenied`.
    AuthDenied,
    /// Login page fetch: non-2xx → `LaunchFailed`.
    LaunchFailed,
    /// Captcha init and revoke: non-2xx → `NetworkFailed`.
    NetworkFailed,
}

/// Signal carrying only the HTTP status.
pub fn signal_from_status(status: u16) -> ErrorSignal {
    ErrorSignal {
        status,
        ..ErrorSignal::default()
    }
}

/// Marker carrying the numeric provider `error_code` through `ErrorSignal.details`
/// without extending the shared domain signal type (FB-24).
const ERROR_CODE_MARKER: &str = "error_code:";
/// SPC-B01: marker distinguishing structured quota code fields from prose.
const CODE_FIELD_MARKER: &str = "\u{1}code:";

fn error_code_marker(code: i64) -> String {
    format!("{ERROR_CODE_MARKER}{code}")
}

/// Signal adapter for the public `WireError` shape.
pub fn signal_from_wire(error: &WireError) -> ErrorSignal {
    let mut details = Vec::new();
    if let Some(description) = &error.description {
        details.push(description.clone());
    }
    if let Some(code) = error.error_code {
        details.push(error_code_marker(code));
    }
    ErrorSignal {
        status: error.status,
        code: error.code.clone(),
        error: error.code.clone(),
        description: error.description.clone(),
        details,
    }
}

/// Builds the shared signal from every reason field of one provider body.
pub fn signal_from_body(status: u16, body: &Value) -> ErrorSignal {
    let mut details = Vec::new();
    collect_reasons(body, &mut details);
    if let Some(code) = body.get("error_code").and_then(|value| {
        value
            .as_i64()
            .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
    }) {
        details.push(error_code_marker(code));
    }
    collect_code_fields(body, &mut details);
    ErrorSignal {
        status,
        code: body
            .get("error")
            .and_then(Value::as_str)
            .or_else(|| body.get("error_code").and_then(Value::as_str))
            .map(str::to_owned),
        error: body.get("error").and_then(Value::as_str).map(str::to_owned),
        description: description_of(body),
        details,
    }
}

/// SPC-B01/F12: structured code fields only (top-level error/code and details reason/code/error).
fn collect_code_fields(value: &Value, out: &mut Vec<String>) {
    let Some(map) = value.as_object() else {
        return;
    };
    let mut push = |text: &str| out.push(format!("{CODE_FIELD_MARKER}{text}"));
    for key in ["error", "error_code", "code"] {
        if let Some(text) = map.get(key).and_then(Value::as_str) {
            push(text);
        }
    }
    for text in crate::wire::detail_code_fields(&[map.get("details"), map.get("error_details")]) {
        push(text);
    }
}

fn description_of(body: &Value) -> Option<String> {
    body.get("error_description")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .or_else(|| first_detail(body.get("error_details")))
        .or_else(|| first_detail(body.get("details")))
        .or_else(|| body.get("message").and_then(Value::as_str))
        .map(str::to_owned)
}

fn first_detail(value: Option<&Value>) -> Option<&str> {
    value
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(|item| item.get("detail"))
        .and_then(Value::as_str)
}

fn collect_reasons(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(text) => out.push(text.clone()),
        Value::Array(items) => items.iter().for_each(|item| collect_reasons(item, out)),
        Value::Object(map) => {
            for key in [
                "error",
                "error_code",
                "error_description",
                "message",
                "detail",
                "code",
            ] {
                let Some(field) = map.get(key) else {
                    continue;
                };
                if let Some(text) = field.as_str() {
                    out.push(text.to_owned());
                } else if let Some(number) = field.as_u64() {
                    out.push(number.to_string());
                }
            }
            for key in ["error_details", "details", "data"] {
                if let Some(field) = map.get(key) {
                    collect_reasons(field, out);
                }
            }
        }
        _ => {}
    }
}

/// SPC-B01: the one table of quota refusals, and the only place these server
/// code names appear. Each of them proves the server wrote nothing, so the
/// answer is definite even when the status is 403, 429 or 5xx.
/// `UploadLimitExceeded` is this app's own limit and never comes from here.
// reuse-ignore: SPC-B01 server-code table entry point; distinct from the page code map
pub fn quota_refusal(code: &str) -> Option<DomainError> {
    match code {
        "file_space_not_enough" => Some(DomainError::DriveSpaceFull),
        "monthly_upload_size_exceeded"
        | "monthly_cloud_download_size_exceeded"
        | "monthly_download_size_exceeded"
        | "daily_download_size_exceeded" => Some(DomainError::TrafficQuotaReached),
        _ if is_daily_task_limit(code) => Some(DomainError::DailyTaskLimit),
        _ => None,
    }
}

fn is_daily_task_limit(code: &str) -> bool {
    if code == "task_daily_create_limit" {
        return true;
    }
    let Some(rest) = code.strip_prefix("task_daily_create_limit_") else {
        return false;
    };
    !rest.is_empty()
        && rest
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// The quota refusal of one signal: its `code`, its `error`, then the
/// structured code fields of the body. A sentence is never searched.
pub fn signal_quota_refusal(signal: &ErrorSignal) -> Option<DomainError> {
    signal
        .code
        .as_deref()
        .and_then(quota_refusal)
        .or_else(|| signal.error.as_deref().and_then(quota_refusal))
        .or_else(|| {
            signal
                .details
                .iter()
                .filter_map(|detail| detail.strip_prefix(CODE_FIELD_MARKER))
                .find_map(quota_refusal)
        })
}

/// Whether the signal classifies as a 2xx success.
pub fn is_success(signal: &ErrorSignal) -> bool {
    matches!(
        classify_http(signal, false),
        HttpClass::Success | HttpClass::PartialContent
    )
}

/// Requires a successful response, mapping non-2xx answers through `policy`.
pub fn require_success(status: u16, body: &Value, policy: ErrorPolicy) -> Result<(), DomainError> {
    let signal = signal_from_body(status, body);
    if is_success(&signal) {
        Ok(())
    } else {
        Err(map_signal(&signal, false, policy))
    }
}

/// Whether any reason field looks like a captcha rejection.
pub fn is_captcha(signal: &ErrorSignal) -> bool {
    classify_http(signal, false) == HttpClass::Captcha
}

/// Whether a response body's reason fields mention captcha, ignoring the HTTP
/// status (body-only callers such as the captcha resend/gate checks).
pub fn looks_like_captcha_body(body: &Value) -> bool {
    mentions_captcha(&signal_from_body(0, body))
}

/// Whether the response proves the access token is no longer valid.
pub fn is_unauthenticated(signal: &ErrorSignal) -> bool {
    classify_http(signal, false) == HttpClass::AuthExpired
}

/// Shared class for a bare status (no body).
pub fn status_class(status: u16, write: bool) -> HttpClass {
    classify_http(&signal_from_status(status), write)
}

/// Status-only 4xx predicate for object-storage definite rejections.
pub fn is_client_status(status: u16) -> bool {
    (400..=499).contains(&status)
}

/// Object-storage status carried by an [`ObjectError`](crate::transport::ObjectError).
pub fn object_status_code(error: &crate::transport::ObjectError) -> Option<u16> {
    match error {
        crate::transport::ObjectError::Status(status) => Some(*status),
        crate::transport::ObjectError::Refused(meta) => Some(meta.status),
        _ => None,
    }
}

/// Read retry decision: 429 and the retryable 5xx set, never 408 (PV-09).
pub fn read_repeats(status: u16) -> bool {
    let class = status_class(status, false);
    matches!(
        class,
        HttpClass::Retryable { .. } | HttpClass::RateLimited { .. }
    ) && status != 408
}

/// `read_repeats` for a whole answer. A server that names a wait longer than a
/// reader stays gets no second request before its time: the refusal goes up.
pub fn read_answer_repeats(status: u16, body: &Value) -> bool {
    read_repeats(status)
        && body
            .get(crate::http_port::RETRY_AFTER_MS_FIELD)
            .and_then(Value::as_u64)
            .is_none_or(|wait| wait <= super::tuning::READ_RETRY_AFTER_MAX_MS)
}

/// Success check with the caller's status window, routed through the shared
/// classifier (the read retry loop keeps its historical `200..300` window).
pub fn is_success_status(status: u16, window: std::ops::Range<u16>) -> bool {
    is_success(&signal_from_status(status)) && window.contains(&status)
}

/// Whether a response status is a rejection (outside the 2xx window).
pub fn is_rejection_status(status: u16) -> bool {
    !(200..300).contains(&status)
}

/// LUP-B03: HTTP statuses treated as a server refusal of an upload step
/// (429 rate limit, 403 permission/STS refusal, or any 5xx).
pub fn is_upload_refusal_status(status: u16) -> bool {
    status == 429 || status == 403 || (500..=599).contains(&status)
}

/// LUP-B22: what the upload gate has to know of one API answer. No status
/// means that no answer came.
// reuse-ignore: makes the core type UploadAnswer out of a classified API answer (BE-R1)
pub(crate) fn upload_answer(
    error: DomainError,
    status: Option<u16>,
    retry_after_ms: Option<u64>,
) -> UploadAnswer {
    match (UploadAnswer::of(error), status) {
        (quota @ UploadAnswer::Quota(_), _) => quota,
        (_, None) => UploadAnswer::NoResponse,
        (_, Some(status)) if is_rate_limited(status) => UploadAnswer::Slowed { retry_after_ms },
        (_, Some(500..=599)) => UploadAnswer::Broken,
        _ => UploadAnswer::Answered,
    }
}

pub(crate) fn is_rate_limited(status: u16) -> bool {
    matches!(status_class(status, false), HttpClass::RateLimited { .. })
}

/// LUP-B22: the same for the object storage, which also asks for a slower pace
/// with 503.
pub(crate) fn object_answer(error: &crate::transport::ObjectError) -> UploadAnswer {
    use crate::transport::ObjectError;
    let retry_after_ms = match error {
        ObjectError::NoResponse => return UploadAnswer::NoResponse,
        ObjectError::Refused(meta) => meta.retry_after_ms,
        _ => None,
    };
    match object_status_code(error) {
        Some(status) if status == 503 || is_rate_limited(status) => {
            UploadAnswer::Slowed { retry_after_ms }
        }
        Some(500..=599) => UploadAnswer::Broken,
        _ => UploadAnswer::Answered,
    }
}

/// Maps the shared HTTP class to a [`DomainError`] (the one provider mapper).
// reuse-ignore: BE-R1 provider HttpClass -> DomainError mapper (plan F8); reuses the domain class
pub fn map_signal(signal: &ErrorSignal, write: bool, policy: ErrorPolicy) -> DomainError {
    // SPC-B01: a quota code proves nothing was written, so it is read before the
    // status and before the ambiguous-write rule below.
    if policy == ErrorPolicy::Api
        && let Some(error) = signal_quota_refusal(signal)
    {
        return error;
    }
    // PV-17: a write answered 408/5xx may have applied; the ambiguity wins over
    // any body code (HEAD checked this before map_error).
    if policy == ErrorPolicy::Api
        && write
        && (signal.status == 408 || (500..=599).contains(&signal.status))
    {
        return DomainError::MutationUnknown;
    }
    if policy == ErrorPolicy::Api
        && let Some(code) = signal.code.as_deref()
    {
        if code == "unzip_password_required" {
            return DomainError::ArchivePasswordRequired;
        }
        if code.starts_with("unzip_password_") {
            return DomainError::ArchivePasswordIncorrect;
        }
    }
    if policy == ErrorPolicy::Api
        && (signal.code.as_deref() == Some("unauthenticated")
            || signal.error.as_deref() == Some("unauthenticated"))
    {
        return DomainError::AuthExpired;
    }
    let mut class = classify_http(signal, write);
    if policy == ErrorPolicy::Api && class == HttpClass::Captcha {
        // The API table keys on status; captcha prose in the body must not move
        // a 5xx/3xx answer into the 4xx row.
        class = classify_http(&signal_from_status(signal.status), write);
    }
    match policy {
        ErrorPolicy::Api => match class {
            HttpClass::AuthExpired => DomainError::AuthExpired,
            HttpClass::PermissionDenied => DomainError::PermissionDenied,
            HttpClass::ProxyAuthRequired | HttpClass::Captcha | HttpClass::InvalidInput => {
                match signal.code.as_deref() {
                    Some("file_restore_own") => DomainError::ShareRestoreOwn,
                    Some("cannot_pack_empty_folder") => DomainError::TarFolderEmpty,
                    _ => DomainError::InvalidInput,
                }
            }
            HttpClass::NotFound => DomainError::DriveNotFound,
            HttpClass::RateLimited { .. } => DomainError::RateLimited,
            HttpClass::Retryable { .. } => {
                if signal.status == 408 {
                    DomainError::InvalidInput
                } else {
                    DomainError::NetworkFailed
                }
            }
            HttpClass::ServerError => DomainError::DriveInvalidResponse,
            HttpClass::AmbiguousWrite => DomainError::MutationUnknown,
            HttpClass::Success
            | HttpClass::PartialContent
            | HttpClass::NotModified
            | HttpClass::Redirect => DomainError::DriveInvalidResponse,
        },
        ErrorPolicy::Login => {
            if matches!(class, HttpClass::RateLimited { .. }) || signal.status == 429 {
                DomainError::RateLimited
            } else if signal.status == 408 {
                DomainError::AuthDenied
            } else if matches!(
                class,
                HttpClass::Retryable { .. } | HttpClass::ServerError | HttpClass::AmbiguousWrite
            ) || (500..=599).contains(&signal.status)
            {
                DomainError::NetworkFailed
            } else {
                DomainError::AuthDenied
            }
        }
        ErrorPolicy::Refresh => {
            if signal.status == 408 || signal.status == 425 {
                DomainError::NetworkFailed
            } else if matches!(class, HttpClass::RateLimited { .. }) || signal.status == 429 {
                DomainError::RateLimited
            } else if matches!(
                class,
                HttpClass::Retryable { .. } | HttpClass::ServerError | HttpClass::AmbiguousWrite
            ) || (500..=599).contains(&signal.status)
            {
                DomainError::NetworkFailed
            } else {
                DomainError::AuthExpired
            }
        }
        ErrorPolicy::DeviceStart => {
            if matches!(class, HttpClass::RateLimited { .. }) || signal.status == 429 {
                DomainError::RateLimited
            } else if signal.status == 408 {
                DomainError::LaunchFailed
            } else if matches!(
                class,
                HttpClass::Retryable { .. } | HttpClass::ServerError | HttpClass::AmbiguousWrite
            ) || (500..=599).contains(&signal.status)
            {
                DomainError::NetworkFailed
            } else {
                DomainError::LaunchFailed
            }
        }
        ErrorPolicy::AuthDenied => DomainError::AuthDenied,
        ErrorPolicy::LaunchFailed => DomainError::LaunchFailed,
        ErrorPolicy::NetworkFailed => DomainError::NetworkFailed,
    }
}
