//! Share wire DTOs (SHR-01..04/10/11, SHR-20).
//!
//! Validity is read exclusively from `share_status` (API-I11): an unknown
//! value fails the decode and surfaces as `DriveInvalidResponse` instead of
//! falling back to the HTTP status. `share_url`, `pass_code` and
//! `pass_code_token` are secret-bearing (PV-12): every `Debug` here redacts
//! them like `SecretText`.

use serde::Deserialize;
use serde_json::Value;

use mypikpak_domain::drive::EntryKind;
use mypikpak_domain::share::{ShareExpiration, ShareId, SharePresetDays, ShareRecord, ShareStatus};

use super::WireDecodeError;
use super::file::FileWire;
use super::flex::{i64_opt, u64_opt};

/// The SHR-10 value list (OFFICIAL 2.16.1, re-checked 2026-11-25). Any other
/// string fails deserialization: unlisted values are invalid responses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum ShareStatusCode {
    #[serde(rename = "OK")]
    Ok,
    #[serde(rename = "PASS_CODE_EMPTY")]
    PassCodeEmpty,
    #[serde(rename = "PASS_CODE_ERROR")]
    PassCodeError,
    #[serde(rename = "DELETED")]
    Deleted,
    #[serde(rename = "EXPIRED")]
    Expired,
    #[serde(rename = "NOT_FOUND")]
    NotFound,
    #[serde(rename = "AUDITING")]
    Auditing,
    #[serde(rename = "MAX_RESTORE_COUNT")]
    MaxRestoreCount,
    #[serde(rename = "SENSITIVE_RESOURCE")]
    SensitiveResource,
    #[serde(rename = "SENSITIVE_WORD")]
    SensitiveWord,
}

impl ShareStatusCode {
    /// Lenient variant of the `Deserialize` impl: resolve and save fail the
    /// page on unknown values, while the my-shares list keeps the row and
    /// derives status from expiration alone (PV-02 spirit, PV3-03).
    pub fn from_wire(value: &str) -> Option<Self> {
        Some(match value {
            "OK" => Self::Ok,
            "PASS_CODE_EMPTY" => Self::PassCodeEmpty,
            "PASS_CODE_ERROR" => Self::PassCodeError,
            "DELETED" => Self::Deleted,
            "EXPIRED" => Self::Expired,
            "NOT_FOUND" => Self::NotFound,
            "AUDITING" => Self::Auditing,
            "MAX_RESTORE_COUNT" => Self::MaxRestoreCount,
            "SENSITIVE_RESOURCE" => Self::SensitiveResource,
            "SENSITIVE_WORD" => Self::SensitiveWord,
            _ => return None,
        })
    }
}

/// One `data[]` element of `GET /drive/v1/share/list` (SHR-03); numeric
/// fields are strings on the wire (API-I13, PV-01).
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct ShareRowWire {
    pub share_id: String,
    /// Raw here: an unknown value in the LIST keeps the row (PV3-03), unlike
    /// the strict `ShareOpenWire.share_status`.
    pub share_status: String,
    #[serde(default)]
    pub share_url: Option<String>,
    #[serde(default)]
    pub pass_code: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    /// SHR-03 `file_kind` (`drive#folder` / `drive#file`); absent or unlisted
    /// values stay `None` and the UI keeps its inference.
    #[serde(default)]
    pub file_kind: Option<String>,
    #[serde(default, deserialize_with = "u64_opt")]
    pub file_num: Option<u64>,
    #[serde(default, deserialize_with = "u64_opt")]
    pub file_size: Option<u64>,
    #[serde(default, deserialize_with = "u64_opt")]
    pub view_count: Option<u64>,
    #[serde(default, deserialize_with = "u64_opt")]
    pub restore_count: Option<u64>,
    #[serde(default, deserialize_with = "u64_opt")]
    pub follow_count: Option<u64>,
    #[serde(default)]
    pub create_time: Option<String>,
    #[serde(default)]
    pub expiration_at: Option<String>,
    #[serde(default, deserialize_with = "i64_opt")]
    pub expiration_days: Option<i64>,
    #[serde(default, deserialize_with = "i64_opt")]
    pub expiration_left_seconds: Option<i64>,
}

