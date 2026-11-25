use std::{collections::HashMap, sync::Arc};

use mypikpak_core::session::{AuthLaunchTicket, AuthRemote, PortFuture, PortResult};
use mypikpak_domain::{
    error::DomainError,
    session::{AccountScope, AttemptId, CredentialRecord},
};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::{
    auth::tokens::{
        ClockSec, TokenHub, account_label, from_response, normalize_device_id,
        user_id_from_access_token,
    },
    http_port::{HttpPort, HttpRequest, HttpResponse},
    identity::Identity,
    transport::{SecretText, percent_encode},
};

const GOOGLE_ID: &str = "google.com";

/// Platform seam for the embedded authorization window (implemented in
/// `desktop`; the provider crate stays free of any window toolkit).
pub struct LoginBrowserRequest {
    pub attempt_id: String,
    pub authorization_url: String,
    pub redirect_uri: String,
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
pub fn authorization_url(identity: &Identity, provider: &str, state: &str) -> String {
    format!(
        "https://{}/v1/auth/provider/uri?client_id={}&provider_id={}&redirect_uri={}&state={}",
        identity.user_host,
        percent_encode(&identity.client_id),
        percent_encode(provider),
        percent_encode(&identity.redirect_uri),
        percent_encode(state),
    )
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

pub(crate) struct Callback {
    code: Option<String>,
    id_token: Option<String>,
}

fn percent_decode(value: &str) -> String {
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
pub(crate) fn parse_callback(
    value: &str,
    redirect: &str,
    expected_state: &str,
) -> Result<Callback, DomainError> {
    let Some(split) = value.find(['?', '#']) else {
        return Err(DomainError::AuthDenied);
    };
    if &value[..split] != redirect {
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

struct Attempt {
    expected_state: String,
    callback: Option<Result<String, DomainError>>,
}

struct AuthInner {
    http: Arc<dyn HttpPort>,
    identity: Arc<Identity>,
    device_id: String,
    hub: Arc<TokenHub>,
    clock: Arc<dyn ClockSec>,
    browser: Arc<dyn LoginBrowser>,
    attempts: Mutex<HashMap<String, Attempt>>,
}

/// Real `AuthRemote` over the LIVE-verified AUTH-02/04/05 sequence.
pub struct PikPakAuth {
    inner: Arc<AuthInner>,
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
    ) -> Self {
        Self {
            inner: Arc::new(AuthInner {
                http,
                identity,
                device_id: normalize_device_id(device_id),
                hub,
                clock,
                browser,
                attempts: Mutex::new(HashMap::new()),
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
    async fn post_json(
        &self,
        path: &str,
        body: Value,
        bearer: Option<&str>,
    ) -> Result<HttpResponse, DomainError> {
        self.request("POST", path, body, bearer).await
    }

    async fn get_json(&self, path_with_query: &str) -> Result<HttpResponse, DomainError> {
        self.request("GET", path_with_query, Value::Null, None)
            .await
    }

    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Value,
        bearer: Option<&str>,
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

    fn record_of(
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
        now: u64,
    ) -> Result<crate::auth::Tokens, DomainError> {
        let mut body = json!({
            "client_id": self.identity.client_id,
            "provider_id": GOOGLE_ID,
            "provider_redirect_uri": self.identity.redirect_uri,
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
        let inner = Arc::clone(&self.inner);
        let id = attempt_id.0.clone();
        Box::pin(async move {
            let state = state()?;
            let payload = state_payload(&state, &inner.identity.redirect_uri);
            let full_url = authorization_url(&inner.identity, GOOGLE_ID, &payload);
            let path = full_url
                .split_once("://")
                .and_then(|(_, rest)| rest.split_once('/'))
                .map(|(_, path_query)| format!("/{path_query}"))
                .ok_or(DomainError::LaunchFailed)?;
            let response = inner.get_json(&path).await?;
            if !(200..=299).contains(&response.status) {
                return Err(DomainError::LaunchFailed);
            }
            let authorization_url = authorization_target(&response.body)
                .ok_or(DomainError::LaunchFailed)?
                .to_string();
            let mut attempts = inner.attempts.lock().await;
            if attempts.len() >= 4 {
                attempts.clear();
            }
            attempts.insert(
                id.clone(),
                Attempt {
                    expected_state: payload,
                    callback: None,
                },
            );
            drop(attempts);
            let browser_return: PortFuture<'static, ()> = {
                let t = Arc::clone(&inner);
                let redirect_uri = inner.identity.redirect_uri.clone();
                Box::pin(async move {
                    let event = t.browser.open(LoginBrowserRequest {
                        attempt_id: id.clone(),
                        authorization_url,
                        redirect_uri,
                    });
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
            let callback =
                parse_callback(&url, &inner.identity.redirect_uri, &attempt.expected_state)?;
            let now = inner.clock.now_secs();
            let tokens = inner.exchange_tokens(&callback, now).await?;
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
            let _ = inner.browser.close(&id).await;
            Ok(())
        })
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
mod tests {
    use super::*;

    fn id() -> Identity {
        Identity {
            client_id: "client".into(),
            client_version: "v".into(),
            package_name: "p".into(),
            shield_captcha_timestamp: "t".into(),
            user_host: "host.example.invalid".into(),
            drive_host: "drive.example.invalid".into(),
            redirect_uri: "https://local.example.invalid/auth".into(),
            captcha_salts: vec!["s".into()],
        }
    }

    #[test]
    fn provider_uri_request_omits_pkce_like_the_live_flow() {
        let url = authorization_url(&id(), GOOGLE_ID, "state-payload");
        assert!(url.contains("provider_id=google.com"));
        assert!(url.contains("client_id=client"));
        assert!(!url.contains("code_challenge"));
        assert!(url.starts_with("https://host.example.invalid/v1/auth/provider/uri?"));
    }

    #[test]
    fn reads_uri_field_from_provider_response() {
        let v: Value = serde_json::from_str(r#"{"uri":"https://accounts.example/o"}"#).unwrap();
        assert_eq!(authorization_target(&v), Some("https://accounts.example/o"));
        let v: Value = serde_json::from_str(r#"{"data":{"url":"https://a.example/x"}}"#).unwrap();
        assert_eq!(authorization_target(&v), Some("https://a.example/x"));
        let v: Value = serde_json::from_str(r#"{"uri":"http://insecure.example"}"#).unwrap();
        assert_eq!(authorization_target(&v), None);
    }

    #[test]
    fn validates_callback_state_like_the_live_flow() {
        let state = state_payload("s", "https://local.example.invalid/auth");
        let returned_state = percent_encode(&state);
        let url =
            format!("https://local.example.invalid/auth?state={returned_state}&code=synthetic");
        assert!(parse_callback(&url, "https://local.example.invalid/auth", &state).is_ok());
        let fragment =
            format!("https://local.example.invalid/auth#state={returned_state}&code=synthetic");
        assert!(parse_callback(&fragment, "https://local.example.invalid/auth", &state).is_ok());
        // A single-encoded state is not the double-encoded one we sent.
        let single = format!("https://local.example.invalid/auth?state={state}&code=x");
        assert!(parse_callback(&single, "https://local.example.invalid/auth", &state).is_err());
        let wrong = "https://local.example.invalid/auth?state=wrong&code=x";
        assert!(parse_callback(wrong, "https://local.example.invalid/auth", &state).is_err());
        let denied = format!(
            "https://local.example.invalid/auth?state={returned_state}&error=access_denied"
        );
        assert!(parse_callback(&denied, "https://local.example.invalid/auth", &state).is_err());
        let other_target = format!("https://evil.example/auth?state={returned_state}&code=x");
        assert!(
            parse_callback(&other_target, "https://local.example.invalid/auth", &state).is_err()
        );
        let no_code = format!("https://local.example.invalid/auth?state={returned_state}");
        assert!(parse_callback(&no_code, "https://local.example.invalid/auth", &state).is_err());
    }

    #[test]
    fn state_is_hex_and_payload_carries_the_redirect() {
        let s = state().unwrap();
        assert_eq!(s.len(), 32);
        assert!(s.chars().all(|c| c.is_ascii_hexdigit()));
        let payload = state_payload("abc", "https://x.invalid/cb");
        assert!(payload.contains("%7B%22state%22"));
    }

    #[test]
    fn browser_echo_of_the_url_state_round_trips_through_parse() {
        // Exactly the chain the real flow takes: payload → provider/uri param →
        // server-embedded state in the returned Google uri → echo → verify.
        let subject = id();
        let inner_state = "deadbeef";
        let payload = state_payload(inner_state, &subject.redirect_uri);
        let url = authorization_url(&subject, GOOGLE_ID, &payload);
        let echoed_state = url.split("state=").nth(1).expect("state param present");
        let echo = format!(
            "{}?state={echoed_state}&code=synthetic-auth-code",
            subject.redirect_uri
        );
        let callback =
            parse_callback(&echo, &subject.redirect_uri, &payload).expect("echo must validate");
        assert_eq!(callback.code.as_deref(), Some("synthetic-auth-code"));
    }
}
