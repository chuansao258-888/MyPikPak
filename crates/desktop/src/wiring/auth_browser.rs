use std::sync::{
    Arc, Mutex as StdMutex,
    atomic::{AtomicBool, Ordering},
};

use mypikpak_core::session::{PortFuture, PortResult};
use mypikpak_domain::session::OAuthProvider;
use mypikpak_provider_pikpak::auth::{LoginBrowser, LoginBrowserEvent, LoginBrowserRequest};
use tauri::{AppHandle, Manager, Runtime, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tokio::sync::oneshot;

/// Embedded provider authorization window (AUTH-02, R11): both redirect forms
/// (the native redirect and the official login web origin) are intercepted —
/// the final URL is captured and the page load cancelled.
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

fn matches_redirect(url: &tauri::Url, primary: &tauri::Url, alt: Option<&tauri::Url>) -> bool {
    let has_payload = url
        .query_pairs()
        .any(|(key, _)| matches!(key.as_ref(), "code" | "id_token" | "access_token" | "error"))
        || url.fragment().is_some_and(|fragment| {
            fragment.split('&').any(|pair| {
                matches!(
                    pair.split('=').next(),
                    Some("code" | "id_token" | "access_token" | "error")
                )
            })
        });
    has_payload && (is_redirect(url, primary) || alt.is_some_and(|alt| is_redirect(url, alt)))
}

fn window_title(provider: OAuthProvider) -> &'static str {
    match provider {
        OAuthProvider::Google => "使用 Google 登录",
        OAuthProvider::Facebook => "使用 Facebook 登录",
        OAuthProvider::Apple => "使用 Apple 登录",
    }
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
            let alt_redirect = request
                .alt_redirect_uri
                .as_deref()
                .and_then(|uri| tauri::Url::parse(uri).ok());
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
            let alt_nav = alt_redirect.clone();
            let close_sender = Arc::clone(&sender);
            let close_settled = Arc::clone(&settled);

            let window =
                WebviewWindowBuilder::new(&handle, &label, WebviewUrl::External(authorization))
                    .title(window_title(request.provider))
                    .inner_size(480.0, 640.0)
                    .center()
                    .resizable(true)
                    // SES-R1: InPrivate, so the PikPak web sign-in never
                    // outlives one attempt; after logout the next login asks
                    // for credentials again instead of auto-approving.
                    .incognito(true)
                    .on_navigation(move |url| {
                        if matches_redirect(url, &redirect_nav, alt_nav.as_ref()) {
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
                && matches_redirect(&current, &redirect, alt_redirect.as_ref())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_window_title_matches_provider() {
        assert_eq!(window_title(OAuthProvider::Google), "使用 Google 登录");
        assert_eq!(window_title(OAuthProvider::Facebook), "使用 Facebook 登录");
        assert_eq!(window_title(OAuthProvider::Apple), "使用 Apple 登录");
    }

    #[test]
    fn auth_window_intercepts_both_redirect_forms() {
        let native = tauri::Url::parse("https://local.example.invalid/auth").unwrap();
        let web = tauri::Url::parse("https://web.example.invalid").unwrap();
        let other = tauri::Url::parse("https://evil.example.invalid/auth").unwrap();
        let at_web = tauri::Url::parse("https://web.example.invalid/?state=s&code=c").unwrap();
        let at_native =
            tauri::Url::parse("https://local.example.invalid/auth?state=s&code=c").unwrap();
        let initial = tauri::Url::parse("https://web.example.invalid/").unwrap();
        let tokens =
            tauri::Url::parse("https://local.example.invalid/auth#access_token=a&refresh_token=r")
                .unwrap();
        assert!(!matches_redirect(&initial, &web, Some(&native)));
        assert!(matches_redirect(&tokens, &web, Some(&native)));
        assert!(matches_redirect(&at_web, &web, Some(&native)));
        assert!(matches_redirect(&at_native, &web, Some(&native)));
        // Without the alt form the native navigation is not intercepted.
        assert!(!matches_redirect(&at_native, &web, None));
        assert!(!matches_redirect(&at_web, &native, None));
        assert!(!matches_redirect(&other, &web, Some(&native)));
    }
}
