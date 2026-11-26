use crate::{
    identity,
    model::{Error, Identity, Result, Tokens},
};
use keyring::Entry;
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};
const SERVICE: &str = "mypikpak-p01-probe";
fn entry(account: &str) -> Result<Entry> {
    Entry::new(SERVICE, account)
        .map_err(|_| Error("Windows Credential Manager operation failed".into()))
}
/// The API-facing form of a device identifier. The official client sends
/// `stored.split(".").pop().substring(0, 32)`, and the captcha sign must cover exactly this value.
pub fn normalize_device_id(stored: &str) -> String {
    stored
        .split('.')
        .next_back()
        .unwrap_or_default()
        .chars()
        .take(32)
        .collect()
}

pub fn device_id() -> Result<String> {
    let entry = entry("device-id")?;
    match entry.get_password() {
        Ok(value) if !value.is_empty() => Ok(normalize_device_id(&value)),
        Ok(_) | Err(keyring::Error::NoEntry) => {
            let mut bytes = [0; 16];
            getrandom::getrandom(&mut bytes)
                .map_err(|_| Error("secure device identifier generation failed".into()))?;
            let value = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
            entry
                .set_password(&value)
                .map_err(|_| Error("Windows Credential Manager operation failed".into()))?;
            Ok(value)
        }
        Err(_) => Err(Error("Windows Credential Manager operation failed".into())),
    }
}
/// Windows Credential Manager caps one blob at 2560 bytes (stored as UTF-16), and PikPak JWTs are
/// long, so the token JSON is split into numbered chunks and read back immediately after saving.
const CHUNK_CHARS: usize = 1000;
const MAX_CHUNKS: usize = 16;
fn chunk_key(index: usize) -> String {
    format!("tokens.{index}")
}
pub fn split_chunks(value: &str) -> Vec<String> {
    let chars: Vec<char> = value.chars().collect();
    chars
        .chunks(CHUNK_CHARS)
        .map(|c| c.iter().collect())
        .collect()
}
fn store_err() -> Error {
    Error("Windows Credential Manager operation failed".into())
}
pub fn save(tokens: &Tokens) -> Result<()> {
    let json = serde_json::to_string(tokens)?;
    let chunks = split_chunks(&json);
    if chunks.len() > MAX_CHUNKS {
        return Err(Error("token set too large for local storage".into()));
    }
    clear_chunks()?;
    entry("tokens.count")?
        .set_password(&chunks.len().to_string())
        .map_err(|_| store_err())?;
    for (i, chunk) in chunks.iter().enumerate() {
        entry(&chunk_key(i))?
            .set_password(chunk)
            .map_err(|_| store_err())?;
    }
    // Read back through fresh entries: proves the real store (not an in-memory mock) persisted it.
    let back =
        load_raw().map_err(|_| Error("credential readback failed; login was not stored".into()))?;
    if back != json {
        return Err(Error(
            "credential readback mismatch; login was not stored".into(),
        ));
    }
    Ok(())
}
fn load_raw() -> Result<String> {
    let count: usize = entry("tokens.count")?
        .get_password()
        .map_err(|_| Error("no local login is available; run login first".into()))?
        .parse()
        .map_err(|_| Error("stored credentials are malformed; run login again".into()))?;
    if count == 0 || count > MAX_CHUNKS {
        return Err(Error(
            "stored credentials are malformed; run login again".into(),
        ));
    }
    let mut out = String::new();
    for i in 0..count {
        out.push_str(
            &entry(&chunk_key(i))?
                .get_password()
                .map_err(|_| Error("stored credentials are incomplete; run login again".into()))?,
        );
    }
    Ok(out)
}
pub fn load() -> Result<Tokens> {
    serde_json::from_str(&load_raw()?)
        .map_err(|_| Error("stored credentials are malformed; run login again".into()))
}
fn clear_chunks() -> Result<()> {
    let mut keys = vec!["tokens".to_string(), "tokens.count".to_string()];
    keys.extend((0..MAX_CHUNKS).map(chunk_key));
    for key in keys {
        match entry(&key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => {}
            Err(_) => return Err(store_err()),
        }
    }
    Ok(())
}
pub fn clear() -> Result<()> {
    clear_chunks()?;
    match entry("device-id")?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(_) => Err(store_err()),
    }
}
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub fn from_response(value: &Value, require_refresh: bool) -> Result<Tokens> {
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
        return Err(Error(
            "signin response did not contain required tokens".into(),
        ));
    }
    let now = now();
    Ok(Tokens {
        access_token: access,
        refresh_token: refresh,
        access_expires_at: now
            + value
                .get("expires_in")
                .and_then(Value::as_u64)
                .unwrap_or(3600),
        refresh_expires_at: value
            .get("refresh_token_expires_in")
            .and_then(Value::as_u64)
            .map(|v| now + v),
    })
}
pub async fn session(timeout: u64) -> Result<(Identity, Tokens, String, Client)> {
    let identity = identity::load()?;
    let mut tokens = load()?;
    let device = device_id()?;
    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(timeout))
        .build()
        .map_err(|_| Error("network client initialization failed".into()))?;
    if tokens.access_expires_at <= now() + 60 {
        tokens = refresh(&client, &identity, &device, tokens).await?;
        save(&tokens)?;
    }
    Ok((identity, tokens, device, client))
}
pub fn build_refresh_body(identity: &Identity, refresh_token: &str) -> Value {
    json!({
        "client_id": identity.client_id,
        "grant_type": "refresh_token",
        "refresh_token": refresh_token,
    })
}

