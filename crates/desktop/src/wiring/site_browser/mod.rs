mod http;
mod page;
#[cfg(test)]
mod tests;
mod window;

pub(crate) use http::SiteHttp;
pub(crate) use window::{SitePage, SiteWindow, TauriSiteWindow};

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex as StdMutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    time::Duration,
};

use mypikpak_core::{
    sync::lock,
    tasks::{PollSpec, PollTick, TaskRegistry, TaskScope, run_poller, spawn_blocking},
};
use mypikpak_domain::error::DomainError;
use tokio::sync::{Mutex, OwnedRwLockReadGuard, RwLock, watch};

use crate::limits::{
    SITE_WINDOW_BLOCKED_MS, SITE_WINDOW_CLOSE_MS, SITE_WINDOW_FORGET_POLL_MS, SITE_WINDOW_IDLE_MS,
    SITE_WINDOW_OPEN_MS, SITE_WINDOW_POLL_MS, SITE_WINDOW_SETTLE_MS, SITE_WINDOW_UNREACHABLE_MS,
};
use page::{PageKind, page_kind};

const IDLE_POLLER: &str = "library.site_browser.idle";
/// Pages in a row that did not come before the site counts as not reachable.
const UNREACHABLE_AFTER: u32 = 2;

/// Why the site is not asked for a while.
#[derive(Clone, Copy)]
enum Rest {
    /// A check or an age question stands there; only the user can answer it.
    Check,
    /// Nothing of the site came; the user has nothing to answer.
    Unreachable,
}

impl Rest {
    fn time(self) -> Duration {
        Duration::from_millis(match self {
            Self::Check => SITE_WINDOW_BLOCKED_MS,
            Self::Unreachable => SITE_WINDOW_UNREACHABLE_MS,
        })
    }

    fn error(self) -> DomainError {
        match self {
            Self::Check => DomainError::ScrapeCheckRequired,
            Self::Unreachable => DomainError::NetworkFailed,
        }
    }
}

pub(crate) struct SiteBrowser {
    window: Arc<dyn SiteWindow>,
    folder: PathBuf,
    turn: Mutex<()>,
    waiting: AtomicBool,
    rest: StdMutex<Option<(tokio::time::Instant, Rest)>>,
    misses: AtomicU32,
    /// SBR-R24: a check came in place of a page and was not waited for to its end.
    unsettled: AtomicBool,
    /// SBR-R26: a lookup ended without a pass and still needs the user's check.
    needed: AtomicBool,
    /// B2/CLI-R4: true when the app runs without a window; never calls `ensure_window`.
    windows_disabled: AtomicBool,
    activity: Arc<RwLock<()>>,
    last_use: Arc<StdMutex<tokio::time::Instant>>,
    now: Arc<dyn Fn() -> tokio::time::Instant + Send + Sync>,
    tasks: TaskRegistry,
    /// Counts the idle pollers; one of an older window stops at its next tick.
    idle: Arc<AtomicU64>,
    open_flight: StdMutex<Option<Arc<OpenFlight>>>,
    forget_generation: AtomicU64,
}

struct OpenFlight {
    done: watch::Sender<Option<Result<bool, DomainError>>>,
}

impl OpenFlight {
    fn new() -> Self {
        let (done, _) = watch::channel(None);
        Self { done }
    }

    async fn wait(&self) -> Result<bool, DomainError> {
        let mut receiver = self.done.subscribe();
        match receiver.wait_for(Option::is_some).await {
            Ok(value) => (*value).unwrap_or(Err(DomainError::Cancelled)),
            Err(_) => Err(DomainError::Cancelled),
        }
    }

    fn publish(&self, result: Result<bool, DomainError>) {
        self.done.send_replace(Some(result));
    }
}

struct OpenLeader<'a> {
    browser: &'a SiteBrowser,
    flight: Arc<OpenFlight>,
    finished: bool,
}

impl OpenLeader<'_> {
    fn finish(mut self, result: Result<bool, DomainError>) {
        self.finished = true;
        self.browser.finish_open(&self.flight, result);
    }
}

