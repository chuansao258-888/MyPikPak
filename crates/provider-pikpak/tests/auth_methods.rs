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

// ---------------------------------------------------------------- LGN-02

#[tokio::test]
async fn lgn02_provider_uri_uses_provider_id() {
    let h = harness_with(provider_uri_respond, Arc::new(EchoBrowser), None);
    for (provider, provider_id) in [
        (OAuthProvider::Google, "google.com"),
        (OAuthProvider::Facebook, "facebook.v2.com"),
        (OAuthProvider::Apple, "apple.com"),
    ] {
        let attempt = AttemptId(format!("lgn02-{}", provider_id));
        let ticket = h
            .auth
            .begin_provider_login(&attempt, provider)
            .await
            .unwrap();
        let uri_call = h.http.calls_where("/v1/auth/provider/uri").pop().unwrap();
        assert!(
            uri_call.1.contains(&format!("provider_id={}", provider_id)),
            "uri request must carry {provider_id}: {}",
            uri_call.1
        );
        ticket.browser_return.await;
        let record = h.auth.verify_login(&attempt).await.unwrap();
        assert_eq!(record.account_scope, "user-1");
        let exchange = h.http.body_where("/v1/auth/provider/token").unwrap();
        assert_eq!(exchange["provider_id"], provider_id);
        assert_eq!(exchange["provider_code"], "synthetic-auth-code");
    }
}

#[tokio::test]
async fn lgn02_apple_facebook_use_web_origin_redirect() {
    let browser = RecordingBrowser::new();
    let h = harness_with(
        provider_uri_respond,
        browser.clone() as Arc<dyn LoginBrowser>,
        None,
    );
    for provider in [OAuthProvider::Facebook, OAuthProvider::Apple] {
        let attempt = AttemptId(format!("lgn02-web-{}", provider.provider_id()));
        let ticket = h
            .auth
            .begin_provider_login(&attempt, provider)
            .await
            .unwrap();
        let uri_call = h.http.calls_where("/v1/auth/provider/uri").pop().unwrap();
        assert!(
            uri_call
                .1
                .contains("redirect_uri=https%3A%2F%2Fweb.example.invalid"),
            "uri request must carry the web origin: {}",
            uri_call.1
        );
        ticket.browser_return.await;
        let (primary, alt, browser_provider, _) = browser.last();
        assert_eq!(primary, "https://web.example.invalid");
        assert_eq!(alt.as_deref(), Some("https://local.example.invalid/auth"));
        assert_eq!(browser_provider, provider);
        let record = h.auth.verify_login(&attempt).await.unwrap();
        assert_eq!(record.account_scope, "user-1");
        let exchange = h.http.body_where("/v1/auth/provider/token").unwrap();
        assert_eq!(
            exchange["provider_redirect_uri"],
            "https://web.example.invalid"
        );
    }
}

#[tokio::test]
async fn lgn02_google_keeps_native_redirect() {
    let browser = RecordingBrowser::new();
    let h = harness_with(
        provider_uri_respond,
        browser.clone() as Arc<dyn LoginBrowser>,
        None,
    );
    let attempt = AttemptId("lgn02-native".into());
    let ticket = h
        .auth
        .begin_provider_login(&attempt, OAuthProvider::Google)
        .await
        .unwrap();
    let uri_call = h.http.calls_where("/v1/auth/provider/uri").pop().unwrap();
    assert!(
        uri_call
            .1
            .contains("redirect_uri=https%3A%2F%2Flocal.example.invalid%2Fauth"),
        "Google must keep the live-verified native redirect: {}",
        uri_call.1
    );
    ticket.browser_return.await;
    let (primary, alt, provider, _) = browser.last();
    assert_eq!(primary, "https://local.example.invalid/auth");
    assert_eq!(alt.as_deref(), Some("https://web.example.invalid"));
    assert_eq!(provider, OAuthProvider::Google);
    h.auth.verify_login(&attempt).await.unwrap();
    let exchange = h.http.body_where("/v1/auth/provider/token").unwrap();
    assert_eq!(
        exchange["provider_redirect_uri"],
        "https://local.example.invalid/auth"
    );
}

