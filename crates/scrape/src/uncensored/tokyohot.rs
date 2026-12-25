//! Tokyo-Hot official search + detail pages (SCRX-U2, R9/R10).
use crate::dom::{selector, text};
use mypikpak_core::library::ports::*;
use mypikpak_domain::{error::DomainError, library::*};
use scraper::{ElementRef, Html};

pub const HOST: &str = "www.tokyo-hot.com";

pub struct TokyoHot;

/// Find the product link whose `/product/<id>/` equals `code` (case-insensitive).
/// `None` when the search page has no exact hit.
pub fn search(html: &str, code: &str) -> Option<String> {
    let doc = Html::parse_document(html);
    let anchor_selector = selector("a[href]").ok()?;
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
        if id.is_empty()
            || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            || !id.eq_ignore_ascii_case(code)
        {
            continue;
        }
        return Some(id.to_owned());
    }
    None
}

/// Prefer the same-work jacket. Older pages may only link a vcap still.
fn cover_url(doc: &Html, id: &str) -> Result<String, DomainError> {
    let anchor_selector = selector("a[href]")?;
    let jacket = format!("/media/{id}/jacket/{id}.jpg");
    let vcap = format!("/media/{id}/vcap/");
    Ok(doc
        .select(&anchor_selector)
        .filter_map(|anchor| anchor.attr("href"))
        .filter(|href| crate::http::allowed(Site::TokyoHot, href))
        .filter_map(|href| {
            let url = reqwest::Url::parse(href).ok()?;
            let path = url.path();
            if path == jacket {
                Some((0, url))
            } else if path.starts_with(&vcap)
                && path
                    .rsplit('/')
                    .next()
                    .is_some_and(|name| name.starts_with("640x480") && name.ends_with(".jpg"))
            {
                Some((1, url))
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
    let dd_selector = selector("dl.info dd")?;
    let dts = doc.select(&dt_selector).collect::<Vec<_>>();
    let dds = doc.select(&dd_selector).collect::<Vec<_>>();
    Ok(dts
        .into_iter()
        .zip(dds)
        .map(|(dt, dd)| (text(dt), dd))
        .collect())
}

pub fn detail(html: &str, code: &str, id: &str) -> Result<ScrapeCandidate, DomainError> {
    let doc = Html::parse_document(html);
    let fanart = cover_url(&doc, id)?;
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
        match key.as_str() {
            "Model" => actors.extend(links()),
            "Play" | "Theme" => tags.extend(links()),
            "Label" => label = text(dd),
            "Release Date" => release_date = text(dd).replace('/', "-"),
            "Duration" => runtime_min = clock_minutes(&text(dd)),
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
    let html = get(http, format!("https://{HOST}/product/{id}/")).await?;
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
