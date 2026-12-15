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
            for retry in 0..=4 {
                sleep_until(*next).await;
                let start = tokio::time::Instant::now();
                *next = start + Duration::from_millis(1500);
                let result = timeout(Duration::from_secs(15), self.inner.send(request.clone()))
                    .await
                    .unwrap_or(Err(DomainError::DriveTimeout));
                self.diag.record(
                    site,
                    result.as_ref().map_or(0, |r| r.status),
                    start.elapsed(),
                );
                let response = result?;
                if response.status != 429 && !(500..600).contains(&response.status) {
                    return Ok(response);
                }
                *next = tokio::time::Instant::now() + Duration::from_secs(3 << retry);
            }
            Err(DomainError::RateLimited)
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
            self.log
                .lock()
                .unwrap()
                .push((s, status, tokio::time::Instant::now()));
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
        let log = t.log.lock().unwrap();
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
            let log = t.log.lock().unwrap();
            assert_eq!(
                log.windows(2)
                    .map(|p| (p[1].2 - p[0].2).as_secs())
                    .collect::<Vec<_>>(),
                [3, 6, 12, 24]
            );
        }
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
        let report = format!("{:?}", t.log.lock().unwrap());
        assert!(report.contains("Dmm") && !report.contains("secret") && !report.contains("https"));
    }
}
