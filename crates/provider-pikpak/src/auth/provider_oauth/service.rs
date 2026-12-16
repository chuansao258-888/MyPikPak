use super::super::verification::PhoneAttempt;
use super::oauth::{Callback, LoginBrowser};
use crate::{
    auth::{
        captcha::CaptchaService,
        tokens::{
            ClockSec, TokenHub, from_response, normalize_device_id, user_id_from_access_token,
        },
    },
    http_port::{HttpPort, HttpRequest, HttpResponse},
    identity::{Identity, web_config::WebConfigSource},
    transport::{SecretText, classify},
};
use mypikpak_domain::{
    error::DomainError,
    session::{CredentialRecord, OAuthProvider},
};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc};
use tokio::sync::Mutex;

pub(super) struct Attempt {
    pub(super) expected_state: String,
    pub(super) provider: OAuthProvider,
    pub(super) redirect: String,
    pub(super) alt_redirect: Option<String>,
    pub(super) callback: Option<Result<String, DomainError>>,
}

pub(in crate::auth) struct AuthInner {
    pub(in crate::auth) http: Arc<dyn HttpPort>,
    pub(in crate::auth) identity: Arc<Identity>,
    pub(in crate::auth) device_id: String,
    pub(in crate::auth) hub: Arc<TokenHub>,
    pub(in crate::auth) clock: Arc<dyn ClockSec>,
    pub(in crate::auth) browser: Arc<dyn LoginBrowser>,
    pub(in crate::auth) captcha: Arc<CaptchaService>,
    web_client_id: Mutex<Option<String>>,
    web_config: std::sync::Mutex<Option<Arc<dyn WebConfigSource>>>,
    pub(super) attempts: Mutex<HashMap<String, Attempt>>,
    pub(in crate::auth) phone_attempts: Mutex<HashMap<String, PhoneAttempt>>,
    pub(in crate::auth) device_attempts: Mutex<HashMap<String, String>>,
}

/// Real `AuthRemote` over the LIVE-verified AUTH-02/04/05 sequence.
pub struct PikPakAuth {
    pub(super) inner: Arc<AuthInner>,
}

impl std::fmt::Debug for PikPakAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PikPakAuth([REDACTED])")
    }
}

impl PikPakAuth {
    pub fn new(
        http: Arc<dyn HttpPort>,
        identity: Arc<Identity>,
        device_id: &str,
        hub: Arc<TokenHub>,
        clock: Arc<dyn ClockSec>,
        browser: Arc<dyn LoginBrowser>,
        captcha: Arc<CaptchaService>,
    ) -> Self {
        hub.set_captcha_service(&captcha);
        Self {
            inner: Arc::new(AuthInner {
                http,
                web_client_id: Mutex::new(
                    identity
                        .login_web_client_id
                        .clone()
                        .filter(|s| !s.is_empty()),
                ),
                web_config: std::sync::Mutex::new(None),
                identity,
                device_id: normalize_device_id(device_id),
                hub,
                clock,
                browser,
                captcha,
                attempts: Mutex::new(HashMap::new()),
                phone_attempts: Mutex::new(HashMap::new()),
                device_attempts: Mutex::new(HashMap::new()),
            }),
        }
    }

    pub fn set_web_config(&self, source: Arc<dyn WebConfigSource>) {
        *self.inner.web_config.lock().unwrap() = Some(source);
    }

    /// Desktop logout hook: server-side revoke of the live session token
    /// (AUTH-05), then full local state clear. Best-effort network.
    pub async fn revoke_and_clear(&self) {
        if let Some(account) = self.inner.hub.snapshot().await {
            let _ = self.inner.revoke_access(&account.tokens.access).await;
        }
        self.inner.hub.clear().await;
        self.inner.captcha.clear();
    }

    pub fn hub(&self) -> &Arc<TokenHub> {
        &self.inner.hub
    }
}

impl AuthInner {
    pub(super) async fn apple_web_client_id(&self) -> Result<String, DomainError> {
        if let Some(existing) = self.web_client_id.lock().await.as_ref() {
            return Ok(existing.clone());
        }
        let login_url = self
            .identity
            .login_web_origin
            .as_deref()
            .ok_or(DomainError::IdentityUnavailable)?;
        let source = self
            .web_config
            .lock()
            .unwrap()
            .clone()
            .ok_or(DomainError::AppleWebConfigUnavailable)?;
        let resolved = source.resolve_client_id(login_url).await?;
        if resolved.is_empty() {
            return Err(DomainError::AppleWebConfigUnavailable);
        }
        *self.web_client_id.lock().await = Some(resolved.clone());
        Ok(resolved)
    }

