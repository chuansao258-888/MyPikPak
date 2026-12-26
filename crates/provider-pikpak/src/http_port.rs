use std::{future::Future, pin::Pin, time::SystemTime};

use serde_json::Value;

use crate::transport::{SecretText, TransportError};

/// Reserved transport metadata kept inside the private adapter seam.  It is
/// never decoded into a provider wire type or exposed beyond retry policy.
pub const RETRY_AFTER_MS_FIELD: &str = "_mypikpak_retry_after_ms";

/// Upper bound for a server-requested delay. The reads cap their own wait lower,
/// so a misbehaving `Retry-After` never parks a request for minutes.
pub use crate::transport::tuning::RETRY_AFTER_MAX_MS;

/// `Retry-After` in delta-seconds form (the form PikPak and its CDN send).
/// The HTTP-date form is ignored (the caller's own backoff applies) so the
/// crate needs no date-parsing dependency; the value is capped at 1 h.
#[doc(hidden)]
pub fn retry_after_ms(value: &str, _now: SystemTime) -> Option<u64> {
    let seconds = value.trim().parse::<u64>().ok()?;
    Some(seconds.saturating_mul(1_000).min(RETRY_AFTER_MAX_MS))
}

/// Stores the header's hint under [`RETRY_AFTER_MS_FIELD`]. The field belongs to
/// the transport: a server-sent one is dropped, so a JSON body never sets a delay.
#[doc(hidden)]
pub fn set_retry_hint(body: &mut Value, retry_after: Option<u64>) {
    if let Some(object) = body.as_object_mut() {
        object.remove(RETRY_AFTER_MS_FIELD);
        if let Some(retry_after) = retry_after {
            object.insert(RETRY_AFTER_MS_FIELD.into(), Value::from(retry_after));
        }
    } else if let Some(retry_after) = retry_after
        && body.is_null()
    {
        *body = serde_json::json!({ RETRY_AFTER_MS_FIELD: retry_after });
    }
}

/// One outbound HTTP call. The only network seam of this crate: every account
/// request (auth exchanges, refresh, revoke, captcha init, API plane) goes
/// through `HttpPort`, so tests script it without sockets.
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, SecretText)>,
    pub body: Option<Value>,
}

impl std::fmt::Debug for HttpRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The URL query can carry one-time codes; body can carry tokens.
        f.debug_struct("HttpRequest")
            .field("method", &self.method)
            .field("url", &"[REDACTED]")
            .field("headers", &self.headers)
            .field("body", &self.body.as_ref().map(|_| "[json]"))
            .finish()
    }
}

pub struct HttpResponse {
    pub status: u16,
    /// Parsed JSON body; `Value::Null` when the response was not valid JSON.
    pub body: Value,
    pub content_type: String,
}

impl std::fmt::Debug for HttpResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpResponse")
            .field("status", &self.status)
            .field("body", &"[json]")
            .field("content_type", &self.content_type)
            .finish()
    }
}

pub type HttpFuture<'a> =
    Pin<Box<dyn Future<Output = Result<HttpResponse, TransportError>> + Send + 'a>>;

pub trait HttpPort: Send + Sync {
    fn request<'a>(&'a self, request: HttpRequest) -> HttpFuture<'a>;
}

impl<T: HttpPort + ?Sized> HttpPort for std::sync::Arc<T> {
    fn request<'a>(&'a self, request: HttpRequest) -> HttpFuture<'a> {
        (**self).request(request)
    }
}

pub struct ReqwestHttpPort {
    planes: std::sync::Arc<crate::transport::planes::Planes>,
}

impl ReqwestHttpPort {
    pub fn new() -> Result<Self, TransportError> {
        Ok(Self {
            planes: crate::transport::planes::Planes::system().map_err(|_| TransportError)?,
        })
    }

    /// Same port with a JSON-plane policy carrying the explicit request timeout,
    /// so the P01 probe can honor its manifest `request_timeout_seconds` without
    /// a second client and without a second timeout layer (BE-R9).
    pub fn with_timeout(timeout: std::time::Duration) -> Result<Self, TransportError> {
        let mut policies = crate::transport::tuning::plane_policies();
        policies.json.request_timeout_ms =
            Some(u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX));
        let planes = crate::transport::planes::Planes::from_policies(
            &crate::transport::proxy::ProxyRule::System,
            &policies,
        )
        .map_err(|_| TransportError)?;
        Ok(Self { planes })
    }

    /// The JSON plane's policy owns the request timeout (BE-R9); there is no
    /// second per-request timeout layer.
    pub fn with_planes(planes: std::sync::Arc<crate::transport::planes::Planes>) -> Self {
        Self { planes }
    }
}

