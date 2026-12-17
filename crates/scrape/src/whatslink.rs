//! CLD-PV-2/5: whatslink.info adapter. It deliberately does not use
//! `ScrapeHttp`/`Site`/`ThrottledHttp` (R1): it takes the proxy-aware reqwest
//! client snapshot and sends at most two HTTPS requests — the JSON lookup and
//! one cover download — with no redirects, no retries and a 6 s per-request
//! timeout. Everything here stays inside Rust memory; nothing is logged.

use std::{sync::Arc, time::Duration};

use mypikpak_core::cloud::{LinkPreviewSource, PreviewCover, RawLinkPreview, ports::CloudFuture};
use mypikpak_domain::error::DomainError;
use reqwest::{Client, Url};

use crate::http::ReqwestScrapeHttp;

const WHATSLINK_API: &str = "https://whatslink.info/api/v1/link";
const WHATSLINK_IMAGE_HOST: &str = "whatslink.link";
const REQUEST_TIMEOUT: Duration =
    Duration::from_millis(mypikpak_domain::limits::WHATSLINK_TIMEOUT_MS);
const JSON_MAX_BYTES: usize = mypikpak_domain::limits::WHATSLINK_JSON_MAX_BYTES;
const IMAGE_MAX_BYTES: usize =
    mypikpak_domain::limits::THUMBNAIL_MAX_BYTES as usize;

pub struct WhatsLinkPreview {
    http: Arc<ReqwestScrapeHttp>,
}

impl WhatsLinkPreview {
    pub fn new(http: Arc<ReqwestScrapeHttp>) -> Self {
        Self { http }
    }
}

/// Parsed API body before the cover is downloaded.
#[derive(Debug, PartialEq, Eq)]
struct WhatsLinkBody {
    name: String,
    size_bytes: Option<u64>,
    count: Option<u64>,
    is_folder: bool,
    cover_url: Option<String>,
}

impl LinkPreviewSource for WhatsLinkPreview {
    fn preview(&self, link: &str) -> CloudFuture<'_, Option<RawLinkPreview>> {
        let link = link.to_owned();
        Box::pin(async move {
            let link = link.trim();
            if link.is_empty() {
                return Err(DomainError::InvalidInput);
            }
            let client = self.http.client();
            let body = fetch(&client, &api_url(link)?, JSON_MAX_BYTES).await?;
            let Some(parsed) = parse_body(&body)? else {
                return Ok(None);
            };
            let cover = match parsed.cover_url.as_deref() {
                Some(url) => fetch_cover(&client, url).await,
                None => None,
            };
            Ok(Some(RawLinkPreview {
                name: parsed.name,
                size_bytes: parsed.size_bytes,
                file_count: parsed.count,
                is_folder: parsed.is_folder,
                cover,
            }))
        })
    }
}

/// R2: the only API URL shape this adapter ever sends. `url` is the sole
/// parameter and `Url` percent-encodes it.
fn api_url(link: &str) -> Result<Url, DomainError> {
    let mut url = Url::parse(WHATSLINK_API).map_err(|_| DomainError::DriveInvalidResponse)?;
    url.query_pairs_mut().append_pair("url", link);
    Ok(url)
}

/// R2: screenshot URL allowlist — https, exact host, no port/user/query/
/// fragment, and `/image/<32 lowercase hex>` only.
fn image_url_allowed(url: &str) -> bool {
    let Ok(parsed) = Url::parse(url) else {
        return false;
    };
    if parsed.scheme() != "https"
        || parsed.host_str() != Some(WHATSLINK_IMAGE_HOST)
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return false;
    }
    let Some(name) = parsed.path().strip_prefix("/image/") else {
        return false;
    };
    name.len() == 32
        && name
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn parse_body(body: &[u8]) -> Result<Option<WhatsLinkBody>, DomainError> {
    let data: serde_json::Value =
        serde_json::from_slice(body).map_err(|_| DomainError::DriveInvalidResponse)?;
    let is_folder = match data["type"].as_str().unwrap_or_default() {
        "FOLDER" => true,
        "FILE" => false,
        // `UNKNOWN` (and any future value) is a silent no-preview.
        _ => return Ok(None),
    };
    let cover_url = data["screenshots"]
        .as_array()
        .and_then(|shots| shots.first())
        .and_then(|shot| shot["screenshot"].as_str())
        .filter(|url| image_url_allowed(url))
        .map(str::to_owned);
    Ok(Some(WhatsLinkBody {
        name: data["name"].as_str().unwrap_or_default().to_owned(),
        size_bytes: number(&data["size"]),
        count: number(&data["count"]),
        is_folder,
        cover_url,
    }))
}

