// Aliyun OSS V1 request signing + the concrete ObjectStorage for PikPak
// uploads. Pure crypto/date primitives live in `oss/primitives.rs` (L-01
// split); the workspace `md5` crate covers MD5. The data plane uses its own
// `OssHttpPort` (raw bytes + response headers) because the JSON-only `HttpPort`
// cannot carry part bytes, initiate/complete XML, or ETag headers — mirroring
// the official ali-oss SDK's raw-HTTP path (P02 ruling: resolve to official).

use std::{future::Future, pin::Pin, sync::Arc};

use crate::transport::{
    ObjectCredentials, ObjectError, ObjectFuture, ObjectPart, ObjectStorage, SecretText,
    TransportError,
};

pub mod primitives;

pub use primitives::{base64_encode, content_md5, hmac_sha1, now_seconds, rfc1123_gm, sha1};

// --- OSS V1 canonicalization and signing ------------------------------------

/// `base64(HMAC-SHA1(access_key_secret, string_to_sign))`.
pub fn sign(access_key_secret: &str, string_to_sign: &str) -> String {
    base64_encode(&hmac_sha1(
        access_key_secret.as_bytes(),
        string_to_sign.as_bytes(),
    ))
}

/// One multipart sub-resource. `None` renders as a bare name in the
/// CanonicalizedResource (e.g. `uploads`) while the wire URL uses `uploads=`
/// (the shape live-observed in `web-1795647995807`; the exact signature-side
/// rendering is an assumption to confirm against `OFFICIAL`).
pub type SubResource<'a> = (&'a str, Option<&'a str>);