impl std::fmt::Debug for ShareRowWire {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShareRowWire")
            .field("share_id", &self.share_id)
            .field("share_status", &self.share_status)
            .field("share_url", &secret(&self.share_url))
            .field("pass_code", &secret(&self.pass_code))
            .field("title", &self.title.as_ref().map(|_| "[REDACTED]"))
            .field("file_kind", &self.file_kind)
            .field("file_num", &self.file_num)
            .field("file_size", &self.file_size)
            .field("view_count", &self.view_count)
            .field("restore_count", &self.restore_count)
            .field("follow_count", &self.follow_count)
            .field("create_time", &self.create_time)
            .field("expiration_days", &self.expiration_days)
            .field("expiration_left_seconds", &self.expiration_left_seconds)
            .finish()
    }
}

impl ShareRowWire {
    pub fn status_code(&self) -> Option<ShareStatusCode> {
        ShareStatusCode::from_wire(&self.share_status)
    }
}

/// `GET /drive/v1/share/list` envelope: the collection key is `data[]`,
/// not `shares[]` (SHR-03 LIVE).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct ShareListWire {
    #[serde(default)]
    pub data: Option<Vec<ShareRowWire>>,
    #[serde(default)]
    pub next_page_token: Option<String>,
}

/// `GET /drive/v1/share` page (SHR-10): the validity carrier plus the
/// shared file pages and the in-memory-only `pass_code_token` (API-I22).
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct ShareOpenWire {
    pub share_status: ShareStatusCode,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub files: Option<Vec<FileWire>>,
    #[serde(default)]
    pub next_page_token: Option<String>,
    #[serde(default)]
    pub pass_code_token: Option<String>,
}

impl std::fmt::Debug for ShareOpenWire {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShareOpenWire")
            .field("share_status", &self.share_status)
            .field("title", &self.title.as_ref().map(|_| "[REDACTED]"))
            .field("files", &self.files.as_ref().map(Vec::len))
            .field("pass_code_token", &secret(&self.pass_code_token))
            .finish()
    }
}

/// `POST /drive/v1/share` answer (SHR-01). `share_error_files` is inspected
/// for emptiness only; its per-file reasons are server text (PV-03).
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct ShareCreateWire {
    #[serde(default)]
    pub share_id: Option<String>,
    #[serde(default)]
    pub share_url: Option<String>,
    #[serde(default)]
    pub pass_code: Option<String>,
    #[serde(default)]
    pub share_error_files: Option<Vec<Value>>,
}

impl std::fmt::Debug for ShareCreateWire {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShareCreateWire")
            .field("share_id", &self.share_id)
            .field("share_url", &secret(&self.share_url))
            .field("pass_code", &secret(&self.pass_code))
            .field("share_error_files", &self.share_error_files_len())
            .finish()
    }
}

impl ShareCreateWire {
    pub fn share_id(&self) -> Option<&str> {
        self.share_id.as_deref().filter(|id| !id.is_empty())
    }

    pub fn has_error_files(&self) -> bool {
        self.share_error_files
            .as_ref()
            .is_some_and(|files| !files.is_empty())
    }

    fn share_error_files_len(&self) -> usize {
        self.share_error_files.as_ref().map_or(0, Vec::len)
    }
}

/// `POST /drive/v1/share/restore` answer (SHR-11). `restore_status` values
/// are not proven (C2 recorded only that the field exists), so only the
/// task id drives the outcome.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ShareRestoreWire {
    #[serde(default)]
    pub restore_task_id: Option<String>,
    #[serde(default)]
    pub restore_status: Option<String>,
}

impl ShareRestoreWire {
    pub fn task_id(&self) -> Option<&str> {
        self.restore_task_id.as_deref().filter(|id| !id.is_empty())
    }
}

fn secret(value: &Option<String>) -> &'static str {
    if value.as_deref().is_some_and(|v| !v.is_empty()) {
        "[REDACTED]"
    } else {
        "None"
    }
}

pub fn decode_share_list(value: &Value) -> Result<ShareListWire, WireDecodeError> {
    serde_json::from_value(value.clone()).map_err(|_| WireDecodeError::Invalid)
}

pub fn decode_share_open(value: &Value) -> Result<ShareOpenWire, WireDecodeError> {
    serde_json::from_value(value.clone()).map_err(|_| WireDecodeError::Invalid)
}

pub fn decode_share_create(value: &Value) -> Result<ShareCreateWire, WireDecodeError> {
    serde_json::from_value(value.clone()).map_err(|_| WireDecodeError::Invalid)
}

pub fn decode_share_restore(value: &Value) -> Result<ShareRestoreWire, WireDecodeError> {
    serde_json::from_value(value.clone()).map_err(|_| WireDecodeError::Invalid)
}

