use mypikpak_core::library::ports::{HttpRequest, HttpResponse, ScrapeHttp, Site};
use mypikpak_core::library::subtitle::PickedSubtitle;
use mypikpak_core::library::subtitle::pick;
use mypikpak_domain::error::DomainError;
use scraper::{Html, Selector};

const MAX_BYTES: usize = 2 * 1024 * 1024;
const BASE: &str = "https://www.subtitlecat.com";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    /// Normalized comparison value taken from the result link slug.
    pub slug: String,
    /// Absolute detail-page URL.
    pub href: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DetailLinks {
    pub zh_cn: Option<String>,
    pub zh_tw: Option<String>,
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex(bytes[index + 1]), hex(bytes[index + 2]))
        {
            out.push(hi * 16 + lo);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn absolute(href: &str) -> String {
    if href.starts_with("http://") || href.starts_with("https://") {
        href.to_owned()
    } else if let Some(rest) = href.strip_prefix('/') {
        format!("{BASE}/{rest}")
    } else {
        format!("{BASE}/{href}")
    }
}

fn slug_of(href: &str) -> Option<String> {
    let path = href.split(['?', '#']).next().unwrap_or(href);
    let file = path.rsplit('/').next()?;
    let stem = file.strip_suffix(".html")?;
    let decoded = percent_decode(stem);
    (!decoded.is_empty()).then_some(decoded)
}

/// Rows of the SubtitleCat search table: `subs/<n>/<slug>.html`.
pub fn parse_search(html: &str) -> Vec<SearchHit> {
    let document = Html::parse_document(html);
    let Ok(selector) = Selector::parse("a[href]") else {
        return vec![];
    };
    document
        .select(&selector)
        .filter_map(|anchor| {
            let href = anchor.value().attr("href")?;
            let slug = slug_of(href)?;
            Some(SearchHit {
                slug,
                href: absolute(href),
            })
        })
        .collect()
}

/// The detail page's download anchors, `id="download_zh-CN"` / `download_zh-TW`.
pub fn parse_detail(html: &str) -> DetailLinks {
    let document = Html::parse_document(html);
    let link = |id: &str| -> Option<String> {
        let selector = Selector::parse(&format!("a#{id}")).ok()?;
        document
            .select(&selector)
            .next()
            .and_then(|anchor| anchor.value().attr("href"))
            .map(absolute)
    };
    DetailLinks {
        zh_cn: link("download_zh-CN"),
        zh_tw: link("download_zh-TW"),
    }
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

async fn get(http: &dyn ScrapeHttp, url: String) -> Result<HttpResponse, DomainError> {
    http.send(HttpRequest {
        site: Site::SubtitleCat,
        url,
        json: None,
        no_redirect: false,
    })
    .await
}

/// SCRX-S2 ③: search → slug match → detail → zh-CN else zh-TW `.srt`.
pub async fn find(
    http: &dyn ScrapeHttp,
    code: &str,
) -> Result<Option<PickedSubtitle>, DomainError> {
    let search_url = format!("{BASE}/index.php?search={}", encode_code(code));
    let response = get(http, search_url).await?;
    if response.status != 200 {
        // SCRX-CR-5: a non-transient 4xx means "no result here", not a failure.
        return if super::no_result(response.status) {
            Ok(None)
        } else {
            Err(DomainError::NetworkFailed)
        };
    }
    let hits = parse_search(&String::from_utf8_lossy(&response.body));
    let Some(hit) = hits
        .into_iter()
        .find(|hit| pick::slug_matches(&hit.slug, code))
    else {
        return Ok(None);
    };
    let detail = get(http, hit.href).await?;
    if detail.status != 200 {
        return if super::no_result(detail.status) {
            Ok(None)
        } else {
            Err(DomainError::NetworkFailed)
        };
    }
    let links = parse_detail(&String::from_utf8_lossy(&detail.body));
    let (url, lang) = match (links.zh_cn, links.zh_tw) {
        (Some(url), _) => (url, "zh-Hans"),
        (None, Some(url)) => (url, "zh-Hant"),
        _ => return Ok(None),
    };
    let download = get(http, url).await?;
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
        source: "subtitlecat".into(),
        lang: lang.into(),
        ext: "srt".into(),
        bytes: download.body,
    }))
}