fn number(value: &serde_json::Value) -> Option<u64> {
    value.as_u64().or_else(|| {
        let float = value.as_f64()?;
        (float.is_finite() && float >= 0.0 && float <= u64::MAX as f64).then_some(float as u64)
    })
}

/// One GET with a 6 s timeout and a strict streaming cap; never redirected
/// (the shared client is `redirect::Policy::none()`).
async fn fetch(client: &Client, url: &Url, cap: usize) -> Result<Vec<u8>, DomainError> {
    let mut response = client
        .get(url.clone())
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await
        .map_err(|_| DomainError::NetworkFailed)?;
    if crate::http::status_outcome(response.status().as_u16()) != crate::http::ScrapeStatus::Ok {
        return Err(DomainError::NetworkFailed);
    }
    read_capped(&mut response, cap).await
}

/// PV-CR-6: the streaming body the cap applies to — `reqwest::Response` in
/// production, a chunk list in tests, so the cap is provable without a network.
/// Boxed and `Send` so the adapter's `CloudFuture` stays `Send`.
type ChunkFuture<'a> = std::pin::Pin<
    Box<dyn std::future::Future<Output = Result<Option<Vec<u8>>, DomainError>> + Send + 'a>,
>;

trait ChunkStream {
    fn next_chunk(&mut self) -> ChunkFuture<'_>;
}

impl ChunkStream for reqwest::Response {
    fn next_chunk(&mut self) -> ChunkFuture<'_> {
        Box::pin(async move {
            self.chunk()
                .await
                .map(|chunk| chunk.map(|bytes| bytes.to_vec()))
                .map_err(|_| DomainError::NetworkFailed)
        })
    }
}

