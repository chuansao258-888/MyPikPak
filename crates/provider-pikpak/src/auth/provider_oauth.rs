use std::{collections::HashMap, sync::Arc};

use mypikpak_core::session::{
    AuthLaunchTicket, AuthRemote, DeviceLoginPoll, DeviceLoginTicket, PortFuture, PortResult,
};
use mypikpak_domain::{
    error::DomainError,
    session::{AccountScope, AttemptId, CredentialRecord, OAuthProvider},
};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use super::verification::PhoneAttempt;
use crate::{
    auth::{
        captcha::CaptchaService,
        tokens::{
            ClockSec, TokenHub, account_label, from_response, normalize_device_id,
            user_id_from_access_token,
        },
    },
    http_port::{HttpPort, HttpRequest, HttpResponse},
    identity::Identity,
    transport::{SecretText, percent_encode},
};

/// Platform seam for the embedded authorization window (implemented in
/// `desktop`; the provider crate stays free of any window toolkit).
pub struct LoginBrowserRequest {
    pub attempt_id: String,
    pub authorization_url: String,
    pub redirect_uri: String,
    /// R11: the other accepted redirect shape (native vs web origin); the
    /// window intercepts navigations to either.
    pub alt_redirect_uri: Option<String>,
    pub provider: OAuthProvider,
}

pub enum LoginBrowserEvent {
    /// Final address-bar URL at the redirect target (query or fragment).
    Callback(String),
    /// The user dismissed the window before completing the flow.
    Cancelled,
}

pub trait LoginBrowser: Send + Sync {
    fn open(&self, request: LoginBrowserRequest) -> PortFuture<'static, LoginBrowserEvent>;
    fn close<'a>(&'a self, attempt_id: &'a str) -> PortResult<'a, ()>;
}