impl Drop for OpenLeader<'_> {
    fn drop(&mut self) {
        if !self.finished {
            self.browser
                .finish_open(&self.flight, Err(DomainError::Cancelled));
        }
    }
}

impl SiteBrowser {
    pub(crate) fn new(window: Arc<dyn SiteWindow>, folder: PathBuf, tasks: TaskRegistry) -> Self {
        Self::with_now(
            window,
            folder,
            tasks,
            Arc::new(|| tokio::time::Instant::from_std(crate::platform::clock::monotonic_now())),
        )
    }

    pub(crate) fn with_now(
        window: Arc<dyn SiteWindow>,
        folder: PathBuf,
        tasks: TaskRegistry,
        now: Arc<dyn Fn() -> tokio::time::Instant + Send + Sync>,
    ) -> Self {
        let last_use = (now)();
        Self {
            window,
            folder,
            turn: Mutex::new(()),
            waiting: AtomicBool::new(false),
            rest: StdMutex::new(None),
            misses: AtomicU32::new(0),
            unsettled: AtomicBool::new(false),
            needed: AtomicBool::new(false),
            windows_disabled: AtomicBool::new(false),
            activity: Arc::new(RwLock::new(())),
            last_use: Arc::new(StdMutex::new(last_use)),
            now,
            tasks,
            idle: Arc::new(AtomicU64::new(0)),
            open_flight: StdMutex::new(None),
            forget_generation: AtomicU64::new(0),
        }
    }

    pub(crate) fn known(&self) -> bool {
        self.folder.join("passed").exists()
    }

    pub(crate) fn needed(&self) -> bool {
        self.needed.load(Ordering::Acquire)
    }

    /// B2/CLI-R4: prevents opening the site window while the app has no window.
    pub(crate) fn set_windows_disabled(&self, disabled: bool) {
        self.windows_disabled.store(disabled, Ordering::Release);
    }

    /// The answer without asking the site, while the user or a rest is awaited.
    fn may_ask(&self) -> Result<(), DomainError> {
        if self.windows_disabled.load(Ordering::Acquire) {
            return Err(DomainError::ScrapeCheckRequired);
        }
        if !self.has_answer() && !self.known() {
            return Err(DomainError::ScrapeCheckRequired);
        }
        if self.waiting.load(Ordering::Acquire) {
            return Err(DomainError::ScrapeCheckRequired);
        }
        match *lock(&self.rest) {
            Some((since, rest)) if since.elapsed() < rest.time() => Err(rest.error()),
            _ => Ok(()),
        }
    }

    /// The site forgets the user's yes with every window; the app remembers it
    /// until the user forgets the site, and presses nothing itself.
    fn has_answer(&self) -> bool {
        self.folder.join("answered").exists()
    }

    fn mark_blocked(&self) {
        *lock(&self.rest) = Some(((self.now)(), Rest::Check));
        let _ = std::fs::remove_file(self.folder.join("passed"));
    }

    /// The next try starts with a new window, never with the page of an error.
    async fn mark_unreachable(&self) {
        *lock(&self.rest) = Some(((self.now)(), Rest::Unreachable));
        self.misses.store(0, Ordering::Release);
        self.stop_idle_poller();
        let _ = self.window.close().await;
    }

    async fn missed_a_page(&self) {
        if self.misses.fetch_add(1, Ordering::AcqRel) + 1 >= UNREACHABLE_AFTER {
            self.mark_unreachable().await;
        }
    }

    fn write_passed(&self) -> Result<(), DomainError> {
        if self.known() {
            return Ok(());
        }
        std::fs::create_dir_all(&self.folder).map_err(|_| DomainError::FileFailed)?;
        std::fs::write(self.folder.join("passed"), b"").map_err(|_| DomainError::FileFailed)
    }

    fn touch(&self) {
        *lock(&self.last_use) = (self.now)();
    }

    async fn begin_use(&self) -> OwnedRwLockReadGuard<()> {
        let guard = Arc::clone(&self.activity).read_owned().await;
        self.touch();
        guard
    }

