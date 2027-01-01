use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use mypikpak_core::{
    library::ports::{HttpRequest, HttpResponse, LibraryFuture, ScrapeHttp, Site, StepTime},
    tasks::TaskRegistry,
};
use mypikpak_domain::error::DomainError;
use tempfile::TempDir;

use super::{SiteBrowser, SiteHttp, SitePage, SiteWindow};
use crate::limits::{
    SITE_WINDOW_IDLE_MS, SITE_WINDOW_LOAD_MS, SITE_WINDOW_POLL_MS, SITE_WINDOW_UNREACHABLE_MS,
};

const HOME: &str = "https://www.javlibrary.com/ja/";
const PAGE: &str = r#"<input id="searchbox"><div id="menu"></div>"#;
const CHECK: &str = "<title>Just a Moment</title><script src='cf-chl'></script>";
const OTHER: &str = "<html><body>no site markers</body></html>";
const IDLE_POLLER: &str = "library.site_browser.idle";

#[derive(Clone)]
struct FakeWindow {
    state: Arc<Mutex<FakeState>>,
}

struct FakeState {
    open: bool,
    visible: bool,
    page: SitePage,
    asks: bool,
    load_reply: Option<(SitePage, bool)>,
    ensures: Vec<bool>,
    loads: Vec<String>,
    reads: usize,
    unreadable: usize,
    answered: bool,
    asks_checks: usize,
    shows: usize,
    closes: usize,
}

impl FakeWindow {
    fn new(html: &str, asks: bool) -> Self {
        Self {
            state: Arc::new(Mutex::new(FakeState {
                open: false,
                visible: false,
                page: SitePage {
                    url: HOME.into(),
                    html: html.into(),
                },
                asks,
                load_reply: None,
                ensures: Vec::new(),
                loads: Vec::new(),
                reads: 0,
                unreadable: 0,
                answered: false,
                asks_checks: 0,
                shows: 0,
                closes: 0,
            })),
        }
    }

    fn set_page(&self, html: &str, asks: bool) {
        let mut state = self.state.lock().unwrap();
        state.page = SitePage {
            url: HOME.into(),
            html: html.into(),
        };
        state.asks = asks;
    }

    fn set_asks(&self, asks: bool) {
        self.state.lock().unwrap().asks = asks;
    }

    fn respond_load(&self, html: &str, asks: bool) {
        self.state.lock().unwrap().load_reply = Some((
            SitePage {
                url: HOME.into(),
                html: html.into(),
            },
            asks,
        ));
    }

    fn user_close(&self) {
        let mut state = self.state.lock().unwrap();
        state.open = false;
        state.visible = false;
    }

    fn ensure_calls(&self) -> Vec<bool> {
        self.state.lock().unwrap().ensures.clone()
    }

    fn load_calls(&self) -> Vec<String> {
        self.state.lock().unwrap().loads.clone()
    }

    fn reads(&self) -> usize {
        self.state.lock().unwrap().reads
    }

    fn asks_checks(&self) -> usize {
        self.state.lock().unwrap().asks_checks
    }

    fn shows(&self) -> usize {
        self.state.lock().unwrap().shows
    }

    fn closes(&self) -> usize {
        self.state.lock().unwrap().closes
    }
}

impl SiteWindow for FakeWindow {
    fn ensure(&self, visible: bool) -> Result<(), DomainError> {
        let mut state = self.state.lock().unwrap();
        if !state.open {
            state.ensures.push(visible);
        }
        state.open = true;
        state.visible = visible;
        Ok(())
    }

    fn load<'a>(&'a self, url: &'a str) -> LibraryFuture<'a, SitePage> {
        let url = url.to_owned();
        Box::pin(async move {
            let mut state = self.state.lock().unwrap();
            state.loads.push(url.clone());
            if let Some((mut page, asks)) = state.load_reply.take() {
                page.url = url;
                state.page = page;
                state.asks = asks;
            } else {
                state.page.url = url;
            }
            Ok(state.page.clone())
        })
    }

