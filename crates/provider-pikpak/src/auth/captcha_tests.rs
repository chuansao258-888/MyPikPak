use super::*;

fn identity() -> Identity {
    Identity {
        client_id: "cid-1".into(),
        client_version: "1.2.3".into(),
        package_name: "com.example.app".into(),
        shield_captcha_timestamp: "1700000000".into(),
        user_host: "user.example.invalid".into(),
        drive_host: "api-drive.example.invalid".into(),
        redirect_uri: "https://example.invalid/cb".into(),
        login_web_origin: None,
        login_web_client_id: None,
        captcha_salts: vec!["salt1".into(), "salt2".into()],
    }
}

#[test]
fn maps_actions_like_the_official_client() {
    assert_eq!(action("GET", "/drive/v1/files"), "GET:/drive/v1/files");
    assert_eq!(action("GET", "/drive/v1/files/{id}"), "GET:/drive/v1/files");
    assert_eq!(
        action("GET", "/drive/v1/files/abc/medias"),
        "GET:/drive/v1/files"
    );
    assert_eq!(action("GET", "/drive/v1/about"), "GET:/drive/v1/about");
    assert_eq!(action("GET", "/v1/user/me"), "GET:/v1/user/me");
    assert_eq!(action("POST", "/drive/v1/files"), "POST:/drive/v1/files");
}

#[test]
fn init_body_carries_sign_and_jwt_sub() {
    let subject = identity();
    let jwt = "eyJhbGciOiJub25lIn0.eyJzdWIiOiJ1c2VyLTQyIn0.sig";
    let body = build_init_body(&subject, "dev-9", jwt, "GET:/drive/v1/files", "prev-tok");
    assert_eq!(body["client_id"], "cid-1");
    assert_eq!(body["action"], "GET:/drive/v1/files");
    assert_eq!(body["device_id"], "dev-9");
    assert_eq!(body["captcha_token"], "prev-tok");
    assert_eq!(
        body["meta"]["captcha_sign"],
        captcha_sign(&subject, "dev-9")
    );
    assert_eq!(body["meta"]["user_id"], "user-42");
    assert_eq!(body["meta"]["timestamp"], "1700000000");
}

#[test]
fn parses_token_shapes_and_url_challenges() {
    assert_eq!(
        parse_init_response(200, &json!({"captcha_token": "t", "expires_in": 300})),
        Ok(InitOutcome::Token {
            token: "t".to_string(),
            expires_in: 300
        })
    );
    assert_eq!(
        parse_init_response(200, &json!({"url": "https://challenge.example/c"})),
        Ok(InitOutcome::Challenge {
            url: "https://challenge.example/c".to_string()
        })
    );
    assert!(parse_init_response(200, &json!({"captcha_token": ""})).is_err());
    assert!(parse_init_response(200, &json!({"url": ""})).is_err());
    assert!(parse_init_response(200, &json!({"captcha_token": "t"})).is_err());
    assert!(parse_init_response(200, &json!({})).is_err());
    assert!(parse_init_response(400, &json!({"error": "bad_sign"})).is_err());
}

#[test]
fn challenge_url_appends_redirect_and_state_like_the_official_page() {
    let url = challenge_url(
        "https://challenge.example/c?k=v",
        "https://local.example.invalid/auth",
        "abc123",
    );
    assert!(url.starts_with("https://challenge.example/c?k=v&redirect_uri="));
    assert!(url.contains("&state=abc123"));
    assert!(url.contains("https%3A%2F%2Flocal.example.invalid%2Fauth"));
    // A bare URL still gets a valid query separator.
    assert!(challenge_url("https://c.example/x", "https://cb", "s").contains("/x?redirect_uri="));
}

#[test]
fn reads_solved_token_only_from_the_matching_redirect() {
    let redirect = "https://local.example.invalid/auth";
    let good = format!("{redirect}?state=st-1&captcha_token=ct-9&expires_in=120");
    assert_eq!(
        parse_challenge_callback(&good, redirect, "st-1"),
        Ok(("ct-9".to_string(), 120))
    );
    // Percent-encoded answer values decode like the official parser.
    let encoded = format!("{redirect}/sub?state=st-1&captcha_token=ct%2D9&expires_in=120");
    assert_eq!(
        parse_challenge_callback(&encoded, redirect, "st-1"),
        Ok(("ct-9".to_string(), 120))
    );
    for bad in [
        format!("{redirect}?state=other&captcha_token=ct&expires_in=120"),
        format!("{redirect}?state=st-1&expires_in=120"),
        format!("{redirect}?state=st-1&captcha_token=&expires_in=120"),
        format!("{redirect}?state=st-1&captcha_token=ct&expires_in=0"),
        format!("{redirect}?state=st-1&captcha_token=ct"),
        format!("{redirect}?state=st-1&captcha_token=ct&expires_in=x"),
        "https://evil.example/auth?state=st-1&captcha_token=ct&expires_in=120".to_string(),
    ] {
        assert_eq!(
            parse_challenge_callback(&bad, redirect, "st-1"),
            Err(DomainError::NetworkFailed),
            "{bad}"
        );
    }
}

