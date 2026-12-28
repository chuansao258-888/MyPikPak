use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex as StdMutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use mypikpak_core::{
    library::ports::LibraryFuture,
    sync::lock,
    tasks::{PollSpec, PollTick, run_poller},
};
use mypikpak_domain::error::DomainError;
use serde::Deserialize;
use tauri::{
    AppHandle, Manager, Runtime, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
    webview::NewWindowResponse,
};
use tokio::sync::oneshot;

use super::page;
use crate::limits::{SITE_WINDOW_CLOSE_MS, SITE_WINDOW_LOAD_MS, SITE_WINDOW_LOAD_POLL_MS};

const LABEL: &str = "site-javlibrary";
/// The site asks for the age in Japanese after its check: the title says which button goes on.
const TITLE: &str = "JavLibrary：完成验证后，再点「同意する」确认年龄";
const HOME: &str = "https://www.javlibrary.com/ja/";
const MARK_OLD_DOCUMENT: &str = "window.__mypikpakSiteOldDocument = true";
const NEW_DOCUMENT_READY: &str =
    "(() => !window.__mypikpakSiteOldDocument && document.readyState !== 'loading')()";
const READ_DOCUMENT: &str = r#"(() => ({
  url: location.href,
  html: document.documentElement ? document.documentElement.outerHTML : ""
}))()"#;
/// The site keeps the answer in this cookie, and only until its window closes.
const ANSWERED: &str = r#"document.cookie.split("; ").includes("over18=18")"#;
const ASKS_USER: &str = r#"(() => {
  const element = document.getElementById("adultwarningprompt");
  if (!element) return false;
  const style = getComputedStyle(element);
  return style.display !== "none"
    && style.visibility !== "hidden"
    && element.getClientRects().length > 0;
})()"#;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SitePage {
    pub(crate) url: String,
    pub(crate) html: String,
}

pub(crate) trait SiteWindow: Send + Sync {
    fn ensure(&self, visible: bool) -> Result<(), DomainError>;
    fn load<'a>(&'a self, url: &'a str) -> LibraryFuture<'a, SitePage>;
    fn read<'a>(&'a self) -> LibraryFuture<'a, SitePage>;
    /// The age question of the site stands on the page.
    fn asks(&self) -> LibraryFuture<'_, bool>;
    /// The user said yes to it in this window.
    fn answered(&self) -> LibraryFuture<'_, bool>;
    fn show(&self) -> Result<(), DomainError>;
    fn hide(&self) -> Result<(), DomainError>;
    fn close<'a>(&'a self) -> LibraryFuture<'a, ()>;
    fn is_open(&self) -> bool;
}

struct Lifecycle {
    open: AtomicBool,
    destroyed: StdMutex<Option<oneshot::Sender<()>>>,
}

impl Lifecycle {
    fn new() -> Self {
        Self {
            open: AtomicBool::new(false),
            destroyed: StdMutex::new(None),
        }
    }

    fn destroyed(&self) {
        self.open.store(false, Ordering::Release);
        let sender = lock(&self.destroyed).take();
        if let Some(sender) = sender {
            let _ = sender.send(());
        }
    }
}

pub(crate) struct TauriSiteWindow<R: Runtime> {
    handle: AppHandle<R>,
    folder: PathBuf,
    lifecycle: Arc<Lifecycle>,
}

impl<R: Runtime> TauriSiteWindow<R> {
    pub(crate) fn new(handle: AppHandle<R>, folder: PathBuf) -> Self {
        Self {
            handle,
            folder,
            lifecycle: Arc::new(Lifecycle::new()),
        }
    }

    fn window(&self) -> Result<WebviewWindow<R>, DomainError> {
        self.handle
            .get_webview_window(LABEL)
            .ok_or(DomainError::NetworkFailed)
    }

    async fn evaluate(&self, script: &'static str) -> Result<String, DomainError> {
        let window = self.window()?;
        evaluate_window(&window, script).await
    }

    async fn read_document(&self) -> Result<SitePage, DomainError> {
        let raw = self.evaluate(READ_DOCUMENT).await?;
        #[derive(Deserialize)]
        struct Reading {
            url: String,
            html: String,
        }
        let reading: Reading =
            serde_json::from_str(&raw).map_err(|_| DomainError::NetworkFailed)?;
        Ok(SitePage {
            url: reading.url,
            html: reading.html,
        })
    }

    async fn evaluate_bool(&self, script: &'static str) -> Result<bool, DomainError> {
        let raw = self.evaluate(script).await?;
        serde_json::from_str(&raw).map_err(|_| DomainError::NetworkFailed)
    }
}

// reuse-ignore: one script in one window; settle repeats readings until the site stops asking.
async fn evaluate_window<R: Runtime>(
    window: &WebviewWindow<R>,
    script: &'static str,
) -> Result<String, DomainError> {
    let (sender, receiver) = oneshot::channel();
    let sender = StdMutex::new(Some(sender));
    window
        .eval_with_callback(script, move |value| {
            if let Some(sender) = lock(&sender).take() {
                let _ = sender.send(value);
            }
        })
        .map_err(|_| DomainError::NetworkFailed)?;
    // A page that is being replaced may never answer.
    tokio::time::timeout(Duration::from_millis(SITE_WINDOW_LOAD_MS), receiver)
        .await
        .map_err(|_| DomainError::NetworkFailed)?
        .map_err(|_| DomainError::NetworkFailed)
}

