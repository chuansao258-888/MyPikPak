pub mod detail;
pub mod search;
use mypikpak_core::library::ports::*;
use mypikpak_domain::{error::DomainError, library::ScrapeCandidate};
use scraper::{ElementRef, Selector};
pub struct JavDb;
fn selector(css: &str) -> Result<Selector, DomainError> {
    Selector::parse(css).map_err(|_| DomainError::DriveInvalidResponse)
}
fn text(node: ElementRef<'_>) -> String {
    node.text().collect::<String>().trim().to_owned()
}
async fn get(http: &dyn ScrapeHttp, path: &str) -> Result<String, DomainError> {
    let r = http
        .send(HttpRequest {
            site: Site::JavDb,
            url: format!("https://javdb.com{path}"),
            json: None,
            no_redirect: true,
        })
        .await?;
    if crate::http::status_outcome(r.status) != crate::http::ScrapeStatus::Ok {
        return Err(DomainError::NetworkFailed);
    }
    String::from_utf8(r.body).map_err(|_| DomainError::DriveInvalidResponse)
}
impl ScrapeSource for JavDb {
    fn lookup<'a>(
        &'a self,
        http: &'a dyn ScrapeHttp,
        code: &'a str,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        Box::pin(async move {
            // R6: JavDB is the fallback for HEYZO / FC2 / Tokyo-Hot / D2Pass /
            // Carib, so it accepts those codes as plain search words. The
            // exact title match below still rejects fuzzy hits.
            if code.len() < 4
                || code.len() > 40
                || !code
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                return Err(DomainError::InvalidInput);
            }
            let html = get(http, &format!("/search?q={code}&f=all")).await?;
            let mut hits = vec![];
            for id in search::parse(&html, code) {
                let html = get(http, &format!("/v/{id}")).await?;
                hits.push(detail::parse(&html, code, &id)?);
            }
            Ok(hits)
        })
    }
}
