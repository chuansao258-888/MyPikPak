#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

use mypikpak_core::session::{AuthRemote, PortFuture, PortResult};
use mypikpak_domain::{error::DomainError, session::AttemptId};
use mypikpak_provider_pikpak::{
    auth::{
        CaptchaService, ClockSec, LoginBrowser, LoginBrowserEvent, LoginBrowserRequest, PikPakAuth,
        RefreshContext, TokenHub, parse_callback,
    },
    http_port::{HttpFuture, HttpPort, HttpRequest, HttpResponse},
    identity::Identity,
};
use serde_json::{Value, json};
use std::sync::Mutex as StdMutex;
use tokio::sync::Mutex;

const JWT: &str = "eyJhbGciOiJub25lIn0.eyJzdWIiOiJ1c2VyLTEifQ.sig";

fn identity() -> Arc<Identity> {
    Arc::new(Identity {
        client_id: "cid".into(),
        client_version: "1.2.3".into(),
        package_name: "pkg".into(),
        shield_captcha_timestamp: "1700000000".into(),
        user_host: "user.example.invalid".into(),
        drive_host: "api-drive.example.invalid".into(),
        redirect_uri: "https://local.example.invalid/auth".into(),
        login_web_origin: None,
        login_web_client_id: None,
        captcha_salts: vec!["salt".into()],
    })
}

fn ok(body: Value) -> HttpResponse {
    HttpResponse {
        status: 200,
        body,
        content_type: "application/json".into(),
    }
}

fn status_body(status: u16, body: Value) -> HttpResponse {
    HttpResponse {
        status,
        body,
        content_type: "application/json".into(),
    }
}

type Call = (String, String, Vec<(String, String)>, Option<Value>);

struct Scripted {
    calls: Mutex<Vec<Call>>,
    respond: Box<dyn Fn(&str) -> HttpResponse + Send + Sync>,
}

impl Scripted {
    fn new(respond: impl Fn(&str) -> HttpResponse + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            calls: Mutex::new(Vec::new()),
            respond: Box::new(respond),
        })
    }
    async fn urls(&self) -> Vec<String> {
        self.calls
            .lock()
            .await
            .iter()
            .map(|(_, url, _, _)| url.clone())
            .collect()
    }
    async fn body_where(&self, needle: &str) -> Option<Value> {
        self.calls
            .lock()
            .await
            .iter()
            .find(|(_, url, _, _)| url.contains(needle))
            .and_then(|(_, _, _, body)| body.clone())
    }
    async fn header_where(&self, needle: &str, name: &str) -> Option<String> {
        self.calls
            .lock()
            .await
            .iter()
            .find(|(_, url, _, _)| url.contains(needle))
            .and_then(|(_, _, headers, _)| {
                headers
                    .iter()
                    .find(|(key, _)| key.eq_ignore_ascii_case(name))
                    .map(|(_, value)| value.clone())
            })
    }
    async fn count_where(&self, needle: &str) -> usize {
        self.urls()
            .await
            .iter()
            .filter(|u| u.contains(needle))
            .count()
    }
}

impl HttpPort for Scripted {
    fn request<'a>(&'a self, request: HttpRequest) -> HttpFuture<'a> {
        Box::pin(async move {
            let url = request.url.clone();
            self.calls.lock().await.push((
                request.method,
                request.url,
                request
                    .headers
                    .iter()
                    .map(|(name, value)| (name.clone(), value.expose().to_string()))
                    .collect(),
                request.body,
            ));
            Ok((self.respond)(&url))
        })
    }
}

struct FixedClock(AtomicU64);

