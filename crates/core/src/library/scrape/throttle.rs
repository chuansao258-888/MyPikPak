use super::super::ports::*;
use mypikpak_domain::error::DomainError;
use std::{sync::Arc, time::Duration};
use tokio::{
    sync::Mutex,
    time::{sleep_until, timeout},
};

pub trait Diagnostics: Send + Sync {
    fn record(&self, site: Site, status: u16, elapsed: Duration);
}
/// Tokio time is driven by the runtime's virtual clock in offline tests.
pub struct ThrottledHttp {
    inner: Arc<dyn ScrapeHttp>,
    diag: Arc<dyn Diagnostics>,
    lanes: [Mutex<tokio::time::Instant>; Site::COUNT],
}
impl ThrottledHttp {
    pub fn new(inner: Arc<dyn ScrapeHttp>, diag: Arc<dyn Diagnostics>) -> Self {
        Self {
            inner,
            diag,
            lanes: std::array::from_fn(|_| Mutex::new(tokio::time::Instant::now())),
        }
    }
}
impl ScrapeHttp for ThrottledHttp {
    fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
        Box::pin(async move {
            let site = request.site;
            let mut next = self.lanes[site as usize].lock().await;
            let outcome: Arc<std::sync::Mutex<Option<Result<HttpResponse, DomainError>>>> =
                Arc::new(std::sync::Mutex::new(None));
            let inner = Arc::clone(&self.inner);
            let diag = Arc::clone(&self.diag);
            let slot = Arc::clone(&outcome);
            let spec = crate::shared::tasks::PollSpec::new(0);
            crate::shared::tasks::run_poller_with_state(
                &mut *next,
                spec,
                move |next: &mut tokio::time::Instant, state| {
                    let inner = Arc::clone(&inner);
                    let diag = Arc::clone(&diag);
                    let slot = Arc::clone(&slot);
                    let req = request.clone();
                    Box::pin(async move {
                        sleep_until(*next).await;
                        let start = tokio::time::Instant::now();
                        *next = start
                            + Duration::from_millis(crate::limits::SCRAPE_THROTTLE_SPACING_MS);
                        let result = timeout(
                            Duration::from_millis(mypikpak_domain::limits::HTTP_REQUEST_TIMEOUT_MS),
                            inner.send(req),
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
                        // Legacy predicate: retry only 429 and every 5xx.
                        if response.status != 429 && !(500..600).contains(&response.status) {
                            *crate::shared::sync::lock(&slot) = Some(Ok(response));
                            return crate::shared::tasks::PollTick::Stop;
                        }
                        let retry = state.tick.min(crate::limits::SCRAPE_THROTTLE_MAX_RETRIES);
                        *next = tokio::time::Instant::now()
                            + Duration::from_secs(
                                crate::limits::SCRAPE_THROTTLE_BACKOFF_BASE_SECS << retry,
                            );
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
        assert_eq!(http.lanes.len(), Site::COUNT);
    }
    #[tokio::test(start_paused = true)]
    async fn lib_b13_one_in_flight_and_spacing() {
        let t = Arc::new(Transport::default());
        let http = ThrottledHttp::new(t.clone(), t.clone());
        let (a, b) = tokio::join!(http.send(request()), http.send(request()));
        assert!(a.is_ok() && b.is_ok());
        let log = crate::shared::sync::lock(&t.log);
        assert!(log[1].2 - log[0].2 >= Duration::from_millis(1500));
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
        for status in [200, 403, 404, 408] {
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
        for status in [429, 500, 501, 503, 599] {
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
}
