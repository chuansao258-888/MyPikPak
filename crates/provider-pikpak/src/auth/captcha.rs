use std::{
    collections::HashMap,
    sync::atomic::{AtomicU64, Ordering},
    sync::{Arc, Mutex as StdMutex, Weak},
};

use mypikpak_core::session::PortFuture;
use mypikpak_domain::error::DomainError;
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::{
    auth::{
        provider_oauth::{percent_decode, state as random_state},
        tokens::{ClockSec, user_id_from_access_token},
    },
    http_port::{HttpPort, HttpRequest},
    identity::Identity,
    signing::captcha_sign,
    transport::{SecretText, percent_encode},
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

/// DIAG-2: records one captcha line per token that was not served from cache.
/// The action id is a code-authored `METHOD:path` pair (see [`action`]); a value
/// that is not a plain method/path token degrades to its method alone.
fn record_wait(action: &str, lock_wait_ms: u64, init_ms: u64, hit_after_lock: bool) {
    let plain = action.len() <= 128
        && action
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, ':' | '/' | '.' | '_' | '-'));
    let label = if plain {
        action.to_owned()
    } else {
        action.split(':').next().unwrap_or_default().to_owned()
    };
    crate::api_diag::record(format!(
        "api captcha action={label} lock_wait_ms={lock_wait_ms} init_ms={init_ms} hit_after_lock={hit_after_lock}"
    ));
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

pub fn parse_init_response(status: u16, doc: &Value) -> Result<InitOutcome, DomainError> {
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
        return Ok(InitOutcome::Token {
            token: token.to_string(),
            expires_in,
        });
    }
    // CAP-01: risk control answers with an interactive challenge page instead
    // of a token (official `_refreshCaptchaToken` `url` branch).
    if let Some(url) = doc
        .get("url")
        .and_then(Value::as_str)
        .filter(|url| !url.is_empty())
    {
        return Ok(InitOutcome::Challenge {
            url: url.to_string(),
        });
    }
    Err(DomainError::NetworkFailed)
}

#[derive(Debug, PartialEq)]
pub enum InitOutcome {
    Token { token: String, expires_in: u64 },
    Challenge { url: String },
}

/// Platform seam for CAP-01 (implemented in `desktop` as an InPrivate window,
/// mirroring the AUTH-02 login browser): open the challenge, intercept the
/// navigation to the redirect target and hand the final URL back, or report
/// that the user dismissed the window.
pub struct ChallengeRequest {
    /// Random per-challenge value; doubles as the platform window label and
    /// the `state` the redirect must echo back.
    pub state: String,
    /// Challenge URL with `redirect_uri` and `state` already appended (R7).
    pub url: String,
    pub redirect_uri: String,
}

pub enum ChallengeOutcome {
    /// The webview reached the redirect target; the query carries the answer.
    Completed(String),
    /// The user closed the challenge window before finishing.
    Cancelled,
}

pub trait ChallengeSolver: Send + Sync {
    fn solve(&self, request: ChallengeRequest) -> PortFuture<'static, ChallengeOutcome>;
}

/// Ruling R7 (official `_viewCaptchaUrl`, verified statically in 2.16.1): the
/// challenge page is opened with `&redirect_uri=<cb>&state=<s>` appended; the
/// solved token arrives as query parameters on a navigation to the redirect.
pub fn challenge_url(url: &str, redirect_uri: &str, state: &str) -> String {
    let sep = if url.contains('?') { '&' } else { '?' };
    format!(
        "{url}{sep}redirect_uri={}&state={}",
        percent_encode(redirect_uri),
        percent_encode(state)
    )
}

/// Extracts `captcha_token` + `expires_in` from the intercepted redirect URL.
/// The official client only prefix-matches the redirect; we additionally
/// require the state to echo back (R7 ruling) and reject an empty answer.
pub fn parse_challenge_callback(
    value: &str,
    redirect: &str,
    expected_state: &str,
) -> Result<(String, u64), DomainError> {
    let Some(split) = value.find(['?', '#']) else {
        return Err(DomainError::NetworkFailed);
    };
    if !value[..split].starts_with(redirect) {
        return Err(DomainError::NetworkFailed);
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
        return Err(DomainError::NetworkFailed);
    }
    let token = pairs
        .get("captcha_token")
        .filter(|token| !token.is_empty())
        .cloned()
        .ok_or(DomainError::NetworkFailed)?;
    let expires_in = pairs
        .get("expires_in")
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|secs| *secs > 0)
        .ok_or(DomainError::NetworkFailed)?;
    Ok((token, expires_in))
}

/// LIVE 2026-12-15: the server answers `{"error":"captcha_invalid", "error_description":"<plain prose>"}`;
/// the prose need not mention captcha, so every reason field is checked, not only the first one.
pub fn looks_like_captcha_error(doc: &Value) -> bool {
    let Some(obj) = doc.as_object() else {
        return false;
    };
    ["error", "error_code", "error_description", "message"]
        .iter()
        .any(|key| {
            obj.get(*key)
                .and_then(Value::as_str)
                .is_some_and(|value| value.to_ascii_lowercase().contains("captcha"))
        })
        || obj.get("data").is_some_and(looks_like_captcha_error)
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
    challenge: Option<Arc<dyn ChallengeSolver>>,
    entries: StdMutex<HashMap<String, Entry>>,
    flights: StdMutex<HashMap<String, Weak<Mutex<()>>>>,
    generation: AtomicU64,
}

fn meta_is_empty(meta: &Value) -> bool {
    match meta {
        Value::Null => true,
        Value::Object(map) => map.is_empty(),
        _ => false,
    }
}