#[tokio::test]
async fn lgn02_missing_web_origin_fails_clearly() {
    for provider in [OAuthProvider::Facebook, OAuthProvider::Apple] {
        let browser = RecordingBrowser::new();
        let h = harness_with_identity(
            provider_uri_respond,
            browser.clone() as Arc<dyn LoginBrowser>,
            None,
            identity_without_web_origin(),
        );
        let attempt = AttemptId(format!("lgn02-absent-{}", provider.provider_id()));
        let error = h
            .auth
            .begin_provider_login(&attempt, provider)
            .await
            .err()
            .expect("must fail without the web origin");
        assert_eq!(error, DomainError::IdentityUnavailable);
        assert!(
            h.http.urls().is_empty(),
            "no request may be sent: {:?}",
            h.http.urls()
        );
        assert!(browser.requests.lock().unwrap().is_empty());
    }
}

// ---------------------------------------------------------------- LGN-03

#[tokio::test]
async fn lgn03_signin_body_and_meta_by_username_shape() {
    for (username, meta_key) in [
        ("+1005550100", "phone_number"),
        ("someone@example.invalid", "email"),
        ("someone-else", "username"),
    ] {
        let h = harness();
        let record = h
            .auth
            .sign_in_password(username, "pw-sentinel")
            .await
            .unwrap();
        assert_eq!(record.account_scope, "user-1");
        assert_eq!(record.access_token, JWT);

        let init = h.http.body_where("/v1/shield/captcha/init").unwrap();
        assert_eq!(init["action"], "POST:/v1/auth/signin");
        assert_eq!(init["client_id"], "cid");
        assert!(init["meta"]["captcha_sign"].is_string());
        assert_eq!(
            init["meta"][meta_key], username,
            "{username} must classify as {meta_key}"
        );
        for other in ["phone_number", "email", "username"] {
            if other != meta_key {
                assert!(
                    init["meta"].get(other).is_none(),
                    "only the classified key may appear, saw {other}"
                );
            }
        }

        let (method, _, headers, signin) = h
            .http
            .calls_where("/v1/auth/signin")
            .into_iter()
            .next()
            .expect("signin was posted");
        assert_eq!(method, "POST");
        assert_eq!(signin.as_ref().unwrap()["client_id"], "cid");
        assert_eq!(signin.as_ref().unwrap()["username"], username);
        assert_eq!(signin.as_ref().unwrap()["password"], "pw-sentinel");
        assert_eq!(
            headers
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case("x-captcha-token"))
                .map(|(_, value)| value.as_str()),
            Some(CAP_TOKEN),
            "solved captcha rides the x-captcha-token header"
        );
        assert_eq!(h.http.count_where("/v1/auth/signin"), 1);
        assert_eq!(h.http.count_where("/v1/shield/captcha/init"), 1);
    }
}

#[tokio::test]
async fn lgn03_invalid_credentials_maps_auth_denied() {
    let h = harness_with(
        |url, body| {
            if url.ends_with("/v1/auth/signin") {
                return status_body(
                    401,
                    json!({"error": "invalid_grant", "error_description": "invalid username or password"}),
                );
            }
            default_respond(url, body)
        },
        Arc::new(NeverOpensBrowser),
        None,
    );
    assert_eq!(
        h.auth.sign_in_password("someone-else", "wrong").await.err(),
        Some(DomainError::AuthDenied)
    );

    // LGN-03 keeps the other displayable classes distinguishable too.
    for (status, expected) in [
        (429u16, DomainError::RateLimited),
        (503u16, DomainError::NetworkFailed),
    ] {
        let h = harness_with(
            move |url, body| {
                if url.ends_with("/v1/auth/signin") {
                    return status_body(status, json!({"error": "rate_limited"}));
                }
                default_respond(url, body)
            },
            Arc::new(NeverOpensBrowser),
            None,
        );
        assert_eq!(
            h.auth.sign_in_password("someone-else", "wrong").await.err(),
            Some(expected)
        );
    }
}

// ---------------------------------------------------------------- LGN-04

