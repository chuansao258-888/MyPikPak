use crate::model::Field;
use serde_json::Value;
pub fn fields(value: &Value) -> Vec<Field> {
    let mut out = Vec::new();
    visit(value, "$", &mut out);
    out
}
fn visit(value: &Value, path: &str, out: &mut Vec<Field>) {
    out.push(Field {
        path: path.into(),
        kind: kind(value).into(),
        present: true,
    });
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                visit(child, &format!("{path}.{key}"), out)
            }
        }
        Value::Array(items) => {
            if let Some(first) = items.first() {
                visit(first, &format!("{path}[]"), out)
            }
        }
        _ => {}
    }
}
fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// The server's own reason for a rejection: `error_description`, else the first
/// `error_details[].message`. These are field diagnostics, so they are the only response *values*
/// worth keeping — but only when the guard below proves the text cannot be an echoed secret.
/// The second item is the character count of a text the guard rejected, so the local log can prove
/// *why* a reason was dropped without ever printing the reason itself.
pub fn error_text(value: &Value) -> (Option<String>, Option<usize>) {
    // PikPak answers a rejection in more than one slot depending on the service: an OAuth-style
    // `error_description` (often empty), a gateway `error_details[]`, or a plain `message`.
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
    // Rejection instead of partial keep: an echoed token, cookie or opaque id always carries a long
    // alphanumeric run, which a validation message (in any script) never does.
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
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projects_only_shape() {
        let fields = fields(
            &serde_json::from_str(include_str!("../tests/fixtures/projection.json")).unwrap(),
        );
        let output = serde_json::to_string(&fields).unwrap();
        assert!(output.contains("$.nested.url"));
        assert!(!output.contains("synthetic-private"));
    }

    #[test]
    fn keeps_plain_field_diagnostics_only() {
        let described = serde_json::json!({"error": "invalid_argument", "error_description": "include.path: required field was empty"});
        assert_eq!(
            error_text(&described),
            (Some("include.path: required field was empty".into()), None)
        );
        let detailed = serde_json::json!({"error_details": [{"message": "bad zone"}]});
        assert_eq!(error_text(&detailed), (Some("bad zone".into()), None));
        // An empty `error_description` (what PikPak sends for some services) falls through to the
        // gateway detail, then the plain message.
        let gateway = serde_json::json!({"error_description": "", "error_details": [{"detail": "field \"updated_time\" is unknown"}]});
        assert_eq!(
            error_text(&gateway),
            (Some("field \"updated_time\" is unknown".into()), None)
        );
        let blank = serde_json::json!({"error_description": "", "message": "参数不合法"});
        assert_eq!(error_text(&blank), (Some("参数不合法".into()), None));
        // Localised validation text is kept; the same shape with an embedded credential is not.
        let chinese = serde_json::json!({"error_description": "include.path 不能为空"});
        assert_eq!(
            error_text(&chinese),
            (Some("include.path 不能为空".into()), None)
        );
        let echoed =
            serde_json::json!({"error_description": "token abcdef0123456789abcdef0123456789 无效"});
        let (kept, dropped) = error_text(&echoed);
        assert_eq!(kept, None);
        assert!(dropped.is_some());
        let token =
            serde_json::json!({"error_description": "invalid token eyJhbGciOiJIUzI1NiIsInR5cCI6"});
        assert_eq!(error_text(&token).0, None);
        // Line breaks are folded into spaces; a real control character voids the whole text.
        assert_eq!(
            error_text(&serde_json::json!({"error_description": "bad\nfield"})),
            (Some("bad field".into()), None)
        );
        let control = serde_json::json!({"error_description": "bad\u{1}field"});
        assert_eq!(error_text(&control).0, None);
        assert_eq!(
            error_text(&serde_json::json!({"error": "bad_request"})),
            (None, None)
        );
        assert_eq!(
            error_text(&serde_json::json!({"error_description": "  "})),
            (None, None)
        );
    }
}
