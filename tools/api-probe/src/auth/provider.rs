use crate::{
    auth::tokens,
    identity,
    model::{Error, Identity, Result},
};
use reqwest::Client;
use serde_json::{Value, json};

const GOOGLE_ID: &str = "google.com";
pub async fn login_google() -> Result<()> {
    let identity = identity::load()?;
    let device = tokens::device_id()?;
    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|_| Error("network client initialization failed".into()))?;
    // Legacy (63aa6fc pikpak-client.js) requests the provider URI WITHOUT PKCE: the code is exchanged
    // by PikPak's server, which never sees a client-side code_verifier (2026-11-25 live 4xx with PKCE).
    let state = state()?;
    let state_payload = state_payload(&state, &identity.redirect_uri);
    let request = authorization_url(&identity, GOOGLE_ID, &state_payload, "");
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
        tokens::save(&tokens::from_response(&value, true)?)?;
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
    tokens::save(&tokens::from_response(&value, true)?)?;
    println!("Google login completed; credentials were stored in Windows Credential Manager");
    Ok(())
}
/// The server answers `{ "uri": "https://…" }` (legacy pikpak-client.js reads `doc.uri`);
/// `url` and a `data` wrapper are accepted defensively.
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
pub fn authorization_target(value: &Value) -> Option<&str> {
    let root = value.get("data").filter(|d| d.is_object()).unwrap_or(value);
    ["uri", "url"]
        .iter()
        .find_map(|key| root.get(*key).and_then(Value::as_str))
        .filter(|url| url.starts_with("https://"))
}
pub fn authorization_url(
    identity: &Identity,
    provider: &str,
    state: &str,
    challenge: &str,
) -> String {
    format!(
        "https://{}/v1/auth/provider/uri?client_id={}&provider_id={}&redirect_uri={}&state={}{}",
        identity.user_host,
        encode(&identity.client_id),
        encode(provider),
        encode(&identity.redirect_uri),
        encode(state),
        if challenge.is_empty() {
            String::new()
        } else {
            format!(
                "&other_params%5Bcode_challenge%5D={}&other_params%5Bcode_challenge_method%5D=S256",
                encode(challenge)
            )
        }
    )
}
pub fn state() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::getrandom(&mut bytes).map_err(|_| Error("secure state generation failed".into()))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
pub fn state_payload(state: &str, redirect: &str) -> String {
    encode(&format!(
        r#"{{"state":"{state}","redirect_uri":"{redirect}"}}"#
    ))
}
pub struct Callback {
    pub code: Option<String>,
    pub id_token: Option<String>,
}
pub fn parse_callback(value: &str, redirect: &str, expected_state: &str) -> Result<Callback> {
    let (target, query) = callback_parts(value)?;
    if target != redirect {
        return Err(Error("oauth_invalid_callback".into()));
    }
    let pairs = query
        .split('&')
        .filter_map(|part| part.split_once('='))
        .map(|(k, v)| (decode(k), decode(v)))
        .collect::<std::collections::BTreeMap<_, _>>();
    let actual = pairs
        .get("state")
        .ok_or_else(|| Error("oauth_state_mismatch".into()))?;
    if actual != expected_state {
        return Err(Error("oauth_state_mismatch".into()));
    }
    if pairs.contains_key("error") {
        return Err(Error("oauth_provider_error".into()));
    }
    let code = pairs.get("code").cloned();
    if code.is_none() {
        return Err(Error("oauth_invalid_response".into()));
    }
    Ok(Callback {
        code,
        id_token: None,
    })
}
fn callback_parts(value: &str) -> Result<(&str, &str)> {
    let split = value
        .find(['?', '#'])
        .ok_or_else(|| Error("oauth_invalid_callback".into()))?;
    Ok((&value[..split], &value[split + 1..]))
}
fn encode(value: &str) -> String {
    value
        .bytes()
        .flat_map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => vec![b as char],
            _ => format!("%{b:02X}").chars().collect(),
        })
        .collect()
}
fn decode(value: &str) -> String {
    let mut out = String::new();
    let bytes = value.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(v) = u8::from_str_radix(&value[i + 1..i + 3], 16)
        {
            out.push(v as char);
            i += 3;
            continue;
        }
        out.push(if bytes[i] == b'+' {
            ' '
        } else {
            bytes[i] as char
        });
        i += 1;
    }
    out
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
            user_host: "host.invalid".into(),
            drive_host: "drive.invalid".into(),
            redirect_uri: "https://local.invalid/auth".into(),
            captcha_salts: vec!["s".into()],
        }
    }
    #[test]
    fn builds_pkce_url() {
        let url = authorization_url(&id(), GOOGLE_ID, "state", "challenge");
        assert!(
            url.contains("provider_id=google.com") && url.contains("code_challenge_method%5D=S256")
        );
    }
    #[test]
    fn authorization_url_omits_pkce_like_legacy() {
        let url = authorization_url(&id(), GOOGLE_ID, "state", "");
        assert!(!url.contains("code_challenge"));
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
    fn validates_callback_state() {
        let state = state_payload("s", "https://local.invalid/auth");
        let returned_state = encode(&state);
        let url = format!("https://local.invalid/auth?state={returned_state}&code=synthetic");
        assert!(parse_callback(&url, "https://local.invalid/auth", &state).is_ok());
        let fragment = format!("https://local.invalid/auth#state={returned_state}&code=synthetic");
        assert!(parse_callback(&fragment, "https://local.invalid/auth", &state).is_ok());
        let single_encoded = format!("https://local.invalid/auth?state={state}&code=synthetic");
        assert!(parse_callback(&single_encoded, "https://local.invalid/auth", &state).is_err());
        let decoded = "https://local.invalid/auth?state={\"state\":\"s\"}&code=synthetic";
        assert!(parse_callback(decoded, "https://local.invalid/auth", &state).is_err());
        assert!(
            parse_callback(
                "https://local.invalid/auth?state=wrong&code=x",
                "https://local.invalid/auth",
                &state
            )
            .is_err()
        );
    }
}