    pub(in crate::auth) async fn post_json(
        &self,
        path: &str,
        body: Value,
        bearer: Option<&str>,
    ) -> Result<HttpResponse, DomainError> {
        self.post_json_captcha(path, body, bearer, None).await
    }

    /// LGN-03/LGN-04: the official wrapper sends the solved captcha token as
    /// the `x-captcha-token` header (verified statically in 2.16.1).
    pub(in crate::auth) async fn post_json_captcha(
        &self,
        path: &str,
        body: Value,
        bearer: Option<&str>,
        captcha: Option<&str>,
    ) -> Result<HttpResponse, DomainError> {
        self.request("POST", path, body, bearer, captcha).await
    }

    pub(super) async fn get_json(
        &self,
        path_with_query: &str,
    ) -> Result<HttpResponse, DomainError> {
        self.request("GET", path_with_query, Value::Null, None, None)
            .await
    }

    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Value,
        bearer: Option<&str>,
        captcha: Option<&str>,
    ) -> Result<HttpResponse, DomainError> {
        let mut headers = vec![
            ("x-device-id".into(), SecretText::new(&self.device_id)),
            (
                "x-client-id".into(),
                SecretText::new(&self.identity.client_id),
            ),
            (
                "x-client-version".into(),
                SecretText::new(&self.identity.client_version),
            ),
        ];
        if let Some(access) = bearer {
            headers.push((
                "authorization".into(),
                SecretText::new(format!("Bearer {access}")),
            ));
        }
        if let Some(token) = captcha {
            headers.push(("x-captcha-token".into(), SecretText::new(token)));
        }
        let request = HttpRequest {
            method: method.into(),
            url: format!("https://{}{}", self.identity.user_host, path),
            headers,
            body: (method != "GET").then_some(body),
        };
        self.http
            .request(request)
            .await
            .map_err(|_| DomainError::NetworkFailed)
    }

    pub(super) async fn revoke_access(&self, access: &str) -> Result<(), DomainError> {
        let response = self
            .post_json("/v1/auth/revoke", json!({"token": access}), Some(access))
            .await?;
        // AUTH-05 (LIVE `C3`): 200 `{}`; an already-dead token is success too.
        let signal = classify::signal_from_body(response.status, &response.body);
        if classify::is_success(&signal) || classify::is_client_status(response.status) {
            Ok(())
        } else {
            Err(classify::map_signal(
                &signal,
                false,
                classify::ErrorPolicy::NetworkFailed,
            ))
        }
    }

    pub(in crate::auth) fn record_of(
        &self,
        tokens: &crate::auth::Tokens,
        label: String,
    ) -> Result<CredentialRecord, DomainError> {
        let scope = user_id_from_access_token(&tokens.access);
        if scope.is_empty() {
            return Err(DomainError::AuthDenied);
        }
        Ok(CredentialRecord {
            account_scope: scope,
            account_label: label,
            access_token: tokens.access.clone(),
            refresh_token: tokens.refresh.clone(),
        })
    }

    pub(super) async fn exchange_tokens(
        &self,
        callback: &Callback,
        provider: OAuthProvider,
        redirect: &str,
        now: u64,
    ) -> Result<crate::auth::Tokens, DomainError> {
        let client_id = if provider == OAuthProvider::Apple {
            self.apple_web_client_id().await?
        } else {
            self.identity.client_id.clone()
        };
        let mut body = json!({
            "client_id": client_id,
            "provider_id": provider.provider_id(),
            "provider_redirect_uri": redirect,
        });
        if let Some(code) = &callback.code {
            body["provider_code"] = Value::String(code.clone());
        } else if let Some(id_token) = &callback.id_token {
            body["provider_id_token"] = Value::String(id_token.clone());
        }
        let response = self
            .post_json("/v1/auth/provider/token", body, None)
            .await?;
        classify::require_success(
            response.status,
            &response.body,
            classify::ErrorPolicy::AuthDenied,
        )?;
        // LIVE: provider/token may already carry the session token set.
        if let Ok(tokens) = from_response(&response.body, true, now) {
            return Ok(tokens);
        }
        let provider_token = response
            .body
            .get("provider_token")
            .and_then(Value::as_str)
            .filter(|token| !token.is_empty())
            .ok_or(DomainError::AuthDenied)?;
        let response = self
            .post_json(
                "/v1/auth/signin/with/provider",
                json!({"client_id": client_id, "provider_token": provider_token}),
                None,
            )
            .await?;
        classify::require_success(
            response.status,
            &response.body,
            classify::ErrorPolicy::AuthDenied,
        )?;
        from_response(&response.body, true, now)
    }
}