impl<R: Runtime> SiteWindow for TauriSiteWindow<R> {
    // reuse-ignore: a window that is kept and stays hidden; the login window is shown for one sign-in.
    fn ensure(&self, visible: bool) -> Result<(), DomainError> {
        if let Some(window) = self.handle.get_webview_window(LABEL) {
            if visible {
                window.show().map_err(|_| DomainError::NetworkFailed)?;
            } else {
                window.hide().map_err(|_| DomainError::NetworkFailed)?;
            }
            return Ok(());
        }
        std::fs::create_dir_all(&self.folder).map_err(|_| DomainError::FileFailed)?;
        let home: tauri::Url = HOME
            .parse()
            .map_err(|_| DomainError::UnsupportedCapability)?;
        let lifecycle = Arc::clone(&self.lifecycle);
        let window = WebviewWindowBuilder::new(&self.handle, LABEL, WebviewUrl::External(home))
            .title(TITLE)
            .inner_size(1100.0, 800.0)
            .center()
            .resizable(true)
            .visible(visible)
            .data_directory(self.folder.clone())
            .incognito(false)
            .on_navigation(page::allowed)
            .on_new_window(|_, _| NewWindowResponse::Deny)
            .on_download(|_, _| false)
            .build()
            .map_err(|_| DomainError::UnsupportedCapability)?;
        window.on_window_event(move |event| {
            if matches!(event, WindowEvent::Destroyed) {
                lifecycle.destroyed();
            }
        });
        self.lifecycle.open.store(true, Ordering::Release);
        Ok(())
    }

    // reuse-ignore: waits for the new document of one address; settle waits for the site's check.
    fn load<'a>(&'a self, url: &'a str) -> LibraryFuture<'a, SitePage> {
        Box::pin(async move {
            let target: tauri::Url = url.parse().map_err(|_| DomainError::InvalidInput)?;
            if !page::allowed(&target) {
                return Err(DomainError::InvalidInput);
            }
            tokio::time::timeout(Duration::from_millis(SITE_WINDOW_LOAD_MS), async {
                let window = self.window()?;
                evaluate_window(&window, MARK_OLD_DOCUMENT).await?;
                window
                    .navigate(target)
                    .map_err(|_| DomainError::NetworkFailed)?;

                let loaded = Arc::new(AtomicBool::new(false));
                let tick_loaded = Arc::clone(&loaded);
                let tick_handle = self.handle.clone();
                let stop_handle = self.handle.clone();
                let stop_lifecycle = Arc::clone(&self.lifecycle);
                let max_ticks = SITE_WINDOW_LOAD_MS / SITE_WINDOW_LOAD_POLL_MS;
                let spec = PollSpec::new(SITE_WINDOW_LOAD_POLL_MS).with_stop(move || {
                    !stop_lifecycle.open.load(Ordering::Acquire)
                        || stop_handle.get_webview_window(LABEL).is_none()
                });
                let spec = spec.with_next_delay(move |state| {
                    (u64::from(state.tick) < max_ticks).then_some(SITE_WINDOW_LOAD_POLL_MS)
                });
                let _ = run_poller(spec, move |_| {
                    let handle = tick_handle.clone();
                    let loaded = Arc::clone(&tick_loaded);
                    async move {
                        let Some(window) = handle.get_webview_window(LABEL) else {
                            return PollTick::Stop;
                        };
                        let answer = evaluate_window(&window, NEW_DOCUMENT_READY)
                            .await
                            .ok()
                            .and_then(|value| serde_json::from_str::<bool>(&value).ok())
                            .unwrap_or(false);
                        if answer {
                            loaded.store(true, Ordering::Release);
                            PollTick::Stop
                        } else {
                            PollTick::Active
                        }
                    }
                })
                .await;
                if loaded.load(Ordering::Acquire) && self.is_open() {
                    self.read_document().await
                } else {
                    Err(DomainError::NetworkFailed)
                }
            })
            .await
            .map_err(|_| DomainError::NetworkFailed)?
        })
    }

    fn read<'a>(&'a self) -> LibraryFuture<'a, SitePage> {
        Box::pin(self.read_document())
    }

    fn asks(&self) -> LibraryFuture<'_, bool> {
        Box::pin(self.evaluate_bool(ASKS_USER))
    }

    fn answered(&self) -> LibraryFuture<'_, bool> {
        Box::pin(self.evaluate_bool(ANSWERED))
    }

    fn show(&self) -> Result<(), DomainError> {
        self.window()?
            .show()
            .map_err(|_| DomainError::NetworkFailed)
    }

    fn hide(&self) -> Result<(), DomainError> {
        if let Some(window) = self.handle.get_webview_window(LABEL) {
            window.hide().map_err(|_| DomainError::NetworkFailed)?;
        }
        Ok(())
    }

    fn close<'a>(&'a self) -> LibraryFuture<'a, ()> {
        Box::pin(async move {
            if !self.is_open() {
                return Ok(());
            }
            let window = self.window()?;
            let (sender, receiver) = oneshot::channel();
            *lock(&self.lifecycle.destroyed) = Some(sender);
            if window.close().is_err() {
                lock(&self.lifecycle.destroyed).take();
                return if self.is_open() {
                    Err(DomainError::NetworkFailed)
                } else {
                    Ok(())
                };
            }
            let _ =
                tokio::time::timeout(Duration::from_millis(SITE_WINDOW_CLOSE_MS), receiver).await;
            lock(&self.lifecycle.destroyed).take();
            Ok(())
        })
    }

    fn is_open(&self) -> bool {
        self.lifecycle.open.load(Ordering::Acquire)
            && self.handle.get_webview_window(LABEL).is_some()
    }
}