async fn read_capped<S: ChunkStream>(source: &mut S, cap: usize) -> Result<Vec<u8>, DomainError> {
    let mut body = Vec::new();
    while let Some(chunk) = source.next_chunk().await? {
        if body.len() + chunk.len() > cap {
            return Err(DomainError::InvalidInput);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// R8: a cover that fails any check is dropped; the name/size preview survives.
async fn fetch_cover(client: &Client, url: &str) -> Option<PreviewCover> {
    if !image_url_allowed(url) {
        return None;
    }
    let bytes = fetch(client, &Url::parse(url).ok()?, IMAGE_MAX_BYTES)
        .await
        .ok()?;
    Some(PreviewCover {
        mime: cover_mime(&bytes)?,
        bytes: bytes.into(),
    })
}

fn cover_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEX: &str = "0123456789abcdef0123456789abcdef";

    fn body(json: serde_json::Value) -> Vec<u8> {
        serde_json::to_vec(&json).unwrap()
    }

    #[test]
    fn parses_folder_with_screenshots() {
        let parsed = parse_body(&body(serde_json::json!({
            "error": "",
            "type": "FOLDER",
            "file_type": "video",
            "name": "示例合集",
            "size": 14799165823_u64,
            "count": 3,
            "screenshots": [
                {"time": 0, "screenshot": format!("https://whatslink.link/image/{HEX}")},
                {"time": 10, "screenshot": format!("https://whatslink.link/image/{HEX}")}
            ]
        })))
        .unwrap()
        .expect("folder preview");
        assert!(parsed.is_folder);
        assert_eq!(parsed.name, "示例合集");
        assert_eq!(parsed.size_bytes, Some(14799165823));
        assert_eq!(parsed.count, Some(3));
        assert_eq!(
            parsed.cover_url.as_deref(),
            Some(format!("https://whatslink.link/image/{HEX}").as_str())
        );
    }

    #[test]
    fn unknown_type_is_no_preview() {
        assert!(
            parse_body(&body(serde_json::json!({
                "error": "",
                "type": "UNKNOWN",
                "name": "",
                "size": 0,
                "count": 0,
                "screenshots": null
            })))
            .unwrap()
            .is_none()
        );
    }

    #[test]
    fn null_screenshots_ok() {
        let parsed = parse_body(&body(serde_json::json!({
            "error": "",
            "type": "FILE",
            "name": "示例文件.mkv",
            "size": 2048,
            "count": 1,
            "screenshots": null
        })))
        .unwrap()
        .expect("file preview");
        assert!(!parsed.is_folder);
        assert_eq!(parsed.name, "示例文件.mkv");
        assert_eq!(parsed.cover_url, None);
    }

    #[test]
    fn rejects_non_whitelisted_screenshot_host() {
        let parsed = parse_body(&body(serde_json::json!({
            "type": "FILE",
            "name": "示例文件.mkv",
            "size": 2048,
            "count": 1,
            "screenshots": [{"time": 0, "screenshot": format!("https://evil.example/image/{HEX}")}]
        })))
        .unwrap()
        .expect("preview survives without a cover");
        assert_eq!(parsed.name, "示例文件.mkv");
        assert_eq!(parsed.cover_url, None);
    }

    #[test]
    fn whatslink_allowlist() {
        let ok = format!("https://whatslink.link/image/{HEX}");
        assert!(image_url_allowed(&ok));
        assert!(!image_url_allowed(&format!(
            "http://whatslink.link/image/{HEX}"
        )));
        assert!(!image_url_allowed(&format!(
            "https://evil.example/image/{HEX}"
        )));
        assert!(!image_url_allowed(&format!(
            "https://whatslink.link/image/{HEX}?x=1"
        )));
        assert!(!image_url_allowed(&format!(
            "https://whatslink.link/thumb/{HEX}"
        )));
        assert!(!image_url_allowed(&format!(
            "https://whatslink.link/image/{}%2F",
            "a".repeat(29)
        )));
        assert!(!image_url_allowed(&format!(
            "https://whatslink.link:8443/image/{HEX}"
        )));
        assert!(!image_url_allowed(&format!(
            "https://user@whatslink.link/image/{HEX}"
        )));
        assert!(!image_url_allowed(&format!(
            "https://whatslink.link/image/{}",
            HEX.to_ascii_uppercase()
        )));
    }

    /// PV-CR-6/R2: the API URL the adapter builds carries the original link in
    /// exactly one `url` pair, nothing else.
    #[test]
    fn whatslink_api_url_has_single_url_pair() {
        let link = "magnet:?xt=urn:btih:demo&dn=a b#fragment";
        let url = api_url(link).unwrap();
        assert_eq!(url.scheme(), "https");
        assert_eq!(url.host_str(), Some("whatslink.info"));
        assert_eq!(url.path(), "/api/v1/link");
        let pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();
        assert_eq!(pairs, vec![("url".to_owned(), link.to_owned())]);
    }

    /// PV-CR-6/R1: the streamed cap aborts on the byte that would exceed it and
    /// keeps an exactly-at-cap body.
    #[tokio::test]
    async fn whatslink_read_capped_aborts_at_cap_plus_one() {
        struct Chunks(std::collections::VecDeque<Vec<u8>>);

        impl ChunkStream for Chunks {
            fn next_chunk(&mut self) -> ChunkFuture<'_> {
                let next = self.0.pop_front();
                Box::pin(async move { Ok(next) })
            }
        }

        let mut exact = Chunks([vec![1_u8; 8]].into());
        assert_eq!(read_capped(&mut exact, 8).await.unwrap().len(), 8);

        let mut over = Chunks([vec![1_u8; 8], vec![2_u8; 1]].into());
        assert_eq!(
            read_capped(&mut over, 8).await.unwrap_err(),
            DomainError::InvalidInput
        );
    }
}
