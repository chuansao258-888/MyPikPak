//! Probe-only captcha token cache used by the runner's request-budget control.
//! The captcha request body, response parsing, signing, JWT `sub` and action
//! naming all belong to provider-pikpak (CA-2); the 30 s early-retirement rule
//! is verified there (`auth::captcha::tests::caches_per_action_until_expiry_minus_the_margin`).
use crate::model::{Error, Identity, Result};
use mypikpak_provider_pikpak::auth::captcha::{InitOutcome, build_init_body, parse_init_response};
use reqwest::Client;
use serde_json::Value;
use std::collections::HashMap;

#[derive(Clone, Debug)]
struct CachedToken {
    token: String,
    expires_at: u64,
}

#[derive(Default)]
pub struct CaptchaCache {
    entries: HashMap<String, CachedToken>,
}

impl CaptchaCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&mut self, action: &str, now: u64) -> Option<String> {
        let valid = self
            .entries
            .get(action)
            .is_some_and(|entry| entry.expires_at > now);
        if valid {
            self.entries.get(action).map(|entry| entry.token.clone())
        } else {
            self.entries.remove(action);
            None
        }
    }

    pub fn insert(&mut self, action: &str, token: String, expires_in: u64, now: u64) {
        self.entries.insert(
            action.to_string(),
            CachedToken {
                token,
                expires_at: now.saturating_add(expires_in.saturating_sub(30)),
            },
        );
    }

    pub fn invalidate(&mut self, action: &str) {
        self.entries.remove(action);
    }
}

/// Issue a captcha init request, building and parsing the body through the
/// provider primitives. Failures surface as a probe error carrying only a
/// status class and server reason (never tokens, challenge URLs or values).
pub async fn init(
    client: &Client,
    identity: &Identity,
    device_id: &str,
    access_token: &str,
    action: &str,
    previous_token: &str,
) -> Result<(String, u64)> {
    let body = build_init_body(identity, device_id, access_token, action, previous_token);
    let response = client
        .post(format!(
            "https://{}/v1/shield/captcha/init",
            identity.user_host
        ))
        .bearer_auth(access_token)
        .header("x-device-id", device_id)
        .header("x-client-id", &identity.client_id)
        .header("x-client-version", &identity.client_version)
        .json(&body)
        .send()
        .await
        .map_err(|_| Error("captcha initialization network failed".into()))?;
    let status = response.status();
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("unknown")
        .to_string();
    let raw = response
        .text()
        .await
        .map_err(|_| Error("captcha initialization response unreadable".into()))?;
    let doc = serde_json::from_str::<Value>(&raw).unwrap_or(Value::Null);
    match parse_init_response(status.as_u16(), &doc) {
        Ok(InitOutcome::Token { token, expires_in }) => Ok((token, expires_in)),
        Ok(InitOutcome::Challenge { .. }) => Err(Error(format!(
            "captcha init demanded an interactive challenge ({}xx, {} bytes, content-type {content_type})",
            status.as_u16() / 100,
            raw.len(),
        ))),
        Err(_) => Err(Error(format!(
            "captcha init failed ({}xx, {} bytes, content-type {content_type}): {}",
            status.as_u16() / 100,
            raw.len(),
            reason(&doc),
        ))),
    }
}

/// Server-side reason text, stripped of URLs and any token-shaped word, capped
/// in length, so a rejected captcha init can be reported without leaking a claim.
fn reason(doc: &Value) -> String {
    let pick = ["error_description", "error", "message"]
        .iter()
        .filter_map(|key| doc.get(*key).and_then(Value::as_str))
        .find(|text| !text.is_empty())
        .unwrap_or_default();
    let secrets = [
        "access_token",
        "refresh_token",
        "captcha_token",
        "provider_token",
        "device_code",
        "password",
        "url",
    ];
    let scrubbed = pick
        .split_whitespace()
        .filter(|word| !word.contains("://"))
        .map(|word| {
            if secrets
                .iter()
                .any(|key| word.to_ascii_lowercase().contains(key))
            {
                "[redacted]"
            } else {
                word
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    let capped: String = scrubbed.chars().take(160).collect();
    if capped.chars().count() < scrubbed.chars().count() {
        format!("{capped}…")
    } else {
        capped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caches_per_action_until_expiry_minus_the_official_margin() {
        let mut cache = CaptchaCache::new();
        cache.insert("GET:/drive/v1/files", "tok-files".into(), 300, 1000);
        cache.insert("GET:/drive/v1/about", "tok-about".into(), 60, 1000);

        // Retired 30 s early, like the official client: usable at 1269, gone at 1270.
        assert_eq!(
            cache.get("GET:/drive/v1/files", 1269).as_deref(),
            Some("tok-files")
        );
        assert_eq!(
            cache.get("GET:/drive/v1/about", 1029).as_deref(),
            Some("tok-about")
        );
        assert_eq!(cache.get("GET:/drive/v1/about", 1030), None);
        assert_eq!(cache.get("GET:/drive/v1/files", 1270), None);
        assert_eq!(cache.get("GET:/drive/v1/files", 1300), None);
    }

    #[test]
    fn invalidate_drops_only_the_named_action() {
        let mut cache = CaptchaCache::new();
        cache.insert("a", "tok-a".into(), 300, 1000);
        cache.insert("b", "tok-b".into(), 300, 1000);
        cache.invalidate("a");
        assert_eq!(cache.get("a", 1000), None);
        assert_eq!(cache.get("b", 1000).as_deref(), Some("tok-b"));
    }

    #[test]
    fn scrubs_urls_and_token_words_from_the_reported_reason() {
        let doc = serde_json::json!({
            "error_description": "bad sign https://shield.example.test/challenge?captcha_token=SECRET other"
        });
        let text = reason(&doc);
        assert!(text.contains("bad sign"), "{text}");
        for leak in ["SECRET", "://", "shield.example.test", "LEAK"] {
            assert!(!text.contains(leak), "{text} leaked {leak}");
        }
    }
}
