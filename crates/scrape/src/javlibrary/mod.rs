pub mod detail;
pub mod search;

use crate::http::{ScrapeStatus, status_outcome};
use mypikpak_core::library::{CodeKind, ports::*};
use mypikpak_domain::{
    error::DomainError,
    library::{ScrapeCandidate, ScrapeSourceKind},
};

const SEARCH_URL: &str = "https://www.javlibrary.com/ja/vl_searchbyid.php?keyword=";

pub struct JavLibrary;

async fn get(http: &dyn ScrapeHttp, url: String) -> Result<HttpResponse, DomainError> {
    if !crate::http::allowed(Site::JavLibrary, &url) {
        return Err(DomainError::InvalidInput);
    }
    http.send(HttpRequest {
        site: Site::JavLibrary,
        url,
        json: None,
        no_redirect: false,
        retry: false,
        max_bytes: None,
    })
    .await
}

async fn page(http: &dyn ScrapeHttp, requested: String) -> Result<(String, String), DomainError> {
    let response = get(http, requested.clone()).await?;
    // Nothing but a page tells that the site has no such work.
    if status_outcome(response.status) != ScrapeStatus::Ok {
        return Err(DomainError::NetworkFailed);
    }
    let html = String::from_utf8(response.body).map_err(|_| DomainError::DriveInvalidResponse)?;
    let final_url = response.location.unwrap_or(requested);
    Ok((html, final_url))
}