impl HttpPort for ReqwestHttpPort {
    fn request<'a>(&'a self, request: HttpRequest) -> HttpFuture<'a> {
        Box::pin(async move {
            let mut builder = crate::transport::request_builder(
                &self.planes,
                crate::transport::planes::Plane::Json,
                &request.method,
                &request.url,
                &request.headers,
            )?;
            if let Some(body) = request.body {
                builder = builder.json(&body);
            }
            let response = builder.send().await.map_err(|error| {
                record_neterr(&request.url, &error);
                if error.is_connect() {
                    TransportError::NOT_SENT
                } else {
                    TransportError
                }
            })?;
            let status = response.status().as_u16();
            observe_upload_ratelimit_headers(
                &request.method,
                &request.url,
                status,
                response.headers().iter().filter_map(|(name, value)| {
                    value.to_str().ok().map(|text| (name.as_str(), text))
                }),
            );
            let content_type = response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default()
                .to_owned();
            // Parse JSON from the raw bytes regardless of the declared
            // content type (the P01 probe is LIVE-verified tolerant here;
            // `Response::json` would reject non-standard type headers).
            let retry_after = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| retry_after_ms(value, crate::platform::clock::now()));
            let bytes = response.bytes().await.map_err(|error| {
                record_neterr(&request.url, &error);
                TransportError
            })?;
            let mut body = parse_response_body::<_, TransportError>(Ok(bytes))?;
            set_retry_hint(&mut body, retry_after);
            Ok(HttpResponse {
                status,
                body,
                content_type,
            })
        })
    }
}

/// DIAG-2: the JSON plane collapses every reqwest error into the unit
/// `TransportError`, so the api timing line can only say `neterr`. Keep the
/// classification (host + code-authored path, never the query) beside it.
fn record_neterr(url: &str, error: &reqwest::Error) {
    let no_query = url.split('?').next().unwrap_or(url);
    let host_path = no_query
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(no_query);
    crate::api_diag::record(format!(
        "api neterr kind={} host_path={host_path}",
        crate::thumb_diag::kind(error)
    ));
}

fn parse_response_body<B: AsRef<[u8]>, E>(bytes: Result<B, E>) -> Result<Value, TransportError> {
    let bytes = bytes.map_err(|_| TransportError)?;
    Ok(serde_json::from_slice(bytes.as_ref()).unwrap_or(Value::Null))
}

fn is_upload_create_request(method: &str, url: &str) -> bool {
    let path = url.split('?').next().unwrap_or(url);
    method.eq_ignore_ascii_case("POST") && path.ends_with("/drive/v1/files")
}

fn is_upload_related_path(url: &str) -> bool {
    let path = url.split('?').next().unwrap_or(url);
    path.contains("/drive/v1/files") || path.contains("/drive/v1/tasks")
}

/// LUP-B02: collects validated `ratelimit-*` headers for upload create calls
/// and refused upload answers without mutating `HttpResponse` or its JSON body.
pub(crate) fn observe_upload_ratelimit_headers<'a>(
    method: &str,
    url: &str,
    status: u16,
    headers: impl IntoIterator<Item = (&'a str, &'a str)>,
) {
    let should_collect = is_upload_create_request(method, url)
        || (crate::transport::classify::is_upload_refusal_status(status)
            && (is_upload_related_path(url)
                || mypikpak_core::transfers::upload_counters_snapshot().open() > 0));
    if !should_collect {
        return;
    }
    let headers: Vec<_> = headers.into_iter().collect();
    if is_upload_create_request(method, url) {
        crate::ops::upload::quota::remember(&headers);
    }
    crate::ops::upload::stats::observe_quota_headers(headers);
}

#[cfg(test)]
mod body_tests {
    use super::*;

    #[test]
    fn http_port_body_read_error_returns_transport_error() {
        assert!(parse_response_body::<Vec<u8>, ()>(Err(())).is_err());
        assert_eq!(
            parse_response_body(Ok::<_, ()>(b"not json".to_vec())),
            Ok(Value::Null)
        );
    }

    #[test]
    fn lup_b02_http_port_collects_ratelimit_headers_for_create_and_refusals() {
        crate::ops::upload::stats::reset_for_test();
        // Unrelated GET 200 is ignored.
        observe_upload_ratelimit_headers(
            "GET",
            "https://api-drive.example.invalid/drive/v1/files?parent_id=root",
            200,
            [("ratelimit-quota-day-upload", "9999")],
        );
        assert!(crate::ops::upload::stats::drain_quota_lines().is_empty());

        // Create POST /drive/v1/files collects validated ratelimit-* headers.
        observe_upload_ratelimit_headers(
            "POST",
            "https://api-drive.example.invalid/drive/v1/files",
            200,
            [
                ("RateLimit-Quota-Day-Upload", "1000"),
                ("RateLimit-Remaining-Day-Upload", "998"),
                ("X-Private-Example", "not-for-the-log"),
            ],
        );
        let lines = crate::ops::upload::stats::drain_quota_lines();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0].contains("ratelimit-quota-day-upload=1000"),
            "{}",
            lines[0]
        );
        assert!(lines[0].contains("min_rest=998"), "{}", lines[0]);
        assert!(!lines[0].contains("not-for-the-log"), "{}", lines[0]);

        // Refused 429 on upload task path collects ratelimit-* headers too.
        observe_upload_ratelimit_headers(
            "GET",
            "https://api-drive.example.invalid/drive/v1/tasks/t-1",
            429,
            [
                ("ratelimit-quota-day-upload", "500"),
                ("ratelimit-remaining-day-upload", "0"),
            ],
        );
        let refused = crate::ops::upload::stats::drain_quota_lines();
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert!(
            refused[0].contains("ratelimit-quota-day-upload=500"),
            "{}",
            refused[0]
        );
        assert!(refused[0].contains("min_rest=0"), "{}", refused[0]);
    }
}
