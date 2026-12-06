use std::{
    sync::{Arc, Mutex as StdMutex, Weak},
    time::{SystemTime, UNIX_EPOCH},
};

use mypikpak_core::session::CredentialStore;
use mypikpak_domain::{
    error::DomainError,
    session::{AccountScope, CredentialRecord},
};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::{
    auth::captcha::CaptchaService,
    http_port::{HttpPort, HttpRequest},
    identity::Identity,
    transport::SecretText,
};

/// Refresh this many seconds before the stated access expiry (official parity).
pub const REFRESH_MARGIN_SECS: u64 = 60;

pub trait ClockSec: Send + Sync {
    fn now_secs(&self) -> u64;
}

pub struct SystemClock;

impl ClockSec for SystemClock {
    fn now_secs(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Tokens {
    pub access: String,
    pub refresh: String,
    pub access_expires_at: u64,
    pub refresh_expires_at: Option<u64>,
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Tokens([REDACTED])")
    }
}

/// The API-facing form of a device identifier: the official client sends
/// `stored.split(".").pop().substring(0, 32)` and the captcha sign must cover
/// exactly this value.
pub fn normalize_device_id(stored: &str) -> String {
    stored
        .split('.')
        .next_back()
        .unwrap_or_default()
        .chars()
        .take(32)
        .collect()
}

pub fn user_id_from_access_token(access_token: &str) -> String {
    let Some(payload) = access_token.split('.').nth(1) else {
        return String::new();
    };
    let Some(bytes) = decode_base64url(payload) else {
        return String::new();
    };
    let Ok(doc) = serde_json::from_slice::<Value>(&bytes) else {
        return String::new();
    };
    doc.get("sub")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

pub(crate) fn decode_base64url(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for b in input.bytes() {
        if b == b'=' {
            break;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Session token set from a signin/provider-token response (AUTH-02).
/// `expires_in` defaults to one hour when the server omits it.
pub fn from_response(
    value: &Value,
    require_refresh: bool,
    now: u64,
) -> Result<Tokens, DomainError> {
    let access = value
        .get("access_token")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let refresh = value
        .get("refresh_token")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if access.is_empty() || (require_refresh && refresh.is_empty()) {
        return Err(DomainError::AuthDenied);
    }
    Ok(Tokens {
        access,
        refresh,
        access_expires_at: now
            + value
                .get("expires_in")
                .and_then(Value::as_u64)
                .unwrap_or(3600),
        refresh_expires_at: value
            .get("refresh_token_expires_in")
            .and_then(Value::as_u64)
            .map(|secs| now + secs),
    })
}

pub fn build_refresh_body(identity: &Identity, refresh_token: &str) -> Value {
    json!({
        "client_id": identity.client_id,
        "grant_type": "refresh_token",
        "refresh_token": refresh_token,
    })
}

/// AUTH-04 (LIVE `B1`): `invalid_grant`/4xx means the grant is gone → re-login;
/// transient statuses must never wipe a stored session.
pub fn parse_refresh_response(
    status: u16,
    value: &Value,
    previous: &Tokens,
    now: u64,
) -> Result<Tokens, DomainError> {
    if !(200..300).contains(&status) {
        return Err(match status {
            429 => DomainError::RateLimited,
            408 | 425 | 500..=599 => DomainError::NetworkFailed,
            _ => DomainError::AuthExpired,
        });
    }
    let mut tokens = from_response(value, false, now)?;
    if tokens.refresh.is_empty() {
        tokens.refresh = previous.refresh.clone();
    }
    if tokens.refresh_expires_at.is_none() {
        tokens.refresh_expires_at = previous.refresh_expires_at;
    }
    Ok(tokens)
}

pub fn looks_like_unauthenticated(status: u16, value: &Value) -> bool {
    if status == 401 {
        return true;
    }
    if (200..300).contains(&status) {
        return false;
    }
    has_unauthenticated_code(value)
}

fn has_unauthenticated_code(value: &Value) -> bool {
    let Some(obj) = value.as_object() else {
        return false;
    };
    for key in ["error", "error_code", "error_description", "message"] {
        if let Some(text) = obj.get(key).and_then(Value::as_str)
            && text.to_ascii_lowercase().contains("unauthenticated")
        {
            return true;
        }
    }
    obj.get("data").is_some_and(has_unauthenticated_code)
}

/// POST `/v1/auth/token` (refresh_token grant). Network or malformed responses
/// are `NetworkFailed` so callers keep their session.
#[allow(clippy::too_many_arguments)]
pub async fn refresh(
    http: &dyn HttpPort,
    identity: &Identity,
    device_id: &str,
    previous: &Tokens,
    now: u64,
) -> Result<Tokens, DomainError> {
    if previous
        .refresh_expires_at
        .is_some_and(|expiry| expiry <= now)
    {
        return Err(DomainError::AuthExpired);
    }
    let request = HttpRequest {
        method: "POST".into(),
        url: format!("https://{}/v1/auth/token", identity.user_host),
        headers: vec![
            ("x-device-id".into(), SecretText::new(device_id)),
            ("x-client-id".into(), SecretText::new(&identity.client_id)),
            (
                "x-client-version".into(),
                SecretText::new(&identity.client_version),
            ),
        ],
        body: Some(build_refresh_body(identity, &previous.refresh)),
    };
    let response = http
        .request(request)
        .await
        .map_err(|_| DomainError::NetworkFailed)?;
    parse_refresh_response(response.status, &response.body, previous, now)
}

/// Best-effort display name from `/v1/user/me` (ACC-01). Never blocks a login.
pub async fn account_label(
    http: &dyn HttpPort,
    identity: &Identity,
    device_id: &str,
    access_token: &str,
) -> String {
    let request = HttpRequest {
        method: "GET".into(),
        url: format!("https://{}/v1/user/me", identity.user_host),
        headers: vec![
            (
                "authorization".into(),
                SecretText::new(format!("Bearer {access_token}")),
            ),
            ("x-device-id".into(), SecretText::new(device_id)),
        ],
        body: None,
    };
    match http.request(request).await {
        Ok(response) if (200..300).contains(&response.status) => response
            .body
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        _ => String::new(),
    }
}

pub struct RefreshContext {
    pub http: Arc<dyn HttpPort>,
    pub identity: Arc<Identity>,
    pub device_id: String,
}

#[derive(Clone)]
pub struct HubAccount {
    pub tokens: Tokens,
    pub scope: AccountScope,
    pub label: String,
}

impl std::fmt::Debug for HubAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HubAccount")
            .field("tokens", &self.tokens)
            .field("scope", &self.scope)
            .field("label", &self.label)
            .finish()
    }
}

/// Single owner of the live token set. All rotations (core-driven port refresh
/// and transport-driven recovery) serialize on one lock, so the store and the
/// in-memory state never diverge.
pub struct TokenHub {
    ctx: RefreshContext,
    store: Option<Arc<dyn CredentialStore>>,
    clock: Arc<dyn ClockSec>,
    inner: Mutex<Option<HubAccount>>,
    captcha: StdMutex<Option<Weak<CaptchaService>>>,
}

impl std::fmt::Debug for TokenHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TokenHub([REDACTED])")
    }
}

impl TokenHub {
    pub fn new(
        ctx: RefreshContext,
        store: Option<Arc<dyn CredentialStore>>,
        clock: Arc<dyn ClockSec>,
    ) -> Self {
        Self {
            ctx,
            store,
            clock,
            inner: Mutex::new(None),
            captcha: StdMutex::new(None),
        }
    }

