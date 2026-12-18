#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! AUTH-2 slice A provider proofs: LGN-02..LGN-05 and CAP-01 flows against a
//! scripted `HttpPort` (invented values, `example.invalid` hosts, no network).

use std::sync::{
    Arc, Mutex as StdMutex,
    atomic::{AtomicU64, AtomicUsize, Ordering},
};

use mypikpak_core::session::{AuthRemote, PortFuture, PortResult};
use mypikpak_domain::{
    error::DomainError,
    session::{AttemptId, OAuthProvider},
};
use mypikpak_provider_pikpak::{
    auth::{
        CaptchaService, ChallengeOutcome, ChallengeRequest, ChallengeSolver, ClockSec,
        LoginBrowser, LoginBrowserEvent, LoginBrowserRequest, PikPakAuth, RefreshContext, TokenHub,
    },
    http_port::{HttpFuture, HttpPort, HttpRequest, HttpResponse},
    identity::Identity,
};
use serde_json::{Value, json};

const JWT: &str = "eyJhbGciOiJub25lIn0.eyJzdWIiOiJ1c2VyLTEifQ.sig";
const CAP_TOKEN: &str = "cap-tok-1";

fn identity() -> Arc<Identity> {
    Arc::new(Identity {
        client_id: "cid".into(),
        client_version: "1.2.3".into(),
        package_name: "pkg".into(),
        shield_captcha_timestamp: "1700000000".into(),
        user_host: "user.example.invalid".into(),
        drive_host: "api-drive.example.invalid".into(),
        redirect_uri: "https://local.example.invalid/auth".into(),
        login_web_origin: Some("https://web.example.invalid".into()),
        login_web_client_id: Some("web-cid".into()),
        captcha_salts: vec!["salt".into()],
    })
}

fn identity_without_web_origin() -> Arc<Identity> {
    Arc::new(Identity {
        login_web_origin: None,
        ..identity().as_ref().clone()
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
type Responder = Box<dyn Fn(&str, Option<&Value>) -> HttpResponse + Send + Sync>;

struct Scripted {
    calls: StdMutex<Vec<Call>>,
    respond: Responder,
}

impl Scripted {
    fn new(
        respond: impl Fn(&str, Option<&Value>) -> HttpResponse + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            calls: StdMutex::new(Vec::new()),
            respond: Box::new(respond),
        })
    }
    fn urls(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .map(|(_, url, _, _)| url.clone())
            .collect()
    }
    fn calls_where(&self, needle: &str) -> Vec<Call> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, url, _, _)| url.contains(needle))
            .cloned()
            .collect()
    }
    fn count_where(&self, needle: &str) -> usize {
        self.calls_where(needle).len()
    }
    fn body_where(&self, needle: &str) -> Option<Value> {
        // Last match: a flow that loops an endpoint (LGN-02 runs three
        // providers) must observe its own call, not the first one's.
        self.calls_where(needle)
            .last()
            .and_then(|(_, _, _, body)| body.clone())
    }
    fn header_where(&self, needle: &str, name: &str) -> Option<String> {
        self.calls_where(needle)
            .last()
            .and_then(|(_, _, headers, _)| {
                headers
                    .iter()
                    .find(|(key, _)| key.eq_ignore_ascii_case(name))
                    .map(|(_, value)| value.clone())
            })
    }
}

impl HttpPort for Scripted {
    fn request<'a>(&'a self, request: HttpRequest) -> HttpFuture<'a> {
        let url = request.url.clone();
        let body = request.body.clone();
        self.calls.lock().unwrap().push((
            request.method.clone(),
            request.url.clone(),
            request
                .headers
                .iter()
                .map(|(name, value)| (name.clone(), value.expose().to_string()))
                .collect(),
            request.body,
        ));
        let respond = &self.respond;
        Box::pin(async move { Ok(respond(&url, body.as_ref())) })
    }
}

struct FixedClock(AtomicU64);

