use std::sync::{
    Arc, Mutex as StdMutex,
    atomic::{AtomicBool, Ordering},
};

use mypikpak_core::session::{PortFuture, PortResult};
use mypikpak_provider_pikpak::auth::{LoginBrowser, LoginBrowserEvent, LoginBrowserRequest};
use tauri::{AppHandle, Manager, Runtime, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tokio::sync::oneshot;

/// Embedded Google authorization window (AUTH-02): the redirect target
/// (`local.mypikpak.com`) is not resolvable on purpose — the navigation to it
/// is intercepted, the final URL captured, and the page load cancelled.
pub struct TauriLoginBrowser<R: Runtime> {
    handle: AppHandle<R>,
}

impl<R: Runtime> TauriLoginBrowser<R> {
    pub fn new(handle: AppHandle<R>) -> Self {
        Self { handle }
    }
}

fn window_label(attempt_id: &str) -> String {
    let cleaned: String = attempt_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(24)
        .collect();
    format!("login-{cleaned}")
}

fn is_redirect(url: &tauri::Url, redirect: &tauri::Url) -> bool {
    url.origin() == redirect.origin() && url.path().starts_with(redirect.path())
}

type Sender = Arc<StdMutex<Option<oneshot::Sender<LoginBrowserEvent>>>>;

fn settle(sender: &Sender, settled: &Arc<AtomicBool>, event: LoginBrowserEvent) {
    if settled.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Some(tx) = sender.lock().unwrap().take() {
        let _ = tx.send(event);
    }
}

impl<R: Runtime> LoginBrowser for TauriLoginBrowser<R> {
    fn open(&self, request: LoginBrowserRequest) -> PortFuture<'static, LoginBrowserEvent> {
        let handle = self.handle.clone();
        Box::pin(async move {
            let Ok(redirect) = tauri::Url::parse(&request.redirect_uri) else {
                return LoginBrowserEvent::Cancelled;
            };
            let Ok(authorization) = tauri::Url::parse(&request.authorization_url) else {
                return LoginBrowserEvent::Cancelled;
            };
            let label = window_label(&request.attempt_id);
            if let Some(stale) = handle.get_webview_window(&label) {
                let _ = stale.close();
            }
            let (tx, rx) = oneshot::channel();
            let sender: Sender = Arc::new(StdMutex::new(Some(tx)));
            let settled = Arc::new(AtomicBool::new(false));

            let nav_sender = Arc::clone(&sender);
            let nav_settled = Arc::clone(&settled);
            let redirect_nav = redirect.clone();
            let close_sender = Arc::clone(&sender);
            let close_settled = Arc::clone(&settled);

            let window =
                WebviewWindowBuilder::new(&handle, &label, WebviewUrl::External(authorization))
                    .title("使用 Google 登录")
                    .inner_size(480.0, 640.0)
                    .resizable(true)
                    // SES-R1: InPrivate, so the PikPak web sign-in never
                    // outlives one attempt; after logout the next login asks
                    // for credentials again instead of auto-approving.
                    .incognito(true)
                    .on_navigation(move |url| {
                        if is_redirect(url, &redirect_nav) {
                            settle(
                                &nav_sender,
                                &nav_settled,
                                LoginBrowserEvent::Callback(url.to_string()),
                            );
                            false
                        } else {
                            true
                        }
                    })
                    .build();
            let Ok(window) = window else {
                return LoginBrowserEvent::Cancelled;
            };
            window.on_window_event(move |event| {
                if matches!(
                    event,
                    WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed
                ) {
                    settle(&close_sender, &close_settled, LoginBrowserEvent::Cancelled);
                }
            });
            // Guard the build race: if the redirect navigation fired before the
            // handler attached, the configured URL check proves completion.
            if let Ok(current) = window.url()
                && is_redirect(&current, &redirect)
            {
                settle(
                    &sender,
                    &settled,
                    LoginBrowserEvent::Callback(current.to_string()),
                );
            }
            let outcome = match rx.await {
                Ok(event) => event,
                Err(_) => LoginBrowserEvent::Cancelled,
            };
            if let Some(opened) = handle.get_webview_window(&label) {
                let _ = opened.close();
            }
            outcome
        })
    }

    fn close<'a>(&'a self, attempt_id: &'a str) -> PortResult<'a, ()> {
        let handle = self.handle.clone();
        let label = window_label(attempt_id);
        Box::pin(async move {
            if let Some(window) = handle.get_webview_window(&label) {
                let _ = window.close();
            }
            Ok(())
        })
    }
}
