//! Caribbean official movie page (EUC-JP). SCRX-U2, R10.
use mypikpak_core::library::ports::*;
use mypikpak_core::library::{CodeKind, extract_code};
use mypikpak_domain::{error::DomainError, library::*};
use scraper::{ElementRef, Html, Selector};

pub const HOST: &str = "www.caribbeancom.com";

pub struct Carib;

fn selector(css: &str) -> Result<Selector, DomainError> {
    Selector::parse(css).map_err(|_| DomainError::DriveInvalidResponse)
}

fn text(node: ElementRef<'_>) -> String {
    node.text().collect::<String>().trim().to_owned()
}

/// Caribbean pages are `charset=EUC-JP` (SCRX-U2). R10 authorises the
/// `encoding_rs` dependency for exactly this boundary.
pub fn decode(body: &[u8]) -> String {
    encoding_rs::EUC_JP.decode(body).0.into_owned()
}

fn iso_duration_minutes(value: &str) -> Option<u32> {
    let mut hours = 0_u32;
    let mut minutes = 0_u32;
    let mut seconds = 0_u32;
    let mut digits = String::new();
    let mut seen = false;
    for ch in value.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
            continue;
        }
        if let Ok(n) = digits.parse::<u32>() {
            match ch {
                'H' => hours = n,
                'M' => minutes = n,
                'S' => seconds = n,
                _ => {}
            }
            seen = true;
        }
        digits.clear();
    }
    seen.then(|| (hours * 3600 + minutes * 60 + seconds) / 60)
}

pub fn parse(body: &[u8], code: &str) -> Result<ScrapeCandidate, DomainError> {
    let html = decode(body);
    parse_html(&html, code)
}

pub fn parse_html(html: &str, code: &str) -> Result<ScrapeCandidate, DomainError> {
    let doc = Html::parse_document(html);
    let first = |css: &str| -> Result<String, DomainError> {
        Ok(doc
            .select(&selector(css)?)
            .next()
            .map(text)
            .unwrap_or_default())
    };
    let title = first("h1[itemprop='name']")?;
    if title.is_empty() {
        return Err(DomainError::DriveInvalidResponse);
    }
    let mut actors = vec![];
    let mut tags = vec![];
    let mut release_date = String::new();
    let mut runtime_min = None;
    let mut series = String::new();
    let row_selector = selector("li.movie-spec")?;
    let key_selector = selector(".spec-title")?;
    let content_selector = selector(".spec-content")?;
    let duration_selector = selector("span[itemprop='duration']")?;
    let actor_selector = selector("a[itemprop='actor']")?;
    let genre_selector = selector("a[itemprop='genre']")?;
    for row in doc.select(&row_selector) {
        let key = row
            .select(&key_selector)
            .next()
            .map(text)
            .unwrap_or_default();
        let content = row.select(&content_selector).next();
        match key.as_str() {
            "配信日" => release_date = content.map(text).unwrap_or_default().replace('/', "-"),
            "再生時間" => {
                runtime_min = content
                    .and_then(|c| {
                        c.select(&duration_selector)
                            .next()
                            .and_then(|s| s.attr("content").map(str::to_owned))
                    })
                    .as_deref()
                    .and_then(iso_duration_minutes);
            }
            "シリーズ" => series = content.map(text).unwrap_or_default(),
            "出演" => {
                actors.extend(content.into_iter().flat_map(|c| {
                    c.select(&actor_selector)
                        .map(text)
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                }));
            }
            "タグ" => {
                tags.extend(content.into_iter().flat_map(|c| {
                    c.select(&genre_selector)
                        .map(text)
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                }));
            }
            _ => {}
        }
    }
    let fanart = doc
        .select(&selector("meta[property='og:image']")?)
        .next()
        .and_then(|m| m.attr("content"))
        .filter(|s| crate::http::allowed(Site::Carib, s))
        .unwrap_or_default()
        .to_owned();
    let cover = if fanart.is_empty() {
        CoverSource::NoOfficialCover
    } else {
        CoverSource::OfficialSite
    };
    Ok(ScrapeCandidate {
        candidate_id: code.into(),
        metadata: NfoMetadata {
            code: code.into(),
            title,
            plot: first("p[itemprop='description']")?,
            release_date,
            runtime_min,
            series,
            actors,
            tags,
            fanart,
            ..Default::default()
        },
        source: ScrapeSourceKind::Carib,
        cover,
        diff: Default::default(),
    })
}

/// CRX-3: Caribbean page ids are `MMDDYY-NNN`; stored `010121_001` values are
/// normalized to the hyphenated route and validated before any request.
fn normalize_id(code: &str) -> Option<String> {
    let normalized = code.trim().replace('_', "-");
    let extracted = extract_code(&normalized, &[])?;
    (extracted.kind == CodeKind::Carib && extracted.value.eq_ignore_ascii_case(&normalized))
        .then_some(extracted.value)
}

async fn lookup(http: &dyn ScrapeHttp, code: &str) -> Result<Vec<ScrapeCandidate>, DomainError> {
    let id = normalize_id(code).ok_or(DomainError::InvalidInput)?;
    let url = format!("https://{HOST}/moviepages/{id}/index.html");
    let response = crate::http::get_checked(http, Site::Carib, url, true).await?;
    Ok(vec![parse(&response.body, &id)?])
}

impl ScrapeSource for Carib {
    fn lookup<'a>(
        &'a self,
        http: &'a dyn ScrapeHttp,
        code: &'a str,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        Box::pin(lookup(http, code))
    }
}