    fn read<'a>(&'a self) -> LibraryFuture<'a, SitePage> {
        Box::pin(async move {
            let mut state = self.state.lock().unwrap();
            state.reads += 1;
            if state.unreadable > 0 {
                state.unreadable -= 1;
                return Err(DomainError::NetworkFailed);
            }
            Ok(state.page.clone())
        })
    }

    fn asks(&self) -> LibraryFuture<'_, bool> {
        Box::pin(async move {
            let mut state = self.state.lock().unwrap();
            state.asks_checks += 1;
            Ok(state.asks)
        })
    }

    fn answered(&self) -> LibraryFuture<'_, bool> {
        Box::pin(async move { Ok(self.state.lock().unwrap().answered) })
    }

    fn show(&self) -> Result<(), DomainError> {
        let mut state = self.state.lock().unwrap();
        state.shows += 1;
        state.visible = true;
        Ok(())
    }

    fn hide(&self) -> Result<(), DomainError> {
        let mut state = self.state.lock().unwrap();
        state.visible = false;
        Ok(())
    }

    fn close<'a>(&'a self) -> LibraryFuture<'a, ()> {
        Box::pin(async move {
            let mut state = self.state.lock().unwrap();
            state.closes += 1;
            state.open = false;
            state.visible = false;
            Ok(())
        })
    }

    fn is_open(&self) -> bool {
        self.state.lock().unwrap().open
    }
}

struct Rig {
    browser: Arc<SiteBrowser>,
    window: FakeWindow,
    tasks: TaskRegistry,
    dir: TempDir,
}

impl Rig {
    fn new(html: &str, asks: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("javlibrary");
        let window = FakeWindow::new(html, asks);
        let tasks = TaskRegistry::new();
        let trait_window: Arc<dyn SiteWindow> = Arc::new(window.clone());
        let browser = Arc::new(SiteBrowser::with_now(
            trait_window,
            folder,
            tasks.clone(),
            Arc::new(tokio::time::Instant::now),
        ));
        Self {
            browser,
            window,
            tasks,
            dir,
        }
    }

    fn folder(&self) -> std::path::PathBuf {
        self.dir.path().join("javlibrary")
    }

    fn put_mark(&self, name: &str) {
        std::fs::create_dir_all(self.folder()).unwrap();
        std::fs::write(self.folder().join(name), b"").unwrap();
    }

    fn window_is_visible(&self) -> bool {
        self.window.state.lock().unwrap().visible
    }

    fn idle_poller_exists(&self) -> bool {
        self.tasks
            .active_names()
            .iter()
            .any(|name| name == IDLE_POLLER)
    }
}

async fn tick(wait: Duration) {
    tokio::time::advance(wait).await;
    tokio::task::yield_now().await;
}

#[tokio::test(start_paused = true)]
async fn sbr_r25_no_hidden_try_before_the_user_answered() {
    for mark in ["answered", "passed"] {
        for call in ["ready", "fetch"] {
            let rig = Rig::new(PAGE, false);
            assert_eq!(
                rig.browser.ready().await,
                Err(DomainError::ScrapeCheckRequired)
            );
            assert_eq!(
                rig.browser.fetch(HOME).await,
                Err(DomainError::ScrapeCheckRequired)
            );
            assert!(rig.window.ensure_calls().is_empty());
            assert!(rig.window.load_calls().is_empty());
            assert_eq!(rig.window.reads(), 0);
            assert!(!rig.window.is_open());

            rig.put_mark(mark);
            if call == "ready" {
                rig.browser.ready().await.unwrap();
            } else {
                rig.browser.fetch(HOME).await.unwrap();
            }
            assert_eq!(rig.window.ensure_calls(), vec![false]);
            assert!(rig.window.is_open());
            assert!(!rig.window_is_visible());
        }
    }

    let rig = Rig::new(PAGE, false);
    assert!(rig.browser.open().await.unwrap());
    assert_eq!(rig.window.ensure_calls(), vec![true]);
    assert!(rig.window.is_open());
}

