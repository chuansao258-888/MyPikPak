use mypikpak_core::library::ports::*;
use mypikpak_domain::error::DomainError;
use reqwest::{Client, ClientBuilder, Url};
use std::{sync::RwLock, time::Duration};

pub struct ReqwestScrapeHttp(RwLock<Client>);
impl ReqwestScrapeHttp {
    /// Slice 2 supplies its proxied builder. Redirect policy is client-wide in reqwest.
    pub fn build(builder: ClientBuilder) -> Result<Client, DomainError> {
        builder
            .redirect(reqwest::redirect::Policy::none())
            .referer(false)
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|_| DomainError::NetworkFailed)
    }
    pub fn new(builder: ClientBuilder) -> Result<Self, DomainError> {
        Ok(Self(RwLock::new(Self::build(builder)?)))
    }
    /// Block new scrape snapshots across the host's proxy publication.
    /// Existing requests keep their snapshot. A failed publication changes neither client.
    pub fn rebuild_with(
        &self,
        client: Client,
        publish: impl FnOnce() -> Result<(), DomainError>,
    ) -> Result<(), DomainError> {
        let mut current = self.0.write().unwrap();
        publish()?;
        *current = client;
        Ok(())
    }
}
pub(crate) fn allowed(site: Site, url: &str) -> bool {
    let Ok(u) = Url::parse(url) else { return false };
    if u.scheme() != "https"
        || !u.username().is_empty()
        || u.password().is_some()
        || u.port().is_some()
        || u.fragment().is_some()
    {
        return false;
    }
    let host = u.host_str().unwrap_or_default();
    match site {
        Site::Dmm => {
            url == "https://api.video.dmm.co.jp/graphql"
                || matches!(host, "pics.dmm.co.jp" | "awsimgsrc.dmm.co.jp") && u.query().is_none()
        }
        Site::JavDb => {
            host == "javdb.com" || host.ends_with(".jdbstatic.com") && u.query().is_none()
        }
        Site::Mgstage => host == "image.mgstage.com" && u.query().is_none(),
        Site::Xunlei => {
            let download = host == "subtitle.v.geilijiasu.com" && u.query().is_none();
            let search = host == "api-shoulei-ssl.xunlei.com"
                && u.path() == "/oracle/subtitle"
                && u.query().is_some_and(|query| query.starts_with("name="));
            download || search
        }
        Site::SubtitleCat => {
            let search = host == "www.subtitlecat.com"
                && u.path() == "/index.php"
                && u.query().is_some_and(|query| query.starts_with("search="));
            let page = host == "www.subtitlecat.com"
                && u.query().is_none()
                && (u.path().ends_with(".html") || u.path().ends_with(".srt"))
                && u.path().starts_with("/subs/");
            search || page
        }
    }
}
impl ScrapeHttp for ReqwestScrapeHttp {
    fn send(&self, r: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
        Box::pin(async move {
            if !allowed(r.site, &r.url) {
                return Err(DomainError::InvalidInput);
            }
            let client = self.0.read().unwrap().clone();
            let req = match r.json {
                Some(body) if r.url == "https://api.video.dmm.co.jp/graphql" => client
                    .post(&r.url)
                    .json(&body)
                    .header("Origin", "https://video.dmm.co.jp")
                    .header("Referer", "https://video.dmm.co.jp/")
                    .header("Fanza-Device", "BROWSER")
                    .header("Cookie", "age_check_done=1"),
                None => client.get(&r.url),
                _ => return Err(DomainError::InvalidInput),
            };
            let mut response = req.send().await.map_err(|_| DomainError::NetworkFailed)?;
            if r.no_redirect && response.url().as_str() != r.url {
                return Err(DomainError::DriveInvalidResponse);
            }
            let status = response.status().as_u16();
            let mut body = Vec::new();
            if status == 200 {
                while let Some(chunk) = response
                    .chunk()
                    .await
                    .map_err(|_| DomainError::NetworkFailed)?
                {
                    if body.len() + chunk.len() > 12 * 1024 * 1024 {
                        return Err(DomainError::DriveInvalidResponse);
                    }
                    body.extend_from_slice(&chunk);
                }
            }
            Ok(HttpResponse { status, body })
        })
    }
}
