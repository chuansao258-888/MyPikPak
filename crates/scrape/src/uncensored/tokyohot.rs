//! Tokyo-Hot official search + detail pages (SCRX-U2, R9/R10).
use crate::dom::{selector, text};
use mypikpak_core::library::ports::*;
use mypikpak_domain::{error::DomainError, library::*};
use scraper::{ElementRef, Html, Selector};

pub const HOST: &str = "www.tokyo-hot.com";

pub struct TokyoHot;

/// LIB-B77 a: the id of the product link whose `/product/<id>/` equals `code`,
/// else of the first one whose picture names exactly `code` (case-insensitive;
/// R5-2). Older works are kept under an inner id. `None` when the search page
/// has no exact hit.
pub fn search(html: &str, code: &str) -> Option<String> {
    let doc = Html::parse_document(html);
    let anchor_selector = selector("a[href]").ok()?;
    let image_selector = selector("img").ok()?;
    let mut by_picture = None;
    for anchor in doc.select(&anchor_selector) {
        let Some(href) = anchor.attr("href") else {
            continue;
        };
        let Some(id) = href
            .strip_prefix("/product/")
            .and_then(|rest| rest.strip_suffix('/'))
        else {
            continue;
        };
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            continue;
        }
        if id.eq_ignore_ascii_case(code) {
            return Some(id.to_owned());
        }
        if by_picture.is_none() && picture_names(anchor, &image_selector, code) {
            by_picture = Some(id.to_owned());
        }
    }
    by_picture
}

fn picture_names(anchor: ElementRef<'_>, image_selector: &Selector, code: &str) -> bool {
    anchor.select(image_selector).any(|image| {
        ["alt", "title"]
            .iter()
            .filter_map(|name| image.attr(name))
            .any(|value| value.eq_ignore_ascii_case(code))
    })
}

/// Prefer the same-work jacket, named by the number (LIB-B77 c) or by the id.
/// Older pages may only link a vcap still.
fn cover_url(doc: &Html, code: &str, id: &str) -> Result<String, DomainError> {
    let anchor_selector = selector("a[href]")?;
    let numbered = format!("/media/{id}/jacket/{}.jpg", code.to_ascii_lowercase());
    let jacket = format!("/media/{id}/jacket/{id}.jpg");
    let vcap = format!("/media/{id}/vcap/");
    Ok(doc
        .select(&anchor_selector)
        .filter_map(|anchor| anchor.attr("href"))
        .filter(|href| crate::http::allowed(Site::TokyoHot, href))
        .filter_map(|href| {
            let url = reqwest::Url::parse(href).ok()?;
            let path = url.path();
            if path == numbered {
                Some((0, url))
            } else if path == jacket {
                Some((1, url))
            } else if path.starts_with(&vcap)
                && path
                    .rsplit('/')
                    .next()
                    .is_some_and(|name| name.starts_with("640x480") && name.ends_with(".jpg"))
            {
                Some((2, url))
            } else {
                None
            }
        })
        .min_by_key(|(priority, _)| *priority)
        .map(|(_, url)| url.to_string())
        .unwrap_or_default())
}

fn clock_minutes(value: &str) -> Option<u32> {
    let parts = value
        .split(':')
        .map(|p| p.trim().parse::<u32>().ok())
        .collect::<Option<Vec<_>>>()?;
    match parts.as_slice() {
        [h, m, s] => Some((h * 3600 + m * 60 + s) / 60),
        [m, s] => Some((m * 60 + s) / 60),
        _ => None,
    }
}

fn detail_rows(doc: &Html) -> Result<Vec<(String, ElementRef<'_>)>, DomainError> {
    let dt_selector = selector("dl.info dt")?;
    // R5-10: each name takes the value that follows it, not the one of its rank.
    Ok(doc
        .select(&dt_selector)
        .filter_map(|dt| {
            let dd = dt.next_siblings().find_map(ElementRef::wrap)?;
            (dd.value().name() == "dd").then(|| (text(dt), dd))
        })
        .collect())
}