impl ClockSec for FixedClock {
    fn now_secs(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
struct NeverOpensBrowser;

impl LoginBrowser for NeverOpensBrowser {
    fn open(&self, _request: LoginBrowserRequest) -> PortFuture<'static, LoginBrowserEvent> {
        Box::pin(async { LoginBrowserEvent::Cancelled })
    }
    fn close<'a>(&'a self, _attempt_id: &'a str) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

/// Echo-capable browser for the AUTH-02 chain (LGN-02): replays the `state`
/// parameter the provider embedded, exactly as the real page would.
#[derive(Default)]
struct EchoBrowser;

impl LoginBrowser for EchoBrowser {
    fn open(&self, request: LoginBrowserRequest) -> PortFuture<'static, LoginBrowserEvent> {
        let state = request
            .authorization_url
            .split("state=")
            .nth(1)
            .map(str::to_owned)
            .unwrap_or_default();
        Box::pin(async move {
            LoginBrowserEvent::Callback(format!(
                "{}?state={state}&code=synthetic-auth-code",
                request.redirect_uri
            ))
        })
    }
    fn close<'a>(&'a self, _attempt_id: &'a str) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

struct RecordingSolver {
    completes: bool,
    seen: StdMutex<Vec<(String, String)>>,
}

impl RecordingSolver {
    fn new(completes: bool) -> Arc<Self> {
        Arc::new(Self {
            completes,
            seen: StdMutex::new(Vec::new()),
        })
    }
    fn calls(&self) -> Vec<(String, String)> {
        self.seen.lock().unwrap().clone()
    }
}

impl ChallengeSolver for RecordingSolver {
    fn solve(&self, request: ChallengeRequest) -> PortFuture<'static, ChallengeOutcome> {
        let final_url = self.completes.then(|| {
            format!(
                "{}?state={}&captcha_token=cap-tok-9&expires_in=300",
                request.redirect_uri, request.state
            )
        });
        self.seen
            .lock()
            .unwrap()
            .push((request.url.clone(), request.state.clone()));
        Box::pin(async move {
            match final_url {
                Some(url) => ChallengeOutcome::Completed(url),
                None => ChallengeOutcome::Cancelled,
            }
        })
    }
}

struct Harness {
    auth: PikPakAuth,
    http: Arc<Scripted>,
}

fn harness_with(
    respond: impl Fn(&str, Option<&Value>) -> HttpResponse + Send + Sync + 'static,
    browser: Arc<dyn LoginBrowser>,
    solver: Option<Arc<dyn ChallengeSolver>>,
) -> Harness {
    harness_with_identity(respond, browser, solver, identity())
}

fn harness_with_identity(
    respond: impl Fn(&str, Option<&Value>) -> HttpResponse + Send + Sync + 'static,
    browser: Arc<dyn LoginBrowser>,
    solver: Option<Arc<dyn ChallengeSolver>>,
    ident: Arc<Identity>,
) -> Harness {
    let http = Scripted::new(respond);
    let subject = http.clone() as Arc<dyn HttpPort>;
    let clock = Arc::new(FixedClock(AtomicU64::new(1000)));
    let hub = Arc::new(TokenHub::new(
        RefreshContext {
            http: Arc::clone(&subject),
            identity: Arc::clone(&ident),
            device_id: "device-1".into(),
        },
        None,
        Arc::clone(&clock) as Arc<dyn ClockSec>,
    ));
    let captcha = CaptchaService::new(
        Arc::clone(&subject),
        Arc::clone(&ident),
        "device-1".into(),
        Arc::clone(&clock) as Arc<dyn ClockSec>,
        solver,
    );
    let auth = PikPakAuth::new(
        subject,
        ident,
        "device-1",
        hub,
        clock as Arc<dyn ClockSec>,
        browser,
        Arc::new(captcha),
    );
    Harness { auth, http }
}

type BrowserRequest = (String, Option<String>, OAuthProvider, String);

struct RecordingBrowser {
    requests: StdMutex<Vec<BrowserRequest>>,
}

impl RecordingBrowser {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            requests: StdMutex::new(Vec::new()),
        })
    }
    fn last(&self) -> (String, Option<String>, OAuthProvider, String) {
        self.requests.lock().unwrap().last().cloned().unwrap()
    }
}

