#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use mypikpak_core::drive::DriveRemote;
use mypikpak_domain::{error::DomainError, session::AccountScope};
use mypikpak_provider_pikpak::{
    HttpApiTransport, PikPakDrive,
    auth::{CaptchaService, ClockSec, RefreshContext, TokenHub, Tokens},
    http_port::{HttpFuture, HttpPort, HttpRequest, HttpResponse},
    identity::Identity,
    transport::{ApiHost, ApiRequest, ApiTransport, TransportError},
};
use serde_json::{Value, json};
use tokio::sync::Mutex;

const JWT_USER_1: &str = "eyJhbGciOiJub25lIn0.eyJzdWIiOiJ1c2VyLTEifQ.sig";
const JWT_USER_2: &str = "eyJhbGciOiJub25lIn0.eyJzdWIiOiJ1c2VyLTIifQ.sig";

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

struct Recorded {
    url: String,
    headers: Vec<(String, String)>,
    body: Option<Value>,
}

impl Recorded {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

type Responder =
    Box<dyn Fn(&Recorded, usize) -> Result<HttpResponse, TransportError> + Send + Sync>;

struct Scripted {
    calls: Mutex<Vec<Recorded>>,
    respond: Responder,
}

impl Scripted {
    fn new(
        respond: impl Fn(&Recorded, usize) -> Result<HttpResponse, TransportError>
        + Send
        + Sync
        + 'static,
    ) -> Arc<Self> {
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
            .map(|c| c.url.clone())
            .collect()
    }
    async fn count_where(&self, needle: &str) -> usize {
        self.urls()
            .await
            .iter()
            .filter(|u| u.contains(needle))
            .count()
    }
    async fn header_at(&self, index: usize, name: &str) -> Option<String> {
        self.calls.lock().await[index]
            .header(name)
            .map(str::to_owned)
    }
    async fn body_at(&self, index: usize) -> Option<Value> {
        self.calls.lock().await[index].body.clone()
    }
}

impl HttpPort for Scripted {
    fn request<'a>(&'a self, request: HttpRequest) -> HttpFuture<'a> {
        Box::pin(async move {
            let index = {
                let mut calls = self.calls.lock().await;
                calls.push(Recorded {
                    url: request.url,
                    headers: request
                        .headers
                        .iter()
                        .map(|(name, value)| (name.clone(), value.expose().to_string()))
                        .collect(),
                    body: request.body,
                });
                calls.len()
            };
            let calls = self.calls.lock().await;
            (self.respond)(&calls[index - 1], index)
        })
    }
}

struct Frozen(AtomicU64);

