use serde_json::Value;

/// The server's own reason for a rejection: `error_description`, else a gateway
/// detail, else a plain `message`. These field diagnostics are the only response
/// *values* safe to surface — but only when the guard below proves the text
/// cannot be an echoed secret. The second item is the character count of a text
/// the guard rejected, so local logs can prove *why* a reason was dropped
/// without ever printing the reason itself.
/// Ported from the P01 probe (`redact::error_text`, golden-tested there).
pub fn error_text(value: &Value) -> (Option<String>, Option<usize>) {
    let raw = [
        "error_description",
        "message",
        "error_details/0/detail",
        "error_details/0/message",
    ]
    .iter()
    .filter_map(|key| value.pointer(&format!("/{key}")).and_then(Value::as_str))
    .map(str::trim)
    .find(|text| !text.is_empty());
    let Some(raw) = raw else {
        return (None, None);
    };
    let flat: String = raw
        .chars()
        .map(|ch| {
            if matches!(ch, '\n' | '\r' | '\t') {
                ' '
            } else {
                ch
            }
        })
        .collect();
    // Rejection instead of partial keep: an echoed token, cookie or opaque id
    // always carries a long alphanumeric run, which a validation message (in any
    // script) never does.
    let looks_safe = flat.chars().count() <= 160
        && !flat.chars().any(char::is_control)
        && !flat
            .split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
            .any(|part| part.chars().count() >= 24);
    match looks_safe {
        true => (Some(flat), None),
        false => (None, Some(raw.chars().count())),
    }
}

/// Only the server's error code slots; never values.
pub fn error_code(value: &Value) -> Option<String> {
    value
        .get("error")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| value.get("error_code").map(|code| code.to_string()))
}

#[cfg(test)]
mod tests {
    use super::{error_code, error_text};
    use serde_json::json;

    #[test]
    fn keeps_plain_field_diagnostics_only() {
        let described = json!({"error": "invalid_argument", "error_description": "include.path: required field was empty"});
        assert_eq!(
            error_text(&described),
            (Some("include.path: required field was empty".into()), None)
        );
        let detailed = json!({"error_details": [{"message": "bad zone"}]});
        assert_eq!(error_text(&detailed), (Some("bad zone".into()), None));
        let gateway = json!({"error_description": "", "error_details": [{"detail": "field \"x\" is unknown"}]});
        assert_eq!(
            error_text(&gateway),
            (Some("field \"x\" is unknown".into()), None)
        );
        let blank = json!({"error_description": "", "message": "参数不合法"});
        assert_eq!(error_text(&blank), (Some("参数不合法".into()), None));
        let echoed = json!({"error_description": "token abcdef0123456789abcdef0123456789 无效"});
        let (kept, dropped) = error_text(&echoed);
        assert_eq!(kept, None);
        assert!(dropped.is_some());
        let jwt = json!({"error_description": "invalid token eyJhbGciOiJIUzI1NiIsInR5cCI6"});
        assert_eq!(error_text(&jwt).0, None);
        assert_eq!(
            error_text(&json!({"error_description": "bad\nfield"})),
            (Some("bad field".into()), None)
        );
        assert_eq!(
            error_text(&json!({"error_description": "bad\u{1}field"})).0,
            None
        );
        assert_eq!(error_text(&json!({"error": "bad_request"})), (None, None));
        assert_eq!(
            error_text(&json!({"error_description": "  "})),
            (None, None)
        );
    }

    #[test]
    fn code_slots_never_leak_values() {
        assert_eq!(
            error_code(&json!({"error": "captcha_required", "error_description": "secret"}))
                .as_deref(),
            Some("captcha_required")
        );
        assert_eq!(
            error_code(&json!({"error_code": 16})).as_deref(),
            Some("16")
        );
        assert_eq!(error_code(&json!({"message": "no code"})), None);
    }
}
