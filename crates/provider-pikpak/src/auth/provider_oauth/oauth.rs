use crate::{identity::Identity, transport::percent_encode};
use mypikpak_core::session::{PortFuture, PortResult};
use mypikpak_domain::{error::DomainError, session::OAuthProvider};
use serde_json::Value;
use std::collections::HashMap;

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
    crate::platform::random::fill(&mut bytes).map_err(|_| DomainError::LaunchFailed)?;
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
    let client_id = if provider == OAuthProvider::Apple.provider_id() {
        identity.login_web_client_id.as_deref().unwrap_or("")
    } else {
        &identity.client_id
    };
    authorization_url_with_client_id(identity, provider, state, redirect_uri, client_id)
}

pub(super) fn authorization_url_with_client_id(
    identity: &Identity,
    provider: &str,
    state: &str,
    redirect_uri: &str,
    client_id: &str,
) -> String {
    format!(
        "https://{}/v1/auth/provider/uri?client_id={}&provider_id={}&redirect_uri={}&state={}",
        identity.user_host,
        percent_encode(client_id),
        percent_encode(provider),
        percent_encode(redirect_uri),
        percent_encode(state),
    )
}

/// R11: Google keeps the LIVE-verified native redirect; Facebook/Apple only
/// accept redirects registered for the official login page's web origin.
pub(super) fn redirect_for(
    identity: &Identity,
    provider: OAuthProvider,
) -> Result<String, DomainError> {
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

pub(in crate::auth) fn percent_decode(value: &str) -> String {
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

/// Shared shape guard for auth response fields the flow cannot proceed without.
pub(in crate::auth) fn required_str(root: &Value, key: &str) -> Result<String, DomainError> {
    root.get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or(DomainError::AuthDenied)
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