impl ClockSec for Frozen {
    fn now_secs(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

fn json_response(status: u16, body: Value) -> HttpResponse {
    HttpResponse {
        status,
        body,
        content_type: "application/json".into(),
    }
}

struct Harness {
    http: Arc<Scripted>,
    transport: Arc<HttpApiTransport>,
    hub: Arc<TokenHub>,
}

fn harness(
    respond: impl Fn(&Recorded, usize) -> Result<HttpResponse, TransportError> + Send + Sync + 'static,
) -> Harness {
    let http = Scripted::new(respond);
    let subject = http.clone() as Arc<dyn HttpPort>;
    let clock = Arc::new(Frozen(AtomicU64::new(1000))) as Arc<dyn ClockSec>;
    let hub = Arc::new(TokenHub::new(
        RefreshContext {
            http: subject.clone(),
            identity: identity(),
            device_id: "device-1".into(),
        },
        None,
        clock.clone(),
    ));
    let captcha = Arc::new(CaptchaService::new(
        subject.clone(),
        identity(),
        "device-1".into(),
        clock,
        None,
    ));
    let transport = Arc::new(HttpApiTransport::new(
        subject,
        &identity(),
        "device-1".into(),
        hub.clone(),
        captcha,
    ));
    Harness {
        http,
        transport,
        hub,
    }
}

fn signed_in() -> Tokens {
    Tokens {
        access: JWT_USER_1.into(),
        refresh: "r1".into(),
        access_expires_at: u64::MAX / 2,
        refresh_expires_at: None,
    }
}

fn drive_get(path: &str) -> ApiRequest {
    ApiRequest {
        method: "GET".into(),
        host: ApiHost::Drive,
        path: path.into(),
        segments: vec![],
        query: vec![],
        headers: vec![],
        body: None,
    }
}

fn default_respond(call: &Recorded, _index: usize) -> Result<HttpResponse, TransportError> {
    if call.url.contains("/v1/shield/captcha/init") {
        return Ok(json_response(
            200,
            json!({"captcha_token": "cap-1", "expires_in": 300}),
        ));
    }
    Ok(json_response(200, json!({"files": []})))
}

#[tokio::test]
async fn drive_requests_carry_account_and_captcha_headers() {
    let h = harness(default_respond);
    h.hub.adopt(signed_in(), "Me".into()).await;
    let response = h
        .transport
        .send(drive_get("/drive/v1/files"))
        .await
        .unwrap();
    assert_eq!(response.status, 200);
    let urls = h.http.urls().await;
    assert_eq!(urls.len(), 2, "{urls:?}");
    assert!(urls[0].contains("/v1/shield/captcha/init"));
    assert!(urls[1].starts_with("https://api-drive.example.invalid/drive/v1/files"));
    assert_eq!(
        h.http.header_at(1, "authorization").await.as_deref(),
        Some(&format!("Bearer {JWT_USER_1}")[..])
    );
    assert_eq!(
        h.http.header_at(1, "x-captcha-token").await.as_deref(),
        Some("cap-1")
    );
    assert_eq!(
        h.http.header_at(1, "x-device-id").await.as_deref(),
        Some("device-1")
    );
    assert_eq!(
        h.http.header_at(1, "x-client-id").await.as_deref(),
        Some("cid")
    );
    assert_eq!(
        h.http.header_at(1, "x-client-version").await.as_deref(),
        Some("1.2.3")
    );
    let init_body = h.http.body_at(0).await.unwrap();
    assert_eq!(init_body["action"], "GET:/drive/v1/files");
    assert_eq!(init_body["meta"]["user_id"], "user-1");
}

#[tokio::test]
async fn user_host_requests_never_fetch_captcha() {
    let h = harness(default_respond);
    h.hub.adopt(signed_in(), String::new()).await;
    let request = ApiRequest {
        method: "GET".into(),
        host: ApiHost::User,
        path: "/v1/user/me".into(),
        segments: vec![],
        query: vec![],
        headers: vec![],
        body: None,
    };
    h.transport.send(request).await.unwrap();
    let urls = h.http.urls().await;
    assert_eq!(urls.len(), 1);
    assert!(urls[0].starts_with("https://user.example.invalid/v1/user/me"));
    assert!(h.http.header_at(0, "x-captcha-token").await.is_none());
}

#[tokio::test]
async fn signed_out_hub_answers_synthetic_401_without_network() {
    let h = harness(default_respond);
    let response = h
        .transport
        .send(drive_get("/drive/v1/files"))
        .await
        .unwrap();
    assert_eq!(response.status, 401);
    assert_eq!(response.body["error"], "unauthenticated");
    assert!(h.http.urls().await.is_empty());
}

#[tokio::test]
async fn unauthenticated_401_rotates_once_and_resends() {
    let h = harness(|call, _| {
        if call.url.contains("/v1/auth/token") {
            return Ok(json_response(
                200,
                json!({"access_token": JWT_USER_2, "refresh_token": "r2", "expires_in": 3600}),
            ));
        }
        if call.url.contains("/v1/shield") {
            return Ok(json_response(
                200,
                json!({"captcha_token": "cap-1", "expires_in": 300}),
            ));
        }
        if call.header("authorization") == Some(format!("Bearer {JWT_USER_2}").as_str()) {
            return Ok(json_response(200, json!({"files": []})));
        }
        Ok(json_response(401, json!({"error": "unauthenticated"})))
    });
    h.hub.adopt(signed_in(), "Me".into()).await;
    let response = h
        .transport
        .send(drive_get("/drive/v1/files"))
        .await
        .unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(h.http.count_where("/drive/v1/files").await, 2);
    assert_eq!(h.http.count_where("/v1/auth/token").await, 1);
    assert_eq!(
        h.http.header_at(3, "authorization").await.as_deref(),
        Some(&format!("Bearer {JWT_USER_2}")[..])
    );
}

#[tokio::test]
async fn captcha_required_refetches_the_token_and_retries_once() {
    let inits = Arc::new(AtomicU64::new(0));
    let counter = inits.clone();
    let h = harness(move |call, _| {
        if call.url.contains("/v1/shield/captcha/init") {
            let n = counter.fetch_add(1, Ordering::SeqCst) + 1;
            return Ok(json_response(
                200,
                json!({"captcha_token": format!("cap-{n}"), "expires_in": 300}),
            ));
        }
        if call.header("x-captcha-token") == Some("cap-1") {
            return Ok(json_response(403, json!({"error": "captcha_required"})));
        }
        Ok(json_response(200, json!({"files": []})))
    });
    h.hub.adopt(signed_in(), "Me".into()).await;
    let response = h
        .transport
        .send(drive_get("/drive/v1/files"))
        .await
        .unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(h.http.count_where("/v1/shield/captcha/init").await, 2);
    assert_eq!(h.http.count_where("/drive/v1/files").await, 2);
}

#[tokio::test]
async fn rotation_failure_passes_the_original_401_through() {
    let h = harness(|call, _| {
        if call.url.contains("/v1/auth/token") {
            return Ok(json_response(400, json!({"error": "invalid_grant"})));
        }
        if call.url.contains("/v1/shield") {
            return Ok(json_response(
                200,
                json!({"captcha_token": "cap-1", "expires_in": 300}),
            ));
        }
        Ok(json_response(401, json!({"error": "unauthenticated"})))
    });
    h.hub.adopt(signed_in(), String::new()).await;
    let response = h
        .transport
        .send(drive_get("/drive/v1/files"))
        .await
        .unwrap();
    assert_eq!(response.status, 401);
    assert_eq!(h.http.count_where("/drive/").await, 1);
    assert_eq!(h.http.count_where("/v1/auth/token").await, 1);
}

#[tokio::test]
async fn transport_failure_surfaces_as_transport_error() {
    let h = harness(|call, _| {
        if call.url.contains("/v1/shield") {
            return Ok(json_response(
                200,
                json!({"captcha_token": "cap-1", "expires_in": 300}),
            ));
        }
        Err(TransportError)
    });
    h.hub.adopt(signed_in(), String::new()).await;
    assert!(
        h.transport
            .send(drive_get("/drive/v1/files"))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn transport_debug_output_holds_no_secrets() {
    let h = harness(default_respond);
    h.hub.adopt(signed_in(), String::new()).await;
    let text = format!("{:?}", h.transport);
    for leak in [JWT_USER_1, "cap-1", "r1", "Bearer"] {
        assert!(!text.contains(leak), "{text} leaked");
    }
}

fn account() -> AccountScope {
    "acct".into()
}

#[tokio::test]
async fn lc77_a_refused_connection_is_network_failed_with_one_try() {
    let h = harness(|call, _| {
        if call.url.contains("/v1/shield/captcha/init") {
            return Ok(json_response(
                200,
                json!({"captcha_token": "cap-1", "expires_in": 300}),
            ));
        }
        Err(TransportError::NOT_SENT)
    });
    h.hub.adopt(signed_in(), "Me".into()).await;
    let drive = PikPakDrive::new(h.transport.clone());
    assert_eq!(
        drive.create_folder(&account(), None, "new").await,
        Err(DomainError::NetworkFailed)
    );
    assert_eq!(h.http.count_where("/drive/v1/files").await, 1);
    assert_eq!(h.http.urls().await.len(), 2);
}

#[tokio::test]
async fn lc77_a_no_captcha_token_is_network_failed() {
    let h = harness(|call, _| {
        if call.url.contains("/v1/shield/captcha/init") {
            return Err(TransportError);
        }
        Ok(json_response(200, json!({"files": []})))
    });
    h.hub.adopt(signed_in(), "Me".into()).await;
    let drive = PikPakDrive::new(h.transport.clone());
    assert_eq!(
        drive.create_folder(&account(), None, "new").await,
        Err(DomainError::NetworkFailed)
    );
    assert_eq!(h.http.count_where("/v1/shield/captcha/init").await, 1);
    assert_eq!(h.http.count_where("/drive/v1/files").await, 0);
}

#[tokio::test]
async fn lc77_a_timeout_after_send_is_mutation_unknown() {
    let h = harness(|call, _| {
        if call.url.contains("/v1/shield/captcha/init") {
            return Ok(json_response(
                200,
                json!({"captcha_token": "cap-1", "expires_in": 300}),
            ));
        }
        Err(TransportError)
    });
    h.hub.adopt(signed_in(), "Me".into()).await;
    let drive = PikPakDrive::new(h.transport.clone());
    assert_eq!(
        drive.create_folder(&account(), None, "new").await,
        Err(DomainError::MutationUnknown)
    );
    assert_eq!(h.http.count_where("/drive/v1/files").await, 1);
}

#[tokio::test]
async fn lc77_a_refused_connection_on_second_send_after_401_is_mutation_unknown() {
    let h = harness(|call, _| {
        if call.url.contains("/v1/shield/captcha/init") {
            return Ok(json_response(
                200,
                json!({"captcha_token": "cap-1", "expires_in": 300}),
            ));
        }
        if call.url.contains("/v1/auth/token") {
            return Ok(json_response(
                200,
                json!({"access_token": JWT_USER_2, "refresh_token": "r2", "expires_in": 3600}),
            ));
        }
        if call.header("authorization") == Some(format!("Bearer {JWT_USER_2}").as_str()) {
            return Err(TransportError::NOT_SENT);
        }
        Ok(json_response(401, json!({"error": "unauthenticated"})))
    });
    h.hub.adopt(signed_in(), "Me".into()).await;
    let drive = PikPakDrive::new(h.transport.clone());
    assert_eq!(
        drive.create_folder(&account(), None, "new").await,
        Err(DomainError::MutationUnknown)
    );
    assert_eq!(h.http.count_where("/drive/v1/files").await, 2);
    assert_eq!(h.http.count_where("/v1/auth/token").await, 1);
}