#[tokio::test]
async fn lgn04_code_flow_verify_then_signin() {
    let h = harness();
    let attempt = AttemptId("lgn04-a".into());
    h.auth
        .send_phone_code(&attempt, "+1005550100")
        .await
        .unwrap();

    let verification = h
        .http
        .calls_where("/v1/auth/verification")
        .into_iter()
        .find(|(_, url, _, _)| url.ends_with("/v1/auth/verification"))
        .expect("verification request");
    let verification_body = verification.3.clone().unwrap();
    assert_eq!(verification_body["client_id"], "cid");
    assert_eq!(verification_body["phone_number"], "+1005550100");
    assert_eq!(verification_body["target"], "ANY");
    assert_eq!(verification_body["usage"], "SIGN_IN");
    assert!(verification_body.get("locale").is_some());
    assert_eq!(
        verification
            .2
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case("x-captcha-token"))
            .map(|(_, value)| value.as_str()),
        Some(CAP_TOKEN)
    );
    let init = h.http.body_where("/v1/shield/captcha/init").unwrap();
    assert_eq!(init["meta"]["phone_number"], "+1005550100");

    let record = h.auth.sign_in_phone_code(&attempt, "123456").await.unwrap();
    assert_eq!(record.account_scope, "user-1");

    let verify = h.http.body_where("/v1/auth/verification/verify").unwrap();
    assert_eq!(verify["client_id"], "cid");
    assert_eq!(verify["verification_id"], "vid-1");
    assert_eq!(verify["verification_code"], "123456");
    let signin = h.http.body_where("/v1/auth/signin").unwrap();
    assert_eq!(signin["username"], "+1005550100");
    assert_eq!(signin["verification_code"], "123456");
    assert_eq!(signin["verification_token"], "vtok-1");
    assert!(signin.get("password").is_none());

    let urls = h.http.urls();
    assert!(
        urls.iter().all(|url| !url.contains("/v1/auth/signup")),
        "login must never sign up: {urls:?}"
    );
}

#[tokio::test]
async fn lgn04_unregistered_phone_never_signs_up() {
    let h = harness_with(
        |url, body| {
            if url.ends_with("/v1/auth/verification") {
                return ok(json!({"verification_id": "vid-1", "is_user": false}));
            }
            default_respond(url, body)
        },
        Arc::new(NeverOpensBrowser),
        None,
    );
    let attempt = AttemptId("lgn04-new".into());
    h.auth
        .send_phone_code(&attempt, "+1005550100")
        .await
        .unwrap();
    assert_eq!(
        h.auth.sign_in_phone_code(&attempt, "123456").await.err(),
        Some(DomainError::PhoneNotRegistered)
    );
    let urls = h.http.urls();
    assert!(
        urls.iter().all(|url| !url.contains("/v1/auth/signup")),
        "ruling R2 forbids signup: {urls:?}"
    );
    // The flow stops before verify: no code is spent on a stranger's number.
    assert_eq!(urls.iter().filter(|u| u.ends_with("/verify")).count(), 0);
}

// ---------------------------------------------------------------- LGN-04 / R8

#[tokio::test]
async fn lgn04_wrong_code_reuses_verification_id() {
    // Ruling R8: a failed verify keeps the phone attempt; the retry posts the
    // SAME verification_id (official keeps phoneVerificationResponseData and
    // only shows the error text).
    let verify_calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&verify_calls);
    let h = harness_with(
        move |url, body| {
            if url.ends_with("/v1/auth/verification/verify") {
                let call = counter.fetch_add(1, Ordering::SeqCst);
                if call == 0 {
                    return status_body(
                        400,
                        json!({"error": "invalid_grant", "error_description": "invalid verification code"}),
                    );
                }
                return ok(json!({"verification_token": format!("vtok-{}", call + 1)}));
            }
            default_respond(url, body)
        },
        Arc::new(NeverOpensBrowser),
        None,
    );
    let attempt = AttemptId("lgn04-retry".into());
    h.auth
        .send_phone_code(&attempt, "+1005550100")
        .await
        .unwrap();
    assert_eq!(
        h.auth.sign_in_phone_code(&attempt, "000000").await.err(),
        Some(DomainError::AuthDenied)
    );
    let record = h.auth.sign_in_phone_code(&attempt, "123456").await.unwrap();
    assert_eq!(record.account_scope, "user-1");

    let verifies = h.http.calls_where("/v1/auth/verification/verify");
    assert_eq!(verifies.len(), 2);
    let ids: Vec<Value> = verifies
        .iter()
        .map(|call| call.3.as_ref().unwrap()["verification_id"].clone())
        .collect();
    assert_eq!(ids[0], json!("vid-1"));
    assert_eq!(
        ids[1],
        json!("vid-1"),
        "retry must reuse the verification_id"
    );
    // The code itself differs per attempt; a third submit would be refused.
    let codes: Vec<Value> = verifies
        .iter()
        .map(|call| call.3.as_ref().unwrap()["verification_code"].clone())
        .collect();
    assert_eq!(codes, vec![json!("000000"), json!("123456")]);
    assert_eq!(
        h.http
            .urls()
            .iter()
            .filter(|url| url.ends_with("/v1/auth/verification"))
            .count(),
        1,
        "verification is requested once, not per retry"
    );
    // Success consumes the attempt; a further submit is dead, not re-verified.
    assert_eq!(
        h.auth.sign_in_phone_code(&attempt, "123456").await.err(),
        Some(DomainError::Cancelled)
    );
    assert_eq!(verifies.len(), 2);
    assert!(
        h.http
            .urls()
            .iter()
            .all(|url| !url.contains("/v1/auth/signup")),
        "ruling R2 still forbids signup on this path"
    );
}