pub fn state() -> Result<String, DomainError> {
    let mut bytes = [0u8; 16];
    getrandom::getrandom(&mut bytes).map_err(|_| DomainError::LaunchFailed)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub fn state_payload(state: &str, redirect: &str) -> String {
    percent_encode(&format!(
        r#"{{"state":"{state}","redirect_uri":"{redirect}"}}"#
    ))
}

/// AUTH-02 (LIVE 2026-11-25): the URI request is sent WITHOUT PKCE — PikPak's
/// server exchanges the code itself and never sees a client-side verifier
/// (a `code_challenge` makes `provider/token` answer 4xx).
pub fn authorization_url(
    identity: &Identity,
    provider: &str,
    state: &str,
    redirect_uri: &str,
) -> String {
    format!(
        "https://{}/v1/auth/provider/uri?client_id={}&provider_id={}&redirect_uri={}&state={}",
        identity.user_host,
        percent_encode(&identity.client_id),
        percent_encode(provider),
        percent_encode(redirect_uri),
        percent_encode(state),
    )
}

/// R11: Google keeps the LIVE-verified native redirect; Facebook/Apple only
/// accept redirects registered for the official login page's web origin.
fn redirect_for(identity: &Identity, provider: OAuthProvider) -> Result<String, DomainError> {
    match provider {
        OAuthProvider::Google => Ok(identity.redirect_uri.clone()),
        OAuthProvider::Facebook | OAuthProvider::Apple => identity
            .login_web_origin
            .clone()
            .ok_or(DomainError::IdentityUnavailable),
    }
}

pub fn authorization_target(value: &Value) -> Option<&str> {
    let root = value
        .get("data")
        .filter(|data| data.is_object())
        .unwrap_or(value);
    ["uri", "url"]
        .iter()
        .find_map(|key| root.get(*key).and_then(Value::as_str))
        .filter(|url| url.starts_with("https://"))
}

pub struct Callback {
    pub code: Option<String>,
    pub id_token: Option<String>,
}

pub(super) fn percent_decode(value: &str) -> String {
    let mut out = Vec::with_capacity(value.len());
    let bytes = value.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(byte) = u8::from_str_radix(&value[i + 1..i + 3], 16)
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The browser hands back the final address-bar URL; only a redirect-target
/// and state match proves it belongs to this attempt.
pub fn parse_callback(
    value: &str,
    redirect: &str,
    expected_state: &str,
) -> Result<Callback, DomainError> {
    let Some(split) = value.find(['?', '#']) else {
        return Err(DomainError::AuthDenied);
    };
    // A bare-origin web redirect comes back with a trailing slash.
    if value[..split].trim_end_matches('/') != redirect.trim_end_matches('/') {
        return Err(DomainError::AuthDenied);
    }
    let pairs = value[split + 1..]
        .split('&')
        .filter_map(|part| part.split_once('='))
        .map(|(key, val)| (percent_decode(key), percent_decode(val)))
        .collect::<HashMap<_, _>>();
    if !pairs
        .get("state")
        .is_some_and(|state| state == expected_state)
    {
        return Err(DomainError::AuthDenied);
    }
    if pairs.contains_key("error") {
        return Err(DomainError::AuthDenied);
    }
    let code = pairs.get("code").filter(|code| !code.is_empty()).cloned();
    let id_token = pairs
        .get("id_token")
        .filter(|token| !token.is_empty())
        .cloned();
    if code.is_none() && id_token.is_none() {
        return Err(DomainError::AuthDenied);
    }
    Ok(Callback { code, id_token })
}

// The web page owns its state; the browser attempt and redirect target fence
// this handoff. Only a complete PikPak session token pair is identified here.
fn web_handoff_tokens(
    value: &str,
    redirect: &str,
    now: u64,
) -> Result<crate::auth::Tokens, DomainError> {
    let split = value.find(['?', '#']).ok_or(DomainError::AuthDenied)?;
    let target = &value[..split];
    let base = redirect.trim_end_matches('/');
    if target != base
        && !target
            .strip_prefix(base)
            .is_some_and(|suffix| suffix.starts_with('/'))
    {
        return Err(DomainError::AuthDenied);
    }
    let pairs: HashMap<_, _> = value[split + 1..]
        .split(['&', '#', '?'])
        .filter_map(|part| part.split_once('='))
        .map(|(key, val)| (percent_decode(key), percent_decode(val)))
        .collect();
    if pairs.contains_key("error") {
        return Err(DomainError::AuthDenied);
    }
    let mut body = serde_json::Map::new();
    for key in ["access_token", "refresh_token"] {
        if let Some(value) = pairs.get(key) {
            body.insert(key.into(), Value::String(value.clone()));
        }
    }
    for key in ["expires_in", "refresh_token_expires_in"] {
        if let Some(value) = pairs.get(key).and_then(|value| value.parse::<u64>().ok()) {
            body.insert(key.into(), json!(value));
        }
    }
    from_response(&Value::Object(body), true, now)
}

/// Shared shape guard for auth response fields the flow cannot proceed without.
pub(super) fn required_str(root: &Value, key: &str) -> Result<String, DomainError> {
    root.get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or(DomainError::AuthDenied)
}

struct Attempt {
    expected_state: String,
    provider: OAuthProvider,
    redirect: String,
    alt_redirect: Option<String>,
    callback: Option<Result<String, DomainError>>,
}

pub(super) struct AuthInner {
    pub(super) http: Arc<dyn HttpPort>,
    pub(super) identity: Arc<Identity>,
    pub(super) device_id: String,
    pub(super) hub: Arc<TokenHub>,
    pub(super) clock: Arc<dyn ClockSec>,
    pub(super) browser: Arc<dyn LoginBrowser>,
    pub(super) captcha: Arc<CaptchaService>,
    attempts: Mutex<HashMap<String, Attempt>>,
    pub(super) phone_attempts: Mutex<HashMap<String, PhoneAttempt>>,
    pub(super) device_attempts: Mutex<HashMap<String, String>>,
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
        Self {
            inner: Arc::new(AuthInner {
                http,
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

    /// Desktop logout hook: server-side revoke of the live session token
    /// (AUTH-05), then full local state clear. Best-effort network.
    pub async fn revoke_and_clear(&self) {
        if let Some(account) = self.inner.hub.snapshot().await {
            let _ = self.inner.revoke_access(&account.tokens.access).await;
        }
        self.inner.hub.clear().await;
    }

    pub fn hub(&self) -> &Arc<TokenHub> {
        &self.inner.hub
    }
}

impl AuthInner {
    pub(super) async fn post_json(
        &self,
        path: &str,
        body: Value,
        bearer: Option<&str>,
    ) -> Result<HttpResponse, DomainError> {
        self.post_json_captcha(path, body, bearer, None).await
    }

    /// LGN-03/LGN-04: the official wrapper sends the solved captcha token as
    /// the `x-captcha-token` header (verified statically in 2.16.1).
    pub(super) async fn post_json_captcha(
        &self,
        path: &str,
        body: Value,
        bearer: Option<&str>,
        captcha: Option<&str>,
    ) -> Result<HttpResponse, DomainError> {
        self.request("POST", path, body, bearer, captcha).await
    }

    async fn get_json(&self, path_with_query: &str) -> Result<HttpResponse, DomainError> {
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

    async fn revoke_access(&self, access: &str) -> Result<(), DomainError> {
        let response = self
            .post_json("/v1/auth/revoke", json!({"token": access}), Some(access))
            .await?;
        // AUTH-05 (LIVE `C3`): 200 `{}`; an already-dead token is success too.
        match response.status {
            200..=299 | 400..=499 => Ok(()),
            _ => Err(DomainError::NetworkFailed),
        }
    }

    pub(super) fn record_of(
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

    async fn exchange_tokens(
        &self,
        callback: &Callback,
        provider: OAuthProvider,
        redirect: &str,
        now: u64,
    ) -> Result<crate::auth::Tokens, DomainError> {
        let mut body = json!({
            "client_id": self.identity.client_id,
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
        if !(200..=299).contains(&response.status) {
            return Err(DomainError::AuthDenied);
        }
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
                json!({"client_id": self.identity.client_id, "provider_token": provider_token}),
                None,
            )
            .await?;
        if !(200..=299).contains(&response.status) {
            return Err(DomainError::AuthDenied);
        }
        from_response(&response.body, true, now)
    }
}

impl AuthRemote for PikPakAuth {
    fn begin_login<'a>(&'a self, attempt_id: &'a AttemptId) -> PortResult<'a, AuthLaunchTicket> {
        self.begin_provider_login(attempt_id, OAuthProvider::Google)
    }

    fn begin_provider_login<'a>(
        &'a self,
        attempt_id: &'a AttemptId,
        provider: OAuthProvider,
    ) -> PortResult<'a, AuthLaunchTicket> {
        let inner = Arc::clone(&self.inner);
        let id = attempt_id.0.clone();
        Box::pin(async move {
            let redirect = redirect_for(&inner.identity, provider)?;
            let alt_redirect = match provider {
                OAuthProvider::Google => inner.identity.login_web_origin.clone(),
                OAuthProvider::Facebook | OAuthProvider::Apple => {
                    Some(inner.identity.redirect_uri.clone())
                }
            };
            let state = state()?;
            let payload = state_payload(&state, &redirect);
            let authorization_url = match provider {
                OAuthProvider::Google => {
                    let full_url = authorization_url(
                        &inner.identity,
                        provider.provider_id(),
                        &payload,
                        &redirect,
                    );
                    let path = full_url
                        .split_once("://")
                        .and_then(|(_, rest)| rest.split_once('/'))
                        .map(|(_, path_query)| format!("/{path_query}"))
                        .ok_or(DomainError::LaunchFailed)?;
                    let response = inner.get_json(&path).await?;
                    if !(200..=299).contains(&response.status) {
                        return Err(DomainError::LaunchFailed);
                    }
                    authorization_target(&response.body)
                        .ok_or(DomainError::LaunchFailed)?
                        .to_string()
                }
                OAuthProvider::Apple | OAuthProvider::Facebook => redirect.clone(),
            };
            let mut attempts = inner.attempts.lock().await;
            if attempts.len() >= 4 {
                attempts.clear();
            }
            attempts.insert(
                id.clone(),
                Attempt {
                    expected_state: payload,
                    provider,
                    redirect: redirect.clone(),
                    alt_redirect: alt_redirect.clone(),
                    callback: None,
                },
            );
            drop(attempts);
            let browser_return: PortFuture<'static, ()> = {
                let t = Arc::clone(&inner);
                let request = LoginBrowserRequest {
                    attempt_id: id.clone(),
                    authorization_url,
                    redirect_uri: redirect,
                    alt_redirect_uri: alt_redirect,
                    provider,
                };
                Box::pin(async move {
                    let event = t.browser.open(request);
                    let outcome = match event.await {
                        LoginBrowserEvent::Callback(url) => Ok(url),
                        LoginBrowserEvent::Cancelled => Err(DomainError::AuthDenied),
                    };
                    if let Some(attempt) = t.attempts.lock().await.get_mut(&id) {
                        attempt.callback = Some(outcome);
                    }
                })
            };
            Ok(AuthLaunchTicket { browser_return })
        })
    }

    fn verify_login<'a>(&'a self, attempt_id: &'a AttemptId) -> PortResult<'a, CredentialRecord> {
        let inner = Arc::clone(&self.inner);
        let id = attempt_id.0.clone();
        Box::pin(async move {
            let Some(attempt) = inner.attempts.lock().await.remove(&id) else {
                return Err(DomainError::Cancelled);
            };
            let url = attempt.callback.ok_or(DomainError::AuthDenied)??;
            let now = inner.clock.now_secs();
            let tokens = match attempt.provider {
                OAuthProvider::Google => {
                    let mut redirects = vec![attempt.redirect.as_str()];
                    if let Some(alt) = &attempt.alt_redirect {
                        redirects.push(alt);
                    }
                    let callback = redirects
                        .iter()
                        .find_map(|redirect| {
                            parse_callback(&url, redirect, &attempt.expected_state).ok()
                        })
                        .ok_or(DomainError::AuthDenied)?;
                    inner
                        .exchange_tokens(&callback, attempt.provider, &attempt.redirect, now)
                        .await?
                }
                OAuthProvider::Apple | OAuthProvider::Facebook => {
                    let native = attempt
                        .alt_redirect
                        .as_deref()
                        .ok_or(DomainError::AuthDenied)?;
                    web_handoff_tokens(&url, native, now)
                        .or_else(|_| web_handoff_tokens(&url, &attempt.redirect, now))?
                }
            };
            let label = account_label(
                &*inner.http,
                &inner.identity,
                &inner.device_id,
                &tokens.access,
            )
            .await;
            let record = inner.record_of(&tokens, label.clone())?;
            inner.hub.adopt(tokens, label).await;
            Ok(record)
        })
    }

    fn cancel_login<'a>(&'a self, attempt_id: &'a AttemptId) -> PortResult<'a, ()> {
        let inner = Arc::clone(&self.inner);
        let id = attempt_id.0.clone();
        Box::pin(async move {
            inner.attempts.lock().await.remove(&id);
            inner.phone_attempts.lock().await.remove(&id);
            inner.device_attempts.lock().await.remove(&id);
            let _ = inner.browser.close(&id).await;
            Ok(())
        })
    }

    fn sign_in_password<'a>(
        &'a self,
        username: &'a str,
        password: &'a str,
    ) -> PortResult<'a, CredentialRecord> {
        Box::pin(self.inner.sign_in_password(username, password))
    }

    fn send_phone_code<'a>(
        &'a self,
        attempt_id: &'a AttemptId,
        phone: &'a str,
    ) -> PortResult<'a, ()> {
        Box::pin(self.inner.send_phone_code(attempt_id, phone))
    }

    fn sign_in_phone_code<'a>(
        &'a self,
        attempt_id: &'a AttemptId,
        code: &'a str,
    ) -> PortResult<'a, CredentialRecord> {
        Box::pin(self.inner.sign_in_phone_code(attempt_id, code))
    }

    fn begin_device_login<'a>(
        &'a self,
        attempt_id: &'a AttemptId,
    ) -> PortResult<'a, DeviceLoginTicket> {
        Box::pin(self.inner.begin_device_login(attempt_id))
    }

    fn poll_device_login<'a>(
        &'a self,
        attempt_id: &'a AttemptId,
    ) -> PortResult<'a, DeviceLoginPoll> {
        Box::pin(self.inner.poll_device_login(attempt_id))
    }

    fn refresh_tokens<'a>(
        &'a self,
        scope: &'a AccountScope,
        refresh_token: &'a str,
    ) -> PortResult<'a, CredentialRecord> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move { inner.hub.refresh_for_port(scope, refresh_token).await })
    }

    fn revoke_tokens<'a>(
        &'a self,
        _scope: &'a AccountScope,
        access_token: &'a str,
    ) -> PortResult<'a, ()> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move { inner.revoke_access(access_token).await })
    }
}

#[cfg(test)]
#[path = "provider_oauth_tests.rs"]
mod tests;
