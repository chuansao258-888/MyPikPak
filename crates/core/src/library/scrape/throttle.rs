use super::{super::ports::*, budget::ItemBudget};
use mypikpak_domain::error::DomainError;
use std::{
    sync::{Arc, Weak},
    time::Duration,
};
use tokio::{
    sync::Mutex,
    time::{sleep_until, timeout},
};

pub trait Diagnostics: Send + Sync {
    fn record(&self, site: Site, status: u16, elapsed: Duration);
    // reuse-ignore: Diagnostics sink method; each transport host supplies its own redacted redirect line
    fn redirect(&self, _site: Site, _request_url: &str, _location: Option<&str>) {}
}
/// Tokio time is driven by the runtime's virtual clock in offline tests.
pub struct ThrottledHttp {
    inner: Arc<dyn ScrapeHttp>,
    diag: Arc<dyn Diagnostics>,
    lanes: [Mutex<Lane>; ThrottledHttp::LANE_COUNT],
}
struct Lane {
    next: tokio::time::Instant,
    /// LC89-R3: when another work may use the lane; each page of JavDB moves it on.
    next_work: tokio::time::Instant,
    owner: Option<Weak<()>>,
}
impl ThrottledHttp {
    /// FB-05: one lane per site plus a dedicated DMM static-image CDN lane, so
    /// cover probes (`pics.dmm.co.jp`, 250 ms spacing) never queue behind the
    /// DMM GraphQL API lane (1000 ms spacing).
    const DMM_CDN_LANE: usize = Site::COUNT;
    /// The pictures of JavDB are on another host and do not wait for its pages.
    const JAVDB_PICTURE_LANE: usize = Site::COUNT + 1;
    const LANE_COUNT: usize = Site::COUNT + 2;
    fn is_javdb_page(site: Site, url: &str) -> bool {
        site == Site::JavDb && url.starts_with("https://javdb.com/")
    }
    fn paid_page(site: Site, url: &str) -> bool {
        Self::is_javdb_page(site, url) || site == Site::JavLibrary
    }
    fn paid_page_spacing_ms(site: Site) -> u64 {
        if site == Site::JavLibrary {
            crate::limits::SCRAPE_JAVLIBRARY_THROTTLE_SPACING_MS
        } else {
            crate::limits::SCRAPE_JAVDB_THROTTLE_SPACING_MS
        }
    }
    fn is_dmm_cdn(site: Site, url: &str) -> bool {
        site == Site::Dmm
            && (url.starts_with("https://pics.dmm.co.jp/")
                || url.starts_with("https://awsimgsrc.dmm.co.jp/"))
    }
    fn lane_index(site: Site, url: &str) -> usize {
        if Self::is_dmm_cdn(site, url) {
            Self::DMM_CDN_LANE
        } else if site == Site::JavDb && !Self::is_javdb_page(site, url) {
            Self::JAVDB_PICTURE_LANE
        } else {
            site as usize
        }
    }
    fn spacing_ms(site: Site, url: &str) -> u64 {
        if site != Site::Dmm {
            return crate::limits::SCRAPE_THROTTLE_SPACING_MS;
        }
        if Self::is_dmm_cdn(site, url) {
            crate::limits::SCRAPE_CDN_THROTTLE_SPACING_MS
        } else {
            crate::limits::SCRAPE_API_THROTTLE_SPACING_MS
        }
    }
    pub fn new(inner: Arc<dyn ScrapeHttp>, diag: Arc<dyn Diagnostics>) -> Self {
        Self {
            inner,
            diag,
            lanes: std::array::from_fn(|_| {
                Mutex::new(Lane {
                    next: crate::shared::clock::monotonic_now(),
                    next_work: crate::shared::clock::monotonic_now(),
                    owner: None,
                })
            }),
        }
    }
    // reuse-ignore: the one lane implementation; budget accounting is optional for other callers.
    pub(super) fn send_with_budget<'a>(
        &'a self,
        request: HttpRequest,
        budget: Option<&'a ItemBudget>,
    ) -> LibraryFuture<'a, HttpResponse> {
        Box::pin(async move {
            let site = request.site;
            let spacing = Duration::from_millis(Self::spacing_ms(site, &request.url));
            let wait = budget.map(ItemBudget::pause);
            let mut lane = self.lanes[Self::lane_index(site, &request.url)]
                .lock()
                .await;
            let owner = budget.map(ItemBudget::owner);
            let same_work = owner.as_ref().is_some_and(|owner| {
                lane.owner
                    .as_ref()
                    .is_some_and(|previous| previous.ptr_eq(owner))
            });
            if !same_work {
                lane.next = lane.next.max(lane.next_work);
            }
            if owner.is_some() && !same_work {
                // Spacing or backoff left by the previous work belongs to that work.
                sleep_until(lane.next).await;
            }
            self.inner.ready(site).await?;
            drop(wait);
            lane.owner = owner;
            if Self::paid_page(site, &request.url) {
                let start = lane.next.max(crate::shared::clock::monotonic_now());
                lane.next_work = lane.next_work.max(start)
                    + Duration::from_millis(Self::paid_page_spacing_ms(site));
            }
            let outcome: Arc<std::sync::Mutex<Option<Result<HttpResponse, DomainError>>>> =
                Arc::new(std::sync::Mutex::new(None));
            let inner = Arc::clone(&self.inner);
            let diag = Arc::clone(&self.diag);
            let slot = Arc::clone(&outcome);
            let spec = crate::shared::tasks::PollSpec::new(0);
            crate::shared::tasks::run_poller_with_state(
                &mut lane.next,
                spec,
                move |next: &mut tokio::time::Instant, state| {
                    let inner = Arc::clone(&inner);
                    let diag = Arc::clone(&diag);
                    let slot = Arc::clone(&slot);
                    let req = request.clone();
                    Box::pin(async move {
                        sleep_until(*next).await;
                        let start = crate::shared::clock::monotonic_now();
                        *next = start + spacing;
                        let result = timeout(
                            Duration::from_millis(mypikpak_domain::limits::HTTP_REQUEST_TIMEOUT_MS),
                            inner.send(req.clone()),
                        )
                        .await
                        .unwrap_or(Err(DomainError::DriveTimeout));
                        diag.record(
                            site,
                            result.as_ref().map_or(0, |r| r.status),
                            start.elapsed(),
                        );
                        let response = match result {
                            Ok(response) => response,
                            Err(error) => {
                                *crate::shared::sync::lock(&slot) = Some(Err(error));
                                return crate::shared::tasks::PollTick::Stop;
                            }
                        };
                        // BE-R1: one classifier decides whether a scrape response retries.
                        let signal = mypikpak_domain::http::ErrorSignal {
                            status: response.status,
                            ..Default::default()
                        };
                        let class = mypikpak_domain::http::classify_http(&signal, false);
                        if class == mypikpak_domain::http::HttpClass::Redirect {
                            diag.redirect(site, &req.url, response.location.as_deref());
                        }
                        // APH-R6: a JavDB 429 closes the shared door and is
                        // never retried; every other rate limit/5xx keeps the
                        // LIB-B13 backoff.
                        let javdb_rate_limit = site == Site::JavDb
                            && matches!(
                                class,
                                mypikpak_domain::http::HttpClass::RateLimited { .. }
                            );
                        let retry = req.retry
                            && !javdb_rate_limit
                            && matches!(
                                class,
                                mypikpak_domain::http::HttpClass::RateLimited { .. }
                                    | mypikpak_domain::http::HttpClass::Retryable { .. }
                                    | mypikpak_domain::http::HttpClass::ServerError
                            );
                        if !retry {
                            *crate::shared::sync::lock(&slot) = Some(Ok(response));
                            return crate::shared::tasks::PollTick::Stop;
                        }
                        let retry = state.tick.min(crate::limits::SCRAPE_THROTTLE_MAX_RETRIES);
                        *next = crate::shared::clock::monotonic_now()
                            + Duration::from_secs(
                                crate::limits::SCRAPE_THROTTLE_BACKOFF_BASE_SECS << retry,
                            )
                            .max(spacing);
                        if state.tick >= crate::limits::SCRAPE_THROTTLE_MAX_RETRIES {
                            crate::shared::tasks::PollTick::Stop
                        } else {
                            crate::shared::tasks::PollTick::Idle
                        }
                    })
                },
            )
            .await;
            match crate::shared::sync::lock(&outcome).take() {
                Some(Ok(response)) => Ok(response),
                Some(Err(error)) => Err(error),
                None => Err(DomainError::RateLimited),
            }
        })
    }
}

