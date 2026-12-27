use crate::dom::{selector, text};
use mypikpak_core::library::ports::{HttpResponse, ScrapeHttp, Site};
use mypikpak_domain::{error::DomainError, library::ScrapeCandidate};
use scraper::{ElementRef, Html, Selector};

/// A site whose whole work is the function `lookup` of its module.
macro_rules! own_site {
    ($site:ident) => {
        pub struct $site;

        impl ScrapeSource for $site {
            fn lookup<'a>(
                &'a self,
                http: &'a dyn ScrapeHttp,
                code: &'a str,
            ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
                Box::pin(lookup(http, code))
            }
        }
    };
}
pub(super) use own_site;

/// The page of the work `id` of the sites that keep it under `/moviepages/`.
pub(super) async fn movie_page(
    http: &dyn ScrapeHttp,
    site: Site,
    host: &str,
    id: &str,
) -> Result<HttpResponse, DomainError> {
    let url = format!("https://{host}/moviepages/{id}/index.html");
    crate::http::get_checked(http, site, url, true).await
}

/// The one work with the number `id`, read by `parse`.
pub(super) async fn one_work(
    http: &dyn ScrapeHttp,
    site: Site,
    host: &str,
    id: Option<String>,
    parse: fn(&[u8], &str) -> Result<ScrapeCandidate, DomainError>,
) -> Result<Vec<ScrapeCandidate>, DomainError> {
    let id = id.ok_or(DomainError::InvalidInput)?;
    let response = movie_page(http, site, host, &id).await?;
    Ok(vec![parse(&response.body, &id)?])
}

/// The rows of a page of the Caribbeancom sites: the name of the field and its content.
pub(super) fn spec_rows(doc: &Html) -> Result<Vec<(String, Option<ElementRef<'_>>)>, DomainError> {
    let rows = selector("li.movie-spec")?;
    let title = selector(".spec-title")?;
    let content = selector(".spec-content")?;
    Ok(doc
        .select(&rows)
        .map(|row| {
            let name = row.select(&title).next().map(text).unwrap_or_default();
            (name, row.select(&content).next())
        })
        .collect())
}

/// The texts of the links of one row.
pub(super) fn names(content: Option<ElementRef<'_>>, links: &Selector) -> Vec<String> {
    content
        .into_iter()
        .flat_map(|content| content.select(links).map(text).collect::<Vec<_>>())
        .filter(|name| !name.is_empty())
        .collect()
}

/// The uncensored site pages that declare EUC-JP (SCRX-U2).
pub(super) fn decode_euc_jp(body: &[u8]) -> String {
    encoding_rs::EUC_JP.decode(body).0.into_owned()
}

pub(super) fn iso_duration_minutes(value: &str) -> Option<u32> {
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

pub(super) fn clock_minutes(value: &str) -> Option<u32> {
    let parts = value
        .trim()
        .split(':')
        .map(|part| part.trim().parse::<u32>().ok())
        .collect::<Option<Vec<_>>>()?;
    match parts.as_slice() {
        [h, m, s] => Some((h * 3600 + m * 60 + s) / 60),
        [m, s] => Some((m * 60 + s) / 60),
        _ => None,
    }
}
