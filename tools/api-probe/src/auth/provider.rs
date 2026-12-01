//! Probe-only interactive Google login (`login --provider google`). The pure
//! primitives — state/PKCE-free authorization URL, target extraction, callback
//! validation and signin→token parsing — come from provider-pikpak (CA-2).
//! The orchestration stays here because the probe drives it with a plain
//! address-bar paste rather than the client's embedded authorization window.
use crate::{
    auth::tokens,
    model::{Error, Tokens},
};
use mypikpak_provider_pikpak::auth::{
    provider_oauth::{
        authorization_target, authorization_url, parse_callback, state, state_payload,
    },
    tokens::from_response,
};
use reqwest::Client;
use serde_json::{Value, json};
use std::time::Duration;

const GOOGLE_ID: &str = "google.com";

pub async fn login_google() -> crate::model::Result<()> {
    let identity = tokens::load_identity()?;
    let device = tokens::device_id()?;
    let client = Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|_| Error("network client initialization failed".into()))?;
    // Legacy (63aa6fc pikpak-client.js) requests the provider URI WITHOUT PKCE: the code is exchanged
    // by PikPak's server, which never sees a client-side code_verifier (2026-11-25 live 4xx with PKCE).
    let state = state()?;
    let state_payload = state_payload(&state, &identity.redirect_uri);
    let request = authorization_url(&identity, GOOGLE_ID, &state_payload, &identity.redirect_uri);
    let response = client
        .get(request)
        .send()
        .await
        .map_err(|_| Error("provider authorization request failed".into()))?;
    let status = response.status();
    let value = response
        .json::<Value>()
        .await
        .map_err(|_| Error("provider authorization response invalid".into()))?;
    if !status.is_success() {
        return Err(Error(format!(
            "provider authorization failed ({}xx)",
            status.as_u16() / 100
        )));
    }
    let url = authorization_target(&value)
        .ok_or_else(|| Error("provider authorization response missing URL".into()))?;
    println!("Open this Google authorization URL in your browser:\n{url}");
    let callback = rpassword::prompt_password("Paste the final address-bar URL (hidden): ")
        .map_err(|_| Error("callback input failed".into()))?;
    let callback = parse_callback(&callback, &identity.redirect_uri, &state_payload)?;
    let mut body = json!({"client_id":identity.client_id,"provider_id":GOOGLE_ID,"provider_redirect_uri":identity.redirect_uri});
    if let Some(code) = callback.code {
        body["provider_code"] = Value::String(code);
    } else {
        body["provider_id_token"] = Value::String(callback.id_token.unwrap_or_default());
    }
    let response = client
        .post(format!(
            "https://{}/v1/auth/provider/token",
            identity.user_host
        ))
        .header("x-device-id", &device)
        .json(&body)
        .send()
        .await
        .map_err(|_| Error("provider token exchange failed".into()))?;
    let status = response.status();
    let value = response
        .json::<Value>()
        .await
        .map_err(|_| Error("provider token response invalid".into()))?;
    if !status.is_success() {
        return Err(Error(format!(
            "provider token exchange failed ({}xx){}",
            status.as_u16() / 100,
            safe_error(&value)
        )));
    }
    // Legacy: provider/token may already return the session token set.
    if value.get("access_token").and_then(Value::as_str).is_some()
        && value.get("refresh_token").and_then(Value::as_str).is_some()
    {
        tokens::save(&sign_in_tokens(&value)?)?;
        println!("Google login completed; credentials were stored in Windows Credential Manager");
        return Ok(());
    }
    let provider_token = value
        .get("provider_token")
        .and_then(Value::as_str)
        .ok_or_else(|| Error("provider token response missing token".into()))?;
    let response = client
        .post(format!(
            "https://{}/v1/auth/signin/with/provider",
            identity.user_host
        ))
        .header("x-device-id", device)
        .json(&json!({"client_id":identity.client_id,"provider_token":provider_token}))
        .send()
        .await
        .map_err(|_| Error("provider signin failed".into()))?;
    let status = response.status();
    let value = response
        .json::<Value>()
        .await
        .map_err(|_| Error("provider signin response invalid".into()))?;
    if !status.is_success() {
        return Err(Error(format!(
            "provider signin failed ({}xx){}",
            status.as_u16() / 100,
            safe_error(&value)
        )));
    }
    tokens::save(&sign_in_tokens(&value)?)?;
    println!("Google login completed; credentials were stored in Windows Credential Manager");
    Ok(())
}

fn sign_in_tokens(value: &Value) -> Result<Tokens, Error> {
    let provider_tokens = from_response(value, true, tokens::now())
        .map_err(|_| Error("signin response did not contain required tokens".into()))?;
    Ok(tokens::from_provider(provider_tokens))
}

/// Only the server's error code/description fields; never tokens, codes or request values.
fn safe_error(value: &Value) -> String {
    let pick = |k: &str| value.get(k).and_then(Value::as_str).map(str::to_owned);
    let code = pick("error").or_else(|| value.get("error_code").map(|v| v.to_string()));
    let desc = pick("error_description").map(|d| d.chars().take(160).collect::<String>());
    match (code, desc) {
        (None, None) => String::new(),
        (c, d) => format!(": {} {}", c.unwrap_or_default(), d.unwrap_or_default()),
    }
}
