pub mod detail;
pub mod search;
use mypikpak_core::library::{cover::cid::parts, ports::*};
use mypikpak_domain::{error::DomainError, library::ScrapeCandidate};
use scraper::{ElementRef, Selector};
pub struct JavDb;
fn selector(css: &str) -> Selector {
    Selector::parse(css).expect("static selector")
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
    if r.status != 200 {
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
            parts(code).ok_or(DomainError::InvalidInput)?;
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
