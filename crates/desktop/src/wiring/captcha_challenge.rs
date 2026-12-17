use mypikpak_core::sync::lock;
use std::sync::{
    Arc, Mutex as StdMutex,
    atomic::{AtomicBool, Ordering},
};

use mypikpak_core::session::PortFuture;
use mypikpak_provider_pikpak::auth::{ChallengeOutcome, ChallengeRequest, ChallengeSolver};
use tauri::{AppHandle, Manager, Runtime, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tokio::sync::oneshot;

/// CAP-01 (ruling R7): the interactive `captcha/init` challenge page, opened
/// exactly like the AUTH-02 window — InPrivate (SES-R1), navigation to the
/// redirect target intercepted, window destroyed once the attempt resolves.
/// The provider owns `state` generation and verification; this window only
/// reports the final URL (or that the user closed it) and never logs either.
pub struct TauriChallengeSolver<R: Runtime> {
    handle: AppHandle<R>,
}

impl<R: Runtime> TauriChallengeSolver<R> {
    pub fn new(handle: AppHandle<R>) -> Self {
        Self { handle }
    }
}

fn is_redirect(url: &tauri::Url, redirect: &tauri::Url) -> bool {
    url.origin() == redirect.origin() && url.path().starts_with(redirect.path())
}

type Sender = Arc<StdMutex<Option<oneshot::Sender<ChallengeOutcome>>>>;

fn settle(sender: &Sender, settled: &Arc<AtomicBool>, event: ChallengeOutcome) {
    if settled.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Some(tx) = lock(&sender).take() {
        let _ = tx.send(event);
    }
}

impl<R: Runtime> ChallengeSolver for TauriChallengeSolver<R> {
    fn solve(&self, request: ChallengeRequest) -> PortFuture<'static, ChallengeOutcome> {
        let handle = self.handle.clone();
        Box::pin(async move {
            let Ok(redirect) = tauri::Url::parse(&request.redirect_uri) else {
                return ChallengeOutcome::Cancelled;
            };
            let Ok(challenge) = tauri::Url::parse(&request.url) else {
                return ChallengeOutcome::Cancelled;
            };
            // State is fresh random hex, safe as a window label (and it keeps
            // concurrent challenges for one attempt addressable).
            let label = format!("captcha-{}", request.state);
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
                WebviewWindowBuilder::new(&handle, &label, WebviewUrl::External(challenge))
                    .title("安全验证")
                    .inner_size(480.0, 640.0)
                    .center()
                    .resizable(true)
                    .incognito(true)
                    .on_navigation(move |url| {
                        if is_redirect(url, &redirect_nav) {
                            settle(
                                &nav_sender,
                                &nav_settled,
                                ChallengeOutcome::Completed(url.to_string()),
                            );
                            false
                        } else {
                            true
                        }
                    })
                    .build();
            let Ok(window) = window else {
                return ChallengeOutcome::Cancelled;
            };
            window.on_window_event(move |event| {
                if matches!(
                    event,
                    WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed
                ) {
                    settle(&close_sender, &close_settled, ChallengeOutcome::Cancelled);
                }
            });
            // Guard the build race: a redirect that fired before the handler
            // attached still proves completion.
            if let Ok(current) = window.url()
                && is_redirect(&current, &redirect)
            {
                settle(
                    &sender,
                    &settled,
                    ChallengeOutcome::Completed(current.to_string()),
                );
            }
            let outcome = match rx.await {
                Ok(event) => event,
                Err(_) => ChallengeOutcome::Cancelled,
            };
            if let Some(opened) = handle.get_webview_window(&label) {
                let _ = opened.close();
            }
            outcome
        })
    }
}
