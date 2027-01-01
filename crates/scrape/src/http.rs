use crate::subtitle::xunlei::ALLOWED_EXT;
use mypikpak_core::library::ports::*;
use mypikpak_domain::{
    error::DomainError,
    http::{ClientPolicy, ErrorSignal, HttpClass, RedirectMode, classify_http},
    limits,
};
use reqwest::{Client, ClientBuilder, Url};
use std::sync::{PoisonError, RwLock};

/// Outcome of one scrape HTTP status (BE-R1 single mapper): 4xx (except 429)
/// means "this source has no result", 5xx/429/redirects stay errors, only
/// 200 carries a usable body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrapeStatus {
    Ok,
    NoResult,
    Error,
}

/// Maps one scrape HTTP status to its outcome through `domain::http::classify_http`.
// reuse-ignore: BE-R1 scrape HttpClass -> ScrapeStatus mapper (plan R1); built on domain::http::classify_http
pub fn status_outcome(status: u16) -> ScrapeStatus {
    let signal = ErrorSignal {
        status,
        ..ErrorSignal::default()
    };
    match classify_http(&signal, false) {
        HttpClass::Success if status == 200 => ScrapeStatus::Ok,
        HttpClass::AuthExpired
        | HttpClass::Captcha
        | HttpClass::PermissionDenied
        | HttpClass::ProxyAuthRequired
        | HttpClass::NotFound
        | HttpClass::RangeNotSatisfiable
        | HttpClass::InvalidInput => ScrapeStatus::NoResult,
        HttpClass::Retryable { .. } if status == 408 => ScrapeStatus::NoResult,
        _ => ScrapeStatus::Error,
    }
}

/// SCR-R4: only its page tells the check of JavDB from a busy server, and both may answer 503.
pub(crate) fn reads_body(site: Site, status: u16) -> bool {
    match status_outcome(status) {
        ScrapeStatus::Ok => true,
        ScrapeStatus::Error => site == Site::JavDb,
        ScrapeStatus::NoResult => false,
    }
}

/// Whether `status` is an HTTP redirect (BE-R1 via `classify_http`).
pub fn is_redirect_status(status: u16) -> bool {
    let signal = ErrorSignal {
        status,
        ..ErrorSignal::default()
    };
    classify_http(&signal, false) == HttpClass::Redirect
}

pub(crate) fn javdb_status(status: u16) -> Result<(), DomainError> {
    let signal = ErrorSignal {
        status,
        ..ErrorSignal::default()
    };
    match classify_http(&signal, false) {
        HttpClass::Success if status == 200 => Ok(()),
        HttpClass::Redirect
        | HttpClass::PermissionDenied
        | HttpClass::AuthExpired
        | HttpClass::Captcha => Err(DomainError::ScrapeSourceUnavailable),
        _ => Err(DomainError::NetworkFailed),
    }
}

// reuse-ignore: BE-R1 scrape status wrapper for picture hosts; built on domain::http::classify_http, distinct from other source mappers
/// F-02: one picture-host status mapping. A refusal or redirect is
/// `ScrapeSourceUnavailable`, a server/transient answer stays a network
/// failure, and only 404 is `SourceUnreadable` (an undecodable or oversized
/// body is classified at the photo gate).
pub fn photo_status(status: u16) -> Result<(), DomainError> {
    let signal = ErrorSignal {
        status,
        ..ErrorSignal::default()
    };
    match classify_http(&signal, false) {
        HttpClass::Success if status == 200 => Ok(()),
        HttpClass::NotFound => Err(DomainError::SourceUnreadable),
        HttpClass::Redirect
        | HttpClass::PermissionDenied
        | HttpClass::RateLimited { .. }
        | HttpClass::AuthExpired
        | HttpClass::Captcha
        | HttpClass::ProxyAuthRequired
        | HttpClass::RangeNotSatisfiable
        | HttpClass::InvalidInput => Err(DomainError::ScrapeSourceUnavailable),
        HttpClass::Retryable { .. } | HttpClass::ServerError | HttpClass::AmbiguousWrite => {
            Err(DomainError::NetworkFailed)
        }
        HttpClass::Success | HttpClass::PartialContent | HttpClass::NotModified => {
            Err(DomainError::SourceUnreadable)
        }
    }
}