    pub async fn adopt(&self, tokens: Tokens, label: String) {
        let scope = user_id_from_access_token(&tokens.access);
        let mut inner = self.inner.lock().await;
        let changed = inner.as_ref().is_some_and(|current| current.scope != scope);
        *inner = Some(HubAccount {
            tokens,
            scope,
            label,
        });
        drop(inner);
        if changed
            && let Some(captcha) = self
                .captcha
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .as_ref()
                .and_then(Weak::upgrade)
        {
            captcha.clear();
        }
    }

    pub(crate) fn set_captcha_service(&self, captcha: &Arc<CaptchaService>) {
        *self
            .captcha
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(Arc::downgrade(captcha));
    }

    pub async fn snapshot(&self) -> Option<HubAccount> {
        self.inner.lock().await.clone()
    }

    pub async fn clear(&self) {
        *self.inner.lock().await = None;
        if let Some(store) = &self.store {
            let _ = store.clear().await;
        }
    }

    /// Access token for an outbound API call; rotates autonomously (and
    /// persists) when inside the refresh margin.
    pub async fn current_access(&self) -> Result<String, DomainError> {
        let mut inner = self.inner.lock().await;
        if inner.is_none() {
            return Err(DomainError::AuthExpired);
        }
        let now = self.clock.now_secs();
        let stale = inner.as_ref().unwrap().tokens.access_expires_at <= now + REFRESH_MARGIN_SECS;
        if stale {
            self.rotate_locked(&mut inner, true).await?;
        }
        Ok(inner.as_ref().unwrap().tokens.access.clone())
    }