/// List-row validity from `share_status` (API-I11): `DELETED` revokes and
/// `EXPIRED` expires; a forever share ignores its countdown (PV3-02) and an
/// unlisted value keeps the row, judged by `expiration_left_seconds` alone
/// (PV3-03 — list only; resolve and save stay strict).
pub fn record_status(
    code: Option<ShareStatusCode>,
    days: Option<i64>,
    left_seconds: Option<i64>,
) -> ShareStatus {
    match code {
        Some(ShareStatusCode::Deleted) => ShareStatus::Revoked,
        Some(ShareStatusCode::Expired) => ShareStatus::Expired,
        // PV3-02: a forever share ignores the countdown.
        _ if days == Some(-1) => ShareStatus::Active,
        _ if left_seconds.is_some_and(|left| left <= 0) => ShareStatus::Expired,
        _ => ShareStatus::Active,
    }
}

/// Server rows carry `expiration_days` as a string number and `expiration_at`
/// as an RFC 3339 string; preset/forever labels use the domain enum while
/// custom/server-normalized expirations display `expiration_at` as-is (API-I21).
pub fn expiration_label(days: Option<i64>, expiration_at: Option<&str>) -> Option<String> {
    let custom_at = || {
        expiration_at
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    match days {
        Some(-1) => Some(ShareExpiration::Forever.display_label()),
        Some(7) => Some(
            ShareExpiration::Preset {
                days: SharePresetDays::Seven,
            }
            .display_label(),
        ),
        Some(14) => Some(
            ShareExpiration::Preset {
                days: SharePresetDays::Fourteen,
            }
            .display_label(),
        ),
        Some(30) => Some(
            ShareExpiration::Preset {
                days: SharePresetDays::Thirty,
            }
            .display_label(),
        ),
        Some(1) => custom_at(),
        Some(days) if days > 0 => custom_at().or_else(|| Some(format!("{days} 天"))),
        _ => None,
    }
}

/// SHR-03 `file_kind`: only the two LIVE values name an entry kind; missing
/// and unknown values return `None` (PV-02 spirit, no inference here).
pub fn entry_kind(file_kind: Option<&str>) -> Option<EntryKind> {
    match file_kind {
        Some("drive#folder") => Some(EntryKind::Folder),
        Some("drive#file") => Some(EntryKind::File),
        _ => None,
    }
}

pub fn row_to_record(row: &ShareRowWire) -> ShareRecord {
    ShareRecord {
        id: ShareId(row.share_id.clone()),
        name: row
            .title
            .clone()
            .filter(|title| !title.is_empty())
            .unwrap_or_default(),
        status: record_status(
            row.status_code(),
            row.expiration_days,
            row.expiration_left_seconds,
        ),
        expiration_display_label: expiration_label(
            row.expiration_days,
            row.expiration_at.as_deref(),
        ),
        created_at: row.create_time.clone().filter(|value| !value.is_empty()),
        // The server list exposes no modification field: `modified_at`
        // stays None and Modified sorting reuses the created order.
        modified_at: None,
        size_bytes: row.file_size,
        view_count: row.view_count,
        save_count: row.restore_count,
        follower_count: row.follow_count,
        file_count: row.file_num,
        entry_kind: entry_kind(row.file_kind.as_deref()),
    }
}

pub fn row_to_share_url(row: &ShareRowWire) -> String {
    row.share_url.clone().unwrap_or_default()
}

pub fn row_to_passcode(row: &ShareRowWire) -> Option<String> {
    row.pass_code.clone().filter(|code| !code.is_empty())
}

/// Defensive `GET /phrase/v1/content/list?type=share&phrase=` decode
/// (SHR-20): the positive shape is NOT_PROVEN, so the share id is looked
/// for under `data` / `items[0]` / `list[0]` with the legacy key aliases.
/// `None` means the shape carries no share id and the caller reports
/// `DriveInvalidResponse`.
pub fn phrase_share_id(value: &Value) -> Option<String> {
    let root = match value.get("data") {
        Some(Value::Object(_) | Value::Array(_)) => value.get("data")?,
        _ => value,
    };
    let row = match root {
        Value::Array(items) => items.first()?,
        Value::Object(map) => match map.get("items").or(map.get("list")) {
            Some(Value::Array(items)) => items.first()?,
            _ => root,
        },
        _ => return None,
    };
    ["share_id", "shareId", "id"]
        .iter()
        .filter_map(|key| row.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .find(|value| !value.is_empty())
        .map(str::to_owned)
}