    fn record_pass(&self) -> Result<(), DomainError> {
        self.write_passed()?;
        self.needed.store(false, Ordering::Release);
        *lock(&self.rest) = None;
        self.misses.store(0, Ordering::Release);
        self.touch();
        Ok(())
    }

    fn ensure_window(&self, visible: bool) -> Result<(), DomainError> {
        let made = !self.window.is_open();
        self.window.ensure(visible)?;
        if made {
            self.start_idle_poller();
        }
        Ok(())
    }

    // reuse-ignore: closes the window that nobody uses; load waits for one document.
    fn start_idle_poller(&self) {
        let generation = self.idle.fetch_add(1, Ordering::AcqRel) + 1;
        let window_for_stop = Arc::clone(&self.window);
        let idle_for_stop = Arc::clone(&self.idle);
        let spec = PollSpec::new(SITE_WINDOW_POLL_MS).with_stop(move || {
            idle_for_stop.load(Ordering::Acquire) != generation || !window_for_stop.is_open()
        });
        let window = Arc::clone(&self.window);
        let activity = Arc::clone(&self.activity);
        let last_use = Arc::clone(&self.last_use);
        self.tasks
            .spawn_poller(IDLE_POLLER, TaskScope::Global, spec, move |_| {
                let window = Arc::clone(&window);
                let activity = Arc::clone(&activity);
                let last_use = Arc::clone(&last_use);
                async move {
                    if !window.is_open() {
                        return PollTick::Stop;
                    }
                    let Ok(closing) = activity.clone().try_write_owned() else {
                        return PollTick::Active;
                    };
                    if !window.is_open() {
                        return PollTick::Stop;
                    }
                    let idle_long_enough =
                        lock(&last_use).elapsed() >= Duration::from_millis(SITE_WINDOW_IDLE_MS);
                    if !idle_long_enough {
                        return PollTick::Active;
                    }
                    let _ = window.close().await;
                    drop(closing);
                    PollTick::Stop
                }
            });
    }

    fn stop_idle_poller(&self) {
        self.idle.fetch_add(1, Ordering::AcqRel);
    }

    /// Waits for a page of the site. `None` means the site asks the user;
    /// a site that shows nothing at all is a network error. A page that cannot
    /// be read is on its way and is read again.
    // reuse-ignore: waits until the site stops asking; load waits for one document.
    async fn settle(&self) -> Result<Option<SitePage>, DomainError> {
        let answer: Arc<StdMutex<Option<Result<SitePage, DomainError>>>> =
            Arc::new(StdMutex::new(None));
        let asks = Arc::new(AtomicBool::new(false));
        let window = Arc::clone(&self.window);
        let settler = Arc::clone(&answer);
        let asked = Arc::clone(&asks);
        let has_answer = self.has_answer();
        let polling = run_poller(PollSpec::new(SITE_WINDOW_POLL_MS), move |_| {
            let window = Arc::clone(&window);
            let answer = Arc::clone(&settler);
            let asks = Arc::clone(&asked);
            async move {
                if let Ok(page) = window.read().await {
                    match page_kind(&page.html) {
                        PageKind::Check => asks.store(true, Ordering::Release),
                        PageKind::Page => match window.asks().await.map(|asks| asks && !has_answer)
                        {
                            Ok(false) => {
                                *lock(&answer) = Some(Ok(page));
                                return PollTick::Stop;
                            }
                            Ok(true) => asks.store(true, Ordering::Release),
                            Err(_) => {}
                        },
                        PageKind::Other => {}
                    }
                }
                if window.is_open() {
                    PollTick::Active
                } else {
                    *lock(&answer) = Some(Err(DomainError::NetworkFailed));
                    PollTick::Stop
                }
            }
        });
        if tokio::time::timeout(Duration::from_millis(SITE_WINDOW_SETTLE_MS), polling)
            .await
            .is_err()
        {
            return if asks.load(Ordering::Acquire) {
                Ok(None)
            } else {
                Err(DomainError::NetworkFailed)
            };
        }
        match lock(&answer).take() {
            Some(Ok(page)) => Ok(Some(page)),
            Some(Err(error)) => Err(error),
            None => Ok(None),
        }
    }

