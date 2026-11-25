use std::{collections::HashMap, sync::Arc};

use mypikpak_domain::error::DomainError;
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::{
    auth::tokens::{ClockSec, user_id_from_access_token},
    http_port::{HttpPort, HttpRequest},
    identity::Identity,
    signing::captcha_sign,
    transport::SecretText,
};

/// Captcha action id, official collapse: all file reads share one action.
pub fn action(method: &str, path: &str) -> String {
    let upper = method.to_ascii_uppercase();
    if upper == "GET" && path.starts_with("/drive/v1/files") {
        "GET:/drive/v1/files".to_string()
    } else {
        format!("{upper}:{path}")
    }
}

pub fn build_init_body(
    identity: &Identity,
    device_id: &str,
    access_token: &str,
    action: &str,
    previous_token: &str,
) -> Value {
    json!({
        "client_id": identity.client_id,
        "action": action,
        "device_id": device_id,
        "captcha_token": previous_token,
        "meta": {
            "captcha_sign": captcha_sign(identity, device_id),
            "client_version": identity.client_version,
            "package_name": identity.package_name,
            "user_id": user_id_from_access_token(access_token),
            "timestamp": identity.shield_captcha_timestamp,
        }
    })
}

pub fn parse_init_response(status: u16, doc: &Value) -> Result<(String, u64), DomainError> {
    if !(200..300).contains(&status) {
        return Err(DomainError::NetworkFailed);
    }
    if let Some(token) = doc
        .get("captcha_token")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
    {
        let expires_in = doc
            .get("expires_in")
            .and_then(Value::as_u64)
            .filter(|secs| *secs > 0)
            .ok_or(DomainError::NetworkFailed)?;
        return Ok((token.to_string(), expires_in));
    }
    // An interactive challenge cannot be satisfied headlessly; AUTH-06's
    // interactive branch is out of P02 scope (never observed in the A wave).
    Err(DomainError::NetworkFailed)
}

fn json_error_reason(doc: &Value) -> String {
    let Some(obj) = doc.as_object() else {
        return String::new();
    };
    for key in ["error_description", "error", "error_code", "message"] {
        if let Some(value) = obj.get(key).and_then(Value::as_str)
            && !value.is_empty()
        {
            return value.to_ascii_lowercase();
        }
    }
    obj.get("data").map(json_error_reason).unwrap_or_default()
}

pub fn looks_like_captcha_error(doc: &Value) -> bool {
    json_error_reason(doc).contains("captcha")
}

#[derive(Clone)]
struct Entry {
    token: String,
    expires_at: u64,
}

/// AUTH-06 per-action captcha token cache. The official client retires a token
/// 30 s before its stated expiry; matching that keeps a long run from reusing a
/// claim the server has already dropped. A retired token is passed back as
/// `captcha_token` on the next init (official `initCaptcha` reuse behavior).
pub struct CaptchaService {
    http: Arc<dyn HttpPort>,
    identity: Arc<Identity>,
    device_id: String,
    clock: Arc<dyn ClockSec>,
    entries: Mutex<HashMap<String, Entry>>,
}

impl CaptchaService {
    pub fn new(
        http: Arc<dyn HttpPort>,
        identity: Arc<Identity>,
        device_id: String,
        clock: Arc<dyn ClockSec>,
    ) -> Self {
        Self {
            http,
            identity,
            device_id,
            clock,
            entries: Mutex::new(HashMap::new()),
        }
    }

    pub async fn token_for(&self, action: &str, access_token: &str) -> Result<String, DomainError> {
        let mut entries = self.entries.lock().await;
        let now = self.clock.now_secs();
        if let Some(entry) = entries.get(action)
            && entry.expires_at > now
        {
            return Ok(entry.token.clone());
        }
        let previous = entries
            .get(action)
            .map(|entry| entry.token.clone())
            .unwrap_or_default();
        let (token, expires_in) = self
            .init(action, access_token, &previous)
            .await
            .inspect_err(|_| {
                entries.remove(action);
            })?;
        entries.insert(
            action.to_string(),
            Entry {
                token: token.clone(),
                expires_at: now.saturating_add(expires_in.saturating_sub(30)),
            },
        );
        Ok(token)
    }

    pub async fn invalidate(&self, action: &str) {
        self.entries.lock().await.remove(action);
    }

    async fn init(
        &self,
        action: &str,
        access_token: &str,
        previous_token: &str,
    ) -> Result<(String, u64), DomainError> {
        let request = HttpRequest {
            method: "POST".into(),
            url: format!("https://{}/v1/shield/captcha/init", self.identity.user_host),
            headers: vec![
                (
                    "authorization".into(),
                    SecretText::new(format!("Bearer {access_token}")),
                ),
                ("x-device-id".into(), SecretText::new(&self.device_id)),
                (
                    "x-client-id".into(),
                    SecretText::new(&self.identity.client_id),
                ),
                (
                    "x-client-version".into(),
                    SecretText::new(&self.identity.client_version),
                ),
            ],
            body: Some(build_init_body(
                &self.identity,
                &self.device_id,
                access_token,
                action,
                previous_token,
            )),
        };
        let response = self
            .http
            .request(request)
            .await
            .map_err(|_| DomainError::NetworkFailed)?;
        parse_init_response(response.status, &response.body)
    }
}

#[cfg(test)]
mod tests {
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
    fn parses_only_non_interactive_token_shapes() {
        assert_eq!(
            parse_init_response(200, &json!({"captcha_token": "t", "expires_in": 300})),
            Ok(("t".to_string(), 300))
        );
        assert!(parse_init_response(200, &json!({"url": "https://challenge"})).is_err());
        assert!(parse_init_response(200, &json!({"captcha_token": ""})).is_err());
        assert!(parse_init_response(200, &json!({"captcha_token": "t"})).is_err());
        assert!(parse_init_response(400, &json!({"error": "bad_sign"})).is_err());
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
        );
        assert_eq!(
            failing.token_for("GET:/drive/v1/about", "a").await.err(),
            Some(DomainError::NetworkFailed)
        );
    }
}