/// CanonicalizedResource: `"/" + bucket + "/" + key` plus `?` and the
/// sub-resources sorted by name (values verbatim, not percent-encoded).
/// With a CNAME host the bucket name still enters the resource (Aliyun V1).
pub fn canonicalized_resource(
    bucket: &str,
    object_key: &str,
    subresources: &[SubResource<'_>],
) -> String {
    let mut resource = format!("/{bucket}/{object_key}");
    if !subresources.is_empty() {
        let mut items: Vec<String> = subresources
            .iter()
            .map(|(name, value)| match value {
                Some(value) => format!("{name}={value}"),
                None => (*name).to_owned(),
            })
            .collect();
        items.sort();
        resource.push('?');
        resource.push_str(&items.join("&"));
    }
    resource
}

/// The V1 `StringToSign`. `headers` may contain any headers; only
/// `x-oss-*` (case-insensitive) participate, lowercased, value-trimmed and
/// sorted by name, each rendered as `"name:value\n"`. `date` is the value of
/// `x-oss-date` (the Date line of the V1 layout).
pub fn canonical_string(
    method: &str,
    content_md5: &str,
    content_type: &str,
    date: &str,
    headers: &[(&str, &str)],
    canonical_resource: &str,
) -> String {
    let mut entries: Vec<(String, String)> = headers
        .iter()
        .filter(|(name, _)| name.len() >= 6 && name.as_bytes()[..6].eq_ignore_ascii_case(b"x-oss-"))
        .map(|(name, value)| (name.to_lowercase(), value.trim().to_owned()))
        .collect();
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    let canonical_headers: String = entries
        .iter()
        .map(|(name, value)| format!("{name}:{value}\n"))
        .collect();
    format!(
        "{method}\n{content_md5}\n{content_type}\n{date}\n{canonical_headers}{canonical_resource}"
    )
}

/// `Authorization: OSS {access_key_id}:{signature}`.
pub fn authorization_header(
    access_key_id: &str,
    access_key_secret: &str,
    string_to_sign: &str,
) -> String {
    format!(
        "OSS {access_key_id}:{}",
        sign(access_key_secret, string_to_sign)
    )
}

/// Object key percent-encoding for the URL path: each `/`-separated segment
/// keeps the RFC 3986 unreserved plus sub-delims set (same allow-list as
/// `transport::percent_encode_path_segment`, kept local because that helper
/// is private). The CanonicalizedResource uses the raw key instead.
fn encode_object_key(key: &str) -> String {
    key.split('/')
        .map(|segment| {
            segment
                .bytes()
                .map(|byte| {
                    if byte.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@".contains(&byte) {
                        (byte as char).to_string()
                    } else {
                        format!("%{byte:02X}")
                    }
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// TRN-10 can send `cname: "true"` with the custom host in `endpoint`.
/// The bucket stays in the signed resource even when absent from the URL.
fn host_base(credentials: &ObjectCredentials) -> String {
    // `endpoint` arrives host-only from STS; a stray scheme is stripped
    // defensively.
    let endpoint = credentials
        .endpoint
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/');
    match credentials.cname.trim() {
        "true" => format!("https://{endpoint}"),
        "" | "false" => format!("https://{}.{endpoint}", credentials.bucket),
        host => format!("https://{host}"),
    }
}

/// Case-insensitive lookup in an `OssHttpResponse` header list.
fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

/// First `<tag>…</tag>` text in an XML body (multipart responses never nest
/// a same-named element inside itself).
pub fn xml_tag_value(body: &[u8], tag: &str) -> Option<String> {
    let text = std::str::from_utf8(body).ok()?;
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = text.find(&open)? + open.len();
    let end = text[start..].find(&close)? + start;
    let value = text[start..end].trim();
    (!value.is_empty()).then(|| value.to_owned())
}

// --- part size policy (official web client, TRN-11 evidence) ----------------

/// TRF-U08: part size follows the official client exactly:
/// `max(1 MiB, ceil(size / 10_000))` rounded up to a 1 MiB multiple. The old
/// 8 MiB floor was our own deviation (it 8x-ed the re-send cost of a failed
/// part on weak networks); resolve-to-official restores 1 MiB, still aligned
/// and still inside OSS's 10 000-part and 5 GiB per-part limits.
pub fn oss_part_size(file_size: u64) -> u64 {
    const MIB: u64 = 1 << 20;
    const MIN_PART: u64 = MIB;
    const PART_CAP: u64 = crate::transport::tuning::OSS_PART_CAP;
    let raw = file_size.div_ceil(PART_CAP);
    let aligned = raw.div_ceil(MIB) * MIB;
    MIN_PART.max(aligned)
}

/// `CompleteMultipartUpload` XML body, matching the web-observed template.
/// ETag values are inserted verbatim (the part-response `ETag` header value
/// is reused as received, quotes included) after XML escaping.
/// Parts are defensively sorted by `part_number` ascending to prevent OSS
/// `InvalidPartOrder` errors even if a caller supplies an unsorted slice.
pub fn complete_xml(parts: &[ObjectPart]) -> String {
    let mut sorted = parts.to_vec();
    sorted.sort_by_key(|part| part.part_number);
    let mut xml =
        String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<CompleteMultipartUpload>\n");
    for part in &sorted {
        let etag = part
            .etag
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        xml.push_str(&format!(
            "<Part>\n<PartNumber>{}</PartNumber>\n<ETag>{etag}</ETag>\n</Part>\n",
            part.part_number
        ));
    }
    xml.push_str("</CompleteMultipartUpload>");
    xml
}

// --- raw object-storage HTTP seam --------------------------------------------

/// `HttpPort` cannot carry the OSS plane: its request body is JSON-only (part
/// bytes are raw) and its response exposes neither headers (part `ETag`) nor
/// raw bytes (initiate/complete XML). `OssHttpPort` mirrors the `HttpPort`
/// shape with raw bodies/headers so `OssObjectStorage` stays socket-free in
/// tests. A `reqwest`-backed implementation belongs to the wiring layer
/// (human-owned; this agent must not edit `http_port.rs` or `wiring/*`).
pub struct OssHttpRequest {
    pub method: String,
    pub url: String,
    /// All values are `SecretText`: the URL and `Authorization` are
    /// account-bearing (PV-12), so nothing renders through `Debug`.
    pub headers: Vec<(String, SecretText)>,
    pub body: Option<bytes::Bytes>,
}

impl std::fmt::Debug for OssHttpRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OssHttpRequest")
            .field("method", &self.method)
            .field("url", &"[REDACTED]")
            .field("headers", &self.headers)
            .field("body", &self.body.as_ref().map(bytes::Bytes::len))
            .finish()
    }
}

impl OssHttpRequest {
    /// Case-insensitive header lookup (test/assembly helper).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.expose())
    }
}

pub struct OssHttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl std::fmt::Debug for OssHttpResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Response bodies/headers can echo account keys, ETags and XML.
        f.debug_struct("OssHttpResponse")
            .field("status", &self.status)
            .field("headers", &self.headers.len())
            .field("body", &self.body.len())
            .finish()
    }
}

pub type OssHttpFuture<'a> =
    Pin<Box<dyn Future<Output = Result<OssHttpResponse, TransportError>> + Send + 'a>>;

pub trait OssHttpPort: Send + Sync {
    fn request<'a>(&'a self, request: OssHttpRequest) -> OssHttpFuture<'a>;
}