impl LoginBrowser for RecordingBrowser {
    fn open(&self, request: LoginBrowserRequest) -> PortFuture<'static, LoginBrowserEvent> {
        let state = request
            .authorization_url
            .split("state=")
            .nth(1)
            .map(str::to_owned)
            .unwrap_or_default();
        let echo = format!(
            "{}/?state={state}&code=synthetic-auth-code",
            request.redirect_uri
        );
        self.requests.lock().unwrap().push((
            request.redirect_uri.clone(),
            request.alt_redirect_uri.clone(),
            request.provider,
            request.attempt_id,
        ));
        Box::pin(async move { LoginBrowserEvent::Callback(echo) })
    }
    fn close<'a>(&'a self, _attempt_id: &'a str) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

fn provider_uri_respond(url: &str, body: Option<&Value>) -> HttpResponse {
    if url.contains("/v1/auth/provider/uri") {
        let state = url.split("state=").nth(1).unwrap_or_default();
        return ok(json!({
            "uri": format!("https://provider.example.invalid/o?client_id=x&state={state}")
        }));
    }
    if url.contains("/v1/auth/provider/token") {
        return ok(json!({"access_token": JWT, "refresh_token": "r1", "expires_in": 3600}));
    }
    if url.ends_with("/v1/user/me") {
        return ok(json!({"sub": "user-1", "name": "Me"}));
    }
    default_respond(url, body)
}

/// The offline happy default: captcha answers with a token, auth endpoints
/// answer with the LIVE-verified shapes.
fn default_respond(url: &str, _body: Option<&Value>) -> HttpResponse {
    if url.ends_with("/v1/shield/captcha/init") {
        return ok(json!({"captcha_token": CAP_TOKEN, "expires_in": 300}));
    }
    if url.ends_with("/v1/auth/signin") {
        return ok(json!({"access_token": JWT, "refresh_token": "r1", "expires_in": 3600}));
    }
    if url.ends_with("/v1/auth/verification") {
        return ok(json!({"verification_id": "vid-1", "is_user": true}));
    }
    if url.ends_with("/v1/auth/verification/verify") {
        return ok(json!({"verification_token": "vtok-1"}));
    }
    if url.ends_with("/v1/auth/device/code") {
        return ok(json!({
            "device_code": "dev-code-1",
            "verification_uri_complete": "https://device.example.invalid/qr?code=x",
            "interval": 2,
            "expires_in": 120,
        }));
    }
    if url.ends_with("/v1/auth/token") {
        return ok(json!({"access_token": JWT, "refresh_token": "r1", "expires_in": 3600}));
    }
    if url.ends_with("/v1/user/me") {
        return ok(json!({"sub": "user-1", "name": "Me"}));
    }
    panic!("unexpected url {url}");
}

fn harness() -> Harness {
    harness_with(default_respond, Arc::new(NeverOpensBrowser), None)
}

#[path = "auth_methods/methods.rs"]
mod methods;

// ---------------------------------------------------------------- LGN-05 (provider shapes)

#[tokio::test]
async fn device_poll_waiting_consent_maps_scanned() {
    let h = harness_with(
        |url, body| {
            if url.ends_with("/v1/auth/token") {
                return status_body(
                    400,
                    json!({"error":"authorization_pending", "details":[{"state":"WAITING_CONSENT"}]}),
                );
            }
            default_respond(url, body)
        },
        Arc::new(NeverOpensBrowser),
        None,
    );
    let id = AttemptId("scanned".into());
    h.auth.begin_device_login(&id).await.unwrap();
    assert_eq!(
        h.auth.poll_device_login(&id).await.unwrap_discriminant(),
        PollTag::Scanned
    );
}

#[tokio::test]
async fn device_code_missing_field_is_launch_failed() {
    for body in [
        json!({"verification_uri_complete":"x", "expires_in":120}),
        json!({"device_code":"x", "expires_in":120}),
        json!({"device_code":"x", "verification_uri_complete":"x"}),
    ] {
        let h = harness_with(
            move |url, request| {
                if url.ends_with("/v1/auth/device/code") {
                    return status_body(200, body.clone());
                }
                default_respond(url, request)
            },
            Arc::new(NeverOpensBrowser),
            None,
        );
        assert_eq!(
            h.auth
                .begin_device_login(&AttemptId("missing".into()))
                .await
                .err(),
            Some(DomainError::LaunchFailed)
        );
    }
}

