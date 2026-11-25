use serde::Deserialize;
use serde_json::Value;

use super::WireDecodeError;
use super::flex::u64_opt;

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

#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct TaskWire {
    pub id: Option<String>,
    pub r#type: Option<String>,
    #[serde(default)]
    pub phase: Option<TaskPhase>,
    #[serde(default, deserialize_with = "u64_opt")]
    pub progress: Option<u64>,
    #[serde(default)]
    pub file_id: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
}

impl std::fmt::Debug for TaskWire {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskWire")
            .field("id", &self.id)
            .field("type", &self.r#type)
            .field("phase", &self.phase)
            .field("progress", &self.progress)
            .field("file_id", &self.file_id)
            .field("message", &self.message.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
}

pub fn decode_task(value: &Value) -> Result<TaskWire, WireDecodeError> {
    serde_json::from_value(value.clone()).map_err(|_| WireDecodeError::Invalid)
}
