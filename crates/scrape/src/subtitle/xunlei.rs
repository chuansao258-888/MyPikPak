use mypikpak_core::library::ports::{HttpRequest, HttpResponse, ScrapeHttp, Site};
use mypikpak_core::library::subtitle::PickedSubtitle;
use mypikpak_core::library::subtitle::pick::{self, Candidate};
use mypikpak_domain::error::DomainError;

/// SCRX S4: only these extensions may be written back to the cloud.
const ALLOWED_EXT: [&str; 4] = ["srt", "ass", "ssa", "vtt"];
/// SCRX C1: subtitle files are capped at 2 MiB.
const MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct XunleiItem {
    pub name: String,
    pub url: String,
    pub ext: String,
    pub duration: Option<u64>,
    pub lang: String,
    pub score: Option<f64>,
}

fn extension_of(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    path.rsplit('/')
        .next()
        .and_then(|file| file.rsplit_once('.'))
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default()
}

fn map_languages(languages: Option<&serde_json::Value>) -> String {
    let values = languages
        .and_then(|value| value.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if values.contains(&"简体") {
        "zh-Hans".into()
    } else if values.contains(&"繁体") {
        "zh-Hant".into()
    } else {
        "und".into()
    }
}

/// SCRX-S3 ②: keep only hits whose name strictly contains the code (the strict
/// picker decides). `ext` is taken from the download URL, not the JSON field.
pub fn parse(json: &str) -> Vec<XunleiItem> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return vec![];
    };
    let Some(data) = value.get("data").and_then(serde_json::Value::as_array) else {
        return vec![];
    };
    data.iter()
        .filter_map(|item| {
            let name = item.get("name")?.as_str()?.to_owned();
            let url = item.get("url")?.as_str()?.to_owned();
            let ext = extension_of(&url);
            if name.is_empty() || !ALLOWED_EXT.contains(&ext.as_str()) {
                return None;
            }
            Some(XunleiItem {
                name,
                url,
                ext,
                duration: item.get("duration").and_then(serde_json::Value::as_u64),
                lang: map_languages(item.get("languages")),
                score: item.get("score").and_then(serde_json::Value::as_f64),
            })
        })
        .collect()
}

fn encode_code(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    for byte in code.trim().bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn https(url: &str) -> String {
    if let Some(rest) = url.strip_prefix("http://") {
        format!("https://{rest}")
    } else if let Some(rest) = url.strip_prefix("//") {
        format!("https://{rest}")
    } else {
        url.to_owned()
    }
}

async fn get(http: &dyn ScrapeHttp, url: String) -> Result<HttpResponse, DomainError> {
    http.send(HttpRequest {
        site: Site::Xunlei,
        url,
        json: None,
        no_redirect: false,
    })
    .await
}

/// SCRX-S2 ②: Xunlei subtitle library by code name.
pub async fn find(
    http: &dyn ScrapeHttp,
    code: &str,
    video_ms: Option<u64>,
) -> Result<Option<PickedSubtitle>, DomainError> {
    let url = format!(
        "https://api-shoulei-ssl.xunlei.com/oracle/subtitle?name={}",
        encode_code(code)
    );
    let response = get(http, url).await?;
    if response.status != 200 {
        // SCRX-CR-5: a non-transient 4xx means "no result here", not a failure.
        return if super::no_result(response.status) {
            Ok(None)
        } else {
            Err(DomainError::NetworkFailed)
        };
    }
    let items = parse(&String::from_utf8_lossy(&response.body));
    let candidates = items
        .iter()
        .map(|item| Candidate {
            name: &item.name,
            duration_ms: item.duration,
            lang: &item.lang,
            score: item.score,
        })
        .collect::<Vec<_>>();
    let Some(index) = pick::best(&candidates, code, video_ms) else {
        return Ok(None);
    };
    let item = &items[index];
    let download = get(http, https(&item.url)).await?;
    if download.status != 200 {
        return if super::no_result(download.status) {
            Ok(None)
        } else {
            Err(DomainError::NetworkFailed)
        };
    }
    if download.body.len() > MAX_BYTES {
        return Err(DomainError::DriveInvalidResponse);
    }
    Ok(Some(PickedSubtitle {
        source: "xunlei".into(),
        lang: item.lang.clone(),
        ext: item.ext.clone(),
        bytes: download.body,
    }))
}