#[tokio::test]
async fn device_code_4xx_is_launch_failed_not_denied() {
    let h = harness_with(
        |url, body| {
            if url.ends_with("/v1/auth/device/code") {
                return status_body(400, json!({"error":"invalid_request"}));
            }
            default_respond(url, body)
        },
        Arc::new(NeverOpensBrowser),
        None,
    );
    assert_eq!(
        h.auth
            .begin_device_login(&AttemptId("bad".into()))
            .await
            .err(),
        Some(DomainError::LaunchFailed)
    );
}

#[tokio::test]
async fn device_poll_uses_official_grant_and_error_mapping() {
    let h = harness();
    let attempt = AttemptId("dev-1".into());
    let ticket = h.auth.begin_device_login(&attempt).await.unwrap();
    assert_eq!(ticket.url, "https://device.example.invalid/qr?code=x");
    assert_eq!(ticket.interval_secs, 2);
    assert_eq!(ticket.expires_in_secs, 120);
    let code_body = h.http.body_where("/v1/auth/device/code").unwrap();
    assert_eq!(code_body["client_id"], "cid");
    assert_eq!(code_body["scope"], "user");

    let pending = harness_with(
        |url, body| {
            if url.ends_with("/v1/auth/token") {
                return status_body(400, json!({"error": "authorization_pending"}));
            }
            default_respond(url, body)
        },
        Arc::new(NeverOpensBrowser),
        None,
    );
    let attempt2 = AttemptId("dev-2".into());
    pending.auth.begin_device_login(&attempt2).await.unwrap();
    assert_eq!(
        pending
            .auth
            .poll_device_login(&attempt2)
            .await
            .unwrap_discriminant(),
        PollTag::Pending
    );
    let poll_body = pending.http.body_where("/v1/auth/token").unwrap();
    assert_eq!(
        poll_body["grant_type"],
        "urn:ietf:params:oauth:grant-type:device_code"
    );
    assert_eq!(poll_body["device_code"], "dev-code-1");
    assert_eq!(poll_body["client_id"], "cid");

    for (error, outcome) in [
        ("slow_down", Ok(PollTag::SlowDown)),
        ("expired_token", Err(DomainError::AuthExpired)),
        ("access_denied", Err(DomainError::AuthDenied)),
        ("invalid_grant", Err(DomainError::AuthDenied)),
    ] {
        let h = harness_with(
            move |url, body| {
                if url.ends_with("/v1/auth/token") {
                    return status_body(400, json!({"error": error}));
                }
                default_respond(url, body)
            },
            Arc::new(NeverOpensBrowser),
            None,
        );
        let attempt = AttemptId(format!("dev-{error}"));
        h.auth.begin_device_login(&attempt).await.unwrap();
        match outcome {
            Ok(tag) => assert_eq!(
                h.auth
                    .poll_device_login(&attempt)
                    .await
                    .unwrap_discriminant(),
                tag
            ),
            Err(domain) => assert_eq!(h.auth.poll_device_login(&attempt).await.err(), Some(domain)),
        }
    }

    // A poll without a live device attempt is dead, not networked.
    assert_eq!(
        h.auth
            .poll_device_login(&AttemptId("missing".into()))
            .await
            .err(),
        Some(DomainError::Cancelled)
    );
    assert_eq!(h.http.count_where("/v1/auth/token"), 0);
}

#[derive(PartialEq, Debug)]
enum PollTag {
    Pending,
    Scanned,
    SlowDown,
    Authenticated,
}

trait PollTagExt {
    fn unwrap_discriminant(self) -> PollTag;
}

impl PollTagExt for Result<mypikpak_core::session::DeviceLoginPoll, DomainError> {
    fn unwrap_discriminant(self) -> PollTag {
        match self.unwrap() {
            mypikpak_core::session::DeviceLoginPoll::Pending => PollTag::Pending,
            mypikpak_core::session::DeviceLoginPoll::Scanned => PollTag::Scanned,
            mypikpak_core::session::DeviceLoginPoll::SlowDown => PollTag::SlowDown,
            mypikpak_core::session::DeviceLoginPoll::Authenticated(_) => PollTag::Authenticated,
        }
    }
}

#[path = "auth_methods/captcha.rs"]
mod captcha;
