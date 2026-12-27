//! APH-R6 / LC-45: the shared JavDB access door.
//!
//! Except for a work login redirect, a redirect, 401, 403, 429, a human check with any status, or a 200 page with a
//! login form closes the door for one hour. While closed no request goes to `javdb.com`
//! from the photo run or a normal scrape alike (the scrape gets
//! `ScrapeSourceUnavailable` without asking). Closing answers are never
//! retried and there is no login, cookie or other way around it.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

use mypikpak_core::library::CodeKind;
use mypikpak_core::library::ports::{
    HttpRequest, HttpResponse, LibraryFuture, ScrapeClock, ScrapeHttp, Site,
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
    /// SCR-R1 / LC85-R3: told once per closing why.
    on_close: fn(&'static str),
    login: Mutex<LoginState>,
    photo: Arc<Mutex<PhotoState>>,
}

#[derive(Default)]
struct PhotoState {
    works: std::collections::VecDeque<u64>,
    lookups: usize,
}

pub struct LookupGuard(Arc<Mutex<PhotoState>>);
impl Drop for LookupGuard {
    fn drop(&mut self) {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        state.lookups -= 1;
    }
}

#[derive(Default)]
struct LoginState {
    kinds: std::collections::HashMap<CodeKind, u64>,
    streak: u32,
}

pub(super) fn login_work_redirect(url: &str, response: &HttpResponse) -> bool {
    let Ok(request) = reqwest::Url::parse(url) else {
        return false;
    };
    if !request.path().starts_with("/v/")
        || request.path().len() <= 3
        || !matches!(
            classify_http(
                &ErrorSignal {
                    status: response.status,
                    ..ErrorSignal::default()
                },
                false
            ),
            HttpClass::Redirect
        )
    {
        return false;
    }
    let Some(location) = response.location.as_deref() else {
        return false;
    };
    let Ok(target) = request.join(location) else {
        return false;
    };
    target.scheme() == "https"
        && target.host_str() == Some("javdb.com")
        && target.port().is_none()
        && target.path() == "/login"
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
        HttpClass::Redirect
            | HttpClass::AuthExpired
            | HttpClass::Captcha
            | HttpClass::PermissionDenied
            | HttpClass::RateLimited { .. }
    )
}

/// SCR-R1: an answer that is the check or the login itself (SCR-R4: the check
/// with any status, the login form only when `answered`). Every ordinary
/// page also carries the script `/cdn-cgi/challenge-platform/scripts/jsd/` and
/// a login form in a hidden dialog; neither says that the site refuses.
fn page_needs_login(body: &[u8], answered: bool) -> bool {
    let text = String::from_utf8_lossy(body).to_ascii_lowercase();
    const HUMAN_CHECK: [&str; 5] = [
        "cf-chl",
        "cf_chl_opt",
        "<title>just a moment",
        "verify you are human",
        "enable javascript and cookies to continue",
    ];
    if HUMAN_CHECK.iter().any(|needle| text.contains(needle)) {
        return true;
    }
    const LOGIN_HINTS: [&str; 3] = ["password", "/login", "/auth/signin"];
    if !answered || !LOGIN_HINTS.iter().any(|needle| text.contains(needle)) {
        return false;
    }
    let (Ok(form), Ok(password)) = (
        crate::dom::selector("form"),
        crate::dom::selector("input[type=password]"),
    ) else {
        return false;
    };
    scraper::Html::parse_document(&text)
        .select(&form)
        .any(|form| {
            let in_dialog = std::iter::once(form)
                .chain(form.ancestors().filter_map(scraper::ElementRef::wrap))
                .any(|element| element.attr("role") == Some("dialog"));
            let path = super::link_path(form.attr("action").unwrap_or_default());
            !in_dialog
                && (path == "/login"
                    || path.starts_with("/login?")
                    || path.starts_with("/auth/signin")
                    || form.select(&password).next().is_some())
        })
}

impl JavDbDoor {
    pub fn new(clock: Arc<dyn ScrapeClock>) -> Self {
        Self::reporting(clock, |_| {})
    }