impl<T: OssHttpPort + ?Sized> OssHttpPort for Arc<T> {
    fn request<'a>(&'a self, request: OssHttpRequest) -> OssHttpFuture<'a> {
        (**self).request(request)
    }
}

// --- the concrete storage -----------------------------------------------------

const OCTET_STREAM: &str = "application/octet-stream";
const XML_CONTENT_TYPE: &str = "application/xml";

/// PV-23: the Aliyun OSS V1 implementation of `ObjectStorage`. All signing
/// is local; all bytes go through the injected port.
pub struct OssObjectStorage {
    http: Arc<dyn OssHttpPort>,
    clock: Arc<dyn Fn() -> i64 + Send + Sync>,
    user_agent: String,
}

impl std::fmt::Debug for OssObjectStorage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OssObjectStorage")
            .field("http", &"[port]")
            .field("clock", &"[function]")
            .field("user_agent", &self.user_agent)
            .finish()
    }
}

impl OssObjectStorage {
    pub fn new(http: Arc<dyn OssHttpPort>) -> Self {
        Self {
            http,
            clock: Arc::new(now_seconds),
            user_agent: "mypikpak-rust/0.1.0".to_owned(),
        }
    }

    /// Test/assembly hook: inject a fixed clock (Unix seconds).
    pub fn with_clock(mut self, clock: Arc<dyn Fn() -> i64 + Send + Sync>) -> Self {
        self.clock = clock;
        self
    }

    /// Assumption to confirm against `OFFICIAL`: our own user agent
    /// (PK-001) instead of the ali-oss SDK string the web client sends.
    pub fn with_user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.user_agent = user_agent.into();
        self
    }

    #[allow(clippy::too_many_arguments)] // request builder: credentials + verb + body + sub-resources
    fn build(
        &self,
        credentials: &ObjectCredentials,
        method: &str,
        content_type: Option<&str>,
        body: Option<bytes::Bytes>,
        with_md5: bool,
        canonical_subs: &[SubResource<'_>],
        wire_query: Option<&str>,
    ) -> OssHttpRequest {
        let date = rfc1123_gm((self.clock)());
        let md5_line = match (&body, with_md5) {
            (Some(bytes), true) => content_md5(bytes),
            _ => String::new(),
        };
        let resource = canonicalized_resource(
            &credentials.bucket,
            credentials.object_key.expose(),
            canonical_subs,
        );
        let token = credentials.security_token.expose();
        let signing_headers = [
            ("x-oss-date", date.as_str()),
            ("x-oss-security-token", token),
            ("x-oss-user-agent", self.user_agent.as_str()),
        ];
        let string_to_sign = canonical_string(
            method,
            &md5_line,
            content_type.unwrap_or_default(),
            &date,
            &signing_headers,
            &resource,
        );
        let authorization = authorization_header(
            credentials.access_key_id.expose(),
            credentials.access_key_secret.expose(),
            &string_to_sign,
        );
        let mut url = format!(
            "{}/{}",
            host_base(credentials),
            encode_object_key(credentials.object_key.expose())
        );
        if let Some(query) = wire_query {
            url.push('?');
            url.push_str(query);
        }
        let mut headers: Vec<(String, SecretText)> = Vec::new();
        if !md5_line.is_empty() {
            headers.push(("content-md5".to_owned(), SecretText::new(md5_line)));
        }
        if let Some(content_type) = content_type {
            headers.push(("content-type".to_owned(), SecretText::new(content_type)));
        }
        headers.push(("x-oss-date".to_owned(), SecretText::new(date)));
        headers.push(("x-oss-security-token".to_owned(), SecretText::new(token)));
        headers.push((
            "x-oss-user-agent".to_owned(),
            SecretText::new(self.user_agent.clone()),
        ));
        headers.push(("authorization".to_owned(), SecretText::new(authorization)));
        OssHttpRequest {
            method: method.to_owned(),
            url,
            headers,
            body,
        }
    }

    async fn sent(&self, request: OssHttpRequest) -> Result<OssHttpResponse, ObjectError> {
        self.http
            .request(request)
            .await
            .map_err(|_| ObjectError::NoResponse)
            .and_then(|response| {
                // LUP-B02: collect validated `ratelimit-*` headers from OSS
                // upload responses (PUT, multipart, and refused answers).
                crate::ops::upload::stats::observe_quota_headers(
                    response
                        .headers
                        .iter()
                        .map(|(name, value)| (name.as_str(), value.as_str())),
                );
                if !super::classify::is_rejection_status(response.status) {
                    Ok(response)
                } else {
                    let xml_code = xml_tag_value(&response.body, "Code");
                    Err(match xml_code.as_deref() {
                        Some("InvalidPartOrder") => ObjectError::InvalidPartOrder,
                        Some("NoSuchUpload") => ObjectError::NoSuchUpload,
                        _ => {
                            let retry_after_ms = header_value(&response.headers, "retry-after")
                                .and_then(|value| {
                                    crate::http_port::retry_after_ms(
                                        value,
                                        crate::platform::clock::now(),
                                    )
                                });
                            match crate::ops::upload::RefusalMeta::from_response(
                                response.status,
                                xml_code.as_deref(),
                                retry_after_ms,
                            ) {
                                Some(meta) => ObjectError::Refused(meta),
                                None => ObjectError::Status(response.status),
                            }
                        }
                    })
                }
            })
    }
}

