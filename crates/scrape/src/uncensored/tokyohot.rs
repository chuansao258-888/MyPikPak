//! Tokyo-Hot official search + detail pages (SCRX-U2, R9/R10).
use mypikpak_core::library::ports::*;
use mypikpak_domain::{error::DomainError, library::*};
use scraper::{ElementRef, Html, Selector};

pub const HOST: &str = "www.tokyo-hot.com";

pub struct TokyoHot;

fn selector(css: &str) -> Selector {
    Selector::parse(css).expect("static selector")
}

fn text(node: ElementRef<'_>) -> String {
    node.text().collect::<String>().trim().to_owned()
}

/// Find the product link whose `/product/<id>/` equals `code` (case-insensitive).
/// `None` when the search page has no exact hit.
pub fn search(html: &str, code: &str) -> Option<String> {
    let doc = Html::parse_document(html);
    for anchor in doc.select(&selector("a[href]")) {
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
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            || !id.eq_ignore_ascii_case(code)
        {
            continue;
        }
        return Some(id.to_owned());
    }
    None
}

/// R8/CR-2: the factory cover is the detail page's first 640×480 vcap still
/// (`my.cdn.tokyo-hot.com/media/<id>/vcap/...`), never the 220×124 search
/// thumbnail that the size gate rejects.
fn vcap(html: &str) -> String {
    let doc = Html::parse_document(html);
    doc.select(&selector("a[href]"))
        .filter_map(|anchor| anchor.attr("href"))
        .find(|href| {
            href.contains("/vcap/")
                && href
                    .rsplit('/')
                    .next()
                    .is_some_and(|name| name.starts_with("640x480") && name.ends_with(".jpg"))
                && crate::http::allowed(Site::TokyoHot, href)
        })
        .unwrap_or_default()
        .to_owned()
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

fn detail_rows(doc: &Html) -> Vec<(String, ElementRef<'_>)> {
    let dts = doc.select(&selector("dl.info dt")).collect::<Vec<_>>();
    let dds = doc.select(&selector("dl.info dd")).collect::<Vec<_>>();
    dts.into_iter()
        .zip(dds)
        .map(|(dt, dd)| (text(dt), dd))
        .collect()
}

pub fn detail(html: &str, code: &str, id: &str) -> Result<ScrapeCandidate, DomainError> {
    let fanart = vcap(html);
    let doc = Html::parse_document(html);
    let title = doc
        .select(&selector("h2"))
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
    for (key, dd) in detail_rows(&doc) {
        let links = || {
            dd.select(&selector("a"))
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
    let response = http
        .send(HttpRequest {
            site: Site::TokyoHot,
            url,
            json: None,
            no_redirect: true,
        })
        .await?;
    if response.status != 200 {
        return Err(DomainError::NetworkFailed);
    }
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
