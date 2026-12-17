#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::sync::{Arc, atomic::AtomicU64};

use mypikpak_core::session::{CredentialStore, PortResult, StoredCredential};
use mypikpak_domain::{
    error::DomainError,
    session::{AccountScope, CredentialRecord},
};
use mypikpak_provider_pikpak::{
    auth::{ClockSec, RefreshContext, TokenHub, Tokens},
    http_port::{HttpFuture, HttpPort, HttpRequest, HttpResponse},
    identity::Identity,
};
use serde_json::{Value, json};
use tokio::sync::Mutex;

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

/// JWT-shaped access token whose payload carries `sub` = the given user id.
fn jwt(sub: &str) -> String {
    let payload = base64url_json(&json!({"sub": sub}));
    format!("eyJhbGciOiJub25lIn0.{payload}.sig")
}

fn base64url_json(value: &Value) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let bytes = serde_json::to_vec(value).unwrap();
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let joined = (chunk[0] as u32) << 16
            | (chunk.get(1).copied().unwrap_or(0) as u32) << 8
            | (chunk.get(2).copied().unwrap_or(0) as u32);
        let groups = chunk.len() + 1;
        for i in 0..groups {
            out.push(ALPHABET[(joined >> (18 - 6 * i) & 0x3F) as usize] as char);
        }
    }
    out
}

struct ScriptedHttp {
    calls: Mutex<Vec<(HttpRequest, Option<Value>)>>,
    respond: Box<dyn Fn(&str) -> HttpResponse + Send + Sync>,
}

impl ScriptedHttp {
    fn new(respond: impl Fn(&str) -> HttpResponse + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            calls: Mutex::new(Vec::new()),
            respond: Box::new(respond),
        })
    }
    async fn count(&self, path_contains: &str) -> usize {
        self.calls
            .lock()
            .await
            .iter()
            .filter(|(request, _)| request.url.contains(path_contains))
            .count()
    }
    async fn refresh_bodies(&self) -> Vec<Value> {
        self.calls
            .lock()
            .await
            .iter()
            .filter(|(request, _)| request.url.contains("/v1/auth/token"))
            .filter_map(|(_request, body)| body.clone())
            .collect()
    }
}

impl HttpPort for ScriptedHttp {
    fn request<'a>(&'a self, request: HttpRequest) -> HttpFuture<'a> {
        let url = request.url.clone();
        let body = request.body.clone();
        Box::pin(async move {
            self.calls.lock().await.push((request, body));
            Ok((self.respond)(&url))
        })
    }
}

fn response(status: u16, body: Value) -> HttpResponse {
    HttpResponse {
        status,
        body,
        content_type: "application/json".into(),
    }
}

#[derive(Default)]
struct RecordingStore {
    saves: Mutex<Vec<CredentialRecord>>,
    clears: AtomicU64,
}

impl CredentialStore for RecordingStore {
    fn load(&self) -> PortResult<'_, Option<StoredCredential>> {
        Box::pin(async { Ok(None) })
    }
    fn save<'a>(&'a self, credential: &'a StoredCredential) -> PortResult<'a, ()> {
        Box::pin(async move {
            self.saves.lock().await.push(credential.clone());
            Ok(())
        })
    }
    fn clear(&self) -> PortResult<'_, ()> {
        Box::pin(async move {
            self.clears
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        })
    }
    fn read_revocation(&self) -> PortResult<'_, Option<AccountScope>> {
        Box::pin(async { Ok(None) })
    }
    fn write_revocation<'a>(&'a self, _scope: &'a AccountScope) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn remove_revocation(&self) -> PortResult<'_, ()> {
        Box::pin(async { Ok(()) })
    }
}

struct FrozenClock(AtomicU64);

impl FrozenClock {
    fn at(now: u64) -> Arc<Self> {
        Arc::new(Self(AtomicU64::new(now)))
    }
}