#[tokio::test(start_paused = true)]
async fn cli_r18_b2_no_window_skips_ensure_window() {
    let rig = Rig::new(PAGE, false);
    rig.put_mark("answered");
    rig.put_mark("passed");
    rig.browser.set_windows_disabled(true);
    assert_eq!(
        rig.browser.ready().await,
        Err(DomainError::ScrapeCheckRequired)
    );
    assert_eq!(
        rig.browser.fetch(HOME).await,
        Err(DomainError::ScrapeCheckRequired)
    );
    assert!(rig.window.ensure_calls().is_empty());
    assert!(!rig.window.is_open());
}

#[tokio::test(start_paused = true)]
async fn sbr_r26_needed_is_remembered_until_the_site_is_passed_or_forgotten() {
    let rig = Rig::new(CHECK, false);
    assert!(!rig.browser.needed());
    assert_eq!(
        rig.browser.ready().await,
        Err(DomainError::ScrapeCheckRequired)
    );
    assert!(rig.browser.needed());

    rig.put_mark("answered");
    assert_eq!(
        rig.browser.ready().await,
        Err(DomainError::ScrapeCheckRequired)
    );
    assert!(rig.browser.needed());

    rig.window.set_page(PAGE, false);
    tick(Duration::from_millis(
        crate::limits::SITE_WINDOW_BLOCKED_MS + SITE_WINDOW_POLL_MS,
    ))
    .await;
    rig.browser.ready().await.unwrap();
    assert!(!rig.browser.needed());

    rig.window.respond_load(CHECK, false);
    assert_eq!(
        rig.browser.fetch(HOME).await,
        Err(DomainError::ScrapeCheckRequired)
    );
    assert!(rig.browser.needed());
    rig.browser.forget().await.unwrap();
    assert!(!rig.browser.needed());
}

#[tokio::test(start_paused = true)]
async fn sbr_r8_no_window_before_a_work_needs_it() {
    let rig = Rig::new(PAGE, false);
    assert!(!rig.window.is_open());
    assert!(rig.window.ensure_calls().is_empty());
    assert!(!rig.idle_poller_exists());
    assert!(!rig.browser.known());
}

#[tokio::test(start_paused = true)]
async fn sbr_r8_a_pass_that_holds_never_shows_the_window() {
    let rig = Rig::new(PAGE, false);
    rig.put_mark("answered");
    rig.browser.ready().await.unwrap();
    assert!(rig.browser.known());
    assert!(rig.window.is_open());
    assert!(!rig.window_is_visible());
    assert_eq!(rig.window.ensure_calls(), vec![false]);
    assert_eq!(rig.window.shows(), 0);

    rig.browser.fetch(HOME).await.unwrap();
    assert!(!rig.window_is_visible());
    assert_eq!(rig.window.ensure_calls(), vec![false]);
    assert_eq!(rig.window.shows(), 0);
}

#[tokio::test(start_paused = true)]
async fn sbr_r8_only_open_shows_the_window() {
    let rig = Rig::new(PAGE, false);
    rig.put_mark("answered");
    rig.browser.ready().await.unwrap();
    assert_eq!(rig.window.shows(), 0);
    assert!(!rig.window_is_visible());

    assert!(rig.browser.open().await.unwrap());
    assert_eq!(rig.window.shows(), 1);
    assert!(!rig.window_is_visible());
    assert!(rig.window.is_open());
}

#[tokio::test(start_paused = true)]
async fn sbr_r8_open_twice_is_one_window() {
    let rig = Rig::new(PAGE, true);
    let first = tokio::spawn({
        let browser = Arc::clone(&rig.browser);
        async move { browser.open().await }
    });
    tokio::task::yield_now().await;
    assert!(rig.window_is_visible());
    assert!(rig.window.is_open());

    let second = tokio::spawn({
        let browser = Arc::clone(&rig.browser);
        async move { browser.open().await }
    });
    tokio::task::yield_now().await;
    assert!(!first.is_finished());
    assert!(!second.is_finished());

    rig.window.set_page(PAGE, false);
    tick(Duration::from_millis(SITE_WINDOW_POLL_MS)).await;
    assert!(first.await.unwrap().unwrap());
    assert!(second.await.unwrap().unwrap());
    assert_eq!(
        rig.window
            .ensure_calls()
            .iter()
            .filter(|visible| **visible)
            .count(),
        1
    );
}