fn performers(candidate: &ScrapeCandidate) -> Vec<&str> {
    let mut names: Vec<_> = candidate
        .metadata
        .actors
        .iter()
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

fn same_work(left: &ScrapeCandidate, right: &ScrapeCandidate) -> bool {
    let maker = left.metadata.studio.trim();
    if maker.is_empty() || maker != right.metadata.studio.trim() {
        return false;
    }
    let left = performers(left);
    !left.is_empty() && left == performers(right)
}

impl ScrapeSource for JavLibrary {
    fn answer_site(&self, kind: CodeKind) -> Option<Site> {
        matches!(kind, CodeKind::Censored).then_some(Site::JavLibrary)
    }

    // reuse-ignore: implements ScrapeSource for this site.
    fn lookup<'a>(
        &'a self,
        http: &'a dyn ScrapeHttp,
        code: &'a str,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        Box::pin(async move {
            crate::javdb::validate_code(code)?;
            if code
                .as_bytes()
                .first()
                .is_some_and(|byte| byte.is_ascii_digit())
            {
                return Ok(Vec::new());
            }
            let (html, url) = page(http, format!("{SEARCH_URL}{code}")).await?;
            match search::parse(&html, code) {
                search::Found::Nothing => Ok(Vec::new()),
                search::Found::Work => Ok(detail::parse(&html, code, &url)?.into_iter().collect()),
                search::Found::Hits(found) => {
                    let mut candidates: Vec<ScrapeCandidate> = Vec::new();
                    for hit in found {
                        let (html, url) = page(http, hit.url).await?;
                        if let Some(candidate) = detail::parse(&html, code, &url)?
                            && !candidates
                                .iter()
                                .any(|existing| same_work(existing, &candidate))
                        {
                            candidates.push(candidate);
                        }
                    }
                    Ok(candidates)
                }
            }
        })
    }

    fn refusing_source(&self) -> Option<ScrapeSourceKind> {
        Some(ScrapeSourceKind::JavLibrary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_core::library::D2PassVariant;
    use std::{
        collections::HashMap,
        sync::{
            Mutex,
            atomic::{AtomicUsize, Ordering},
        },
    };

    #[derive(Clone)]
    struct Reply {
        status: u16,
        body: String,
        location: Option<String>,
    }

    fn ok(body: String, location: Option<String>) -> Reply {
        Reply {
            status: 200,
            body,
            location,
        }
    }

    struct Pages {
        replies: HashMap<String, Reply>,
        requests: Mutex<Vec<HttpRequest>>,
    }

    impl Pages {
        fn new(replies: impl IntoIterator<Item = (String, Reply)>) -> Self {
            Self {
                replies: replies.into_iter().collect(),
                requests: Mutex::new(Vec::new()),
            }
        }

        fn requests(&self) -> Vec<HttpRequest> {
            self.requests.lock().unwrap().clone()
        }
    }

    impl ScrapeHttp for Pages {
        fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            self.requests.lock().unwrap().push(request.clone());
            let reply = self.replies.get(&request.url).unwrap().clone();
            Box::pin(async move {
                Ok(HttpResponse {
                    status: reply.status,
                    body: reply.body.into_bytes(),
                    location: reply.location,
                })
            })
        }
    }

    fn search_url(code: &str) -> String {
        format!("{SEARCH_URL}{code}")
    }

    fn work_url(id: &str) -> String {
        format!("https://www.javlibrary.com/ja/{id}.html")
    }

    fn search_page(hits: &[(&str, &str, &str)]) -> String {
        let videos = hits
            .iter()
            .map(|(id, number, title)| {
                format!(
                    r#"<div class="video"><a href="./{id}.html"><span class="id">{number}</span><span class="title">{title}</span></a></div>"#
                )
            })
            .collect::<String>();
        format!(r#"<div class="videothumblist">{videos}</div>"#)
    }

    fn detail_page(code: &str, title: &str, maker: &str, actors: &[&str]) -> String {
        let cast = actors
            .iter()
            .map(|actor| format!(r#"<span class="star"><a href="/star">{actor}</a></span>"#))
            .collect::<String>();
        format!(
            r#"<div id="video_id"><span class="text">{code}</span></div>
            <div id="video_title"><a href="./page.html">{code} {title}</a></div>
            <div id="video_maker"><span class="maker"><a href="/maker">{maker}</a></span></div>
            <div id="video_cast">{cast}</div>"#
        )
    }

    #[tokio::test]
    async fn sbr_r9_one_hit_follows_to_the_page_without_another_request() {
        let final_url = work_url("javkv116");
        let pages = Pages::new([(
            search_url("KV-116"),
            ok(
                detail_page("KV-116", "Followed title", "Maker One", &["Actor One"]),
                Some(final_url.clone()),
            ),
        )]);
        let hits = JavLibrary.lookup(&pages, "KV-116").await.unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].candidate_id, "javkv116");
        assert_eq!(hits[0].metadata.website, final_url);
        let requests = pages.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].site, Site::JavLibrary);
        assert_eq!(requests[0].url, search_url("KV-116"));
        assert!(!requests[0].no_redirect && !requests[0].retry);
    }

    #[tokio::test]
    async fn sbr_r9_same_work_twice_is_one_hit() {
        let first = work_url("javfirst");
        let second = work_url("javsecond");
        let pages = Pages::new([
            (
                search_url("KV-116"),
                ok(
                    search_page(&[
                        ("javfirst", "KV-116", "First copy"),
                        ("javsecond", "KV-116", "Second copy"),
                    ]),
                    None,
                ),
            ),
            (
                first.clone(),
                ok(
                    detail_page(
                        "KV-116",
                        "First copy",
                        "Maker One",
                        &["Actor One", "Actor Two"],
                    ),
                    None,
                ),
            ),
            (
                second.clone(),
                ok(
                    detail_page(
                        "KV-116",
                        "Second copy",
                        "Maker One",
                        &["Actor Two", "Actor One"],
                    ),
                    None,
                ),
            ),
        ]);
        let hits = JavLibrary.lookup(&pages, "KV-116").await.unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].candidate_id, "javfirst");
        assert_eq!(hits[0].metadata.title, "First copy");
        let urls: Vec<_> = pages.requests().into_iter().map(|r| r.url).collect();
        assert_eq!(urls, [search_url("KV-116"), first, second]);
    }

    #[tokio::test]
    async fn sbr_r9_two_works_are_two_candidates() {
        let first = work_url("javfirst");
        let second = work_url("javsecond");
        let pages = Pages::new([
            (
                search_url("KV-116"),
                ok(
                    search_page(&[
                        ("javfirst", "KV-116", "First copy"),
                        ("javsecond", "KV-116", "Second copy"),
                    ]),
                    None,
                ),
            ),
            (
                first.clone(),
                ok(
                    detail_page("KV-116", "First copy", "Maker One", &["Actor One"]),
                    None,
                ),
            ),
            (
                second.clone(),
                ok(
                    detail_page("KV-116", "Second copy", "Maker One", &["Actor Two"]),
                    None,
                ),
            ),
        ]);
        let hits = JavLibrary.lookup(&pages, "KV-116").await.unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(
            hits.iter()
                .map(|hit| hit.candidate_id.as_str())
                .collect::<Vec<_>>(),
            ["javfirst", "javsecond"]
        );
        assert_eq!(
            pages
                .requests()
                .into_iter()
                .map(|r| r.url)
                .collect::<Vec<_>>(),
            [search_url("KV-116"), first, second]
        );
    }

    struct Check(AtomicUsize);

    impl ScrapeHttp for Check {
        fn send(&self, _: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Err(DomainError::ScrapeCheckRequired) })
        }
    }

    #[tokio::test]
    async fn sbr_r7_the_check_goes_through_as_its_own_error() {
        let http = Check(AtomicUsize::new(0));
        assert_eq!(
            JavLibrary.lookup(&http, "KV-116").await.err(),
            Some(DomainError::ScrapeCheckRequired)
        );
        assert_eq!(http.0.load(Ordering::SeqCst), 1);

        let refused = Pages::new([(
            search_url("KV-116"),
            Reply {
                status: 403,
                body: String::new(),
                location: None,
            },
        )]);
        assert_eq!(
            JavLibrary.lookup(&refused, "KV-116").await.err(),
            Some(DomainError::NetworkFailed)
        );
    }

    struct NoRequests;

    impl ScrapeHttp for NoRequests {
        fn send(&self, _: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            panic!("an MGStage number must not be asked");
        }
    }

    #[tokio::test]
    async fn sbr_r20_numbers_of_mgstage_are_not_asked() {
        for code in ["459TEN-001", "300MIUM-100"] {
            assert!(
                JavLibrary
                    .lookup(&NoRequests, code)
                    .await
                    .unwrap()
                    .is_empty()
            );
        }
    }

    #[test]
    fn sbr_r9_route_and_refusal_are_javlibrary() {
        assert_eq!(
            JavLibrary.answer_site(CodeKind::Censored),
            Some(Site::JavLibrary)
        );
        for kind in [
            CodeKind::Heyzo,
            CodeKind::Fc2,
            CodeKind::TokyoHot,
            CodeKind::D2Pass(D2PassVariant::OnePondo),
            CodeKind::Carib,
            CodeKind::Unknown,
        ] {
            assert_eq!(JavLibrary.answer_site(kind), None, "{kind:?}");
        }
        assert_eq!(
            JavLibrary.refusing_source(),
            Some(ScrapeSourceKind::JavLibrary)
        );
    }
}
