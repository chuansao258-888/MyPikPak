use std::{future::Future, pin::Pin};

use serde_json::Value;

use crate::transport::{SecretText, TransportError};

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
    client: reqwest::Client,
}

impl ReqwestHttpPort {
    pub fn new() -> Result<Self, TransportError> {
        Self::with_timeout(std::time::Duration::from_secs(20))
    }

    /// Same port with an explicit per-request timeout, so the P01 probe can
    /// honor its manifest `request_timeout_seconds` without a second client.
    pub fn with_timeout(timeout: std::time::Duration) -> Result<Self, TransportError> {
        let client = crate::transport::tuning::apply(reqwest::Client::builder())
            .timeout(timeout)
            .build()
            .map_err(|_| TransportError)?;
        Ok(Self { client })
    }
}

impl HttpPort for ReqwestHttpPort {
    fn request<'a>(&'a self, request: HttpRequest) -> HttpFuture<'a> {
        Box::pin(async move {
            let method = reqwest::Method::from_bytes(request.method.as_bytes())
                .map_err(|_| TransportError)?;
            let mut builder = self.client.request(method, &request.url);
            for (name, value) in &request.headers {
                let name = reqwest::header::HeaderName::from_bytes(name.as_bytes())
                    .map_err(|_| TransportError)?;
                let value = reqwest::header::HeaderValue::from_str(value.expose())
                    .map_err(|_| TransportError)?;
                builder = builder.header(name, value);
            }
            if let Some(body) = request.body {
                builder = builder.json(&body);
            }
            let response = builder.send().await.map_err(|_| TransportError)?;
            let status = response.status().as_u16();
            let content_type = response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default()
                .to_owned();
            // Parse JSON from the raw bytes regardless of the declared
            // content type (the P01 probe is LIVE-verified tolerant here;
            // `Response::json` would reject non-standard type headers).
            let body = response
                .bytes()
                .await
                .map(|bytes| serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null))
                .unwrap_or(Value::Null);
            Ok(HttpResponse {
                status,
                body,
                content_type,
            })
        })
    }
}