    async fn ready_locked(&self) -> Result<(), DomainError> {
        self.may_ask()?;
        if self.window.is_open() && !self.unsettled.load(Ordering::Acquire) {
            self.touch();
            return Ok(());
        }
        self.ensure_window(false)?;
        self.touch();
        let settled = self.settle().await;
        self.unsettled.store(false, Ordering::Release);
        match settled {
            Ok(Some(_)) => self.record_pass(),
            Ok(None) => {
                self.mark_blocked();
                Err(DomainError::ScrapeCheckRequired)
            }
            Err(error) => {
                self.mark_unreachable().await;
                Err(error)
            }
        }
    }

    pub(crate) async fn ready(&self) -> Result<(), DomainError> {
        let result = async {
            self.may_ask()?;
            let _turn = self.turn.lock().await;
            let _use = self.begin_use().await;
            self.ready_locked().await
        }
        .await;
        if matches!(&result, Err(DomainError::ScrapeCheckRequired)) {
            self.needed.store(true, Ordering::Release);
        }
        result
    }

    pub(crate) async fn fetch(&self, url: &str) -> Result<SitePage, DomainError> {
        let result = async {
            self.may_ask()?;
            let _turn = self.turn.lock().await;
            let _use = self.begin_use().await;
            self.ready_locked().await?;
            let page = match self.window.load(url).await {
                Ok(page) => page,
                Err(error) => {
                    self.missed_a_page().await;
                    return Err(error);
                }
            };
            match page_kind(&page.html) {
                PageKind::Other => {
                    self.missed_a_page().await;
                    Err(DomainError::NetworkFailed)
                }
                PageKind::Page if self.has_answer() || !self.window.asks().await? => {
                    self.record_pass()?;
                    Ok(page)
                }
                PageKind::Page | PageKind::Check => {
                    // The time of a work may end before the check does.
                    self.unsettled.store(true, Ordering::Release);
                    let settled = self.settle().await;
                    self.unsettled.store(false, Ordering::Release);
                    match settled? {
                        Some(page) => {
                            self.record_pass()?;
                            Ok(page)
                        }
                        None => {
                            self.mark_blocked();
                            Err(DomainError::ScrapeCheckRequired)
                        }
                    }
                }
            }
        }
        .await;
        if matches!(&result, Err(DomainError::ScrapeCheckRequired)) {
            self.needed.store(true, Ordering::Release);
        }
        result
    }

    pub(crate) async fn open(&self) -> Result<bool, DomainError> {
        let existing = { lock(&self.open_flight).clone() };
        if let Some(flight) = existing {
            return flight.wait().await;
        }
        let use_window = self.begin_use().await;
        let flight = {
            let mut slot = lock(&self.open_flight);
            match slot.clone() {
                Some(flight) => Err(flight),
                None => {
                    let flight = Arc::new(OpenFlight::new());
                    *slot = Some(Arc::clone(&flight));
                    self.waiting.store(true, Ordering::Release);
                    Ok(flight)
                }
            }
        };
        let flight = match flight {
            Ok(flight) => flight,
            Err(others) => {
                drop(use_window);
                return others.wait().await;
            }
        };
        let leader = OpenLeader {
            browser: self,
            flight,
            finished: false,
        };
        let result = self.open_cycle().await;
        leader.finish(result);
        result
    }

