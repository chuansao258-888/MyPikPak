use super::*;
use crate::library::ports::*;
use crate::library::scrape::throttle::{Diagnostics, ThrottledHttp};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Default)]
struct Transport(Mutex<Vec<(String, bool)>>);

impl Diagnostics for Transport {
    fn record(&self, _: Site, _: u16, _: Duration) {}
}
impl ScrapeHttp for Transport {
    fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
        Box::pin(async move {
            self.0.lock().unwrap().push((request.url.clone(), true));
            tokio::task::yield_now().await;
            let status = if request.url == "busy" { 503 } else { 200 };
            self.0.lock().unwrap().push((request.url, false));
            Ok(HttpResponse {
                status,
                body: vec![],
                location: None,
            })
        })
    }
}

fn request(url: &str) -> HttpRequest {
    HttpRequest {
        site: Site::Dmm,
        url: url.into(),
        json: None,
        no_redirect: true,
        retry: true,
        max_bytes: None,
    }
}

#[tokio::test(start_paused = true)]
async fn lib_b30_backoff_of_one_work_does_not_time_out_the_next() {
    let transport = Arc::new(Transport::default());
    let http = ThrottledHttp::new(transport.clone(), transport.clone());
    let second = ItemBudget::new();
    let before = crate::shared::clock::monotonic_now();
    let (first, next) = tokio::join!(
        http.send(request("busy")),
        second.run(http.send_with_budget(request("next"), Some(&second))),
    );
    assert!(matches!(
        first,
        Err(mypikpak_domain::error::DomainError::RateLimited)
    ));
    assert_eq!(next.unwrap().unwrap().status, 200);
    assert!(before.elapsed() > Duration::from_millis(crate::limits::SCRAPE_ITEM_BUDGET_MS));
    let log = transport.0.lock().unwrap();
    assert_eq!(
        &log[log.len() - 2..],
        &[("next".to_owned(), true), ("next".to_owned(), false)]
    );
}

#[tokio::test(start_paused = true)]
async fn sbr_r8_the_wait_for_a_ready_site_is_not_counted() {
    struct Ready(
        Result<(), mypikpak_domain::error::DomainError>,
        std::sync::atomic::AtomicUsize,
    );
    impl ScrapeHttp for Ready {
        fn send(&self, _: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async {
                Ok(HttpResponse {
                    status: 200,
                    body: vec![],
                    location: None,
                })
            })
        }
        fn ready(&self, _: Site) -> LibraryFuture<'_, ()> {
            let answer = self.0;
            Box::pin(async move {
                tokio::time::sleep(Duration::from_secs(20)).await;
                answer
            })
        }
    }
    impl Diagnostics for Ready {
        fn record(&self, _: Site, _: u16, _: Duration) {}
    }

    for (ready, sent) in [
        (Ok(()), 1),
        (
            Err(mypikpak_domain::error::DomainError::ScrapeCheckRequired),
            0,
        ),
    ] {
        let transport = Arc::new(Ready(ready, std::sync::atomic::AtomicUsize::new(0)));
        let http = ThrottledHttp::new(transport.clone(), transport.clone());
        let budget = ItemBudget::new();
        let started = crate::shared::clock::monotonic_now();
        let outcome = budget
            .run(http.send_with_budget(request("https://www.javlibrary.com/ja/"), Some(&budget)))
            .await;
        assert_eq!(started.elapsed(), Duration::from_millis(20_000));
        assert_eq!(transport.1.load(std::sync::atomic::Ordering::SeqCst), sent);
        match ready {
            Ok(()) => assert_eq!(outcome.unwrap().unwrap().status, 200),
            Err(error) => assert_eq!(outcome.unwrap().err(), Some(error)),
        }
    }
}