pub fn parse_refresh_response(
    status: StatusCode,
    value: &Value,
    previous: &Tokens,
) -> Result<Tokens> {
    if !status.is_success() {
        return Err(Error(format!(
            "token refresh failed ({}xx)",
            status.as_u16() / 100
        )));
    }
    let mut tokens = from_response(value, false)?;
    if tokens.refresh_token.is_empty() {
        tokens.refresh_token = previous.refresh_token.clone();
    }
    if tokens.refresh_expires_at.is_none() {
        tokens.refresh_expires_at = previous.refresh_expires_at;
    }
    Ok(tokens)
}

pub fn looks_like_unauthenticated(status: StatusCode, value: &Value) -> bool {
    if status == StatusCode::UNAUTHORIZED {
        return true;
    }
    if status.is_success() {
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

pub async fn refresh(
    client: &Client,
    identity: &Identity,
    device: &str,
    previous: Tokens,
) -> Result<Tokens> {
    if previous
        .refresh_expires_at
        .is_some_and(|time| time <= now())
    {
        return Err(Error(
            "stored refresh token expired; run login again".into(),
        ));
    }
    let response = client
        .post(format!("https://{}/v1/auth/token", identity.user_host))
        .header("x-device-id", device)
        .header("x-client-id", &identity.client_id)
        .header("x-client-version", &identity.client_version)
        .json(&build_refresh_body(identity, &previous.refresh_token))
        .send()
        .await
        .map_err(|_| Error("token refresh network failed".into()))?;
    let status = response.status();
    let value = response
        .json::<Value>()
        .await
        .map_err(|_| Error("token refresh response invalid".into()))?;
    parse_refresh_response(status, &value, &previous)
}

pub async fn refresh_and_save(
    client: &Client,
    identity: &Identity,
    device: &str,
    previous: Tokens,
) -> Result<Tokens> {
    let tokens = refresh(client, identity, device, previous).await?;
    save(&tokens)?;
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn splits_long_json_into_bounded_chunks_and_rejoins() {
        let value = "x".repeat(2_345);
        let chunks = split_chunks(&value);
        assert_eq!(chunks.len(), 3);
        assert!(chunks.iter().all(|c| c.chars().count() <= CHUNK_CHARS));
        assert_eq!(chunks.concat(), value);
    }

    #[test]
    fn detects_401_or_unauthenticated_errors() {
        assert!(looks_like_unauthenticated(
            StatusCode::UNAUTHORIZED,
            &Value::Null
        ));
        assert!(looks_like_unauthenticated(
            StatusCode::FORBIDDEN,
            &json!({"error": "unauthenticated"})
        ));
        assert!(looks_like_unauthenticated(
            StatusCode::BAD_REQUEST,
            &json!({"data": {"error_code": "UNAUTHENTICATED"}})
        ));
        assert!(!looks_like_unauthenticated(
            StatusCode::OK,
            &json!({"error": "unauthenticated"})
        ));
        assert!(!looks_like_unauthenticated(
            StatusCode::FORBIDDEN,
            &json!({"error": "captcha_invalid"})
        ));
    }

    #[test]
    fn refresh_response_preserves_previous_refresh_token_when_omitted() {
        let prev = Tokens {
            access_token: "old-access".into(),
            refresh_token: "keep-refresh".into(),
            access_expires_at: 100,
            refresh_expires_at: Some(9999),
        };
        let parsed = parse_refresh_response(
            StatusCode::OK,
            &json!({"access_token": "new-access", "expires_in": 3600}),
            &prev,
        )
        .unwrap();
        assert_eq!(parsed.access_token, "new-access");
        assert_eq!(parsed.refresh_token, "keep-refresh");
        assert_eq!(parsed.refresh_expires_at, Some(9999));
    }
}

#[cfg(test)]
mod device_tests {
    use super::*;

    #[test]
    fn keeps_the_last_dotted_segment_capped_at_32_chars() {
        assert_eq!(
            normalize_device_id("mypikpak-install.0123456789abcdef0123456789abcdef9999"),
            "0123456789abcdef0123456789abcdef"
        );
        assert_eq!(normalize_device_id("p01-aaaa"), "p01-aaaa");
        assert_eq!(normalize_device_id("plain.short"), "short");
        assert_eq!(normalize_device_id(""), "");
    }
}