    pub fn reporting(clock: Arc<dyn ScrapeClock>, on_close: fn(&'static str)) -> Self {
        Self {
            clock,
            closed_until_ms: AtomicU64::new(0),
            on_close,
            login: Mutex::new(LoginState::default()),
            photo: Arc::new(Mutex::new(PhotoState::default())),
        }
    }

    pub fn begin_lookup(&self) -> LookupGuard {
        let mut state = self.photo.lock().unwrap_or_else(|e| e.into_inner());
        state.lookups += 1;
        LookupGuard(self.photo.clone())
    }
    pub fn retry_after_ms(&self) -> Option<u64> {
        let remaining = self
            .closed_until_ms
            .load(Ordering::SeqCst)
            .saturating_sub(self.clock.now_ms());
        (remaining > 0).then_some(remaining)
    }
    pub fn take_photo_work(&self) -> bool {
        let mut state = self.photo.lock().unwrap_or_else(|e| e.into_inner());
        let now = self.clock.now_ms();
        while state
            .works
            .front()
            .is_some_and(|time| now.saturating_sub(*time) >= JAVDB_DOOR_MS)
        {
            state.works.pop_front();
        }
        if self.is_closed()
            || state.lookups != 0
            || state.works.len() >= mypikpak_domain::limits::ACTOR_PHOTO_JAVDB_WORKS_PER_HOUR
        {
            return false;
        }
        state.works.push_back(now);
        true
    }

    // reuse-ignore: JavDB access-door state (APH-R6), unrelated to a playback controller's closed flag
    pub fn is_closed(&self) -> bool {
        self.closed_until_ms.load(Ordering::SeqCst) > self.clock.now_ms()
    }

    #[cfg(test)]
    pub(crate) fn close(&self) {
        self.shut("test");
    }

    fn shut(&self, reason: &'static str) {
        let now = self.clock.now_ms();
        let until = now.saturating_add(JAVDB_DOOR_MS);
        if self.closed_until_ms.fetch_max(until, Ordering::SeqCst) <= now {
            (self.on_close)(reason);
        }
    }

    /// LC85-R2: whether works of this kind were seen to need a login within the hour.
    pub fn kind_closed(&self, kind: CodeKind) -> bool {
        self.login
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .kinds
            .get(&login_kind(kind))
            .is_some_and(|until| *until > self.clock.now_ms())
    }

    /// LC85-R1: the login page in place of the page of one work.
    pub(super) fn work_login_answer(&self, url: &str, response: &HttpResponse) -> bool {
        login_work_redirect(url, response) && !page_needs_login(&response.body, false)
    }

    /// LC85-R2 / R3: a work without a mosaic speaks for its kind, any other for itself;
    /// several of those in a row mean that JavDB wants a login for everything.
    pub fn work_login(&self, kind: CodeKind) {
        let mut state = self.login.lock().unwrap_or_else(|e| e.into_inner());
        match kind {
            CodeKind::Censored | CodeKind::Unknown => {
                state.streak += 1;
                if state.streak >= mypikpak_domain::limits::JAVDB_LOGIN_STREAK_LIMIT {
                    state.streak = 0;
                    self.shut("login");
                }
            }
            _ => {
                state.kinds.insert(
                    login_kind(kind),
                    self.clock.now_ms().saturating_add(JAVDB_DOOR_MS),
                );
            }
        }
    }

    /// LC85-R3: a page of a work was read without a login.
    pub fn work_read(&self) {
        self.login.lock().unwrap_or_else(|e| e.into_inner()).streak = 0;
    }

    /// Why this answer closed the door, when it did.
    fn judge(&self, response: &HttpResponse) -> Option<&'static str> {
        let answered = status_outcome(response.status) == ScrapeStatus::Ok;
        let reason = if closes_door(response) {
            "status"
        } else if page_needs_login(&response.body, answered) {
            "page"
        } else {
            return None;
        };
        self.shut(reason);
        Some(reason)
    }

    /// Close the door when this JavDB response is a closing answer (redirect,
    /// 401, 403, 429, a human check, or a 200 login form). Never retried.
    pub fn note(&self, response: &HttpResponse) {
        self.judge(response);
    }

    /// Classify one JavDB response for a normal scrape request: a closing
    /// answer shuts the door and maps to `ScrapeSourceUnavailable`.
    pub fn observe(&self, response: &HttpResponse) -> Result<(), DomainError> {
        if self.judge(response).is_some() {
            return Err(DomainError::ScrapeSourceUnavailable);
        }
        crate::http::javdb_status(response.status)
    }
}

