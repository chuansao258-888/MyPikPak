use crate::{
    model::{Error, Identity, Result},
    signing,
};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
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
        // The official client retires a captcha token 30 s before its stated expiry; matching that
        // keeps a long run from reusing a claim the server has already dropped.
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

pub fn action(method: &str, path: &str) -> String {
    let upper = method.to_ascii_uppercase();
    if upper == "GET" && path.starts_with("/drive/v1/files") {
        "GET:/drive/v1/files".to_string()
    } else {
        format!("{upper}:{path}")
    }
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

fn decode_base64url(input: &str) -> Option<Vec<u8>> {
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

pub fn build_init_body(
    identity: &Identity,
    device_id: &str,
    access_token: &str,
    action: &str,
    previous_token: &str,
) -> Value {
    let captcha_sign = signing::captcha(identity, device_id);
    let user_id = user_id_from_access_token(access_token);
    json!({
        "client_id": identity.client_id,
        "action": action,
        "device_id": device_id,
        "captcha_token": previous_token,
        "meta": {
            "captcha_sign": captcha_sign,
            "client_version": identity.client_version,
            "package_name": identity.package_name,
            "user_id": user_id,
            "timestamp": identity.shield_captcha_timestamp,
        }
    })
}

/// Server-side reason text, stripped of URLs and any token-shaped word, capped in length.
fn safe_reason(raw: &str) -> String {
    let flattened = raw
        .split_whitespace()
        .filter(|word| !word.contains("://"))
        .collect::<Vec<_>>()
        .join(" ");
    let doc = serde_json::from_str::<Value>(&flattened).unwrap_or(Value::Null);
    let from_json = json_error_reason(&doc);
    let text = if from_json.is_empty() {
        flattened.as_str()
    } else {
        from_json
    };
    let secrets = [
        "access_token",
        "refresh_token",
        "captcha_token",
        "provider_token",
        "device_code",
        "password",
        "url",
    ];
    let reason = text
        .split_whitespace()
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
    let capped: String = reason.chars().take(160).collect();
    if capped.chars().count() < reason.chars().count() {
        format!("{capped}…")
    } else {
        capped
    }
}

fn init_error(status: StatusCode, raw: &str, content_type: &str) -> Error {
    let reason = safe_reason(raw);
    let shape = format!(
        "{}xx, {} bytes, content-type {content_type}",
        status.as_u16() / 100,
        raw.len()
    );
    if reason.is_empty() {
        Error(format!("captcha init failed ({shape})"))
    } else {
        Error(format!("captcha init failed ({shape}): {reason}"))
    }
}

pub fn parse_init_response(
    status: StatusCode,
    doc: &Value,
    raw: &str,
    content_type: &str,
) -> Result<(String, u64)> {
    if !status.is_success() {
        return Err(init_error(status, raw, content_type));
    }
    if let Some(token) = doc
        .get("captcha_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        let expires_in = doc
            .get("expires_in")
            .and_then(Value::as_u64)
            .filter(|&s| s > 0)
            .ok_or_else(|| Error("captcha init response had invalid expiry".into()))?;
        return Ok((token.to_string(), expires_in));
    }
    if doc
        .get("url")
        .and_then(Value::as_str)
        .is_some_and(|u| !u.is_empty())
    {
        return Err(Error("interactive captcha challenge required".into()));
    }
    let reason = safe_reason(raw);
    Err(Error(if reason.is_empty() {
        "captcha init response had no token or challenge".into()
    } else {
        format!("captcha init rejected: {reason}")
    }))
}

fn json_error_reason(doc: &Value) -> &str {
    let Some(obj) = doc.as_object() else {
        return "";
    };
    for key in ["error_description", "error", "error_code", "message"] {
        if let Some(val) = obj.get(key).and_then(Value::as_str)
            && !val.is_empty()
        {
            return val;
        }
    }
    if let Some(data) = obj.get("data") {
        return json_error_reason(data);
    }
    ""
}

pub fn looks_like_captcha_error(doc: &Value, raw: &str) -> bool {
    if json_error_reason(doc)
        .to_ascii_lowercase()
        .contains("captcha")
    {
        return true;
    }
    raw.to_ascii_lowercase().contains("captcha")
}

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
    parse_init_response(status, &doc, &raw, &content_type)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_identity() -> Identity {
        Identity {
            client_id: "cid-1".into(),
            client_version: "1.2.3".into(),
            package_name: "com.example.app".into(),
            shield_captcha_timestamp: "1700000000".into(),
            user_host: "user.example.test".into(),
            drive_host: "drive.example.test".into(),
            redirect_uri: "https://example.test/cb".into(),
            captcha_salts: vec!["salt1".into(), "salt2".into()],
        }
    }

    #[test]
    fn maps_actions_like_legacy() {
        assert_eq!(action("GET", "/drive/v1/files"), "GET:/drive/v1/files");
        assert_eq!(action("GET", "/drive/v1/files/{id}"), "GET:/drive/v1/files");
        assert_eq!(
            action("GET", "/drive/v1/files/abc/medias"),
            "GET:/drive/v1/files"
        );
        assert_eq!(action("GET", "/drive/v1/about"), "GET:/drive/v1/about");
        assert_eq!(
            action("GET", "/drive/v1/privilege/vip"),
            "GET:/drive/v1/privilege/vip"
        );
        assert_eq!(action("GET", "/drive/v1/tasks"), "GET:/drive/v1/tasks");
        assert_eq!(
            action("GET", "/drive/v1/tasks/{id}"),
            "GET:/drive/v1/tasks/{id}"
        );
        assert_eq!(action("GET", "/drive/v1/events"), "GET:/drive/v1/events");
        assert_eq!(action("GET", "/v1/user/me"), "GET:/v1/user/me");
        assert_eq!(action("POST", "/drive/v1/files"), "POST:/drive/v1/files");
    }

    #[test]
    fn builds_captcha_init_body_with_jwt_sub_and_sign() {
        let identity = test_identity();
        // {"sub":"user-42"} in base64url (unpadded)
        let jwt = "eyJhbGciOiJub25lIn0.eyJzdWIiOiJ1c2VyLTQyIn0.sig";
        let body = build_init_body(&identity, "dev-9", jwt, "GET:/drive/v1/files", "prev-tok");

        assert_eq!(body["client_id"], "cid-1");
        assert_eq!(body["action"], "GET:/drive/v1/files");
        assert_eq!(body["device_id"], "dev-9");
        assert_eq!(body["captcha_token"], "prev-tok");
        assert_eq!(
            body["meta"]["captcha_sign"],
            signing::captcha(&identity, "dev-9")
        );
        assert_eq!(body["meta"]["client_version"], "1.2.3");
        assert_eq!(body["meta"]["package_name"], "com.example.app");
        assert_eq!(body["meta"]["user_id"], "user-42");
        assert_eq!(body["meta"]["timestamp"], "1700000000");
    }

    #[test]
    fn extracts_user_id_from_padded_or_invalid_jwt() {
        // {"sub":"u1"} padded
        let padded = "e30=.eyJzdWIiOiJ1MSJ9.sig";
        assert_eq!(user_id_from_access_token(padded), "u1");
        assert_eq!(user_id_from_access_token("not-a-jwt"), "");
        assert_eq!(user_id_from_access_token("a.!!!.c"), "");
    }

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
    fn detects_captcha_errors_like_legacy() {
        assert!(looks_like_captcha_error(
            &json!({"error": "captcha_invalid"}),
            ""
        ));
        assert!(looks_like_captcha_error(
            &json!({"data": {"message": "Captcha required"}}),
            ""
        ));
        assert!(looks_like_captcha_error(&Value::Null, "raw captcha error"));
        assert!(!looks_like_captcha_error(
            &json!({"error": "file_not_found"}),
            "{\"error\":\"file_not_found\"}"
        ));
    }
}

#[cfg(test)]
mod reason_tests {
    use super::*;

    #[test]
    fn init_failure_carries_redacted_server_reason() {
        let raw = r#"{"error_code":"BAD_REQUEST","error_description":"bad sign https://shield.example.test/challenge?captcha_token=SECRET","captcha_token":"LEAK"}"#;
        let doc: Value = serde_json::from_str(raw).unwrap();
        let error = parse_init_response(StatusCode::BAD_REQUEST, &doc, raw, "application/json")
            .unwrap_err();
        let text = error.to_string();
        assert!(text.contains("4xx"), "{text}");
        assert!(text.contains("bad sign"), "{text}");
        for leak in ["SECRET", "LEAK", "://", "shield.example.test"] {
            assert!(!text.contains(leak), "{text} leaked {leak}");
        }
    }

    #[test]
    fn rejected_ok_response_reports_reason_without_challenge() {
        let doc = json!({"message": "captcha_sign mismatch"});
        let raw = doc.to_string();
        let error =
            parse_init_response(StatusCode::OK, &doc, &raw, "application/json").unwrap_err();
        assert_eq!(
            error.to_string(),
            "captcha init rejected: captcha_sign mismatch"
        );
    }

    #[test]
    fn unreadable_body_still_yields_status_class() {
        let error = parse_init_response(
            StatusCode::FORBIDDEN,
            &Value::Null,
            "",
            "application/octet-stream",
        )
        .unwrap_err()
        .to_string();
        assert_eq!(
            error,
            "captcha init failed (4xx, 0 bytes, content-type application/octet-stream)"
        );
    }
}