impl ClockSec for FrozenClock {
    fn now_secs(&self) -> u64 {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
}

fn hub_with(
    http: Arc<ScriptedHttp>,
    store: Option<Arc<RecordingStore>>,
    clock: Arc<FrozenClock>,
) -> Arc<TokenHub> {
    let dyn_store: Option<Arc<dyn CredentialStore>> =
        store.map(|store| store as Arc<dyn CredentialStore>);
    Arc::new(TokenHub::new(
        RefreshContext {
            http,
            identity: identity(),
            device_id: "device-1".into(),
        },
        dyn_store,
        clock,
    ))
}

#[tokio::test]
async fn empty_hub_denies_access_without_network() {
    let http = ScriptedHttp::new(|_| response(200, json!({})));
    let hub = hub_with(http.clone(), None, FrozenClock::at(1000));
    assert_eq!(
        hub.current_access().await.err(),
        Some(DomainError::AuthExpired)
    );
    assert_eq!(http.calls.lock().await.len(), 0);
}

#[tokio::test]
async fn current_access_rotates_within_margin_and_persists() {
    let http = ScriptedHttp::new(|url| {
        assert!(url.contains("/v1/auth/token"));
        response(
            200,
            json!({"access_token": jwt("user-1"), "refresh_token": "r2", "expires_in": 3600}),
        )
    });
    let store = Arc::new(RecordingStore::default());
    let clock = FrozenClock::at(1000);
    let hub = hub_with(http.clone(), Some(store.clone()), clock.clone());
    hub.adopt(
        Tokens {
            access: jwt("user-1"),
            refresh: "r1".into(),
            access_expires_at: 1030,
            refresh_expires_at: None,
        },
        "Me".into(),
    )
    .await;
    assert_eq!(hub.current_access().await.unwrap(), jwt("user-1"));
    assert_eq!(http.count("/v1/auth/token").await, 1);
    let saves = store.saves.lock().await;
    assert_eq!(saves.len(), 1);
    assert_eq!(saves[0].refresh_token, "r2");
    assert_eq!(saves[0].account_scope, "user-1");
    assert_eq!(saves[0].account_label, "Me");
}

#[tokio::test]
async fn concurrent_access_rotates_exactly_once() {
    let http = ScriptedHttp::new(|_| {
        response(
            200,
            json!({"access_token": jwt("user-1"), "refresh_token": "r2", "expires_in": 3600}),
        )
    });
    let clock = FrozenClock::at(1000);
    let hub = hub_with(http.clone(), None, clock.clone());
    hub.adopt(
        Tokens {
            access: jwt("user-1"),
            refresh: "r1".into(),
            access_expires_at: 1010,
            refresh_expires_at: None,
        },
        String::new(),
    )
    .await;
    let tasks: Vec<_> = (0..10)
        .map(|_| {
            let hub = hub.clone();
            tokio::spawn(async move { hub.current_access().await })
        })
        .collect();
    for task in tasks {
        assert_eq!(task.await.unwrap().unwrap(), jwt("user-1"));
    }
    assert_eq!(http.count("/v1/auth/token").await, 1);
}

#[tokio::test]
async fn port_refresh_on_cold_hub_restores_from_input_without_saving() {
    let http = ScriptedHttp::new(|url| {
        if url.contains("/v1/auth/token") {
            response(
                200,
                json!({"access_token": jwt("user-9"), "refresh_token": "r2", "expires_in": 3600}),
            )
        } else {
            response(200, json!({"sub": "user-9", "name": "Nine"}))
        }
    });
    let store = Arc::new(RecordingStore::default());
    let hub = hub_with(http.clone(), Some(store.clone()), FrozenClock::at(1000));
    let record = hub
        .refresh_for_port(&"stored-scope".into(), "stored-refresh")
        .await
        .unwrap();
    assert_eq!(record.account_scope, "user-9");
    assert_eq!(record.account_label, "Nine");
    assert_eq!(record.access_token, jwt("user-9"));
    assert_eq!(record.refresh_token, "r2");
    // core persists this record itself (commit_restore); the hub must not double-write.
    assert!(store.saves.lock().await.is_empty());
    // hub adopted the restored state: access now works without another request.
    assert_eq!(hub.current_access().await.unwrap(), jwt("user-9"));
    assert_eq!(http.count("/v1/auth/token").await, 1);
}

#[tokio::test]
async fn port_refresh_prefers_hub_state_over_stale_input() {
    let http = ScriptedHttp::new(|_| {
        response(
            200,
            json!({"access_token": jwt("user-1"), "refresh_token": "r3", "expires_in": 3600}),
        )
    });
    let clock = FrozenClock::at(1000);
    let hub = hub_with(http.clone(), None, clock.clone());
    hub.adopt(
        Tokens {
            access: jwt("user-1"),
            refresh: "hub-refresh".into(),
            access_expires_at: 5000,
            refresh_expires_at: None,
        },
        "Me".into(),
    )
    .await;
    let record = hub
        .refresh_for_port(&"user-1".into(), "stale-input")
        .await
        .unwrap();
    let bodies = http.refresh_bodies().await;
    assert_eq!(bodies[0]["refresh_token"], "hub-refresh");
    assert_eq!(record.refresh_token, "r3");
    assert_eq!(record.account_label, "Me");
}

#[tokio::test]
async fn port_refresh_honors_expired_refresh_grant_without_request() {
    let http = ScriptedHttp::new(|_| response(200, json!({})));
    let clock = FrozenClock::at(1000);
    let hub = hub_with(http.clone(), None, clock.clone());
    hub.adopt(
        Tokens {
            access: jwt("user-1"),
            refresh: "r1".into(),
            access_expires_at: 9000,
            refresh_expires_at: Some(999),
        },
        String::new(),
    )
    .await;
    assert_eq!(
        hub.refresh_for_port(&"user-1".into(), "r1").await.err(),
        Some(DomainError::AuthExpired)
    );
    assert_eq!(http.calls.lock().await.len(), 0);
}

#[tokio::test]
async fn rotate_after_skips_when_state_already_moved() {
    let http = ScriptedHttp::new(|_| response(200, json!({})));
    let clock = FrozenClock::at(1000);
    let hub = hub_with(http.clone(), None, clock.clone());
    hub.adopt(
        Tokens {
            access: jwt("user-1"),
            refresh: "r1".into(),
            access_expires_at: 9000,
            refresh_expires_at: None,
        },
        String::new(),
    )
    .await;
    hub.rotate_after("someone-elses-token").await.unwrap();
    assert_eq!(http.calls.lock().await.len(), 0);
}

#[tokio::test]
async fn transient_refresh_failure_keeps_the_session_state() {
    let fail = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let fail_in_responder = Arc::clone(&fail);
    let http = ScriptedHttp::new(move |_| {
        let fail = &fail_in_responder;
        if fail.load(std::sync::atomic::Ordering::SeqCst) {
            response(503, json!({"error": "unavailable"}))
        } else {
            response(
                200,
                json!({"access_token": jwt("user-2"), "refresh_token": "r2", "expires_in": 3600}),
            )
        }
    });
    let store = Arc::new(RecordingStore::default());
    let clock = FrozenClock::at(1000);
    let hub = hub_with(http.clone(), Some(store.clone()), clock.clone());
    hub.adopt(
        Tokens {
            access: jwt("user-1"),
            refresh: "r1".into(),
            access_expires_at: 1010,
            refresh_expires_at: None,
        },
        String::new(),
    )
    .await;
    assert_eq!(
        hub.current_access().await.err(),
        Some(DomainError::NetworkFailed)
    );
    assert!(store.saves.lock().await.is_empty());
    fail.store(false, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(hub.current_access().await.unwrap(), jwt("user-2"));
    assert_eq!(http.count("/v1/auth/token").await, 2);
}

#[tokio::test]
async fn clear_drops_state_and_store() {
    let http = ScriptedHttp::new(|_| response(200, json!({})));
    let store = Arc::new(RecordingStore::default());
    let clock = FrozenClock::at(1000);
    let hub = hub_with(http.clone(), Some(store.clone()), clock.clone());
    hub.adopt(
        Tokens {
            access: jwt("user-1"),
            refresh: "r1".into(),
            access_expires_at: 9000,
            refresh_expires_at: None,
        },
        String::new(),
    )
    .await;
    hub.clear().await;
    assert!(hub.snapshot().await.is_none());
    assert_eq!(store.clears.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(
        hub.current_access().await.err(),
        Some(DomainError::AuthExpired)
    );
    assert_eq!(http.calls.lock().await.len(), 0);
}

#[test]
fn jwt_fixture_helper_round_trips_through_the_crate_decoder() {
    assert_eq!(
        mypikpak_provider_pikpak::auth::user_id_from_access_token(&jwt("user-42")),
        "user-42"
    );
}