/// Whether a status carries a usable body: `Ok(true)` for 200, `Ok(false)`
/// for "this source has no result", `Err` for transient/other errors.
pub fn usable(status: u16) -> Result<bool, DomainError> {
    match status_outcome(status) {
        ScrapeStatus::Ok => Ok(true),
        ScrapeStatus::NoResult => Ok(false),
        ScrapeStatus::Error => Err(DomainError::NetworkFailed),
    }
}

/// Sends one scrape GET and returns the response only for an `Ok` outcome;
/// any other status is `NetworkFailed` (BE-R1).
pub async fn get_checked(
    http: &dyn ScrapeHttp,
    site: Site,
    url: String,
    no_redirect: bool,
) -> Result<HttpResponse, DomainError> {
    let response = http
        .send(HttpRequest {
            site,
            url,
            json: None,
            no_redirect,
            retry: true,
            max_bytes: None,
        })
        .await?;
    if status_outcome(response.status) != ScrapeStatus::Ok {
        return Err(DomainError::NetworkFailed);
    }
    Ok(response)
}

/// The scrape client policy (BE-R9): one timeout layer, no redirects.
// reuse-ignore: BE-R9 scrape policy values over domain::http::ClientPolicy
pub fn scrape_client_policy() -> ClientPolicy {
    ClientPolicy {
        connect_timeout_ms: limits::HTTP_REQUEST_TIMEOUT_MS,
        request_timeout_ms: Some(limits::HTTP_REQUEST_TIMEOUT_MS),
        read_timeout_ms: None,
        redirect: RedirectMode::None,
        user_agent: None,
    }
}

/// The single scrape HTTP client factory (BE-R9): applies the domain policy to
/// the caller's proxied builder and builds one client with one timeout layer.
// reuse-ignore: BE-R9 scrape client factory; desktop wiring scrape_client already builds through it (caller, not a duplicate)
pub fn client_from_policy(
    builder: ClientBuilder,
    policy: &ClientPolicy,
) -> Result<Client, DomainError> {
    let builder = mypikpak_domain::apply_client_policy!(builder.referer(false), policy);
    builder.build().map_err(|_| DomainError::NetworkFailed)
}