/// LIB-B77 a: whether the page itself states the number.
fn states_number(html: &str, code: &str) -> Result<bool, DomainError> {
    let doc = Html::parse_document(html);
    Ok(detail_rows(&doc)?.into_iter().any(|(key, dd)| {
        matches!(key.as_str(), "作品番号" | "Product ID") && text(dd).eq_ignore_ascii_case(code)
    }))
}

/// LIB-B77 d: a value that only names a remaster or the exclusive offer is no series.
fn names_series(value: &str) -> bool {
    let value = value.to_ascii_lowercase();
    value != "tokyo hot exclusive"
        && value != "撮りおろし徹底陵辱ビデオ"
        && ![
            "aiデジタルリマスター",
            "ai-enhanced digital remaster",
            "ai digitally remastered",
        ]
        .iter()
        .any(|prefix| value.starts_with(prefix))
}

pub fn detail(html: &str, code: &str, id: &str) -> Result<ScrapeCandidate, DomainError> {
    let doc = Html::parse_document(html);
    let fanart = cover_url(&doc, code, id)?;
    let title_selector = selector("h2")?;
    let title = doc
        .select(&title_selector)
        .next()
        .map(text)
        .unwrap_or_default();
    if title.is_empty() {
        return Err(DomainError::DriveInvalidResponse);
    }
    let mut actors = vec![];
    let mut tags = vec![];
    let mut label = String::new();
    let mut series = String::new();
    let mut release_date = String::new();
    let mut runtime_min = None;
    let link_selector = selector("a")?;
    for (key, dd) in detail_rows(&doc)? {
        let links = || {
            dd.select(&link_selector)
                .map(text)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
        };
        // LIB-B77 b/d: Japanese and English names; only Play gives tags.
        match key.as_str() {
            "出演者" | "Model" => actors.extend(links()),
            "プレイ内容" | "Play" => tags.extend(links()),
            "シリーズ" | "Theme" => {
                series = links()
                    .into_iter()
                    .find(|value| names_series(value))
                    .unwrap_or_default();
            }
            "レーベル" | "Label" => label = text(dd),
            "配信開始日" | "Release Date" => release_date = text(dd).replace('/', "-"),
            "収録時間" | "Duration" => runtime_min = clock_minutes(&text(dd)),
            _ => {}
        }
    }
    let cover_source = if fanart.is_empty() {
        CoverSource::NoOfficialCover
    } else {
        CoverSource::OfficialSite
    };
    Ok(ScrapeCandidate {
        candidate_id: id.into(),
        metadata: NfoMetadata {
            code: code.into(),
            title,
            release_date,
            runtime_min,
            label,
            series,
            actors,
            tags,
            fanart,
            ..Default::default()
        },
        source: ScrapeSourceKind::TokyoHot,
        cover: cover_source,
        diff: Default::default(),
    })
}

async fn get(http: &dyn ScrapeHttp, url: String) -> Result<String, DomainError> {
    let response = crate::http::get_checked(http, Site::TokyoHot, url, true).await?;
    String::from_utf8(response.body).map_err(|_| DomainError::DriveInvalidResponse)
}

async fn lookup(http: &dyn ScrapeHttp, code: &str) -> Result<Vec<ScrapeCandidate>, DomainError> {
    let id = code.to_ascii_lowercase();
    let html = get(http, format!("https://{HOST}/product/?q={id}")).await?;
    let Some(id) = search(&html, code) else {
        return Ok(vec![]);
    };
    // LIB-B77 b: the Japanese page.
    let html = get(http, format!("https://{HOST}/product/{id}/?lang=ja")).await?;
    if !id.eq_ignore_ascii_case(code) && !states_number(&html, code)? {
        return Ok(vec![]);
    }
    Ok(vec![detail(&html, code, &id)?])
}

impl ScrapeSource for TokyoHot {
    fn lookup<'a>(
        &'a self,
        http: &'a dyn ScrapeHttp,
        code: &'a str,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        Box::pin(lookup(http, code))
    }
}
