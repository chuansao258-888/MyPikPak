use serde::{Deserialize, Deserializer, de};
use serde_json::Value;

pub fn u64_opt<'de, D>(deserializer: D) -> Result<Option<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    match value {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::Number(n)) => n
            .as_u64()
            .ok_or_else(|| de::Error::custom("invalid u64"))
            .map(Some),
        Some(serde_json::Value::String(s)) if s.is_empty() => Ok(None),
        Some(serde_json::Value::String(s)) => s
            .parse()
            .map(Some)
            .map_err(|_| de::Error::custom("invalid u64")),
        _ => Err(de::Error::custom("invalid u64")),
    }
}

pub fn i64_opt<'de, D>(deserializer: D) -> Result<Option<i64>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    match value {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::Number(n)) => n
            .as_i64()
            .ok_or_else(|| de::Error::custom("invalid i64"))
            .map(Some),
        Some(serde_json::Value::String(s)) if s.is_empty() => Ok(None),
        Some(serde_json::Value::String(s)) => s
            .parse()
            .map(Some)
            .map_err(|_| de::Error::custom("invalid i64")),
        _ => Err(de::Error::custom("invalid i64")),
    }
}

/// Lenient byte-size read (R59-B-F3): JSON number (integer or whole float),
/// numeric string, or nothing at all. Unlike `u64_opt` an unexpected shape
/// degrades to `None` instead of failing the row, because one odd `size` must
/// never cost the user an entire list page.
pub fn u64_lenient<'de, D>(deserializer: D) -> Result<Option<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.as_ref().and_then(|value| match value {
        Value::Number(n) => n.as_u64().or_else(|| {
            n.as_f64()
                .filter(|number| number.is_finite() && number >= &0.0)
                .map(|number| number.floor() as u64)
        }),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }))
}

/// Lenient string read of an already-decoded `Value` (PV-02): a string is
/// taken as-is, a number/bool is stringified, anything else (null, object,
/// array, missing) is `None`. One unexpected scalar must never fail an entire
/// list page — P02 live observed numeric values inside `tags[]` rows.
pub fn text_opt<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.as_ref().and_then(text_of))
}

pub fn text_of(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// Lenient bool read (PV-02): `true`/`false`, numeric `1`/`0`, string
/// `"true"`/`"false"`; anything else is `None`, so one odd scalar in a list
/// row cannot fail the whole page.
pub fn bool_opt<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.as_ref().and_then(|value| match value {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => n.as_u64().map(|number| number != 0),
        Value::String(s) => match s.as_str() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        },
        _ => None,
    }))
}

/// Lenient numeric read of an already-decoded `Value` (PV-01 shapes): JSON
/// number or numeric string; anything else is `None`. Unlike `u64_opt` this
/// never turns a bad server value into a decode error, so one malformed field
/// cannot fail an entire list page (PV-02).
pub fn number_opt(value: &Value) -> Option<u64> {
    match value {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

/// Float form of `number_opt` for values the server sends as plain numbers
/// (e.g. task `progress`); a non-numeric or bool value is `None`.
pub fn float_opt(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) if s.parse::<f64>().is_ok() => s.parse().ok(),
        _ => None,
    }
}
