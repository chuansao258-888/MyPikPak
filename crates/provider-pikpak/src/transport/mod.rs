pub mod classify;
mod content_failure;
pub mod content_http;
pub mod http;
pub mod oss;
pub mod oss_http;
pub mod planes;
pub mod proxy;
pub mod sleeper;
pub mod tuning;
pub mod unavailable;

pub use bytes::Bytes;

use std::{future::Future, pin::Pin, sync::Arc};

use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApiHost {
    Drive,
    User,
}

#[derive(Clone, PartialEq, Eq)]
pub struct SecretText(String);

impl SecretText {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for SecretText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretText([REDACTED])")
    }
}

/// Parses the method and headers into one reqwest request builder (BE-R9).
pub(crate) fn request_builder(
    planes: &crate::transport::planes::Planes,
    plane: crate::transport::planes::Plane,
    method: &str,
    url: &str,
    headers: &[(String, SecretText)],
) -> Result<reqwest::RequestBuilder, TransportError> {
    let client = planes.client(plane);
    let method = reqwest::Method::from_bytes(method.as_bytes()).map_err(|_| TransportError)?;
    let mut builder = client.request(method, url);
    for (name, value) in headers {
        let name =
            reqwest::header::HeaderName::from_bytes(name.as_bytes()).map_err(|_| TransportError)?;
        let value =
            reqwest::header::HeaderValue::from_str(value.expose()).map_err(|_| TransportError)?;
        builder = builder.header(name, value);
    }
    Ok(builder)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiRequest {
    pub method: String,
    pub host: ApiHost,
    pub path: String,
    /// Raw (unencoded) id segments appended by `push_segment`; the base `path`
    /// is code-authored and never carries user data.
    pub segments: Vec<String>,
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, SecretText)>,
    pub body: Option<Value>,
}

impl ApiRequest {
    pub fn push_segment(&mut self, segment: &str) {
        self.segments.push(segment.to_owned());
    }

    pub fn path_and_query(&self) -> String {
        let mut parts = self
            .path
            .split('/')
            .map(percent_encode_path_segment)
            .collect::<Vec<_>>();
        parts.extend(self.segments.iter().map(|s| percent_encode_path_segment(s)));
        let path = parts.join("/");
        let query = self
            .query
            .iter()
            .map(|(key, value)| format!("{}={}", percent_encode(key), percent_encode(value)))
            .collect::<Vec<_>>()
            .join("&");
        if query.is_empty() {
            path
        } else {
            format!("{path}?{query}")
        }
    }
}

pub fn percent_encode(value: &str) -> String {
    percent_encode_with(value, b"-_.~")
}

fn percent_encode_path_segment(value: &str) -> String {
    percent_encode_with(value, b"-._~!$&'()*+,;=:@")
}

fn percent_encode_with(value: &str, allowed: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || allowed.contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push('%');
            encoded.push(char::from(HEX[(byte >> 4) as usize]));
            encoded.push(char::from(HEX[(byte & 0x0f) as usize]));
        }
    }
    encoded
}

#[derive(Clone, Debug, PartialEq)]
pub struct ApiResponse {
    pub status: u16,
    pub body: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransportError {
    not_sent: bool,
}

#[allow(non_upper_case_globals)]
pub const TransportError: TransportError = TransportError { not_sent: false };

impl TransportError {
    /// The first send certainly did not leave this process.
    pub const NOT_SENT: Self = Self { not_sent: true };

    pub(crate) fn not_sent(self) -> bool {
        self.not_sent
    }
}

pub type TransportFuture<'a> =
    Pin<Box<dyn Future<Output = Result<ApiResponse, TransportError>> + Send + 'a>>;

pub trait ApiTransport: Send + Sync {
    fn send<'a>(&'a self, request: ApiRequest) -> TransportFuture<'a>;
}

impl<T: ApiTransport + ?Sized> ApiTransport for Arc<T> {
    fn send<'a>(&'a self, request: ApiRequest) -> TransportFuture<'a> {
        (**self).send(request)
    }
}

pub type GateFuture<'a> = Pin<Box<dyn Future<Output = bool> + Send + 'a>>;

pub trait RestoreGate: Send + Sync {
    fn wait_ready(&self) -> GateFuture<'_>;
}

/// Single choke point gating all authenticated PikPak `ApiTransport` requests
/// on session restore completion. OSS and content planes obtain their
/// pre-signed URLs / STS credentials through authenticated `ApiTransport` calls
/// first, so gating here covers every remote family and background poller.
pub struct GatedApiTransport {
    gate: Arc<dyn RestoreGate>,
    inner: Arc<dyn ApiTransport>,
}

impl GatedApiTransport {
    pub fn new(inner: Arc<dyn ApiTransport>, gate: Arc<dyn RestoreGate>) -> Self {
        Self { gate, inner }
    }
}

impl ApiTransport for GatedApiTransport {
    fn send<'a>(&'a self, request: ApiRequest) -> TransportFuture<'a> {
        Box::pin(async move {
            if !self.gate.wait_ready().await {
                return Ok(http::unauthenticated());
            }
            self.inner.send(request).await
        })
    }
}

