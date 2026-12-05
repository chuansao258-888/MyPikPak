use mypikpak_domain::time::parse_rfc3339_utc_ms;
use serde_json::Value;

use crate::transport::SecretText;

use super::WireDecodeError;
use super::flex::number_opt;

/// The `application/octet-stream` link key of the DRV-04 `usage=ALL`
/// response (TRN-01); the only link family the adapter may download from.
pub const OCTET_STREAM_LINK: &str = "application/octet-stream";
const HTTPS_PREFIX: &str = "https://";

/// PV-19: one resolved download source. `link_url` is secret-bearing
/// (signed direct link) and never renders (PV-12).
#[derive(Clone, PartialEq, Eq)]
pub struct DownloadWire {
    pub id: String,
    pub folder: bool,
    pub name: String,
    pub size: Option<u64>,
    pub modified_time: Option<String>,
    /// `params.gcid`, preferred identity ingredient; else top-level `hash`.
    pub content_id: Option<String>,
    pub link_url: Option<SecretText>,
    /// Raw `links[octet-stream].expire` (RFC 3339); parsed leniently.
    pub expire: Option<String>,
}

impl std::fmt::Debug for DownloadWire {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DownloadWire")
            .field("id", &self.id)
            .field("folder", &self.folder)
            .field("name", &self.name)
            .field("size", &self.size)
            .field("modified_time", &self.modified_time)
            .field("content_id", &self.content_id)
            .field("link_url", &self.link_url)
            .finish_non_exhaustive()
    }
}

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// The GCID of a file object: `params.gcid`, else the top-level `hash`.
pub fn content_id(value: &Value) -> Option<String> {
    value
        .get("params")
        .and_then(|params| params.get("gcid"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|gcid| !gcid.is_empty())
        .or_else(|| {
            value
                .get("hash")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|hash| !hash.is_empty())
        })
        .map(str::to_owned)
}

/// PV-19: `links["application/octet-stream"]` first, `web_content_link`
/// as fallback, `medias` never (transcoded streams are not the original
/// file). Returns `Ok(None)`-shaped `link_url` when neither is usable.
pub fn parse_download(value: &Value) -> Result<DownloadWire, WireDecodeError> {
    let id = text(value, "id").ok_or(WireDecodeError::Invalid)?;
    let folder = value.get("kind").and_then(Value::as_str) == Some("drive#folder");
    let octet = value
        .get("links")
        .and_then(Value::as_object)
        .and_then(|links| links.get(OCTET_STREAM_LINK));
    let link_url = octet
        .and_then(|link| link.get("url"))
        .and_then(Value::as_str)
        .or_else(|| {
            value
                .get("web_content_link")
                .and_then(Value::as_str)
                .filter(|url| is_downloadable(url))
        })
        .filter(|url| !url.is_empty())
        .map(SecretText::new);
    let expire = octet
        .and_then(|link| link.get("expire"))
        .and_then(Value::as_str)
        .filter(|expire| !expire.is_empty())
        .map(str::to_owned);
    Ok(DownloadWire {
        id,
        folder,
        name: text(value, "name").unwrap_or_default(),
        size: value.get("size").and_then(number_opt),
        modified_time: text(value, "modified_time"),
        content_id: content_id(value),
        link_url,
        expire,
    })
}

/// PV-38: the DRV-04 `thumbnail_link` of a file object (DRV-01 key list).
/// It is a signed content link, so it is secret-bearing like the download
/// link (PV-12) and there is deliberately no fallback to another field.
pub fn thumbnail_url(value: &Value) -> Option<SecretText> {
    text(value, "thumbnail_link").map(SecretText::new)
}

/// PV-20: a direct link must be an https URL without userinfo.
pub fn is_downloadable(url: &str) -> bool {
    let Some(rest) = strip_https(url) else {
        return false;
    };
    let authority = match rest.find(['/', '?', '#']) {
        Some(end) => &rest[..end],
        None => rest,
    };
    !authority.is_empty() && !authority.contains('@')
}

fn strip_https(url: &str) -> Option<&str> {
    let (head, _) = url.split_at(HTTPS_PREFIX.len().min(url.len()));
    if head.eq_ignore_ascii_case(HTTPS_PREFIX) {
        Some(&url[HTTPS_PREFIX.len()..])
    } else {
        None
    }
}

/// `expire` → absolute unix ms; missing or unparseable is `None` and the
/// caller applies the registered 10-minute default (PV-19).
pub fn expire_ms(expire: Option<&str>) -> Option<u64> {
    parse_rfc3339_utc_ms(expire).and_then(|ms| u64::try_from(ms).ok())
}