    /// Transport recovery after a request proved `unauthenticated`: rotate
    /// unless another path already did (the failed call's token is stale).
    pub async fn rotate_after(&self, stale_access: &str) -> Result<(), DomainError> {
        let mut inner = self.inner.lock().await;
        if inner
            .as_ref()
            .is_some_and(|account| account.tokens.access != stale_access)
        {
            return Ok(());
        }
        self.rotate_locked(&mut inner, true).await.map(|_| ())
    }

    /// `AuthRemote::refresh_tokens` body: the hub's own rotation state wins
    /// over the caller's possibly stale input; a cold hub restores from it.
    pub async fn refresh_for_port(
        &self,
        scope: &AccountScope,
        refresh_token: &str,
    ) -> Result<CredentialRecord, DomainError> {
        let mut inner = self.inner.lock().await;
        let has_refresh = inner
            .as_ref()
            .is_some_and(|account| !account.tokens.refresh.is_empty());
        if has_refresh {
            let account = self.rotate_locked(&mut inner, false).await?;
            return Ok(to_record(&account));
        }
        let previous = Tokens {
            access: String::new(),
            refresh: refresh_token.to_owned(),
            access_expires_at: 0,
            refresh_expires_at: None,
        };
        let now = self.clock.now_secs();
        let tokens = refresh(
            &*self.ctx.http,
            &self.ctx.identity,
            &self.ctx.device_id,
            &previous,
            now,
        )
        .await?;
        let mut account = HubAccount {
            scope: pick(user_id_from_access_token(&tokens.access), scope.clone()),
            tokens,
            label: String::new(),
        };
        account.label = account_label(
            &*self.ctx.http,
            &self.ctx.identity,
            &self.ctx.device_id,
            &account.tokens.access,
        )
        .await;
        *inner = Some(account.clone());
        Ok(to_record(&account))
    }