pub struct ReqwestScrapeHttp(RwLock<Client>);
impl ReqwestScrapeHttp {
    /// Slice 2 supplies its proxied builder. Redirect policy is client-wide in reqwest.
    pub fn build(builder: ClientBuilder) -> Result<Client, DomainError> {
        client_from_policy(builder, &scrape_client_policy())
    }
    pub fn new(builder: ClientBuilder) -> Result<Self, DomainError> {
        Ok(Self(RwLock::new(Self::build(builder)?)))
    }
    /// R1 (CLD-PV): a snapshot of the current (proxy-aware) client for callers
    /// that send their own requests. Existing requests keep their snapshot.
    pub fn client(&self) -> Client {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
    /// Block new scrape snapshots across the host's proxy publication.
    /// Existing requests keep their snapshot. A failed publication changes neither client.
    pub fn rebuild_with(
        &self,
        client: Client,
        publish: impl FnOnce() -> Result<(), DomainError>,
    ) -> Result<(), DomainError> {
        let mut current = self.0.write().unwrap_or_else(PoisonError::into_inner);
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
    let path = u.path();
    let none_query = u.query().is_none();
    // Single textual query parameter (R10: "only q"/"only name"/"only search").
    let only = |key: &str| {
        u.query()
            .is_some_and(|q| q.starts_with(key) && !q.contains('&'))
    };
    match site {
        Site::Dmm => {
            url == "https://api.video.dmm.co.jp/graphql"
                || matches!(host, "pics.dmm.co.jp" | "awsimgsrc.dmm.co.jp") && none_query
        }
        Site::JavDb => host == "javdb.com" || host.ends_with(".jdbstatic.com") && none_query,
        Site::Mgstage => host == "image.mgstage.com" && none_query,
        Site::OnePondo => official_json("www.1pondo.tv", host, path, none_query),
        Site::TenMusume => official_json("www.10musume.com", host, path, none_query),
        Site::Pacopacomama => official_json("www.pacopacomama.com", host, path, none_query),
        Site::Carib => {
            host == "www.caribbeancom.com"
                && path.starts_with("/moviepages/")
                && ((path.ends_with("/index.html") && none_query)
                    || (path.contains("/images/") && path.ends_with(".jpg") && none_query))
        }
        Site::Fc2 => match host {
            "adult.contents.fc2.com" => {
                path.strip_prefix("/article/")
                    .and_then(|path| path.strip_suffix('/'))
                    .is_some_and(|id| numeric(id, 6..=8))
                    && none_query
            }
            "contents-thumbnail2.fc2.com" => path.ends_with(".jpg") && none_query,
            host if fc2_storage_host(host) => path.ends_with(".jpg") && none_query,
            _ => false,
        },
        Site::CaribPr => {
            host == "www.caribbeancompr.com"
                && none_query
                && path.strip_prefix("/moviepages/").is_some_and(|rest| {
                    rest.strip_suffix("/index.html")
                        .or_else(|| rest.strip_suffix("/images/l_l.jpg"))
                        .is_some_and(carib_pr_id)
                })
        }
        Site::H4610 => {
            matches!(host, "www.h4610.com" | "www.c0930.com" | "www.h0930.com")
                && none_query
                && path.strip_prefix("/moviepages/").is_some_and(|rest| {
                    rest.strip_suffix("/index.html")
                        .or_else(|| rest.strip_suffix("/images/movie.jpg"))
                        .is_some_and(h4610_id)
                })
        }
        Site::TokyoHot => match host {
            "www.tokyo-hot.com" => {
                // LIB-B77 b: a product page may ask for Japanese, nothing else.
                let product = path.starts_with("/product/") && path.ends_with('/');
                (path == "/product/" && only("q="))
                    || (product && none_query)
                    || (product && path != "/product/" && u.query() == Some("lang=ja"))
            }
            "my.cdn.tokyo-hot.com" => {
                path.starts_with("/media/") && path.ends_with(".jpg") && none_query
            }
            _ => false,
        },
        Site::Xunlei => match host {
            "api-shoulei-ssl.xunlei.com" => path == "/oracle/subtitle" && only("name="),
            "subtitle.v.geilijiasu.com" => xunlei_file(path) && none_query,
            _ => false,
        },
        Site::SubtitleCat => {
            host == "www.subtitlecat.com"
                && ((path == "/index.php" && only("search="))
                    || (path.starts_with("/subs/")
                        && (path.ends_with(".html") || path.ends_with(".srt"))
                        && none_query))
        }
        // SRC-M1 e: the search page of one number, the pages of works and the
        // uploaded pictures.
        Site::KnightsVisual => {
            host == "www.knights-visual.com"
                && ((path == "/" && only("s="))
                    || (path.starts_with("/works/")
                        && path != "/works/"
                        && path.ends_with('/')
                        && none_query)
                    || (path.starts_with("/wp-content/uploads/")
                        && path.ends_with(".jpg")
                        && none_query))
        }
        Site::JavLibrary => {
            host == "www.javlibrary.com"
                && ((path == "/ja/vl_searchbyid.php" && only("keyword="))
                    || (path
                        .strip_prefix("/ja/jav")
                        .and_then(|name| name.strip_suffix(".html"))
                        .is_some_and(|id| {
                            !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric())
                        })
                        && none_query))
        }
    }
}

fn numeric(value: &str, lengths: std::ops::RangeInclusive<usize>) -> bool {
    lengths.contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_digit())
}