    fn finish_open(&self, flight: &Arc<OpenFlight>, result: Result<bool, DomainError>) {
        self.waiting.store(false, Ordering::Release);
        {
            let mut slot = lock(&self.open_flight);
            if slot
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, flight))
            {
                *slot = None;
            }
        }
        flight.publish(result);
    }

    // reuse-ignore: waits for the user in the visible window; load waits for one document.
    async fn open_cycle(&self) -> Result<bool, DomainError> {
        let generation = self.forget_generation.load(Ordering::Acquire);
        {
            let _turn = self.turn.lock().await;
            if self.forget_generation.load(Ordering::Acquire) != generation {
                return Ok(false);
            }
            self.ensure_window(true)?;
            self.window.show()?;
            self.touch();
        }
        let decision: Arc<StdMutex<Option<Result<bool, DomainError>>>> =
            Arc::new(StdMutex::new(None));
        let window = Arc::clone(&self.window);
        let opener = Arc::clone(&decision);
        let has_answer = self.has_answer();
        let polling = run_poller(PollSpec::new(SITE_WINDOW_POLL_MS), move |_| {
            let window = Arc::clone(&window);
            let decision = Arc::clone(&opener);
            async move {
                if !window.is_open() {
                    *lock(&decision) = Some(Ok(false));
                    return PollTick::Stop;
                }
                let page = match window.read().await {
                    Ok(page) => page,
                    Err(_error) => {
                        if window.is_open() {
                            return PollTick::Active;
                        }
                        *lock(&decision) = Some(Ok(false));
                        return PollTick::Stop;
                    }
                };
                if page_kind(&page.html) == PageKind::Page {
                    match window.asks().await.map(|asks| asks && !has_answer) {
                        Ok(false) => {
                            *lock(&decision) = Some(Ok(true));
                            return PollTick::Stop;
                        }
                        Ok(true) => {}
                        Err(_) if !window.is_open() => {
                            *lock(&decision) = Some(Ok(false));
                            return PollTick::Stop;
                        }
                        Err(_) => {}
                    }
                }
                PollTick::Active
            }
        });
        let waited = tokio::time::timeout(Duration::from_millis(SITE_WINDOW_OPEN_MS), async {
            let _ = polling.await;
            let decided = lock(&decision).take();
            match decided {
                Some(Ok(true)) => self.commit_open(generation).await,
                Some(Ok(false)) | None => Ok(false),
                Some(Err(error)) => Err(error),
            }
        })
        .await;
        match waited {
            Ok(result) => {
                if matches!(result, Ok(false)) {
                    self.stop_idle_poller();
                }
                result
            }
            Err(_) => {
                self.stop_idle_poller();
                let _ = self.window.close().await;
                Ok(false)
            }
        }
    }

    async fn commit_open(&self, generation: u64) -> Result<bool, DomainError> {
        let _turn = self.turn.lock().await;
        if self.forget_generation.load(Ordering::Acquire) != generation || !self.window.is_open() {
            return Ok(false);
        }
        self.record_pass()?;
        if self.window.answered().await.unwrap_or(false) {
            std::fs::write(self.folder.join("answered"), b"")
                .map_err(|_| DomainError::FileFailed)?;
        }
        self.window.hide()?;
        Ok(true)
    }

    // reuse-ignore: deletes the folder once the window let go of it; load waits for one document.
    pub(crate) async fn forget(&self) -> Result<(), DomainError> {
        let _turn = self.turn.lock().await;
        let _use = self.begin_use().await;
        self.forget_generation.fetch_add(1, Ordering::AcqRel);
        self.mark_blocked();
        self.stop_idle_poller();
        self.window.close().await?;

        let removed = Arc::new(AtomicBool::new(false));
        let attempt_removed = Arc::clone(&removed);
        let retry = run_poller(PollSpec::new(SITE_WINDOW_FORGET_POLL_MS), move |_| {
            let folder = self.folder.clone();
            let removed = Arc::clone(&attempt_removed);
            async move {
                let removed_now =
                    match spawn_blocking(move || std::fs::remove_dir_all(folder)).await {
                        Ok(Ok(())) => true,
                        Ok(Err(error)) => error.kind() == std::io::ErrorKind::NotFound,
                        Err(_) => false,
                    };
                if removed_now {
                    removed.store(true, Ordering::Release);
                    PollTick::Stop
                } else {
                    PollTick::Active
                }
            }
        });
        let _ = tokio::time::timeout(Duration::from_millis(SITE_WINDOW_CLOSE_MS), retry).await;
        self.needed.store(false, Ordering::Release);
        if removed.load(Ordering::Acquire) {
            Ok(())
        } else {
            Err(DomainError::FileFailed)
        }
    }
}