/// Official caches per `(action, meta)` pair; an empty meta keeps the bare
/// action key so the long-standing per-action cache behavior is unchanged.
fn cache_key(action: &str, meta: Option<&Value>) -> String {
    match meta {
        Some(meta) if !meta_is_empty(meta) => format!("{action}\u{1}{meta}"),
        _ => action.to_string(),
    }
}

impl CaptchaService {
    pub fn new(
        http: Arc<dyn HttpPort>,
        identity: Arc<Identity>,
        device_id: String,
        clock: Arc<dyn ClockSec>,
        challenge: Option<Arc<dyn ChallengeSolver>>,
    ) -> Self {
        Self {
            http,
            identity,
            device_id,
            clock,
            challenge,
            entries: StdMutex::new(HashMap::new()),
            flights: StdMutex::new(HashMap::new()),
            generation: AtomicU64::new(0),
        }
    }

    pub async fn token_for(&self, action: &str, access_token: &str) -> Result<String, DomainError> {
        self.token_for_meta(action, access_token, None).await
    }

    /// CAP-01 login flows: the official sends the account-shaped key
    /// (`phone_number` / `email` / `username`) inside the init meta.
    pub async fn token_for_meta(
        &self,
        action: &str,
        access_token: &str,
        meta: Option<&Value>,
    ) -> Result<String, DomainError> {
        let key = cache_key(action, meta);
        if let Some(token) = self.cached_token(&key) {
            return Ok(token);
        }
        // DIAG-2: reaching here means no cached token served this call, so its
        // single-flight wait and init cost are recorded (never the token).
        let waited = std::time::Instant::now();
        let flight = self.flight_lock(&key);
        let _guard = flight.lock().await;
        let lock_wait_ms = waited.elapsed().as_millis() as u64;
        if let Some(token) = self.cached_token(&key) {
            record_wait(action, lock_wait_ms, 0, true);
            return Ok(token);
        }
        let previous = self
            .entries
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&key)
            .map(|entry| entry.token.clone())
            .unwrap_or_default();
        let generation = self.generation.load(Ordering::Acquire);
        let init_started = std::time::Instant::now();
        let initiated = self.init(action, access_token, &previous, meta).await;
        record_wait(
            action,
            lock_wait_ms,
            init_started.elapsed().as_millis() as u64,
            false,
        );
        let (token, expires_in) = match initiated {
            Ok(result) => result,
            Err(error) => {
                self.entries
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .remove(&key);
                return Err(error);
            }
        };
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if self.generation.load(Ordering::Acquire) == generation {
            entries.insert(
                key,
                Entry {
                    token: token.clone(),
                    expires_at: self
                        .clock
                        .now_secs()
                        .saturating_add(expires_in.saturating_sub(30)),
                },
            );
        }
        Ok(token)
    }

    pub async fn invalidate(&self, action: &str) {
        self.entries
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(action);
    }

    pub async fn invalidate_meta(&self, action: &str, meta: &Value) {
        self.entries
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&cache_key(action, Some(meta)));
    }

    pub fn clear(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.entries
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
    }

    fn cached_token(&self, key: &str) -> Option<String> {
        let now = self.clock.now_secs();
        self.entries
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(key)
            .filter(|entry| entry.expires_at > now)
            .map(|entry| entry.token.clone())
    }

    fn flight_lock(&self, key: &str) -> Arc<Mutex<()>> {
        let mut flights = self
            .flights
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        flights.retain(|_, weak| weak.strong_count() > 0);
        match flights.get(key).and_then(Weak::upgrade) {
            Some(existing) => existing,
            None => {
                let fresh = Arc::new(Mutex::new(()));
                flights.insert(key.to_owned(), Arc::downgrade(&fresh));
                fresh
            }
        }
    }

    async fn init(
        &self,
        action: &str,
        access_token: &str,
        previous_token: &str,
        meta: Option<&Value>,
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
            body: Some(init_body_with_meta(
                &self.identity,
                &self.device_id,
                access_token,
                action,
                previous_token,
                meta,
            )),
        };
        let response = self
            .http
            .request(request)
            .await
            .map_err(|_| DomainError::NetworkFailed)?;
        match parse_init_response(response.status, &response.body)? {
            InitOutcome::Token { token, expires_in } => Ok((token, expires_in)),
            InitOutcome::Challenge { url } => self.solve_challenge(url).await,
        }
    }

    /// CAP-01 (R7): open the challenge in the platform window, then read the
    /// token back from the intercepted redirect. Closing the window fails the
    /// attempt with `CaptchaCancelled`; an answer that does not carry our
    /// state is rejected without a retry.
    async fn solve_challenge(&self, url: String) -> Result<(String, u64), DomainError> {
        let solver = self.challenge.as_ref().ok_or(DomainError::NetworkFailed)?;
        let state = random_state()?;
        let redirect_uri = self.identity.redirect_uri.clone();
        let outcome = solver
            .solve(ChallengeRequest {
                redirect_uri: redirect_uri.clone(),
                state: state.clone(),
                url: challenge_url(&url, &redirect_uri, &state),
            })
            .await;
        match outcome {
            ChallengeOutcome::Completed(final_url) => {
                parse_challenge_callback(&final_url, &redirect_uri, &state)
            }
            ChallengeOutcome::Cancelled => Err(DomainError::CaptchaCancelled),
        }
    }
}

fn init_body_with_meta(
    identity: &Identity,
    device_id: &str,
    access_token: &str,
    action: &str,
    previous_token: &str,
    meta: Option<&Value>,
) -> Value {
    let mut body = build_init_body(identity, device_id, access_token, action, previous_token);
    if let Some(extra) = meta.and_then(Value::as_object)
        && let Some(base) = body["meta"].as_object_mut()
    {
        base.extend(extra.clone());
    }
    body
}

#[cfg(test)]
#[path = "captcha_tests.rs"]
mod tests;