impl ScrapeHttp for ThrottledHttp {
    fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
        self.send_with_budget(request, None)
    }

    fn ready(&self, site: Site) -> LibraryFuture<'_, ()> {
        self.inner.ready(site)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    #[derive(Default)]
    struct Transport {
        active: AtomicUsize,
        log: std::sync::Mutex<Vec<(Site, u16, tokio::time::Instant)>>,
        status: u16,
    }
    impl Diagnostics for Transport {
        fn record(&self, s: Site, status: u16, _: Duration) {
            crate::shared::sync::lock(&self.log).push((s, status, tokio::time::Instant::now()));
        }
    }
    impl ScrapeHttp for Transport {
        fn send(&self, _: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            Box::pin(async move {
                assert_eq!(self.active.fetch_add(1, SeqCst), 0);
                tokio::task::yield_now().await;
                self.active.fetch_sub(1, SeqCst);
                Ok(HttpResponse {
                    status: self.status,
                    body: vec![],
                    location: None,
                })
            })
        }
    }
    fn request() -> HttpRequest {
        HttpRequest {
            site: Site::Dmm,
            url: "https://pics.dmm.co.jp/secret".into(),
            json: None,
            no_redirect: true,
            retry: true,
            max_bytes: None,
        }
    }
    #[test]
    fn scrx_throttle_lanes_cover_all_sites() {
        let all = Site::ALL;
        assert_eq!(all.len(), Site::COUNT);
        let lanes: Vec<usize> = all.iter().map(|site| *site as usize).collect();
        assert_eq!(
            lanes,
            (0..Site::COUNT).collect::<Vec<_>>(),
            "lanes index by `Site as usize`, so every variant needs its own lane"
        );
        let t = Arc::new(Transport::default());
        let http = ThrottledHttp::new(t.clone(), t);
        assert_eq!(http.lanes.len(), Site::COUNT + 2);
        for site in Site::ALL {
            assert!(
                ThrottledHttp::lane_index(site, "https://example.test/")
                    < ThrottledHttp::LANE_COUNT
            );
        }
        assert_eq!(
            ThrottledHttp::lane_index(Site::Dmm, "https://pics.dmm.co.jp/a.jpg"),
            ThrottledHttp::DMM_CDN_LANE
        );
        assert_eq!(
            ThrottledHttp::lane_index(Site::Dmm, "https://api.video.dmm.co.jp/graphql"),
            Site::Dmm as usize
        );
    }
    #[tokio::test(start_paused = true)]
    async fn lib_b13_one_in_flight_and_spacing() {
        let t = Arc::new(Transport {
            status: 200,
            ..Default::default()
        });
        let http = ThrottledHttp::new(t.clone(), t.clone());
        let (a, b) = tokio::join!(http.send(request()), http.send(request()));
        assert!(a.is_ok() && b.is_ok());
        let log = crate::shared::sync::lock(&t.log);
        assert!(log[1].2 - log[0].2 >= Duration::from_millis(250));
    }
    #[tokio::test(start_paused = true)]
    async fn lib_b13_backoff_then_fail() {
        for status in [429, 503] {
            let t = Arc::new(Transport {
                status,
                ..Default::default()
            });
            let http = ThrottledHttp::new(t.clone(), t.clone());
            assert!(matches!(
                http.send(request()).await,
                Err(DomainError::RateLimited)
            ));
            let log = crate::shared::sync::lock(&t.log);
            assert_eq!(
                log.windows(2)
                    .map(|p| (p[1].2 - p[0].2).as_secs())
                    .collect::<Vec<_>>(),
                [3, 6, 12, 24]
            );
        }
    }
    #[tokio::test(start_paused = true)]
    async fn throttle_retry_status_matrix_matches_legacy() {
        for status in [200, 403, 404] {
            let t = Arc::new(Transport {
                status,
                ..Default::default()
            });
            let http = ThrottledHttp::new(t.clone(), t.clone());
            let response = http.send(request()).await.unwrap();
            assert_eq!(response.status, status);
            assert_eq!(
                crate::shared::sync::lock(&t.log).len(),
                1,
                "status {status} must return Ok on the first attempt"
            );
        }
        // BE-R1 classify_http: 408 is Retryable (read), so it joins 429 and 5xx.
        for status in [408, 429, 500, 501, 503, 599] {
            let t = Arc::new(Transport {
                status,
                ..Default::default()
            });
            let http = ThrottledHttp::new(t.clone(), t.clone());
            assert!(
                matches!(http.send(request()).await, Err(DomainError::RateLimited)),
                "status {status} must exhaust the retry budget"
            );
            assert_eq!(
                crate::shared::sync::lock(&t.log).len(),
                5,
                "status {status} must be attempted five times"
            );
        }
    }
    #[tokio::test(start_paused = true)]
    async fn retry_policy_throttle() {
        let t = Arc::new(Transport {
            status: 503,
            ..Default::default()
        });
        let http = ThrottledHttp::new(t.clone(), t.clone());
        assert!(matches!(
            http.send(request()).await,
            Err(DomainError::RateLimited)
        ));
        let log = crate::shared::sync::lock(&t.log);
        assert_eq!(log.len(), 5, "one initial attempt plus four retries");
        assert_eq!(
            log.windows(2)
                .map(|p| (p[1].2 - p[0].2).as_secs())
                .collect::<Vec<_>>(),
            [3, 6, 12, 24],
            "unscaled legacy backoff sequence, no Retry-After override"
        );
    }
    #[tokio::test(start_paused = true)]
    async fn lib_b13_no_identifiers_in_diag_report() {
        let t = Arc::new(Transport {
            status: 200,
            ..Default::default()
        });
        ThrottledHttp::new(t.clone(), t.clone())
            .send(request())
            .await
            .unwrap();
        let report = format!("{:?}", crate::shared::sync::lock(&t.log));
        assert!(report.contains("Dmm") && !report.contains("secret") && !report.contains("https"));
    }
    #[tokio::test(start_paused = true)]
    async fn throttle_separates_dmm_cdn_and_api_lanes() {
        struct Lanes(std::sync::Mutex<Vec<(String, tokio::time::Instant)>>);
        impl ScrapeHttp for Lanes {
            fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
                Box::pin(async move {
                    crate::shared::sync::lock(&self.0)
                        .push((request.url, tokio::time::Instant::now()));
                    tokio::task::yield_now().await;
                    Ok(HttpResponse {
                        status: 200,
                        body: vec![],
                        location: None,
                    })
                })
            }
        }
        impl Diagnostics for Lanes {
            fn record(&self, _: Site, _: u16, _: Duration) {}
        }
        let inner = Arc::new(Lanes(std::sync::Mutex::new(vec![])));
        let http = ThrottledHttp::new(inner.clone(), inner.clone());
        let api = || HttpRequest {
            site: Site::Dmm,
            url: "https://api.video.dmm.co.jp/graphql".into(),
            json: Some(serde_json::json!({})),
            no_redirect: true,
            retry: true,
            max_bytes: None,
        };
        let cdn = || HttpRequest {
            site: Site::Dmm,
            url: "https://pics.dmm.co.jp/digital/video/abp00100/abp00100pl.jpg".into(),
            json: None,
            no_redirect: true,
            retry: true,
            max_bytes: None,
        };
        let (a, b, c, d) = tokio::join!(
            http.send(api()),
            http.send(cdn()),
            http.send(api()),
            http.send(cdn())
        );
        assert!(a.is_ok() && b.is_ok() && c.is_ok() && d.is_ok());
        let log = crate::shared::sync::lock(&inner.0);
        let api_times: Vec<_> = log
            .iter()
            .filter(|(url, _)| url.contains("api.video.dmm.co.jp"))
            .map(|(_, at)| *at)
            .collect();
        let cdn_times: Vec<_> = log
            .iter()
            .filter(|(url, _)| url.contains("pics.dmm.co.jp"))
            .map(|(_, at)| *at)
            .collect();
        assert_eq!(api_times.len(), 2);
        assert_eq!(cdn_times.len(), 2);
        assert!(
            api_times[1] - api_times[0] >= Duration::from_millis(1_000),
            "DMM API lane keeps the 1000 ms spacing"
        );
        let cdn_gap = cdn_times[1] - cdn_times[0];
        assert!(
            cdn_gap >= Duration::from_millis(250),
            "DMM CDN lane spacing"
        );
        assert!(
            cdn_gap < Duration::from_millis(1_000),
            "CDN probes do not wait on the API lane"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn aph_r6_javdb_429_is_not_retried() {
        let t = Arc::new(Transport {
            status: 429,
            ..Default::default()
        });
        let http = ThrottledHttp::new(t.clone(), t.clone());
        let response = http
            .send(HttpRequest {
                site: Site::JavDb,
                url: "https://javdb.com/search?q=SSIS-001&f=all".into(),
                json: None,
                no_redirect: true,
                retry: true,
                max_bytes: None,
            })
            .await
            .unwrap();
        assert_eq!(response.status, 429);
        assert_eq!(
            crate::shared::sync::lock(&t.log).len(),
            1,
            "a JavDB 429 closes the door and is never retried"
        );
    }
    #[tokio::test(start_paused = true)]
    async fn lc89_r3_javdb_requests_are_spaced() {
        let t = Arc::new(Transport {
            status: 200,
            ..Default::default()
        });
        let http = ThrottledHttp::new(t.clone(), t.clone());
        let mut req = request();
        req.site = Site::JavDb;
        req.url = "https://javdb.com/test".into();
        let (a, b) = tokio::join!(http.send(req.clone()), http.send(req));
        assert!(a.is_ok() && b.is_ok());
        let log = crate::shared::sync::lock(&t.log);
        assert!(log[1].2 - log[0].2 >= Duration::from_secs(5));
    }
    /// A work gets its search, its page and its picture at once; the next work waits for them.
    #[tokio::test(start_paused = true)]
    async fn lc89_r3_the_pages_of_one_work_stay_together() {
        let t = Arc::new(Transport {
            status: 200,
            ..Default::default()
        });
        let http = ThrottledHttp::new(t.clone(), t.clone());
        let ask = |url: &str| HttpRequest {
            site: Site::JavDb,
            url: url.into(),
            ..request()
        };
        let picture = "https://c0.jdbstatic.com/covers/ab/abc.jpg";
        let start = tokio::time::Instant::now();
        for _ in 0..2 {
            let work = ItemBudget::new();
            for url in [
                "https://javdb.com/search",
                "https://javdb.com/v/abc",
                picture,
            ] {
                http.send_with_budget(ask(url), Some(&work)).await.unwrap();
            }
        }
        http.send(ask("https://javdb.com/v/photos")).await.unwrap();
        let at: Vec<u128> = crate::shared::sync::lock(&t.log)
            .iter()
            .map(|entry| (entry.2 - start).as_millis())
            .collect();
        assert_eq!(at, [0, 1_500, 1_500, 10_000, 11_500, 11_500, 20_000]);
    }
}