fn fc2_storage_host(host: &str) -> bool {
    host.strip_prefix("storage")
        .and_then(|rest| rest.strip_suffix(".contents.fc2.com"))
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

fn carib_pr_id(id: &str) -> bool {
    id.len() == 10
        && id.as_bytes()[..6].iter().all(u8::is_ascii_digit)
        && id.as_bytes()[6] == b'_'
        && id.as_bytes()[7..].iter().all(u8::is_ascii_digit)
}

fn h4610_id(id: &str) -> bool {
    let letters = id.bytes().take_while(u8::is_ascii_alphabetic).count();
    (2..=4).contains(&letters) && numeric(&id[letters..], 3..=6)
}

/// LC-62: a subtitle lies at `/<2 hex>/<2 hex>/<40 hex>.<ext>`.
fn xunlei_file(path: &str) -> bool {
    fn hex(text: &str, len: usize) -> bool {
        text.len() == len && text.bytes().all(|byte| byte.is_ascii_hexdigit())
    }
    let parts: Vec<&str> = path.split('/').collect();
    let ["", first, second, file] = parts.as_slice() else {
        return false;
    };
    hex(first, 2)
        && hex(second, 2)
        && file.split_once('.').is_some_and(|(name, ext)| {
            hex(name, 40)
                && ALLOWED_EXT
                    .iter()
                    .any(|allowed| ext.eq_ignore_ascii_case(allowed))
        })
}

/// D2Pass JSON detail + its own cover images (R10): same shape for 1pondo,
/// 10musume and Pacopacomama.
fn official_json(want: &str, host: &str, path: &str, none_query: bool) -> bool {
    host == want
        && ((path.starts_with("/dyn/phpauto/movie_details/movie_id/")
            && path.ends_with(".json")
            && none_query)
            || (path.starts_with("/moviepages/")
                && path.contains("/images/")
                && path.ends_with(".jpg")
                && none_query))
}
async fn read_capped(response: &mut reqwest::Response, cap: usize) -> Result<Vec<u8>, DomainError> {
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| DomainError::NetworkFailed)?
    {
        if body.len() + chunk.len() > cap {
            return Err(DomainError::DriveInvalidResponse);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

impl ScrapeHttp for ReqwestScrapeHttp {
    fn send(&self, r: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
        Box::pin(async move {
            if !allowed(r.site, &r.url) {
                return Err(DomainError::InvalidInput);
            }
            let client = self
                .0
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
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
            let location = matches!(status, 301 | 302 | 303 | 307 | 308)
                .then(|| {
                    response
                        .headers()
                        .get(reqwest::header::LOCATION)
                        .and_then(|value| value.to_str().ok())
                        .map(str::to_owned)
                })
                .flatten();
            let mut body = Vec::new();
            if reads_body(r.site, status) {
                let cap = r.max_bytes.unwrap_or(12 * 1024 * 1024);
                body = match read_capped(&mut response, cap).await {
                    // The status of a refusal closes the door also without its page.
                    Err(_) if status_outcome(status) != ScrapeStatus::Ok => Vec::new(),
                    read => read?,
                };
            }
            Ok(HttpResponse {
                status,
                body,
                location,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::allowed;
    use mypikpak_core::library::ports::Site;

    #[test]
    fn r14_accepts_uppercase_and_mixed_case_xunlei_subtitle_extensions() {
        for ext in ["SRT", "aSs"] {
            assert!(allowed(
                Site::Xunlei,
                &format!(
                    "https://subtitle.v.geilijiasu.com/9f/3c/9f3c0123456789abcdef0123456789abcdef0123.{ext}"
                ),
            ));
        }
    }

    #[test]
    fn src_m1_e_the_maker_site_has_three_kinds_of_address() {
        for (url, want) in [
            ("https://www.knights-visual.com/?s=kv-179", true),
            (
                "https://www.knights-visual.com/wp-content/uploads/2020/01/kv-179.jpg",
                true,
            ),
            ("https://www.knights-visual.com/works/series/kv-179/", true),
            ("https://www.knights-visual.com/works/", false),
            ("https://www.knights-visual.com/works/series/kv-179", false),
            ("https://www.knights-visual.com/works/kv-179/?age=1", false),
            (
                "https://www.knights-visual.com/works/kv-179/#respond",
                false,
            ),
            ("https://www.knights-visual.com/works/../wp-admin/", false),
            ("https://www.knights-visual.com/news/kv-179/", false),
            ("http://www.knights-visual.com/works/kv-179/", false),
            ("https://evil.example/works/kv-179/", false),
            ("https://www.knights-visual.com/", false),
            ("https://www.knights-visual.com/?p=1", false),
            ("https://www.knights-visual.com/?s=kv-179&paged=2", false),
            ("https://www.knights-visual.com/works/?s=kv-179", false),
            (
                "https://www.knights-visual.com/wp-content/uploads/2020/01/kv-179.jpg?x=1",
                false,
            ),
            (
                "https://www.knights-visual.com/wp-content/uploads/2020/01/kv-179.png",
                false,
            ),
            (
                "https://www.knights-visual.com/wp-content/uploads/../../kv-179.jpg",
                false,
            ),
            ("http://www.knights-visual.com/?s=kv-179", false),
            ("https://knights-visual.com/?s=kv-179", false),
            (
                "https://www.knights-visual.com.evil.example/?s=kv-179",
                false,
            ),
            ("https://www.knights-visual.com:8443/?s=kv-179", false),
        ] {
            assert_eq!(allowed(Site::KnightsVisual, url), want, "{url}");
        }
    }

    #[test]
    fn lib_b77_b_only_the_japanese_parameter_passes_on_a_product_page() {
        for (url, want) in [
            ("https://www.tokyo-hot.com/product/6160/?lang=ja", true),
            ("https://www.tokyo-hot.com/product/n1500/?lang=ja", true),
            ("https://www.tokyo-hot.com/product/6160/?lang=en", false),
            ("https://www.tokyo-hot.com/product/6160/?lang=jax", false),
            ("https://www.tokyo-hot.com/product/6160/?lang=ja&x=1", false),
            ("https://www.tokyo-hot.com/product/6160/?x=1&lang=ja", false),
            ("https://www.tokyo-hot.com/product/6160/?x=1", false),
            ("https://www.tokyo-hot.com/product/?lang=ja", false),
            ("https://www.tokyo-hot.com/cast/1/?lang=ja", false),
            ("http://www.tokyo-hot.com/product/6160/?lang=ja", false),
            ("https://tokyo-hot.com/product/6160/?lang=ja", false),
            ("https://evil.example/product/6160/?lang=ja", false),
            (
                "https://my.cdn.tokyo-hot.com/media/6160/jacket/n1099.jpg?lang=ja",
                false,
            ),
        ] {
            assert_eq!(allowed(Site::TokyoHot, url), want, "{url}");
        }
    }

    #[test]
    fn scrx_allowlist_per_site() {
        let cases = [
            // Accepts.
            (
                Site::OnePondo,
                "https://www.1pondo.tv/dyn/phpauto/movie_details/movie_id/010121_001.json",
                true,
            ),
            (
                Site::OnePondo,
                "https://www.1pondo.tv/moviepages/010121_001/images/str.jpg",
                true,
            ),
            (
                Site::TenMusume,
                "https://www.10musume.com/dyn/phpauto/movie_details/movie_id/010121_01.json",
                true,
            ),
            (
                Site::Pacopacomama,
                "https://www.pacopacomama.com/dyn/phpauto/movie_details/movie_id/010121_001.json",
                true,
            ),
            (
                Site::Carib,
                "https://www.caribbeancom.com/moviepages/010121-001/index.html",
                true,
            ),
            (
                Site::Carib,
                "https://www.caribbeancom.com/moviepages/010121-001/images/l_l.jpg",
                true,
            ),
            (
                Site::Fc2,
                "https://adult.contents.fc2.com/article/1234567/",
                true,
            ),
            (
                Site::Fc2,
                "https://storage17.contents.fc2.com/images/sample.jpg",
                true,
            ),
            (
                Site::Fc2,
                "https://contents-thumbnail2.fc2.com/images/sample.jpg",
                true,
            ),
            (
                Site::CaribPr,
                "https://www.caribbeancompr.com/moviepages/010121_001/index.html",
                true,
            ),
            (
                Site::CaribPr,
                "https://www.caribbeancompr.com/moviepages/010121_001/images/l_l.jpg",
                true,
            ),
            (
                Site::H4610,
                "https://www.h4610.com/moviepages/ori1234/index.html",
                true,
            ),
            (
                Site::H4610,
                "https://www.c0930.com/moviepages/ki220101/images/movie.jpg",
                true,
            ),
            (
                Site::H4610,
                "https://www.h0930.com/moviepages/ori1000/index.html",
                true,
            ),
            (
                Site::TokyoHot,
                "https://www.tokyo-hot.com/product/?q=n1500",
                true,
            ),
            (
                Site::TokyoHot,
                "https://www.tokyo-hot.com/product/n1500/",
                true,
            ),
            (
                Site::TokyoHot,
                "https://my.cdn.tokyo-hot.com/media/n1500/list_image/x.jpg",
                true,
            ),
            (
                Site::Xunlei,
                "https://api-shoulei-ssl.xunlei.com/oracle/subtitle?name=SSIS-001",
                true,
            ),
            (
                Site::Xunlei,
                "https://subtitle.v.geilijiasu.com/9f/3c/9f3c0123456789abcdef0123456789abcdef0123.srt",
                true,
            ),
            (
                Site::Xunlei,
                "https://subtitle.v.geilijiasu.com/9F/3C/9F3C0123456789ABCDEF0123456789ABCDEF0123.ass",
                true,
            ),
            (
                Site::Xunlei,
                "https://subtitle.v.geilijiasu.com/9f/3c/9f3c0123456789abcdef0123456789abcdef0123.ssa",
                true,
            ),
            (
                Site::Xunlei,
                "https://subtitle.v.geilijiasu.com/9f/3c/9f3c0123456789abcdef0123456789abcdef0123.vtt",
                true,
            ),
            (
                Site::SubtitleCat,
                "https://www.subtitlecat.com/index.php?search=SSIS-001",
                true,
            ),
            (
                Site::SubtitleCat,
                "https://www.subtitlecat.com/subs/252/SSIS-001.html",
                true,
            ),
            (
                Site::SubtitleCat,
                "https://www.subtitlecat.com/subs/252/SSIS-001-zh-CN.srt",
                true,
            ),
            (
                Site::JavLibrary,
                "https://www.javlibrary.com/ja/vl_searchbyid.php?keyword=KV-116",
                true,
            ),
            (
                Site::JavLibrary,
                "https://www.javlibrary.com/ja/javabc123.html",
                true,
            ),
            (
                Site::JavLibrary,
                "https://www.javlibrary.com/ja/javA1b2.html",
                true,
            ),
            // Rejects: wrong host, http, query where none is allowed, extra params, wrong path.
            (
                Site::OnePondo,
                "https://evil.example/dyn/phpauto/movie_details/movie_id/010121_001.json",
                false,
            ),
            (
                Site::OnePondo,
                "http://www.1pondo.tv/dyn/phpauto/movie_details/movie_id/010121_001.json",
                false,
            ),
            (
                Site::TenMusume,
                "https://www.1pondo.tv/dyn/phpauto/movie_details/movie_id/010121_01.json",
                false,
            ),
            (
                Site::Carib,
                "https://www.caribbeancom.com/moviepages/010121-001/index.html?x=1",
                false,
            ),
            (
                Site::Carib,
                "https://evil.example/moviepages/010121-001/images/l_l.jpg",
                false,
            ),
            (
                Site::Fc2,
                "https://adult.contents.fc2.com/article/12345/",
                false,
            ),
            (
                Site::Fc2,
                "https://adult.contents.fc2.com/article/123456789/",
                false,
            ),
            (
                Site::Fc2,
                "https://adult.contents.fc2.com/article/1234567/?x=1",
                false,
            ),
            (
                Site::Fc2,
                "https://storage.fc2.com/images/sample.jpg",
                false,
            ),
            (
                Site::Fc2,
                "https://storage12.contents.fc2.com/images/sample.png",
                false,
            ),
            (
                Site::CaribPr,
                "https://www.caribbeancompr.com/moviepages/010121-001/index.html",
                false,
            ),
            (
                Site::CaribPr,
                "https://www.caribbeancompr.com/moviepages/010121_001/images/other.jpg",
                false,
            ),
            (
                Site::CaribPr,
                "https://www.caribbeancompr.com/moviepages/010121_001/index.html?x=1",
                false,
            ),
            (
                Site::H4610,
                "https://www.h4610.com/moviepages/ori/index.html",
                false,
            ),
            (
                Site::H4610,
                "https://www.h4610.com/moviepages/ori1234567/index.html",
                false,
            ),
            (
                Site::H4610,
                "https://www.c0930.com/moviepages/ki220101/images/other.jpg",
                false,
            ),
            (
                Site::H4610,
                "https://www.c0930.com/moviepages/ki220101/index.html?x=1",
                false,
            ),
            (
                Site::TokyoHot,
                "https://www.tokyo-hot.com/product/?q=n1500&x=1",
                false,
            ),
            (
                Site::TokyoHot,
                "https://www.tokyo-hot.com/product/?filter=n1500",
                false,
            ),
            (Site::TokyoHot, "https://evil.example/product/n1500/", false),
            (
                Site::Xunlei,
                "https://api-shoulei-ssl.xunlei.com/oracle/subtitle?name=SSIS-001&x=1",
                false,
            ),
            (
                Site::Xunlei,
                "http://subtitle.v.geilijiasu.com/9f/3c/9f3c0123456789abcdef0123456789abcdef0123.srt",
                false,
            ),
            (
                Site::Xunlei,
                "https://subtitle.v.geilijiasu.com/00/00/abc.srt",
                false,
            ),
            (
                Site::Xunlei,
                "https://subtitle.v.geilijiasu.com/9f/3c/9f3c0123456789abcdef0123456789abcdef0123.exe",
                false,
            ),
            (
                Site::Xunlei,
                "https://subtitle.v.geilijiasu.com/9f/3c/9f3c0123456789abcdef0123456789abcdef0123.srt?x=1",
                false,
            ),
            (
                Site::Xunlei,
                "https://subtitle.v.geilijiasu.com/9f/3c/3c/9f3c0123456789abcdef0123456789abcdef0123.srt",
                false,
            ),
            (
                Site::Xunlei,
                "https://subtitle.v.geilijiasu.com/9f/zz/9f3c0123456789abcdef0123456789abcdef0123.srt",
                false,
            ),
            (
                Site::SubtitleCat,
                "https://www.subtitlecat.com/index.php?search=x&page=2",
                false,
            ),
            (
                Site::SubtitleCat,
                "https://evil.example/subs/252/SSIS-001.html",
                false,
            ),
            (
                Site::JavLibrary,
                "https://javlibrary.com/ja/javabc123.html",
                false,
            ),
            (
                Site::JavLibrary,
                "http://www.javlibrary.com/ja/javabc123.html",
                false,
            ),
            (
                Site::JavLibrary,
                "https://www.javlibrary.com/ja/javabc123.html?x=1",
                false,
            ),
            (
                Site::JavLibrary,
                "https://www.javlibrary.com/ja/javabc-123.html",
                false,
            ),
            (
                Site::JavLibrary,
                "https://www.javlibrary.com/ja/jav.html",
                false,
            ),
            (
                Site::JavLibrary,
                "https://www.javlibrary.com/ja/vl_searchbyid.php?keyword=KV-116&page=2",
                false,
            ),
            (
                Site::JavLibrary,
                "https://www.javlibrary.com/ja/vl_searchbyid.php?query=KV-116",
                false,
            ),
            (
                Site::JavLibrary,
                "https://www.javlibrary.com/ja/other.php?keyword=KV-116",
                false,
            ),
        ];
        for (site, url, want) in cases {
            assert_eq!(allowed(site, url), want, "{site:?} {url}");
        }
    }
}