    async fn rotate_locked(
        &self,
        inner: &mut Option<HubAccount>,
        persist: bool,
    ) -> Result<HubAccount, DomainError> {
        let account = inner.as_ref().ok_or(DomainError::AuthExpired)?.clone();
        let now = self.clock.now_secs();
        let tokens = refresh(
            &*self.ctx.http,
            &self.ctx.identity,
            &self.ctx.device_id,
            &account.tokens,
            now,
        )
        .await?;
        let next = HubAccount {
            scope: pick(user_id_from_access_token(&tokens.access), account.scope),
            tokens,
            label: account.label,
        };
        *inner = Some(next.clone());
        if persist && let Some(store) = &self.store {
            let _ = store.save(&to_record(&next)).await;
        }
        Ok(next)
    }
}

fn pick(primary: String, fallback: String) -> String {
    if primary.is_empty() {
        fallback
    } else {
        primary
    }
}

pub fn to_record(account: &HubAccount) -> CredentialRecord {
    CredentialRecord {
        account_scope: account.scope.clone(),
        account_label: account.label.clone(),
        access_token: account.tokens.access.clone(),
        refresh_token: account.tokens.refresh.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_device_id_keeps_last_segment_capped_at_32() {
        assert_eq!(
            normalize_device_id("mypikpak-install.0123456789abcdef0123456789abcdef9999"),
            "0123456789abcdef0123456789abcdef"
        );
        assert_eq!(normalize_device_id("p01-aaaa"), "p01-aaaa");
        assert_eq!(normalize_device_id("plain.short"), "short");
        assert_eq!(normalize_device_id(""), "");
    }

    #[test]
    fn user_id_from_jwt_sub_handles_padded_and_invalid() {
        let jwt = "eyJhbGciOiJub25lIn0.eyJzdWIiOiJ1c2VyLTQyIn0.sig";
        assert_eq!(user_id_from_access_token(jwt), "user-42");
        assert_eq!(user_id_from_access_token("e30=.eyJzdWIiOiJ1MSJ9.sig"), "u1");
        assert_eq!(user_id_from_access_token("not-a-jwt"), "");
        assert_eq!(user_id_from_access_token("a.!!!.c"), "");
    }

    #[test]
    fn from_response_defaults_expiry_and_requires_refresh_on_signin() {
        let tokens = from_response(
            &json!({"access_token": "a", "refresh_token": "r"}),
            true,
            1000,
        )
        .unwrap();
        assert_eq!(tokens.access_expires_at, 4600);
        assert_eq!(tokens.refresh_expires_at, None);
        let with_expiry = from_response(
            &json!({"access_token": "a", "expires_in": 60, "refresh_token_expires_in": 120}),
            false,
            1000,
        )
        .unwrap();
        assert_eq!(with_expiry.access_expires_at, 1060);
        assert_eq!(with_expiry.refresh_expires_at, Some(1120));
        assert_eq!(
            from_response(&json!({"access_token": "a"}), true, 0).err(),
            Some(DomainError::AuthDenied)
        );
    }

    #[test]
    fn refresh_response_keeps_previous_refresh_when_omitted() {
        let prev = Tokens {
            access: "old".into(),
            refresh: "keep".into(),
            access_expires_at: 100,
            refresh_expires_at: Some(9999),
        };
        let parsed = parse_refresh_response(
            200,
            &json!({"access_token": "new", "expires_in": 3600}),
            &prev,
            1000,
        )
        .unwrap();
        assert_eq!(parsed.access, "new");
        assert_eq!(parsed.refresh, "keep");
        assert_eq!(parsed.refresh_expires_at, Some(9999));
    }

    #[test]
    fn refresh_failure_maps_transient_versus_final() {
        let prev = Tokens {
            access: "a".into(),
            refresh: "r".into(),
            access_expires_at: 0,
            refresh_expires_at: None,
        };
        for status in [408u16, 425, 500, 503] {
            assert_eq!(
                parse_refresh_response(status, &json!({}), &prev, 0).err(),
                Some(DomainError::NetworkFailed),
                "{status}"
            );
        }
        // R60-B1: 429 is RateLimited — still transient for the session layer
        // (only AuthDenied/AuthExpired end the session), never a logout.
        assert_eq!(
            parse_refresh_response(429, &json!({}), &prev, 0).err(),
            Some(DomainError::RateLimited)
        );
        for status in [400u16, 401, 403] {
            assert_eq!(
                parse_refresh_response(status, &json!({"error": "invalid_grant"}), &prev, 0).err(),
                Some(DomainError::AuthExpired),
                "{status}"
            );
        }
    }

    #[test]
    fn detects_unauthenticated_like_the_official_shapes() {
        assert!(looks_like_unauthenticated(401, &Value::Null));
        assert!(looks_like_unauthenticated(
            403,
            &json!({"error": "unauthenticated"})
        ));
        assert!(looks_like_unauthenticated(
            400,
            &json!({"data": {"error_code": "UNAUTHENTICATED"}})
        ));
        assert!(!looks_like_unauthenticated(
            200,
            &json!({"error": "unauthenticated"})
        ));
        assert!(!looks_like_unauthenticated(
            403,
            &json!({"error": "captcha_invalid"})
        ));
    }
}