fn login_kind(kind: CodeKind) -> CodeKind {
    match kind {
        CodeKind::D2Pass(_) => CodeKind::D2Pass(mypikpak_core::library::D2PassVariant::Ambiguous),
        other => other,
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
            let url = request.url.clone();
            let response = self.inner.send(request).await?;
            // LC85-R1: the look-up decides what a login for one work means.
            if self.door.work_login_answer(&url, &response) {
                return Ok(response);
            }
            // SCR-R4: the throttle repeats a 5xx, and a check must not be asked again.
            if self.door.judge(&response) == Some("page")
                && status_outcome(response.status) != ScrapeStatus::Ok
            {
                return Err(DomainError::ScrapeSourceUnavailable);
            }
            Ok(response)
        })
    }

    fn ready(&self, site: Site) -> LibraryFuture<'_, ()> {
        self.inner.ready(site)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_core::library::{
        ports::Site,
        scrape::throttle::{Diagnostics, ThrottledHttp},
    };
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

    #[test]
    fn lc89_r2_guard_ends_with_cancel() {
        let door = JavDbDoor::new(Arc::new(FixedClock));
        let task = async {
            let _guard = door.begin_lookup();
            std::future::pending::<()>().await
        };
        let mut task = Box::pin(task);
        use std::future::Future;
        let waker = std::task::Waker::noop();
        let mut context = std::task::Context::from_waker(waker);
        assert!(task.as_mut().poll(&mut context).is_pending());
        assert!(!door.take_photo_work());
        drop(task);
        assert!(door.take_photo_work());
    }

    #[tokio::test]
    async fn lc85_redirect_boundary_and_request_count() {
        struct Redirect(&'static str, Mutex<usize>);
        impl ScrapeHttp for Redirect {
            fn send(&self, _: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
                *self.1.lock().unwrap() += 1;
                let location = self.0.to_owned();
                Box::pin(async move {
                    Ok(HttpResponse {
                        status: 302,
                        body: vec![],
                        location: Some(location),
                    })
                })
            }
        }
        for (path, location, open) in [
            ("/search?q=x", "/login", false),
            ("/v/a", "/login?next=x", true),
            ("/v/a", "https://javdb.com/login", true),
            ("/v/a", "/login2", false),
            ("/v/a", "https://other.example/login", false),
            ("/actors/a", "/login", false),
        ] {
            let door = Arc::new(JavDbDoor::new(Arc::new(FixedClock)));
            let transport = Arc::new(Redirect(location, Mutex::new(0)));
            let http = DoorHttp::new(transport.clone(), door.clone());
            let url = format!("https://javdb.com{path}");
            http.send(request(&url)).await.unwrap();
            let _ = http.send(request(&url)).await;
            assert_eq!(!door.is_closed(), open, "{path} {location}");
            assert_eq!(*transport.1.lock().unwrap(), if open { 2 } else { 1 });
        }
    }

    #[tokio::test]
    async fn lc85_kind_closure_blocks_requests_until_hour() {
        use mypikpak_core::library::ports::ScrapeSource;
        struct Clock(AtomicU64);
        impl ScrapeClock for Clock {
            fn now_ms(&self) -> u64 {
                self.0.load(Ordering::SeqCst)
            }
        }
        struct Pages(Mutex<Vec<String>>);
        impl ScrapeHttp for Pages {
            fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
                self.0.lock().unwrap().push(request.url.clone());
                let search = request.url.contains("/search?");
                let code = if request.url.contains("FC2") {
                    "FC2-PPV-100001"
                } else {
                    "SSIS-001"
                };
                let body = if search {
                    format!(
                        r#"<div class="movie-list"><a class="box" href="/v/fixture"><span class="video-title"><strong>{code}</strong></span></a></div>"#
                    )
                } else {
                    String::new()
                };
                Box::pin(async move {
                    Ok(HttpResponse {
                        status: if search { 200 } else { 302 },
                        body: body.into_bytes(),
                        location: (!search).then(|| "/login".into()),
                    })
                })
            }
        }
        let clock = Arc::new(Clock(AtomicU64::new(1000)));
        let door = Arc::new(JavDbDoor::new(clock.clone()));
        let source = super::super::JavDb::new(door);
        let http = Pages(Mutex::new(vec![]));
        assert_eq!(
            source.lookup(&http, "FC2-PPV-100001").await.err(),
            Some(DomainError::ScrapeLoginRequired)
        );
        assert_eq!(
            source.lookup(&http, "FC2-PPV-100002").await.err(),
            Some(DomainError::ScrapeLoginRequired)
        );
        assert_eq!(http.0.lock().unwrap().len(), 2);
        assert_eq!(
            source.lookup(&http, "SSIS-001").await.err(),
            Some(DomainError::ScrapeLoginRequired)
        );
        assert_eq!(http.0.lock().unwrap().len(), 4);
        clock.0.store(1000 + JAVDB_DOOR_MS, Ordering::SeqCst);
        assert_eq!(
            source.lookup(&http, "FC2-PPV-100001").await.err(),
            Some(DomainError::ScrapeLoginRequired)
        );
        assert_eq!(http.0.lock().unwrap().len(), 6);
    }

    #[test]
    fn lc85_login_streak_and_kind_expiry() {
        use std::sync::atomic::AtomicU64;
        struct Clock(AtomicU64);
        impl ScrapeClock for Clock {
            fn now_ms(&self) -> u64 {
                self.0.load(Ordering::SeqCst)
            }
        }
        let clock = Arc::new(Clock(AtomicU64::new(1000)));
        let door = JavDbDoor::new(clock.clone());
        door.work_login(CodeKind::Fc2);
        assert!(door.kind_closed(CodeKind::Fc2));
        assert!(!door.kind_closed(CodeKind::Censored));
        clock.0.store(1000 + JAVDB_DOOR_MS, Ordering::SeqCst);
        assert!(!door.kind_closed(CodeKind::Fc2));
        door.work_login(CodeKind::Censored);
        door.work_login(CodeKind::Unknown);
        assert!(!door.is_closed());
        door.work_read();
        door.work_login(CodeKind::Censored);
        door.work_login(CodeKind::Unknown);
        assert!(!door.is_closed());
        door.work_login(CodeKind::Censored);
        assert!(door.is_closed());
    }

    #[test]
    fn scr_r1_a_closing_is_reported_once_with_its_reason() {
        static TOLD: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
        let door = JavDbDoor::reporting(Arc::new(FixedClock), |reason| {
            TOLD.lock().unwrap().push(reason);
        });
        let answer = |status, body: &[u8]| HttpResponse {
            status,
            body: body.to_vec(),
            location: None,
        };
        door.note(&answer(200, b"<title>JavDB</title>"));
        assert!(TOLD.lock().unwrap().is_empty());
        door.note(&answer(200, b"<title>Just a moment...</title>"));
        door.note(&answer(403, b""));
        assert_eq!(*TOLD.lock().unwrap(), ["page"]);
    }

    struct Silent;
    impl Diagnostics for Silent {
        fn record(&self, _: Site, _: u16, _: std::time::Duration) {}
    }

    /// Answers 503 with `body` once, then an empty 200.
    struct Unavailable {
        body: &'static str,
        sent: Mutex<usize>,
    }

    impl ScrapeHttp for Unavailable {
        fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            let mut sent = self.sent.lock().unwrap();
            *sent += 1;
            let (status, body) = if *sent == 1 {
                (503, self.body)
            } else {
                (200, "")
            };
            // The rule of the real transport: without it the page never gets here.
            let body = if crate::http::reads_body(request.site, status) {
                body
            } else {
                ""
            };
            Box::pin(async move {
                Ok(HttpResponse {
                    status,
                    body: body.into(),
                    location: None,
                })
            })
        }
    }

    #[tokio::test]
    async fn scr_r4_a_503_is_repeated_unless_it_is_the_check() {
        for (body, checked) in [("<title>Just a moment...</title>", true), ("", false)] {
            let door = Arc::new(JavDbDoor::new(Arc::new(FixedClock)));
            let transport = Arc::new(Unavailable {
                body,
                sent: Mutex::default(),
            });
            let guarded = Arc::new(DoorHttp::new(transport.clone(), door.clone()));
            let http = ThrottledHttp::new(guarded, Arc::new(Silent));
            let answer = http.send(request("https://javdb.com/v/Ab12")).await;
            assert_eq!(
                answer.map(|response| response.status).ok(),
                (!checked).then_some(200)
            );
            assert_eq!(door.is_closed(), checked);
            assert_eq!(*transport.sent.lock().unwrap(), if checked { 1 } else { 2 });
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
            (401, true),
            (403, true),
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
