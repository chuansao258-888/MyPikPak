use std::sync::Arc;

use serde_json::json;

use crate::{
    auth::{
        TokenHub,
        captcha::{CaptchaService, action as captcha_action},
        looks_like_unauthenticated,
    },
    http_port::{HttpPort, HttpRequest},
    identity::Identity,
    transport::{
        ApiHost, ApiRequest, ApiResponse, ApiTransport, SecretText, TransportError, classify,
    },
};

/// The real `ApiTransport`: the single place where account headers
/// (`Authorization`, `x-device-id`, `x-captcha-token`) are attached. Ops keep
/// sending header-free requests, so the existing per-op header assertions stay
/// true below this seam.
pub struct HttpApiTransport {
    http: Arc<dyn HttpPort>,
    drive_base: String,
    user_base: String,
    device_id: String,
    client_id: String,
    client_version: String,
    hub: Arc<TokenHub>,
    captcha: Arc<CaptchaService>,
}

impl std::fmt::Debug for HttpApiTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpApiTransport")
            .field("device_id", &"[redacted]")
            .finish_non_exhaustive()
    }
}

impl HttpApiTransport {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        http: Arc<dyn HttpPort>,
        identity: &Identity,
        device_id: String,
        hub: Arc<TokenHub>,
        captcha: Arc<CaptchaService>,
    ) -> Self {
        Self {
            http,
            drive_base: format!("https://{}", identity.drive_host),
            user_base: format!("https://{}", identity.user_host),
            device_id,
            client_id: identity.client_id.clone(),
            client_version: identity.client_version.clone(),
            hub,
            captcha,
        }
    }

    fn build(
        &self,
        request: &ApiRequest,
        url: String,
        access: &str,
        captcha: Option<&str>,
    ) -> HttpRequest {
        let mut headers = request.headers.clone();
        headers.push((
            "authorization".into(),
            SecretText::new(format!("Bearer {access}")),
        ));
        headers.push(("x-device-id".into(), SecretText::new(&self.device_id)));
        // The LIVE-verified official request wrapper sends these on every API
        // call; the drive gateway answers differently without them.
        headers.push(("x-client-id".into(), SecretText::new(&self.client_id)));
        headers.push((
            "x-client-version".into(),
            SecretText::new(&self.client_version),
        ));
        if let Some(token) = captcha {
            headers.push(("x-captcha-token".into(), SecretText::new(token)));
        }
        HttpRequest {
            method: request.method.clone(),
            url,
            headers,
            body: request.body.clone(),
        }
    }

    async fn send_inner(&self, request: ApiRequest) -> Result<ApiResponse, TransportError> {
        let base = match request.host {
            ApiHost::Drive => &self.drive_base,
            ApiHost::User => &self.user_base,
        };
        let url = format!("{}{}", base, request.path_and_query());
        // No live session: answer like the server would (AUTH-04 `B1` shape) so
        // `wire::map_error` yields `AuthExpired`; never hit the network naked.
        let Ok(access) = self.hub.current_access().await else {
            return Ok(unauthenticated());
        };
        let captcha_needed = request.host == ApiHost::Drive;
        let action = captcha_action(&request.method, &request.path);
        let Ok(token) = self.captcha_token(captcha_needed, &action, &access).await else {
            return Err(TransportError::NOT_SENT);
        };
        // Only the first send can still be known not to have happened.
        let mut response = self
            .http
            .request(self.build(&request, url.clone(), &access, token.as_deref()))
            .await?;

        if looks_like_unauthenticated(response.status, &response.body) {
            // 401 proved the call never executed; rotating and resending is the
            // safe one-shot recovery (A wave observed expiry mid-run).
            if self.hub.rotate_after(&access).await.is_ok()
                && let Ok(fresh) = self.hub.current_access().await
            {
                let token = self.captcha_token(captcha_needed, &action, &fresh).await?;
                response = self
                    .http
                    .request(self.build(&request, url.clone(), &fresh, token.as_deref()))
                    .await
                    .map_err(|_| TransportError)?;
            }
            // A rotated success proceeds through captcha recovery; a remaining
            // authentication rejection is passed through unchanged.
            if looks_like_unauthenticated(response.status, &response.body) {
                return Ok(ApiResponse {
                    status: response.status,
                    body: response.body,
                });
            }
        }

        if captcha_needed
            && classify::is_rejection_status(response.status)
            && classify::looks_like_captcha_body(&response.body)
            && let Ok(fresh) = self.hub.current_access().await
        {
            self.captcha.invalidate(&action).await;
            if let Ok(Some(token)) = self.captcha_token(true, &action, &fresh).await {
                response = self
                    .http
                    .request(self.build(&request, url, &fresh, Some(&token)))
                    .await
                    .map_err(|_| TransportError)?;
            }
        }
        Ok(ApiResponse {
            status: response.status,
            body: response.body,
        })
    }

    async fn captcha_token(
        &self,
        needed: bool,
        action: &str,
        access: &str,
    ) -> Result<Option<String>, TransportError> {
        if !needed {
            return Ok(None);
        }
        self.captcha
            .token_for(action, access)
            .await
            .map(Some)
            .map_err(|_| TransportError)
    }
}

