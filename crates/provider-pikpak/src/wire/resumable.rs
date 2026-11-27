use serde_json::Value;

use crate::transport::{ObjectCredentials, SecretText};

use super::WireDecodeError;

/// PV-21: the TRN-10 answer. `Instant` is an instant-hit (秒传: the file
/// object is already `PHASE_TYPE_COMPLETE`); `Resumable` carries the STS
/// credentials and the upload task to poll after completion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProbeWire {
    Instant {
        entry_id: String,
        final_name: String,
    },
    Resumable {
        credentials: ObjectCredentials,
        task_id: String,
        remote_file_id: Option<String>,
    },
}

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn secret(value: &Value, key: &str) -> Option<SecretText> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(SecretText::new)
}

/// Parses one TRN-10 2xx body. A malformed answer after the write was
/// accepted must not fabricate a plan; the caller maps `Invalid` to the
/// ambiguous outcome (PV-21/PV-09, ERR-02).
pub fn parse_probe(value: &Value) -> Result<ProbeWire, WireDecodeError> {
    let file = value.get("file").ok_or(WireDecodeError::Invalid)?;
    if file.get("phase").and_then(Value::as_str) == Some("PHASE_TYPE_COMPLETE") {
        let entry_id = text(file, "id").ok_or(WireDecodeError::Invalid)?;
        let final_name = text(file, "name").ok_or(WireDecodeError::Invalid)?;
        return Ok(ProbeWire::Instant {
            entry_id,
            final_name,
        });
    }
    let params = value
        .get("resumable")
        .and_then(|resumable| resumable.get("params"))
        .ok_or(WireDecodeError::Invalid)?;
    let credentials = ObjectCredentials {
        bucket: text(params, "bucket").ok_or(WireDecodeError::Invalid)?,
        endpoint: text(params, "endpoint").ok_or(WireDecodeError::Invalid)?,
        cname: match params.get("cname") {
            // Observed live answers omit it; absent means "not a CNAME", the
            // official client's default (virtual-host addressing).
            None => String::new(),
            Some(Value::Bool(enabled)) => enabled.to_string(),
            Some(Value::String(value)) => value.clone(),
            _ => return Err(WireDecodeError::Invalid),
        },
        object_key: secret(params, "key").ok_or(WireDecodeError::Invalid)?,
        access_key_id: secret(params, "access_key_id").ok_or(WireDecodeError::Invalid)?,
        access_key_secret: secret(params, "access_key_secret").ok_or(WireDecodeError::Invalid)?,
        security_token: secret(params, "security_token").ok_or(WireDecodeError::Invalid)?,
        expiration: text(params, "expiration").unwrap_or_default(),
    };
    let task_id = value
        .get("task")
        .and_then(|task| task.get("id"))
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .ok_or(WireDecodeError::Invalid)?
        .to_owned();
    let remote_file_id = text(file, "id");
    Ok(ProbeWire::Resumable {
        credentials,
        task_id,
        remote_file_id,
    })
}