impl ObjectStorage for OssObjectStorage {
    /// Small file: one `PUT /{key}` with `Content-MD5` over the bytes.
    fn put<'a>(
        &'a self,
        credentials: &'a ObjectCredentials,
        body: bytes::Bytes,
    ) -> ObjectFuture<'a, ()> {
        let request = self.build(
            credentials,
            "PUT",
            Some(OCTET_STREAM),
            Some(body),
            true,
            &[],
            None,
        );
        Box::pin(async move { self.sent(request).await.map(|_| ()) })
    }

    /// `POST /{key}?uploads=`; the UploadId comes back in the XML body.
    fn initiate<'a>(&'a self, credentials: &'a ObjectCredentials) -> ObjectFuture<'a, String> {
        let request = self.build(
            credentials,
            "POST",
            Some(OCTET_STREAM),
            None,
            false,
            &[("uploads", None)],
            Some("uploads="),
        );
        Box::pin(async move {
            let response = self.sent(request).await?;
            // A 2xx without a readable UploadId still means "answer received,
            // nothing committed": report the received status.
            xml_tag_value(&response.body, "UploadId").ok_or(ObjectError::Status(response.status))
        })
    }

    /// `PUT /{key}?partNumber=N&uploadId=ID`; the ETag comes from the
    /// response headers. Web evidence sent no `Content-MD5` on parts, so
    /// none is added (the signature's Content-MD5 line stays empty).
    fn put_part<'a>(
        &'a self,
        credentials: &'a ObjectCredentials,
        upload_id: &'a str,
        part_number: u32,
        body: bytes::Bytes,
    ) -> ObjectFuture<'a, String> {
        let part_owned = part_number.to_string();
        let request = self.build(
            credentials,
            "PUT",
            Some(OCTET_STREAM),
            Some(body),
            false,
            &[
                ("partNumber", Some(part_owned.as_str())),
                ("uploadId", Some(upload_id)),
            ],
            Some(&format!("partNumber={part_owned}&uploadId={upload_id}")),
        );
        Box::pin(async move {
            let response = self.sent(request).await?;
            // Same rule as `initiate`: an answer without the ETag is a
            // received-but-unusable outcome, reported as `Status`.
            header_value(&response.headers, "etag")
                .map(str::to_owned)
                .ok_or(ObjectError::Status(response.status))
        })
    }

    /// `POST /{key}?uploadId=ID` with the `CompleteMultipartUpload` XML.
    fn complete<'a>(
        &'a self,
        credentials: &'a ObjectCredentials,
        upload_id: &'a str,
        parts: Vec<ObjectPart>,
    ) -> ObjectFuture<'a, ()> {
        let xml = complete_xml(&parts);
        let request = self.build(
            credentials,
            "POST",
            Some(XML_CONTENT_TYPE),
            Some(bytes::Bytes::from(xml.into_bytes())),
            true,
            &[("uploadId", Some(upload_id))],
            Some(&format!("uploadId={upload_id}")),
        );
        Box::pin(async move { self.sent(request).await.map(|_| ()) })
    }

    /// `DELETE /{key}?uploadId=ID`; PV-25 treats every answer as best-effort.
    fn abort<'a>(
        &'a self,
        credentials: &'a ObjectCredentials,
        upload_id: &'a str,
    ) -> ObjectFuture<'a, ()> {
        let request = self.build(
            credentials,
            "DELETE",
            None,
            None,
            false,
            &[("uploadId", Some(upload_id))],
            Some(&format!("uploadId={upload_id}")),
        );
        Box::pin(async move { self.sent(request).await.map(|_| ()) })
    }
}