#[test]
fn detects_captcha_errors_like_legacy() {
    assert!(looks_like_captcha_error(
        &json!({"error": "captcha_invalid"})
    ));
    assert!(looks_like_captcha_error(
        &json!({"data": {"message": "Captcha required"}})
    ));
    assert!(!looks_like_captcha_error(
        &json!({"error": "file_not_found"})
    ));
    assert!(!looks_like_captcha_error(&Value::Null));
}

#[test]
fn detects_captcha_code_behind_plain_description() {
    // LIVE 2026-12-15 shape: the code field says captcha, the prose does not.
    assert!(looks_like_captcha_error(&json!({
        "error": "captcha_invalid",
        "error_description": "Verification failed, please try again"
    })));
    assert!(!looks_like_captcha_error(&json!({
        "error": "file_not_found",
        "error_description": "Not found"
    })));
}

use crate::http_port::{HttpFuture, HttpResponse};
use std::sync::atomic::{AtomicU64, Ordering};

struct CountingHttp {
    calls: AtomicU64,
}

impl HttpPort for CountingHttp {
    fn request<'a>(&'a self, _request: HttpRequest) -> HttpFuture<'a> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(HttpResponse {
                status: 200,
                body: json!({"captcha_token": format!("tok-{}", self.calls.load(Ordering::SeqCst)), "expires_in": 300}),
                content_type: "application/json".into(),
            })
        })
    }
}

struct FixedClock(AtomicU64);

impl ClockSec for FixedClock {
    fn now_secs(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

fn service(http: Arc<CountingHttp>, now: u64) -> (CaptchaService, Arc<FixedClock>) {
    let clock = Arc::new(FixedClock(AtomicU64::new(now)));
    let service = CaptchaService::new(
        http as Arc<dyn HttpPort>,
        Arc::new(identity()),
        "dev".into(),
        clock.clone() as Arc<dyn ClockSec>,
        None,
    );
    (service, clock)
}

#[tokio::test]
async fn caches_per_action_until_expiry_minus_the_margin() {
    let http = Arc::new(CountingHttp {
        calls: AtomicU64::new(0),
    });
    let (service, clock) = service(http.clone(), 1000);
    assert_eq!(
        service.token_for("GET:/drive/v1/files", "a").await.unwrap(),
        "tok-1"
    );
    assert_eq!(
        service.token_for("GET:/drive/v1/files", "a").await.unwrap(),
        "tok-1"
    );
    assert_eq!(http.calls.load(Ordering::SeqCst), 1);
    // usable until 1000+300-30, gone one second later.
    clock.0.store(1270, Ordering::SeqCst);
    assert_eq!(
        service.token_for("GET:/drive/v1/files", "a").await.unwrap(),
        "tok-2"
    );
    assert_eq!(http.calls.load(Ordering::SeqCst), 2);
    service.invalidate("GET:/drive/v1/files").await;
    assert_eq!(
        service.token_for("GET:/drive/v1/files", "a").await.unwrap(),
        "tok-3"
    );
    assert_eq!(
        service
            .token_for("POST:/drive/v1/files", "a")
            .await
            .unwrap(),
        "tok-4"
    );
    assert_eq!(http.calls.load(Ordering::SeqCst), 4);
}

#[tokio::test]
async fn captcha_service_clear_evicts_cached_tokens() {
    let http = Arc::new(CountingHttp {
        calls: AtomicU64::new(0),
    });
    let (service, _) = service(http.clone(), 1000);
    assert_eq!(service.token_for("action", "a").await.unwrap(), "tok-1");
    service.clear();
    assert_eq!(service.token_for("action", "a").await.unwrap(), "tok-2");
    assert_eq!(http.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn captcha_service_cached_action_does_not_block_during_challenge() {
    use tokio::sync::{Notify, mpsc};

    struct SelectiveHttp;
    impl HttpPort for SelectiveHttp {
        fn request<'a>(&'a self, request: HttpRequest) -> HttpFuture<'a> {
            Box::pin(async move {
                let action = request
                    .body
                    .as_ref()
                    .and_then(|body| body["action"].as_str());
                let body = if action == Some("challenge") {
                    json!({"url": "https://challenge.example/c"})
                } else {
                    json!({"captcha_token": "cached-token", "expires_in": 300})
                };
                Ok(HttpResponse {
                    status: 200,
                    body,
                    content_type: "application/json".into(),
                })
            })
        }
    }
    struct BlockingSolver {
        started: mpsc::UnboundedSender<()>,
        release: Arc<Notify>,
    }
    impl ChallengeSolver for BlockingSolver {
        fn solve(&self, _request: ChallengeRequest) -> PortFuture<'static, ChallengeOutcome> {
            let _ = self.started.send(());
            let release = self.release.clone();
            Box::pin(async move {
                release.notified().await;
                ChallengeOutcome::Cancelled
            })
        }
    }

    let (started_tx, mut started_rx) = mpsc::unbounded_channel();
    let release = Arc::new(Notify::new());
    let service = Arc::new(CaptchaService::new(
        Arc::new(SelectiveHttp),
        Arc::new(identity()),
        "dev".into(),
        Arc::new(FixedClock(AtomicU64::new(1000))),
        Some(Arc::new(BlockingSolver {
            started: started_tx,
            release: release.clone(),
        })),
    ));
    assert_eq!(
        service.token_for("cached", "a").await.unwrap(),
        "cached-token"
    );
    let blocked_service = service.clone();
    let challenge = tokio::spawn(async move { blocked_service.token_for("challenge", "a").await });
    tokio::time::timeout(std::time::Duration::from_secs(1), started_rx.recv())
        .await
        .unwrap();
    let cached = tokio::time::timeout(
        std::time::Duration::from_millis(100),
        service.token_for("cached", "a"),
    )
    .await
    .expect("cached key was blocked by another key's challenge")
    .unwrap();
    assert_eq!(cached, "cached-token");
    release.notify_one();
    assert_eq!(challenge.await.unwrap(), Err(DomainError::CaptchaCancelled));
}

#[tokio::test]
async fn init_failure_surfaces_as_network_failed() {
    struct FailingHttp;
    impl HttpPort for FailingHttp {
        fn request<'a>(&'a self, _request: HttpRequest) -> HttpFuture<'a> {
            Box::pin(async {
                Ok(HttpResponse {
                    status: 400,
                    body: json!({"error": "bad_sign"}),
                    content_type: "application/json".into(),
                })
            })
        }
    }
    let failing = CaptchaService::new(
        Arc::new(FailingHttp) as Arc<dyn HttpPort>,
        Arc::new(identity()),
        "dev".into(),
        Arc::new(FixedClock(AtomicU64::new(0))) as Arc<dyn ClockSec>,
        None,
    );
    assert_eq!(
        failing.token_for("GET:/drive/v1/about", "a").await.err(),
        Some(DomainError::NetworkFailed)
    );
}

