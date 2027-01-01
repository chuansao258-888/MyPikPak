//! Pure HTTP outcome classification shared by every transport crate (BE-R1).
//! Reason strings are plain text so the domain keeps no JSON dependency.

/// The fields of an unsuccessful (or error-envelope) HTTP response that can
/// carry a reason. Every field is inspected by [`classify_http`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ErrorSignal {
    pub status: u16,
    pub code: Option<String>,
    pub error: Option<String>,
    pub description: Option<String>,
    pub details: Vec<String>,
}

/// Outcome class of one HTTP response. Retry decisions read this class, never
/// the raw status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpClass {
    Success,
    PartialContent,
    NotModified,
    Redirect,
    Retryable {
        retry_after_ms: Option<u64>,
    },
    AuthExpired,
    Captcha,
    RateLimited {
        retry_after_ms: Option<u64>,
    },
    PermissionDenied,
    ProxyAuthRequired,
    NotFound,
    RangeNotSatisfiable,
    InvalidInput,
    /// Transport loss, 408 or 5xx on a write: the mutation may have applied.
    AmbiguousWrite,
    ServerError,
}

/// Connection and request policy for a transport client (BE-R9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientPolicy {
    pub connect_timeout_ms: u64,
    pub request_timeout_ms: Option<u64>,
    pub read_timeout_ms: Option<u64>,
    pub redirect: RedirectMode,
    pub user_agent: Option<String>,
}

/// Client redirect handling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RedirectMode {
    None,
    Limited(u8),
}

/// Applies a [`ClientPolicy`] to a reqwest client builder (BE-R9); shared by
/// the transport crates so the domain stays free of a `reqwest` dependency.
#[macro_export]
macro_rules! apply_client_policy {
    ($builder:expr, $policy:expr) => {{
        let policy: &$crate::http::ClientPolicy = $policy;
        let mut builder = $builder;
        builder = builder
            .connect_timeout(::std::time::Duration::from_millis(
                policy.connect_timeout_ms,
            ))
            .redirect(match policy.redirect {
                $crate::http::RedirectMode::None => ::reqwest::redirect::Policy::none(),
                $crate::http::RedirectMode::Limited(limit) => {
                    ::reqwest::redirect::Policy::limited(usize::from(limit))
                }
            });
        if let Some(ms) = policy.request_timeout_ms {
            builder = builder.timeout(::std::time::Duration::from_millis(ms));
        }
        if let Some(ms) = policy.read_timeout_ms {
            builder = builder.read_timeout(::std::time::Duration::from_millis(ms));
        }
        if let Some(agent) = &policy.user_agent {
            builder = builder.user_agent(agent.as_str());
        }
        builder
    }};
}

fn fields(signal: &ErrorSignal) -> impl Iterator<Item = &str> {
    signal
        .code
        .as_deref()
        .into_iter()
        .chain(signal.error.as_deref())
        .chain(signal.description.as_deref())
        .chain(signal.details.iter().map(String::as_str))
}

fn contains_ascii_case_insensitive(signal: &ErrorSignal, needle: &str) -> bool {
    fields(signal).any(|field| field.to_ascii_lowercase().contains(needle))
}

fn has_unauthenticated(signal: &ErrorSignal) -> bool {
    signal.status == 401
        || (!(200..300).contains(&signal.status)
            && contains_ascii_case_insensitive(signal, "unauthenticated"))
}

/// Whether any reason field mentions captcha, regardless of the HTTP status.
pub fn mentions_captcha(signal: &ErrorSignal) -> bool {
    contains_ascii_case_insensitive(signal, "captcha")
}

fn has_captcha(signal: &ErrorSignal) -> bool {
    !(200..300).contains(&signal.status) && mentions_captcha(signal)
}

fn is_not_found(signal: &ErrorSignal) -> bool {
    signal.status == 404
        || fields(signal).any(|field| {
            matches!(field, "file_not_found" | "phrase_not_exists_in_share")
                || field.to_ascii_lowercase().contains("already in recycler")
        })
}

/// Classify a response with no Retry-After information.
pub fn classify_http(signal: &ErrorSignal, write: bool) -> HttpClass {
    classify_http_with_retry_after(signal, write, None)
}

/// Classify a response carrying an optional server-requested Retry-After.
pub fn classify_http_with_retry_after(
    signal: &ErrorSignal,
    write: bool,
    retry_after_ms: Option<u64>,
) -> HttpClass {
    if has_unauthenticated(signal) {
        return HttpClass::AuthExpired;
    }
    if has_captcha(signal) {
        return HttpClass::Captcha;
    }
    match signal.status {
        206 => HttpClass::PartialContent,
        200..=299 => HttpClass::Success,
        304 => HttpClass::NotModified,
        300..=399 => HttpClass::Redirect,
        407 => HttpClass::ProxyAuthRequired,
        429 => HttpClass::RateLimited { retry_after_ms },
        403 => HttpClass::PermissionDenied,
        408 if write => HttpClass::AmbiguousWrite,
        408 => HttpClass::Retryable { retry_after_ms },
        416 => HttpClass::RangeNotSatisfiable,
        400..=499 => {
            if is_not_found(signal) {
                HttpClass::NotFound
            } else {
                HttpClass::InvalidInput
            }
        }
        500 | 502 | 503 | 504 | 509 if write => HttpClass::AmbiguousWrite,
        500 | 502 | 503 | 504 | 509 => HttpClass::Retryable { retry_after_ms },
        500..=599 if write => HttpClass::AmbiguousWrite,
        500..=599 => HttpClass::ServerError,
        _ => HttpClass::ServerError,
    }
}