pub fn unauthenticated() -> ApiResponse {
    ApiResponse {
        status: 401,
        body: json!({"error": "unauthenticated", "error_code": 16, "error_description": "Authorize failed"}),
    }
}

impl ApiTransport for HttpApiTransport {
    fn send<'a>(&'a self, request: ApiRequest) -> super::TransportFuture<'a> {
        Box::pin(async move { self.send_inner(request).await })
    }
}

#[cfg(test)]
mod ba18_tests {
    use super::*;
    use crate::{
        auth::{ClockSec, Tokens, captcha::CaptchaService, tokens::RefreshContext},
        http_port::{HttpFuture, HttpResponse},
        identity::Identity,
        transport::ApiRequest,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct FixedClock;
    impl ClockSec for FixedClock {
        fn now_secs(&self) -> u64 {
            1_000
        }
    }

    struct ScriptedHttp {
        api_calls: AtomicUsize,
        captcha_calls: AtomicUsize,
    }
    impl crate::http_port::HttpPort for ScriptedHttp {
        fn request<'a>(&'a self, request: HttpRequest) -> HttpFuture<'a> {
            Box::pin(async move {
                let response = if request.url.ends_with("/v1/auth/token") {
                    HttpResponse {
                        status: 200,
                        body: json!({"access_token":"fresh", "refresh_token":"r2", "expires_in":3600}),
                        content_type: "application/json".into(),
                    }
                } else if request.url.ends_with("/v1/shield/captcha/init") {
                    let call = self.captcha_calls.fetch_add(1, Ordering::SeqCst);
                    HttpResponse {
                        status: 200,
                        body: json!({"captcha_token":format!("captcha-{call}"), "expires_in":300}),
                        content_type: "application/json".into(),
                    }
                } else {
                    let call = self.api_calls.fetch_add(1, Ordering::SeqCst);
                    match call {
                        0 => HttpResponse {
                            status: 401,
                            body: json!({"error":"unauthenticated"}),
                            content_type: "application/json".into(),
                        },
                        1 => HttpResponse {
                            status: 400,
                            body: json!({"error":"captcha_invalid"}),
                            content_type: "application/json".into(),
                        },
                        _ => HttpResponse {
                            status: 200,
                            body: json!({"ok":true}),
                            content_type: "application/json".into(),
                        },
                    }
                };
                Ok(response)
            })
        }
    }

    fn test_identity() -> Identity {
        Identity {
            client_id: "cid".into(),
            client_version: "1".into(),
            package_name: "pkg".into(),
            shield_captcha_timestamp: "1".into(),
            user_host: "user.example.invalid".into(),
            drive_host: "drive.example.invalid".into(),
            redirect_uri: "https://example.invalid/cb".into(),
            login_web_origin: None,
            login_web_client_id: None,
            captcha_salts: vec!["salt".into()],
        }
    }

    struct CaptchaScript {
        responses: std::sync::Mutex<std::collections::VecDeque<(u16, serde_json::Value)>>,
        api_calls: AtomicUsize,
        captcha_calls: AtomicUsize,
    }

    impl CaptchaScript {
        fn new(responses: Vec<(u16, serde_json::Value)>) -> Arc<Self> {
            Arc::new(Self {
                responses: std::sync::Mutex::new(responses.into()),
                api_calls: AtomicUsize::new(0),
                captcha_calls: AtomicUsize::new(0),
            })
        }
    }

    impl crate::http_port::HttpPort for CaptchaScript {
        fn request<'a>(&'a self, request: HttpRequest) -> HttpFuture<'a> {
            Box::pin(async move {
                if request.url.ends_with("/v1/shield/captcha/init") {
                    let call = self.captcha_calls.fetch_add(1, Ordering::SeqCst);
                    return Ok(HttpResponse {
                        status: 200,
                        body: json!({"captcha_token": format!("captcha-{call}"), "expires_in": 300}),
                        content_type: "application/json".into(),
                    });
                }
                self.api_calls.fetch_add(1, Ordering::SeqCst);
                let (status, body) = self
                    .responses
                    .lock()
                    .unwrap()
                    .pop_front()
                    .unwrap_or((200, json!({"ok": true})));
                Ok(HttpResponse {
                    status,
                    body,
                    content_type: "application/json".into(),
                })
            })
        }
    }

    async fn transport_for(http: Arc<dyn crate::http_port::HttpPort>) -> HttpApiTransport {
        let identity = Arc::new(test_identity());
        let hub = Arc::new(TokenHub::new(
            RefreshContext {
                http: http.clone(),
                identity: identity.clone(),
                device_id: "dev".into(),
            },
            None,
            Arc::new(FixedClock),
        ));
        hub.adopt(
            Tokens {
                access: "token".into(),
                refresh: "r1".into(),
                access_expires_at: 20_000,
                refresh_expires_at: None,
            },
            "account".into(),
        )
        .await;
        let captcha = Arc::new(CaptchaService::new(
            http.clone(),
            identity.clone(),
            "dev".into(),
            Arc::new(FixedClock),
            None,
        ));
        HttpApiTransport::new(http, &identity, "dev".into(), hub, captcha)
    }

    fn drive_get() -> ApiRequest {
        ApiRequest {
            method: "GET".into(),
            host: ApiHost::Drive,
            path: "/drive/v1/files".into(),
            segments: vec![],
            query: vec![],
            headers: vec![],
            body: None,
        }
    }

    #[tokio::test]
    async fn captcha_resend_only_on_rejection_status() {
        // A 2xx response whose body mentions captcha is a success: the token
        // is not invalidated and the request is not resent.
        let accepted_http = CaptchaScript::new(vec![(
            200,
            json!({"ok": true, "details": [{"detail": "captcha accepted"}]}),
        )]);
        let accepted = transport_for(accepted_http.clone()).await;
        let response = accepted.send(drive_get()).await.unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(accepted_http.api_calls.load(Ordering::SeqCst), 1);
        assert_eq!(accepted_http.captcha_calls.load(Ordering::SeqCst), 1);

        // A non-2xx captcha rejection invalidates the token and resends once.
        let rejected_http = CaptchaScript::new(vec![
            (
                400,
                json!({
                    "error": "captcha_invalid",
                    "error_description": "Verification failed, please try again"
                }),
            ),
            (200, json!({"ok": true})),
        ]);
        let rejected = transport_for(rejected_http.clone()).await;
        let response = rejected.send(drive_get()).await.unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(rejected_http.api_calls.load(Ordering::SeqCst), 2);
        assert_eq!(rejected_http.captcha_calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn http_401_retry_recovers_captcha_error() {
        let identity = Arc::new(test_identity());
        let http = Arc::new(ScriptedHttp {
            api_calls: AtomicUsize::new(0),
            captcha_calls: AtomicUsize::new(0),
        });
        let hub = Arc::new(TokenHub::new(
            RefreshContext {
                http: http.clone(),
                identity: identity.clone(),
                device_id: "dev".into(),
            },
            None,
            Arc::new(FixedClock),
        ));
        hub.adopt(
            Tokens {
                access: "stale".into(),
                refresh: "r1".into(),
                access_expires_at: 20_000,
                refresh_expires_at: None,
            },
            "account".into(),
        )
        .await;
        let captcha = Arc::new(CaptchaService::new(
            http.clone(),
            identity.clone(),
            "dev".into(),
            Arc::new(FixedClock),
            None,
        ));
        let transport = HttpApiTransport::new(http.clone(), &identity, "dev".into(), hub, captcha);
        let result = transport
            .send(ApiRequest {
                method: "GET".into(),
                host: ApiHost::Drive,
                path: "/drive/v1/files".into(),
                segments: vec![],
                query: vec![],
                headers: vec![],
                body: None,
            })
            .await
            .unwrap();
        assert_eq!(result.status, 200);
        assert_eq!(http.api_calls.load(Ordering::SeqCst), 3);
        assert_eq!(http.captcha_calls.load(Ordering::SeqCst), 2);
    }
}