impl ClockSec for FixedClock {
    fn now_secs(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
struct FakeBrowser {
    cancelled: AtomicBool,
    requests: StdMutex<Vec<LoginBrowserRequest>>,
    closes: StdMutex<Vec<String>>,
}

impl LoginBrowser for FakeBrowser {
    fn open(&self, request: LoginBrowserRequest) -> PortFuture<'static, LoginBrowserEvent> {
        // Echo the exact `state` the provider sent, as the browser would.
        let state = request
            .authorization_url
            .split("state=")
            .nth(1)
            .map(str::to_owned)
            .unwrap_or_default();
        let echo = format!(
            "{}?state={state}&code=synthetic-auth-code",
            request.redirect_uri
        );
        self.requests.lock().unwrap().push(request);
        let cancelled = self.cancelled.load(Ordering::SeqCst);
        Box::pin(async move {
            if cancelled {
                LoginBrowserEvent::Cancelled
            } else {
                LoginBrowserEvent::Callback(echo)
            }
        })
    }
    fn close<'a>(&'a self, attempt_id: &'a str) -> PortResult<'a, ()> {
        self.closes.lock().unwrap().push(attempt_id.to_string());
        Box::pin(async { Ok(()) })
    }
}

struct Harness {
    auth: PikPakAuth,
    http: Arc<Scripted>,
    browser: Arc<FakeBrowser>,
    hub: Arc<TokenHub>,
}

fn harness(respond: impl Fn(&str) -> HttpResponse + Send + Sync + 'static) -> Harness {
    let http = Scripted::new(respond);
    let subject = http.clone() as Arc<dyn HttpPort>;
    let clock = Arc::new(FixedClock(AtomicU64::new(1000)));
    let hub = Arc::new(TokenHub::new(
        RefreshContext {
            http: subject.clone(),
            identity: identity(),
            device_id: "device-1".into(),
        },
        None,
        clock.clone() as Arc<dyn ClockSec>,
    ));
    let browser = Arc::new(FakeBrowser::default());
    let captcha = CaptchaService::new(
        subject.clone(),
        identity(),
        "device-1".into(),
        clock.clone() as Arc<dyn ClockSec>,
        None,
    );
    let auth = PikPakAuth::new(
        subject,
        identity(),
        "device-1",
        hub.clone(),
        clock as Arc<dyn ClockSec>,
        browser.clone() as Arc<dyn LoginBrowser>,
        Arc::new(captcha),
    );
    Harness {
        auth,
        http,
        browser,
        hub,
    }
}

fn success(url: &str) -> HttpResponse {
    if url.contains("/v1/auth/provider/uri") {
        // The real server embeds the request's state payload into the returned
        // Google uri; the browser later echoes it back at the redirect.
        let state = url.split("state=").nth(1).unwrap_or_default();
        ok(
            json!({"uri": format!("https://accounts.google.com/o/oauth2/v2/auth?client_id=x&response_type=code&scope=profile&state={state}")}),
        )
    } else if url.contains("/v1/auth/provider/token") {
        ok(json!({"access_token": JWT, "refresh_token": "r1", "expires_in": 3600}))
    } else if url.contains("/v1/user/me") {
        ok(json!({"sub": "user-1", "name": "Me"}))
    } else if url.contains("/v1/auth/revoke") {
        ok(json!({}))
    } else {
        panic!("unexpected url {url}")
    }
}

#[tokio::test]
async fn google_login_direct_tokens_variant() {
    let h = harness(success);
    let attempt = AttemptId("a-1".into());
    let ticket = h.auth.begin_login(&attempt).await.unwrap();
    assert_eq!(h.http.count_where("/v1/auth/provider/uri").await, 1);
    ticket.browser_return.await;
    assert_eq!(h.browser.requests.lock().unwrap().len(), 1);
    let record = h.auth.verify_login(&attempt).await.unwrap();
    assert_eq!(record.account_scope, "user-1");
    assert_eq!(record.account_label, "Me");
    assert_eq!(record.access_token, JWT);
    assert_eq!(record.refresh_token, "r1");
    assert_eq!(h.hub.current_access().await.unwrap(), JWT);
    let exchange = h.http.body_where("/v1/auth/provider/token").await.unwrap();
    assert_eq!(exchange["provider_code"], "synthetic-auth-code");
    assert_eq!(exchange["provider_id"], "google.com");
    assert_eq!(exchange["client_id"], "cid");
    assert_eq!(
        h.http
            .header_where("/v1/auth/provider/token", "x-device-id")
            .await
            .as_deref(),
        Some("device-1")
    );
}

#[tokio::test]
async fn google_login_provider_token_exchange_variant() {
    let h = harness(|url| {
        if url.contains("/v1/auth/provider/token") {
            return ok(json!({"provider_token": "pt-1"}));
        }
        if url.contains("/v1/auth/signin/with/provider") {
            return ok(json!({"access_token": JWT, "refresh_token": "r1", "expires_in": 3600}));
        }
        success(url)
    });
    let attempt = AttemptId("a-2".into());
    let ticket = h.auth.begin_login(&attempt).await.unwrap();
    ticket.browser_return.await;
    let record = h.auth.verify_login(&attempt).await.unwrap();
    assert_eq!(record.access_token, JWT);
    let signin = h
        .http
        .body_where("/v1/auth/signin/with/provider")
        .await
        .unwrap();
    assert_eq!(signin["provider_token"], "pt-1");
    assert_eq!(signin["client_id"], "cid");
}

#[tokio::test]
async fn browser_cancel_denies_and_sends_no_exchange() {
    let h = harness(success);
    h.browser.cancelled.store(true, Ordering::SeqCst);
    let attempt = AttemptId("a-3".into());
    let ticket = h.auth.begin_login(&attempt).await.unwrap();
    ticket.browser_return.await;
    assert_eq!(
        h.auth.verify_login(&attempt).await.err(),
        Some(DomainError::AuthDenied)
    );
    assert_eq!(h.http.count_where("/v1/auth/provider/token").await, 0);
}

#[tokio::test]
async fn verify_without_begin_is_cancelled() {
    let h = harness(success);
    assert_eq!(
        h.auth
            .verify_login(&AttemptId("missing".into()))
            .await
            .err(),
        Some(DomainError::Cancelled)
    );
}

#[tokio::test]
async fn launch_failure_never_opens_the_browser() {
    let h = harness(|url| {
        if url.contains("/v1/auth/provider/uri") {
            return status_body(500, json!({"error": "boom"}));
        }
        success(url)
    });
    let result = h.auth.begin_login(&AttemptId("a-5".into())).await;
    assert_eq!(result.err(), Some(DomainError::LaunchFailed));
    assert!(h.browser.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn provider_token_rejection_denies_login() {
    let h = harness(|url| {
        if url.contains("/v1/auth/provider/token") {
            return status_body(400, json!({"error": "invalid_grant"}));
        }
        success(url)
    });
    let attempt = AttemptId("a-6".into());
    let ticket = h.auth.begin_login(&attempt).await.unwrap();
    ticket.browser_return.await;
    assert_eq!(
        h.auth.verify_login(&attempt).await.err(),
        Some(DomainError::AuthDenied)
    );
}

#[tokio::test]
async fn cancel_login_closes_browser_and_voids_attempt() {
    let h = harness(success);
    let attempt = AttemptId("a-7".into());
    let _ticket = h.auth.begin_login(&attempt).await.unwrap();
    h.auth.cancel_login(&attempt).await.unwrap();
    assert_eq!(
        h.browser.closes.lock().unwrap().as_slice(),
        ["a-7".to_string()]
    );
    assert_eq!(
        h.auth.verify_login(&attempt).await.err(),
        Some(DomainError::Cancelled)
    );
}

#[tokio::test]
async fn refresh_and_revoke_ports_use_the_live_shapes() {
    let h = harness(|url| {
        if url.contains("/v1/auth/token") {
            return ok(json!({"access_token": JWT, "expires_in": 3600}));
        }
        success(url)
    });
    let record = h
        .auth
        .refresh_tokens(&"user-1".into(), "stored-refresh")
        .await
        .unwrap();
    assert_eq!(record.account_scope, "user-1");
    // kept the previous refresh when the server omits a new one
    assert_eq!(record.refresh_token, "stored-refresh");
    let body = h.http.body_where("/v1/auth/token").await.unwrap();
    assert_eq!(body["grant_type"], "refresh_token");
    assert_eq!(body["refresh_token"], "stored-refresh");

    h.auth
        .revoke_tokens(&"user-1".into(), "access-xyz")
        .await
        .unwrap();
    let revoke = h.http.body_where("/v1/auth/revoke").await.unwrap();
    assert_eq!(revoke["token"], "access-xyz");
    assert_eq!(
        h.http
            .header_where("/v1/auth/revoke", "authorization")
            .await
            .as_deref(),
        Some("Bearer access-xyz")
    );
}

#[test]
fn callback_rejects_mismatched_state_redirect_and_provider_error() {
    let redirect = "https://local.example.invalid/auth";
    assert!(matches!(
        parse_callback(
            &format!("{redirect}?state=wrong&code=code"),
            redirect,
            "expected"
        ),
        Err(DomainError::AuthDenied)
    ));
    assert!(matches!(
        parse_callback(
            "https://other.example.invalid/auth?state=expected&code=code",
            redirect,
            "expected"
        ),
        Err(DomainError::AuthDenied)
    ));
    assert!(matches!(
        parse_callback(
            &format!("{redirect}?state=expected&error=access_denied"),
            redirect,
            "expected"
        ),
        Err(DomainError::AuthDenied)
    ));
}

#[tokio::test]
async fn refresh_tokens_maps_expired_and_network_failures() {
    for (status, expected) in [
        (400, DomainError::AuthExpired),
        (500, DomainError::NetworkFailed),
    ] {
        let h = harness(move |url| {
            if url.contains("/v1/auth/token") {
                return status_body(status, json!({"error":"refresh_failed"}));
            }
            success(url)
        });
        assert!(matches!(
            h.auth.refresh_tokens(&"user-1".into(), "stored-refresh").await,
            Err(error) if error == expected
        ));
    }
}

#[tokio::test]
async fn revoke_treats_dead_tokens_and_4xx_as_success() {
    let h = harness(|_| status_body(401, json!({"error": "unauthenticated"})));
    assert!(h.auth.revoke_tokens(&"u".into(), "dead").await.is_ok());
}

#[tokio::test]
async fn revoke_and_clear_removes_hub_state() {
    let h = harness(success);
    let attempt = AttemptId("a-8".into());
    let ticket = h.auth.begin_login(&attempt).await.unwrap();
    ticket.browser_return.await;
    h.auth.verify_login(&attempt).await.unwrap();
    h.auth.revoke_and_clear().await;
    assert!(h.hub.snapshot().await.is_none());
    assert_eq!(h.http.count_where("/v1/auth/revoke").await, 1);
}

#[test]
fn debug_output_holds_no_secrets() {
    // PikPakAuth Debug must never render tokens.
    let h = harness(success);
    let text = format!("{:?}", h.auth);
    assert_eq!(text, "PikPakAuth([REDACTED])");
}