pub trait Sleeper: Send + Sync {
    fn sleep<'a>(&'a self, millis: u64) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>>;
}

pub use sleeper::TokioSleeper;

/// Injected randomness for adapter-memory handles (PV-19/PV-24); the same
/// shape as `core::share::TokenSource`. A `None` answer is a caller-side
/// failure, never a guess.
pub type HandleSource = Arc<dyn Fn() -> Option<String> + Send + Sync>;

/// PV-28: a streamed body. `next` yields at most `max_len` bytes of the
/// response body, `Ok(None)` at the clean end, or a
/// `TransportError` when the connection died mid-stream. The adapter never buffers
/// a range: core asks for whole segments (gigabytes), pulls lazily and
/// abandons the body by dropping the stream. Chunks are `Bytes` so a
/// source-delivered segment can be handed out without a copy (PERF-F18b);
/// a caller that needs `Vec<u8>` converts explicitly.
pub trait ContentBody: Send {
    fn next<'a>(&'a mut self, max_len: usize) -> ContentBodyFuture<'a>;
}

pub type ContentBodyFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Option<bytes::Bytes>, TransportError>> + Send + 'a>>;

/// PV-28: one content-plane response. `content_range` carries the raw
/// `Content-Range` header (byte numbers only, no secret material);
/// `content_length` is the `Content-Length` of whole-body answers.
pub struct ContentResponse {
    pub status: u16,
    pub content_range: Option<String>,
    pub content_length: Option<u64>,
    pub body: Box<dyn ContentBody>,
}

impl std::fmt::Debug for ContentResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContentResponse")
            .field("status", &self.status)
            .field("content_range", &self.content_range)
            .field("content_length", &self.content_length)
            .field("body", &"[stream]")
            .finish()
    }
}

pub type ContentFuture<'a> =
    Pin<Box<dyn Future<Output = Result<ContentResponse, TransportError>> + Send + 'a>>;

/// PV-20/PV-28: the direct-link byte port, deliberately separate from
/// `ApiTransport`: it takes only the secret URL and the requested window,
/// so it cannot attach account headers, and the adapter never routes link
/// traffic through the drive API.
pub trait ContentTransport: Send + Sync {
    fn get_range<'a>(&'a self, url: &'a SecretText, offset: u64, max_len: u64)
    -> ContentFuture<'a>;
}

/// PV-23: the STS credentials from `resumable.params`, kept only in the
/// in-memory upload session. Secret fields never render.
#[derive(Clone, PartialEq, Eq)]
pub struct ObjectCredentials {
    pub bucket: String,
    pub endpoint: String,
    pub cname: String,
    /// Signed-upload object key (PV-12: secret-bearing).
    pub object_key: SecretText,
    pub access_key_id: SecretText,
    pub access_key_secret: SecretText,
    pub security_token: SecretText,
    /// Raw STS `expiration` timestamp (not a secret value).
    pub expiration: String,
}

impl std::fmt::Debug for ObjectCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ObjectCredentials")
            .field("bucket", &self.bucket)
            .field("endpoint", &self.endpoint)
            .field("cname", &self.cname)
            .field("object_key", &self.object_key)
            .field("access_key_id", &self.access_key_id)
            .field("access_key_secret", &self.access_key_secret)
            .field("security_token", &self.security_token)
            .finish_non_exhaustive()
    }
}

/// PV-23/PV-25: object-storage failure categories. `Status` and `Refused` mean
/// a response was received (the write did not take effect); `Refused` carries
/// the response's [`RefusalMeta`](crate::ops::upload::RefusalMeta) on the error
/// itself (LUP-B03 / LUP-B22); `NoResponse` means the request left without an
/// answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ObjectError {
    Status(u16),
    Refused(crate::ops::upload::RefusalMeta),
    InvalidPartOrder,
    NoSuchUpload,
    NoResponse,
}

/// One finished multipart part as recorded for `complete`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectPart {
    pub part_number: u32,
    pub etag: String,
}

pub type ObjectFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, ObjectError>> + Send + 'a>>;

/// PV-23: the object-storage port. Signing and HTTP belong to the
/// implementation; the adapter only sequences `put`/`initiate`/`put_part`
/// /`complete`/`abort` against the injected credentials.
pub trait ObjectStorage: Send + Sync {
    fn put<'a>(
        &'a self,
        credentials: &'a ObjectCredentials,
        body: bytes::Bytes,
    ) -> ObjectFuture<'a, ()>;
    fn initiate<'a>(&'a self, credentials: &'a ObjectCredentials) -> ObjectFuture<'a, String>;
    fn put_part<'a>(
        &'a self,
        credentials: &'a ObjectCredentials,
        upload_id: &'a str,
        part_number: u32,
        body: bytes::Bytes,
    ) -> ObjectFuture<'a, String>;
    fn complete<'a>(
        &'a self,
        credentials: &'a ObjectCredentials,
        upload_id: &'a str,
        parts: Vec<ObjectPart>,
    ) -> ObjectFuture<'a, ()>;
    fn abort<'a>(
        &'a self,
        credentials: &'a ObjectCredentials,
        upload_id: &'a str,
    ) -> ObjectFuture<'a, ()>;
}