struct ChallengeHttp;

impl HttpPort for ChallengeHttp {
    fn request<'a>(&'a self, _request: HttpRequest) -> HttpFuture<'a> {
        Box::pin(async {
            Ok(HttpResponse {
                status: 200,
                body: json!({"url": "https://challenge.example/c?k=v"}),
                content_type: "application/json".into(),
            })
        })
    }
}

struct ScriptedSolver {
    completes: bool,
    seen: std::sync::Mutex<Vec<(String, String)>>,
}

impl ScriptedSolver {
    fn new(completes: bool) -> Arc<Self> {
        Arc::new(Self {
            completes,
            seen: std::sync::Mutex::new(Vec::new()),
        })
    }
    fn calls(&self) -> Vec<(String, String)> {
        self.seen.lock().unwrap().clone()
    }
}

impl ChallengeSolver for ScriptedSolver {
    fn solve(&self, request: ChallengeRequest) -> PortFuture<'static, ChallengeOutcome> {
        let final_url = self.completes.then(|| {
            format!(
                "{}?state={}&captcha_token=ct-9&expires_in=300",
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

fn challenge_service(solver: Option<Arc<dyn ChallengeSolver>>) -> CaptchaService {
    CaptchaService::new(
        Arc::new(ChallengeHttp) as Arc<dyn HttpPort>,
        Arc::new(identity()),
        "dev".into(),
        Arc::new(FixedClock(AtomicU64::new(0))) as Arc<dyn ClockSec>,
        solver,
    )
}

#[tokio::test]
async fn url_challenge_without_solver_keeps_the_headless_failure() {
    let service = challenge_service(None);
    assert_eq!(
        service.token_for("POST:/v1/auth/signin", "").await.err(),
        Some(DomainError::NetworkFailed)
    );
}

#[tokio::test]
async fn url_challenge_resumes_with_the_solved_token_and_caches_it() {
    let solver = ScriptedSolver::new(true);
    let service = challenge_service(Some(solver.clone()));
    let meta = json!({"username": "someone"});
    assert_eq!(
        service
            .token_for_meta("POST:/v1/auth/signin", "", Some(&meta))
            .await
            .unwrap(),
        "ct-9"
    );
    let (url, state) = solver.calls()[0].clone();
    assert!(url.starts_with("https://challenge.example/c?k=v&redirect_uri="));
    assert!(url.contains(&format!("&state={state}")));
    // Cached under the (action, meta) key: the second call solves nothing.
    assert_eq!(
        service
            .token_for_meta("POST:/v1/auth/signin", "", Some(&meta))
            .await
            .unwrap(),
        "ct-9"
    );
    assert_eq!(solver.calls().len(), 1);
    // A different meta is a different cache entry (official keying).
    service.invalidate_meta("POST:/v1/auth/signin", &meta).await;
    assert_eq!(
        service
            .token_for_meta("POST:/v1/auth/signin", "", Some(&meta))
            .await
            .unwrap(),
        "ct-9"
    );
    assert_eq!(solver.calls().len(), 2);
}

#[tokio::test]
async fn closed_challenge_window_is_captcha_cancelled() {
    let solver = ScriptedSolver::new(false);
    let service = challenge_service(Some(solver));
    assert_eq!(
        service.token_for("POST:/v1/auth/signin", "").await.err(),
        Some(DomainError::CaptchaCancelled)
    );
}
