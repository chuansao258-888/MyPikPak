pub mod actors;
pub mod detail;
pub mod door;
pub mod mark;
pub mod search;
use mypikpak_core::library::ports::*;
use mypikpak_domain::{
    error::DomainError,
    library::{ScrapeCandidate, ScrapeSourceKind},
};
use std::sync::Arc;

/// LC-45: the only cover address form accepted from a JavDB page:
/// `https://c0.jdbstatic.com/covers/<two id chars, lower case>/<id>.jpg`.
pub fn is_cover_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    if parsed.scheme() != "https"
        || parsed.host_str() != Some("c0.jdbstatic.com")
        || parsed.port().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return false;
    }
    let mut segments = parsed.path().split('/');
    if segments.next() != Some("") || segments.next() != Some("covers") {
        return false;
    }
    let (Some(folder), Some(file)) = (segments.next(), segments.next()) else {
        return false;
    };
    if segments.next().is_some() {
        return false;
    }
    let Some(id) = file.strip_suffix(".jpg") else {
        return false;
    };
    let id_ok = (3..=8).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_alphanumeric());
    let Some(prefix) = id.get(..2) else {
        return false;
    };
    let expected = prefix.to_ascii_lowercase();
    id_ok && folder == expected.as_str()
}

/// F-08 / LC-45: the one place that spells the JavDB work page address.
pub(crate) fn work_url(id: &str) -> String {
    format!("https://javdb.com/v/{id}")
}

/// A page of the site behind the access door. The picture host
/// (`c0.jdbstatic.com`) is not: it answers without a session.
pub(crate) fn is_site_page(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|url| url.host_str() == Some("javdb.com"))
}

/// The path of a link on a site page; the page writes some of its links in full.
fn link_path(link: &str) -> &str {
    link.strip_prefix("https://javdb.com").unwrap_or(link)
}

pub(crate) fn validate_code(code: &str) -> Result<(), DomainError> {
    if code.len() < 4
        || code.len() > 40
        || !code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(DomainError::InvalidInput);
    }
    Ok(())
}

pub struct JavDb {
    door: Arc<door::JavDbDoor>,
}

// reuse-ignore: the one JavDB page GET behind get and get_once; ScrapeClock is only a clock port
async fn get_with(
    door: &door::JavDbDoor,
    http: &dyn ScrapeHttp,
    path: &str,
    retry: bool,
    work_kind: Option<mypikpak_core::library::CodeKind>,
) -> Result<String, DomainError> {
    if door.is_closed() {
        return Err(DomainError::ScrapeSourceUnavailable);
    }
    let url = format!("https://javdb.com{path}");
    let response = http
        .send(HttpRequest {
            site: Site::JavDb,
            url: url.clone(),
            json: None,
            no_redirect: true,
            retry,
            max_bytes: None,
        })
        .await?;
    if let Some(kind) = work_kind
        && door.work_login_answer(&url, &response)
    {
        door.work_login(kind);
        return Err(DomainError::ScrapeLoginRequired);
    }
    door.observe(&response)?;
    let page = String::from_utf8(response.body).map_err(|_| DomainError::DriveInvalidResponse)?;
    if work_kind.is_some() {
        door.work_read();
    }
    Ok(page)
}

/// APH-R6 / LC-45: the one guarded JavDB page GET. While the door is closed
/// it asks nothing; a closing answer shuts the door and maps to
/// `ScrapeSourceUnavailable`.
pub(crate) async fn get(
    door: &door::JavDbDoor,
    http: &dyn ScrapeHttp,
    path: &str,
) -> Result<String, DomainError> {
    get_with(door, http, path, true, None).await
}

/// F-03: one attempt bounded by the transport timeout, for the photo run's
/// page GETs (no four-step retry behind a cancel).
pub(crate) async fn get_once(
    door: &door::JavDbDoor,
    http: &dyn ScrapeHttp,
    path: &str,
) -> Result<String, DomainError> {
    get_with(door, http, path, false, None).await
}

impl JavDb {
    pub fn new(door: Arc<door::JavDbDoor>) -> Self {
        Self { door }
    }

    async fn get(&self, http: &dyn ScrapeHttp, path: &str) -> Result<String, DomainError> {
        get(&self.door, http, path).await
    }
}
impl ScrapeSource for JavDb {
    fn answer_site(&self, _: mypikpak_core::library::CodeKind) -> Option<Site> {
        Some(Site::JavDb)
    }

    fn lookup<'a>(
        &'a self,
        http: &'a dyn ScrapeHttp,
        code: &'a str,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        Box::pin(async move {
            // R6: JavDB is the fallback for HEYZO / FC2 / Tokyo-Hot / D2Pass /
            // Carib, so it accepts those codes as plain search words. The
            // exact title match below still rejects fuzzy hits.
            validate_code(code)?;
            let kind = mypikpak_core::library::classify(code);
            if self.door.is_closed() {
                return Err(DomainError::ScrapeSourceUnavailable);
            }
            if self.door.kind_closed(kind) {
                return Err(DomainError::ScrapeLoginRequired);
            }
            let html = self.get(http, &format!("/search?q={code}&f=all")).await?;
            let mut hits = vec![];
            for id in search::parse(&html, code) {
                let html =
                    get_with(&self.door, http, &format!("/v/{id}"), true, Some(kind)).await?;
                hits.push(detail::parse(&html, code, &id)?);
            }
            Ok(hits)
        })
    }
    fn refusing_source(&self) -> Option<ScrapeSourceKind> {
        Some(ScrapeSourceKind::JavDb)
    }
}
