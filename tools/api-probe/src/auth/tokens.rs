//! Probe-only credential persistence. Token *protocol* logic (refresh, sign-in
//! parsing, device-id normalisation, JWT `sub`) lives in provider-pikpak (CA-2);
//! this module keeps only the Windows Credential Manager storage that is
//! specific to the probe's CLI.
use crate::model::{Error, Identity, Result, Tokens};
use keyring::Entry;
use mypikpak_domain::error::DomainError;
use mypikpak_provider_pikpak::{
    auth::Tokens as ProviderTokens,
    auth::tokens::{normalize_device_id, refresh as provider_refresh},
    http_port::ReqwestHttpPort,
    identity,
};
use reqwest::Client;
use std::{
    fs,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const SERVICE: &str = "mypikpak-p01-probe";
fn entry(account: &str) -> Result<Entry> {
    Entry::new(SERVICE, account)
        .map_err(|_| Error("Windows Credential Manager operation failed".into()))
}

/// Map a provider refresh failure into the probe's error text.
pub fn map_refresh_error(error: DomainError) -> Error {
    match error {
        DomainError::AuthExpired => {
            Error("token refresh failed: refresh token expired or rejected; run login again".into())
        }
        DomainError::NetworkFailed => Error("token refresh failed (network)".into()),
        _ => Error("token refresh failed".into()),
    }
}

/// The API-facing device identifier, generated on first use and stored locally.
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
            Ok(normalize_device_id(&value))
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

/// Read and validate the probe's P01 identity config, with probe-specific
/// CLI messages; parsing/validation itself is provider-pikpak's (CA-2).
pub fn load_identity() -> Result<Identity> {
    let path = identity::p01_path();
    let bytes = fs::read(&path).map_err(|_| {
        Error(format!(
            "identity config unavailable at {}; run init-identity",
            path.display()
        ))
    })?;
    identity::parse(&bytes).map_err(|_| Error("identity config is incomplete".into()))
}

pub fn to_provider(tokens: &Tokens) -> ProviderTokens {
    ProviderTokens {
        access: tokens.access_token.clone(),
        refresh: tokens.refresh_token.clone(),
        access_expires_at: tokens.access_expires_at,
        refresh_expires_at: tokens.refresh_expires_at,
    }
}

pub fn from_provider(tokens: ProviderTokens) -> Tokens {
    Tokens {
        access_token: tokens.access,
        refresh_token: tokens.refresh,
        access_expires_at: tokens.access_expires_at,
        refresh_expires_at: tokens.refresh_expires_at,
    }
}

/// Rotate the stored token set when inside the refresh margin, persisting the
/// result. The refresh request and response handling belong to provider-pikpak.
pub async fn refresh_and_save(
    http: &ReqwestHttpPort,
    identity: &Identity,
    device: &str,
    previous: &Tokens,
) -> Result<Tokens> {
    let refreshed = provider_refresh(http, identity, device, &to_provider(previous), now())
        .await
        .map_err(map_refresh_error)?;
    let tokens = from_provider(refreshed);
    save(&tokens)?;
    Ok(tokens)
}

/// Load identity + tokens + device id and a client, refreshing if the access
/// token is near expiry.
pub async fn session(timeout: u64) -> Result<(Identity, Tokens, String, Client)> {
    let identity = load_identity()?;
    let mut tokens = load()?;
    let device = device_id()?;
    let client = Client::builder()
        .timeout(Duration::from_secs(timeout))
        .build()
        .map_err(|_| Error("network client initialization failed".into()))?;
    if tokens.access_expires_at <= now() + 60 {
        let http = ReqwestHttpPort::with_timeout(Duration::from_secs(timeout))
            .map_err(|_| Error("network client initialization failed".into()))?;
        tokens = refresh_and_save(&http, &identity, &device, &tokens).await?;
    }
    Ok((identity, tokens, device, client))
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
    fn converts_to_and_from_the_provider_token_shape() {
        let probe = Tokens {
            access_token: "a".into(),
            refresh_token: "r".into(),
            access_expires_at: 10,
            refresh_expires_at: Some(20),
        };
        let provider = to_provider(&probe);
        assert_eq!(
            (provider.access.as_str(), provider.refresh.as_str()),
            ("a", "r")
        );
        let back = from_provider(provider);
        assert_eq!(
            (
                back.access_token.as_str(),
                back.refresh_token.as_str(),
                back.access_expires_at,
                back.refresh_expires_at
            ),
            ("a", "r", 10, Some(20))
        );
    }
}
