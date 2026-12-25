use mypikpak_domain::time::parse_rfc3339_utc_ms;
use serde::Deserialize;
use serde_json::Value;

use super::WireDecodeError;
use super::flex::{float_opt, number_opt};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskPhase {
    /// `PHASE_TYPE_UNKNOW`, a real server enum member (not a decode fallback).
    Unknow,
    Pending,
    Running,
    Paused,
    Error,
    Complete,
    /// PV-02: any unrecognized phase value; never fails the whole object.
    Unknown,
}

impl<'de> Deserialize<'de> for TaskPhase {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Ok(match raw.as_str() {
            "PHASE_TYPE_UNKNOW" => TaskPhase::Unknow,
            "PHASE_TYPE_PENDING" => TaskPhase::Pending,
            "PHASE_TYPE_RUNNING" => TaskPhase::Running,
            "PHASE_TYPE_PAUSED" => TaskPhase::Paused,
            "PHASE_TYPE_ERROR" => TaskPhase::Error,
            "PHASE_TYPE_COMPLETE" => TaskPhase::Complete,
            _ => TaskPhase::Unknown,
        })
    }
}

/// One CLD-02/CLD-03 task object. Numeric and time fields stay raw
/// `Value`s so one malformed server value degrades a single accessor
/// instead of failing the whole task page (PV-01/PV-02); the accessors
/// below are the lenient readers.
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct TaskWire {
    pub id: Option<String>,
    pub r#type: Option<String>,
    #[serde(default)]
    pub phase: Option<TaskPhase>,
    #[serde(default)]
    pub progress: Option<Value>,
    #[serde(default)]
    pub file_id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub file_name: Option<String>,
    #[serde(default)]
    pub file_size: Option<Value>,
    #[serde(default)]
    pub status_size: Option<Value>,
    #[serde(default)]
    pub created_time: Option<String>,
    /// Carries the raw `params.url` (secret-bearing, PV-12): never printed.
    #[serde(default)]
    pub params: Option<Value>,
    /// SPC-B02: the reason code fields of a failed task. The prose `message` is
    /// deliberately absent — a sentence never becomes a reason.
    #[serde(default)]
    pub error: Option<Value>,
    #[serde(default)]
    pub error_code: Option<Value>,
    #[serde(default)]
    pub code: Option<Value>,
    #[serde(default)]
    pub details: Option<Value>,
    #[serde(default)]
    pub error_details: Option<Value>,
}

impl std::fmt::Debug for TaskWire {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskWire")
            .field("id", &self.id)
            .field("type", &self.r#type)
            .field("phase", &self.phase)
            .field("progress", &self.progress_percent())
            .field("file_id", &self.file_id)
            .field("file_name", &self.display_name())
            .field("params", &self.params.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
}

impl TaskWire {
    /// `progress` is a 0..=100 number on the wire (API-I13: `progress` is
    /// one of the few true numbers); malformed values read as no progress.
    pub fn progress_percent(&self) -> Option<f64> {
        self.progress.as_ref().and_then(float_opt)
    }

    /// `file_size` is a string number on the wire.
    pub fn file_size_bytes(&self) -> Option<u64> {
        self.file_size.as_ref().and_then(number_opt)
    }

    /// `status_size` counts the task's inner files when the server reports it.
    pub fn status_count(&self) -> Option<u32> {
        self.status_size
            .as_ref()
            .and_then(number_opt)
            .and_then(|count| u32::try_from(count).ok())
    }

    /// RFC 3339 `created_time`; unparseable values are `None`, never a guess.
    pub fn created_ms(&self) -> Option<i64> {
        parse_rfc3339_utc_ms(self.created_time.as_deref())
    }

    pub fn id(&self) -> Option<&str> {
        self.id.as_deref().filter(|id| !id.is_empty())
    }

    /// Batch task replies have no reliable single name (PV-18 spirit):
    /// `name` first, then `file_name`, blank when neither is present.
    pub fn display_name(&self) -> String {
        self.name
            .clone()
            .filter(|name| !name.is_empty())
            .or_else(|| self.file_name.clone().filter(|name| !name.is_empty()))
            .unwrap_or_default()
    }

    /// The submitted link (magnet or plain) when the server echoes it in
    /// `params.url`; used only for prefix checks, never printed (PV-12).
    pub fn param_url(&self) -> Option<&str> {
        self.params
            .as_ref()
            .and_then(|params| params.get("url"))
            .and_then(Value::as_str)
    }

    /// CLD-01 `params.thumbnail_link` (CLIP-3b): a signed CDN link, so it is
    /// only ever read into a redacting `SecretText` and never printed.
    pub fn param_thumbnail_link(&self) -> Option<&str> {
        self.params
            .as_ref()
            .and_then(|params| params.get("thumbnail_link"))
            .and_then(Value::as_str)
            .filter(|link| link.starts_with("https://") || link.starts_with("http://"))
    }

    /// SPC-B02: the task's own code fields in reading order. Only a code field
    /// is offered; nothing is searched inside server prose.
    pub fn reason_codes(&self) -> Vec<&str> {
        let mut out = Vec::new();
        if let Some(error) = &self.error {
            match error {
                Value::String(text) => out.push(text.as_str()),
                Value::Object(map) => {
                    for key in ["code", "error", "error_code", "reason"] {
                        if let Some(text) = map.get(key).and_then(Value::as_str) {
                            out.push(text);
                        }
                    }
                    for text in crate::wire::detail_code_fields(&[
                        map.get("details"),
                        map.get("error_details"),
                    ]) {
                        out.push(text);
                    }
                }
                _ => {}
            }
        }
        for value in [&self.error_code, &self.code] {
            if let Some(text) = value.as_ref().and_then(Value::as_str) {
                out.push(text);
            }
        }
        for text in
            crate::wire::detail_code_fields(&[self.details.as_ref(), self.error_details.as_ref()])
        {
            out.push(text);
        }
        out
    }

    /// SPC-B02: the shapes of the code fields, for the unrecognized-code log.
    pub fn reason_field_kinds(&self) -> Vec<&'static str> {
        fn kind(value: &Value) -> &'static str {
            match value {
                Value::String(_) => "str",
                Value::Number(_) => "num",
                Value::Object(_) => "obj",
                Value::Array(_) => "arr",
                Value::Bool(_) => "bool",
                Value::Null => "null",
            }
        }
        let mut out = Vec::new();
        for value in [&self.error, &self.error_code, &self.code]
            .into_iter()
            .flatten()
        {
            if !value.is_null() {
                out.push(kind(value));
            }
        }
        for value in [&self.details, &self.error_details].into_iter().flatten() {
            if !value.is_null() {
                out.push(kind(value));
            }
        }
        out
    }
}

pub fn decode_task(value: &Value) -> Result<TaskWire, WireDecodeError> {
    serde_json::from_value(value.clone()).map_err(|_| WireDecodeError::Invalid)
}

/// `GET /drive/v1/tasks` envelope (CLD-02): `tasks[]` plus the standard
/// `next_page_token`; `expires_in` is ignored.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct TaskPageWire {
    #[serde(default)]
    pub tasks: Option<Vec<TaskWire>>,
    #[serde(default)]
    pub next_page_token: Option<String>,
}

pub fn decode_task_page(value: &Value) -> Result<TaskPageWire, WireDecodeError> {
    serde_json::from_value(value.clone()).map_err(|_| WireDecodeError::Invalid)
}