// ---------------------------------------------------------------- LGN-05 (provider shapes)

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
            mypikpak_core::session::DeviceLoginPoll::SlowDown => PollTag::SlowDown,
            mypikpak_core::session::DeviceLoginPoll::Authenticated(_) => PollTag::Authenticated,
        }
    }
}

// ---------------------------------------------------------------- CAP-01

#[tokio::test]
async fn cap01_url_response_opens_challenge_and_resumes() {
    let solver = RecordingSolver::new(true);
    let h = harness_with(
        |url, body| {
            if url.ends_with("/v1/shield/captcha/init") {
                return ok(json!({"url": "https://challenge.example/c?k=v"}));
            }
            default_respond(url, body)
        },
        Arc::new(NeverOpensBrowser),
        Some(solver.clone()),
    );
    let record = h
        .auth
        .sign_in_password("someone-else", "pw-sentinel")
        .await
        .unwrap();
    assert_eq!(record.account_scope, "user-1");

    // R7: the challenge page is opened with redirect_uri and state appended.
    let (opened, state) = solver.calls()[0].clone();
    assert!(opened.starts_with("https://challenge.example/c?k=v&redirect_uri="));
    assert!(opened.contains(&format!("&state={state}")));
    assert!(opened.contains("https%3A%2F%2Flocal.example.invalid%2Fauth"));
    // The original request resumes with the token extracted from the redirect.
    assert_eq!(
        h.http
            .header_where("/v1/auth/signin", "x-captcha-token")
            .as_deref(),
        Some("cap-tok-9")
    );
}

#[tokio::test]
async fn cap01_closed_challenge_fails_attempt() {
    let solver = RecordingSolver::new(false);
    let h = harness_with(
        |url, body| {
            if url.ends_with("/v1/shield/captcha/init") {
                return ok(json!({"url": "https://challenge.example/c?k=v"}));
            }
            default_respond(url, body)
        },
        Arc::new(NeverOpensBrowser),
        Some(solver),
    );
    assert_eq!(
        h.auth
            .sign_in_password("someone-else", "pw-sentinel")
            .await
            .err(),
        Some(DomainError::CaptchaCancelled)
    );
    // Nothing was attempted with a token that was never solved.
    assert_eq!(h.http.count_where("/v1/auth/signin"), 0);

    // Same semantics for the phone start.
    let solver = RecordingSolver::new(false);
    let h = harness_with(
        |url, body| {
            if url.ends_with("/v1/shield/captcha/init") {
                return ok(json!({"url": "https://challenge.example/c?k=v"}));
            }
            default_respond(url, body)
        },
        Arc::new(NeverOpensBrowser),
        Some(solver),
    );
    assert_eq!(
        h.auth
            .send_phone_code(&AttemptId("cap-b".into()), "+1005550100")
            .await
            .err(),
        Some(DomainError::CaptchaCancelled)
    );
    assert_eq!(h.http.count_where("/v1/auth/verification"), 0);
}