#[tokio::test(start_paused = true)]
async fn sbr_r8_after_half_an_hour_it_is_tried_hidden_again() {
    let rig = Rig::new(CHECK, false);
    rig.put_mark("answered");
    assert_eq!(
        rig.browser.ready().await,
        Err(DomainError::ScrapeCheckRequired)
    );
    assert_eq!(rig.window.ensure_calls(), vec![false]);
    assert_eq!(rig.window.shows(), 0);

    rig.window.set_page(PAGE, false);
    tick(Duration::from_millis(
        crate::limits::SITE_WINDOW_BLOCKED_MS - SITE_WINDOW_POLL_MS * 2,
    ))
    .await;
    assert_eq!(
        rig.browser.ready().await,
        Err(DomainError::ScrapeCheckRequired)
    );
    assert_eq!(rig.window.ensure_calls(), vec![false]);

    tick(Duration::from_millis(SITE_WINDOW_POLL_MS * 4)).await;
    rig.browser.ready().await.unwrap();
    assert_eq!(rig.window.ensure_calls(), vec![false, false]);
    assert!(!rig.window_is_visible());
    assert!(rig.browser.known());
}

#[tokio::test(start_paused = true)]
async fn sbr_r8_a_check_ends_the_reading_and_nothing_is_asked_again() {
    let rig = Rig::new(PAGE, false);
    rig.put_mark("answered");
    rig.window.respond_load(CHECK, false);
    assert_eq!(
        rig.browser.fetch(HOME).await,
        Err(DomainError::ScrapeCheckRequired)
    );
    let reads = rig.window.reads();
    let asks = rig.window.asks_checks();
    let loads = rig.window.load_calls().len();
    assert_eq!(asks, 1, "the initial ready page was asked once");
    assert!(!rig.browser.known());

    assert_eq!(
        rig.browser.fetch(HOME).await,
        Err(DomainError::ScrapeCheckRequired)
    );
    assert_eq!(rig.window.reads(), reads);
    assert_eq!(rig.window.asks_checks(), asks);
    assert_eq!(rig.window.load_calls().len(), loads);
    assert_eq!(rig.window.ensure_calls().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn sbr_r8_a_check_that_passes_by_itself_gives_the_page() {
    let rig = Rig::new(PAGE, false);
    rig.put_mark("answered");
    rig.window.respond_load(CHECK, false);
    let fetch = tokio::spawn({
        let browser = Arc::clone(&rig.browser);
        async move { browser.fetch(HOME).await }
    });
    tokio::task::yield_now().await;
    assert!(!fetch.is_finished());
    tick(Duration::from_millis(SITE_WINDOW_LOAD_MS)).await;
    assert!(!fetch.is_finished());
    rig.window.set_page(PAGE, false);
    tick(Duration::from_millis(SITE_WINDOW_POLL_MS)).await;

    let page = fetch.await.unwrap().unwrap();
    assert!(page.html.contains("searchbox"));
    assert!(!rig.window_is_visible());
    assert!(rig.browser.known());
}

#[tokio::test(start_paused = true)]
async fn sbr_r8_open_waits_for_the_page_and_hides() {
    let rig = Rig::new(CHECK, false);
    rig.put_mark("answered");
    assert_eq!(
        rig.browser.ready().await,
        Err(DomainError::ScrapeCheckRequired)
    );
    let open = tokio::spawn({
        let browser = Arc::clone(&rig.browser);
        async move { browser.open().await }
    });
    tokio::task::yield_now().await;
    assert!(rig.window_is_visible());
    assert!(!open.is_finished());
    assert!(!rig.browser.known());

    rig.window.set_page(PAGE, false);
    tick(Duration::from_millis(SITE_WINDOW_POLL_MS)).await;
    assert!(open.await.unwrap().unwrap());
    assert!(rig.window.is_open());
    assert!(!rig.window_is_visible());
    assert!(rig.browser.known());
    rig.browser.ready().await.unwrap();
    assert_eq!(rig.window.ensure_calls().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn sbr_r8_closing_the_window_gives_false() {
    let rig = Rig::new(CHECK, false);
    rig.put_mark("answered");
    assert_eq!(
        rig.browser.ready().await,
        Err(DomainError::ScrapeCheckRequired)
    );
    let open = tokio::spawn({
        let browser = Arc::clone(&rig.browser);
        async move { browser.open().await }
    });
    tokio::task::yield_now().await;
    assert!(rig.window_is_visible());
    rig.window.user_close();
    tick(Duration::from_millis(SITE_WINDOW_POLL_MS)).await;
    assert!(!open.await.unwrap().unwrap());
    assert!(!rig.window.is_open());
    assert_eq!(
        rig.browser.ready().await,
        Err(DomainError::ScrapeCheckRequired)
    );
    assert_eq!(rig.window.ensure_calls().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn sbr_r8_an_age_question_is_left_to_the_user() {
    let rig = Rig::new(PAGE, false);
    rig.put_mark("passed");
    rig.browser.ready().await.unwrap();
    rig.window.respond_load(PAGE, true);
    assert_eq!(
        rig.browser.fetch(HOME).await,
        Err(DomainError::ScrapeCheckRequired)
    );
    assert!(!rig.browser.known());
    assert_eq!(rig.window.load_calls().len(), 1);
    assert!(!rig.window_is_visible());

    let open = tokio::spawn({
        let browser = Arc::clone(&rig.browser);
        async move { browser.open().await }
    });
    tokio::task::yield_now().await;
    assert!(rig.window_is_visible());
    assert!(!open.is_finished());
    rig.window.set_asks(false);
    tick(Duration::from_millis(SITE_WINDOW_POLL_MS)).await;
    assert!(open.await.unwrap().unwrap());
    assert!(!rig.window_is_visible());
    assert!(rig.browser.known());
}

/// The site asks for the age again in every new window; the user answers once.
#[tokio::test(start_paused = true)]
async fn sbr_r8_the_age_is_answered_once() {
    let rig = Rig::new(PAGE, true);
    assert_eq!(
        rig.browser.ready().await,
        Err(DomainError::ScrapeCheckRequired)
    );
    {
        let mut state = rig.window.state.lock().unwrap();
        state.asks = false;
        state.answered = true;
    }
    assert!(rig.browser.open().await.unwrap());

    rig.window.user_close();
    rig.window.set_page(PAGE, true);
    rig.browser.ready().await.unwrap();
    rig.window.respond_load(PAGE, true);
    rig.browser.fetch(HOME).await.unwrap();
    assert!(!rig.window_is_visible());

    // A check is another question: the answer to the age does not cover it.
    rig.window.respond_load(CHECK, true);
    assert_eq!(
        rig.browser.fetch(HOME).await.err(),
        Some(DomainError::ScrapeCheckRequired)
    );
    rig.browser.forget().await.unwrap();
    assert!(!rig.folder().join("answered").exists());
}

/// SBR-R24: the time of a work ends while a check stands there; the next work waits for it.
#[tokio::test(start_paused = true)]
async fn sbr_r24_a_check_in_a_run_is_waited_for_before_the_next_work() {
    let rig = Rig::new(PAGE, false);
    rig.put_mark("answered");
    rig.browser.ready().await.unwrap();
    rig.window.respond_load(CHECK, false);
    let cut = tokio::time::timeout(Duration::from_secs(2), rig.browser.fetch(HOME)).await;
    assert!(cut.is_err());

    let next = tokio::spawn({
        let browser = Arc::clone(&rig.browser);
        async move { browser.ready().await }
    });
    tick(Duration::from_millis(SITE_WINDOW_POLL_MS * 4)).await;
    assert!(!next.is_finished());
    rig.window.set_page(PAGE, false);
    tick(Duration::from_millis(SITE_WINDOW_POLL_MS)).await;
    next.await.unwrap().unwrap();
    assert!(!rig.window_is_visible());
}

#[tokio::test(start_paused = true)]
async fn sbr_r8_a_page_on_its_way_is_read_again() {
    let rig = Rig::new(PAGE, false);
    rig.put_mark("answered");
    rig.window.state.lock().unwrap().unreadable = 2;
    rig.browser.ready().await.unwrap();
    assert_eq!(rig.window.reads(), 3);
}

#[tokio::test(start_paused = true)]
async fn sbr_r8_a_site_that_does_not_answer_asks_nothing_of_the_user() {
    let rig = Rig::new(OTHER, false);
    rig.put_mark("answered");
    assert_eq!(rig.browser.ready().await, Err(DomainError::NetworkFailed));
    assert!(!rig.window.is_open());

    rig.window.set_page(PAGE, false);
    assert_eq!(rig.browser.ready().await, Err(DomainError::NetworkFailed));
    assert_eq!(rig.window.ensure_calls().len(), 1);
    tick(Duration::from_millis(SITE_WINDOW_UNREACHABLE_MS)).await;
    rig.browser.ready().await.unwrap();

    // One page that does not come is only that page; two in a row are the site.
    for open in [true, false] {
        rig.window.respond_load(OTHER, false);
        assert_eq!(
            rig.browser.fetch(HOME).await,
            Err(DomainError::NetworkFailed)
        );
        assert_eq!(rig.window.is_open(), open);
    }
    let loads = rig.window.load_calls().len();
    assert_eq!(
        rig.browser.fetch(HOME).await,
        Err(DomainError::NetworkFailed)
    );
    assert_eq!(rig.window.load_calls().len(), loads);
}

#[tokio::test(start_paused = true)]
async fn sbr_forget_deletes_the_folder() {
    let rig = Rig::new(PAGE, false);
    rig.put_mark("answered");
    rig.browser.ready().await.unwrap();
    assert!(rig.folder().exists());
    assert!(rig.browser.known());
    rig.browser.forget().await.unwrap();
    assert!(!rig.folder().exists());
    assert!(!rig.window.is_open());
    tick(Duration::from_millis(SITE_WINDOW_POLL_MS)).await;
    assert!(!rig.idle_poller_exists());

    assert_eq!(
        rig.browser.ready().await,
        Err(DomainError::ScrapeCheckRequired)
    );
    assert_eq!(rig.window.ensure_calls().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn sbr_forget_stops_what_waits() {
    let rig = Rig::new(CHECK, false);
    let open = tokio::spawn({
        let browser = Arc::clone(&rig.browser);
        async move { browser.open().await }
    });
    tokio::task::yield_now().await;
    assert!(rig.window_is_visible());
    rig.browser.forget().await.unwrap();
    assert!(rig.window.closes() >= 1);
    assert!(!rig.folder().exists());
    tick(Duration::from_millis(SITE_WINDOW_POLL_MS)).await;
    assert!(!open.await.unwrap().unwrap());
}

#[tokio::test(start_paused = true)]
async fn sbr_a_cancelled_request_leaves_no_window_for_ever() {
    let rig = Rig::new(CHECK, false);
    rig.put_mark("answered");
    let ready = tokio::spawn({
        let browser = Arc::clone(&rig.browser);
        async move { browser.ready().await }
    });
    tokio::task::yield_now().await;
    assert!(rig.window.is_open());
    ready.abort();
    let _ = ready.await;
    tick(Duration::from_millis(
        SITE_WINDOW_IDLE_MS + SITE_WINDOW_POLL_MS,
    ))
    .await;
    assert!(!rig.window.is_open());
    tokio::task::yield_now().await;
    assert!(!rig.idle_poller_exists());
}

#[tokio::test(start_paused = true)]
async fn sbr_the_window_stays_while_the_user_answers() {
    let rig = Rig::new(CHECK, false);
    let open = tokio::spawn({
        let browser = Arc::clone(&rig.browser);
        async move { browser.open().await }
    });
    tokio::task::yield_now().await;
    tick(Duration::from_millis(
        SITE_WINDOW_IDLE_MS + SITE_WINDOW_POLL_MS,
    ))
    .await;
    assert!(rig.window.is_open());
    assert!(rig.window_is_visible());
    assert!(!open.is_finished());

    rig.window.set_page(PAGE, false);
    tick(Duration::from_millis(SITE_WINDOW_POLL_MS)).await;
    assert!(open.await.unwrap().unwrap());
    assert!(!rig.window_is_visible());
}

#[tokio::test(start_paused = true)]
async fn sbr_the_window_closes_after_the_idle_time() {
    let rig = Rig::new(PAGE, false);
    rig.put_mark("answered");
    rig.browser.ready().await.unwrap();
    assert!(rig.window.is_open());
    assert!(rig.idle_poller_exists());

    tick(Duration::from_millis(
        SITE_WINDOW_IDLE_MS - SITE_WINDOW_POLL_MS,
    ))
    .await;
    assert!(rig.window.is_open());
    tick(Duration::from_millis(SITE_WINDOW_POLL_MS * 2)).await;
    assert!(!rig.window.is_open());
    tokio::task::yield_now().await;
    assert!(!rig.idle_poller_exists());
}

#[derive(Default)]
struct InnerHttp {
    sends: AtomicUsize,
    readies: AtomicUsize,
    steps: AtomicUsize,
    covers: AtomicUsize,
}

impl ScrapeHttp for InnerHttp {
    fn send(&self, _request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
        self.sends.fetch_add(1, Ordering::Relaxed);
        Box::pin(async {
            Ok(HttpResponse {
                status: 201,
                body: b"inner".to_vec(),
                location: Some("location-from-inner".into()),
            })
        })
    }

    fn ready(&self, _site: Site) -> LibraryFuture<'_, ()> {
        self.readies.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Ok(()) })
    }

    fn step<'a>(&'a self, _time: StepTime, work: LibraryFuture<'a, ()>) -> LibraryFuture<'a, ()> {
        self.steps.fetch_add(1, Ordering::Relaxed);
        work
    }

    fn cover_budget<'a>(&'a self, work: LibraryFuture<'a, ()>) -> LibraryFuture<'a, ()> {
        self.covers.fetch_add(1, Ordering::Relaxed);
        work
    }
}

#[tokio::test(start_paused = true)]
async fn sbr_other_sites_do_not_touch_the_window() {
    let rig = Rig::new(OTHER, false);
    let inner = Arc::new(InnerHttp::default());
    let http = SiteHttp::new(inner.clone(), Arc::clone(&rig.browser));
    let response = http
        .send(HttpRequest {
            site: Site::Dmm,
            url: "https://example.invalid/dmm".into(),
            json: None,
            no_redirect: false,
            retry: true,
            max_bytes: None,
        })
        .await
        .unwrap();
    assert_eq!(response.status, 201);
    assert_eq!(response.body, b"inner".to_vec());
    assert_eq!(response.location.as_deref(), Some("location-from-inner"));
    http.ready(Site::Dmm).await.unwrap();
    http.step(StepTime::Share(1), Box::pin(async { Ok(()) }))
        .await
        .unwrap();
    http.cover_budget(Box::pin(async { Ok(()) })).await.unwrap();

    assert_eq!(inner.sends.load(Ordering::Relaxed), 1);
    assert_eq!(inner.readies.load(Ordering::Relaxed), 1);
    assert_eq!(inner.steps.load(Ordering::Relaxed), 1);
    assert_eq!(inner.covers.load(Ordering::Relaxed), 1);
    assert!(rig.window.ensure_calls().is_empty());
    assert!(rig.window.load_calls().is_empty());
    assert_eq!(rig.window.reads(), 0);
    assert!(!rig.window.is_open());
}
