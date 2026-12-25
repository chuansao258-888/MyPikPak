//! APH-R6 / LC-45: the shared JavDB access door.
//!
//! A redirect, 403, 429, or a 200 page with a human check or a login form
//! closes the door for one hour. While closed no request goes to `javdb.com`
//! from the photo run or a normal scrape alike (the scrape gets
//! `ScrapeSourceUnavailable` without asking). Closing answers are never
//! retried and there is no login, cookie or other way around it.

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use mypikpak_core::library::ports::{
    HttpRequest, HttpResponse, LibraryFuture, ScrapeClock, ScrapeHttp,
};
use mypikpak_domain::{
    error::DomainError,
    http::{ErrorSignal, HttpClass, classify_http},
};

use crate::http::{ScrapeStatus, status_outcome};

/// One hour (APH-R6 ruling: 1 h, because the real reopen time is unknown and
/// the first request after it asks politely once).
pub const JAVDB_DOOR_MS: u64 = mypikpak_domain::limits::JAVDB_DOOR_MS;

pub struct JavDbDoor {
    clock: Arc<dyn ScrapeClock>,
    closed_until_ms: AtomicU64,
}

fn closes_door(response: &HttpResponse) -> bool {
    let class = classify_http(
        &ErrorSignal {
            status: response.status,
            ..ErrorSignal::default()
        },
        false,
    );
    matches!(
        class,
        HttpClass::Redirect | HttpClass::PermissionDenied | HttpClass::RateLimited { .. }
    )
}

fn page_needs_login(body: &[u8]) -> bool {
    let text = String::from_utf8_lossy(body).to_ascii_lowercase();
    const HUMAN_CHECK: [&str; 5] = [
        "cf-chl",
        "challenge-platform",
        "just a moment",
        "verify you are human",
        "enable javascript and cookies to continue",
    ];
    if HUMAN_CHECK.iter().any(|needle| text.contains(needle)) {
        return true;
    }
    text.contains("<form")
        && (text.contains("action=\"/login\"")
            || text.contains("action='/login'")
            || text.contains("name=\"password\"")
            || text.contains("type=\"password\""))
}

impl JavDbDoor {
    pub fn new(clock: Arc<dyn ScrapeClock>) -> Self {
        Self {
            clock,
            closed_until_ms: AtomicU64::new(0),
        }
    }

    // reuse-ignore: JavDB access-door state (APH-R6), unrelated to a playback controller's closed flag
    pub fn is_closed(&self) -> bool {
        self.closed_until_ms.load(Ordering::SeqCst) > self.clock.now_ms()
    }

    // reuse-ignore: JavDB access-door shutdown (APH-R6), unrelated to playback control close
    pub fn close(&self) {
        let until = self.clock.now_ms().saturating_add(JAVDB_DOOR_MS);
        self.closed_until_ms.fetch_max(until, Ordering::SeqCst);
    }

    /// Close the door when this JavDB response is a closing answer (redirect,
    /// 403, 429, or a 200 human check / login form). Never retried.
    pub fn note(&self, response: &HttpResponse) {
        let human_check =
            status_outcome(response.status) == ScrapeStatus::Ok && page_needs_login(&response.body);
        if closes_door(response) || human_check {
            self.close();
        }
    }

    /// Classify one JavDB response for a normal scrape request: a closing
    /// answer shuts the door and maps to `ScrapeSourceUnavailable`.
    pub fn observe(&self, response: &HttpResponse) -> Result<(), DomainError> {
        let human_check =
            status_outcome(response.status) == ScrapeStatus::Ok && page_needs_login(&response.body);
        if closes_door(response) || human_check {
            self.close();
            return Err(DomainError::ScrapeSourceUnavailable);
        }
        crate::http::javdb_status(response.status)
    }
}

/// APH-R6: the check where a request leaves, between the throttle and the
/// transport. The answer closes the door before the throttle lets the next
/// request go, so one that waited for its turn meanwhile is not sent.
pub struct DoorHttp {
    inner: Arc<dyn ScrapeHttp>,
    door: Arc<JavDbDoor>,
}

impl DoorHttp {
    pub fn new(inner: Arc<dyn ScrapeHttp>, door: Arc<JavDbDoor>) -> Self {
        Self { inner, door }
    }
}

impl ScrapeHttp for DoorHttp {
    fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
        Box::pin(async move {
            if !super::is_site_page(&request.url) {
                return self.inner.send(request).await;
            }
            if self.door.is_closed() {
                return Err(DomainError::ScrapeSourceUnavailable);
            }
            let response = self.inner.send(request).await?;
            self.door.note(&response);
            Ok(response)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_core::library::ports::Site;
    use std::sync::Mutex;

    struct FixedClock;

    impl ScrapeClock for FixedClock {
        fn now_ms(&self) -> u64 {
            1_000
        }
    }

    struct Transport {
        status: u16,
        sent: Mutex<Vec<String>>,
    }

    impl ScrapeHttp for Transport {
        fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            self.sent.lock().unwrap().push(request.url);
            let status = self.status;
            Box::pin(async move {
                Ok(HttpResponse {
                    status,
                    body: Vec::new(),
                    location: None,
                })
            })
        }
    }

    fn request(url: &str) -> HttpRequest {
        HttpRequest {
            site: Site::JavDb,
            url: url.into(),
            json: None,
            no_redirect: true,
            retry: true,
            max_bytes: None,
        }
    }

    #[tokio::test]
    async fn aph_r6_the_door_is_checked_where_the_request_leaves() {
        const PAGE: &str = "https://javdb.com/v/Ab12";
        const PICTURE: &str = "https://c0.jdbstatic.com/avatars/a5/A5yq.jpg";
        for (status, closes) in [
            (200, false),
            (404, false),
            (503, false),
            (302, true),
            (429, true),
        ] {
            let door = Arc::new(JavDbDoor::new(Arc::new(FixedClock)));
            let transport = Arc::new(Transport {
                status,
                sent: Mutex::default(),
            });
            let http = DoorHttp::new(transport.clone(), door.clone());
            let picture = http.send(request(PICTURE)).await.unwrap();
            assert_eq!(picture.status, status);
            assert!(!door.is_closed(), "the picture host has no door: {status}");

            assert_eq!(http.send(request(PAGE)).await.unwrap().status, status);
            assert_eq!(door.is_closed(), closes, "status {status}");
            let second = http.send(request(PAGE)).await;
            assert_eq!(
                second.err(),
                closes.then_some(DomainError::ScrapeSourceUnavailable)
            );
            http.send(request(PICTURE)).await.unwrap();
            let pages = if closes { 1 } else { 2 };
            assert_eq!(transport.sent.lock().unwrap().len(), 2 + pages);
        }
    }
}
