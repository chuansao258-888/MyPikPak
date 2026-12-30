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
    #[serde(rename = "PROHIBITED")]
    Prohibited,
}

impl ShareStatusCode {
    /// Lenient variant of the `Deserialize` impl: resolve and save fail the
    /// page on unknown values, while the my-shares list keeps the row and
    /// derives status from the official countdown (PV-02 spirit, PV3-03).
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
            "PROHIBITED" => Self::Prohibited,
            _ => return None,
        })
    }

    /// FB-13: explicit owner-state mapping; `None` means active for `OK` and
    /// the passcode states (LC-135 R1).
    // reuse-ignore: wire ShareStatusCode -> domain ShareStatus mapping is distinct from ShareStatus::label_key wording
    fn domain_status(self) -> Option<ShareStatus> {
        match self {
            Self::Deleted => Some(ShareStatus::Deleted),
            Self::Expired => Some(ShareStatus::Expired),
            Self::Auditing => Some(ShareStatus::Auditing),
            Self::SensitiveResource => Some(ShareStatus::SensitiveResource),
            Self::SensitiveWord => Some(ShareStatus::SensitiveWord),
            Self::MaxRestoreCount => Some(ShareStatus::MaxRestoreCount),
            Self::NotFound => Some(ShareStatus::NotFound),
            Self::Prohibited => Some(ShareStatus::Prohibited),
            Self::Ok | Self::PassCodeEmpty | Self::PassCodeError => None,
        }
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
    /// Owner-side state text supplied by the server (FB-13); sanitized before it
    /// reaches the domain record.
    #[serde(default)]
    pub share_status_text: Option<String>,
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
    pub expiration_left: Option<i64>,
    #[serde(default, deserialize_with = "i64_opt")]
    pub expiration_left_seconds: Option<i64>,
}

impl std::fmt::Debug for ShareRowWire {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShareRowWire")
            .field("share_id", &self.share_id)
            .field("share_status", &self.share_status)
            .field(
                "share_status_text",
                &self.share_status_text.as_ref().map(|_| "[REDACTED]"),
            )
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
            .field("expiration_left", &self.expiration_left)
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
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct ShareRestoreWire {
    #[serde(default)]
    pub params: Option<Value>,
    #[serde(default)]
    pub restore_task_id: Option<String>,
    #[serde(default)]
    pub restore_status: Option<String>,
}

impl std::fmt::Debug for ShareRestoreWire {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShareRestoreWire")
            .field("restore_task_id", &"[REDACTED]")
            .field("params", &"[REDACTED]")
            .finish()
    }
}

pub fn restore_map(params: Option<&Value>) -> Vec<(String, mypikpak_domain::drive::EntryId)> {
    let map = match params.and_then(|value| value.get("trace_file_ids")) {
        Some(Value::Object(map)) => map.clone(),
        Some(Value::String(text)) => {
            let Ok(Value::Object(map)) = serde_json::from_str::<Value>(text) else {
                return Vec::new();
            };
            map
        }
        _ => return Vec::new(),
    };
    map.into_iter()
        .filter_map(|(key, value)| {
            value
                .as_str()
                .filter(|v| !v.is_empty())
                .map(|v| (key, mypikpak_domain::drive::EntryId(v.to_owned())))
        })
        .collect()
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

/// Official countdown helper shared by `record_status` and
/// `active_expiration_label` (`main.1469fcd0.js`): `expiration_left_seconds`
/// is a correction to the whole days in `expiration_left`, negative for most
/// of the day. Returns `(days_left, remaining_seconds)` where
/// `remaining_seconds <= 0` means expired.
fn official_countdown(base_days: i64, left_seconds: Option<i64>) -> (i64, i64) {
    let seconds = left_seconds.unwrap_or(0);
    let days_left = if seconds < 0 {
        base_days.saturating_sub(1)
    } else {
        base_days
    };
    let remaining_seconds = base_days
        .saturating_mul(86_400)
        .saturating_add(seconds.min(0));
    (days_left, remaining_seconds)
}

/// List-row validity from `share_status` (API-I11, FB-13, LC-135): every
/// official 2.16.1 code has its own domain state. `OK` and the passcode
/// variants are always active owner shares (official `chunk/1445`: the owner
/// menu excludes only `SENSITIVE_WORD`, `SENSITIVE_RESOURCE`, `DELETED` and
/// `PROHIBITED`, and never judges `OK` by the countdown); `EXPIRED` alone
/// marks a known share expired; `DELETED` is its own `Deleted` state and
/// `Revoked` stays reserved for the optimistic local revoke. A forever share
/// ignores its countdown (PV3-02). Only a missing or unlisted list value
/// falls back to the official countdown (`expiration_left * 86400 +
/// min(seconds, 0) <= 0`), staying active when `expiration_left` is absent
/// (PV3-03 — list only; resolve and save stay strict).
pub fn record_status(
    code: Option<ShareStatusCode>,
    days: Option<i64>,
    expiration_left: Option<i64>,
    left_seconds: Option<i64>,
) -> ShareStatus {
    match code {
        // LC-135 R1: OK and the passcode states have no state of their own.
        Some(known) => known.domain_status().unwrap_or(ShareStatus::Active),
        // PV3-02: a forever share ignores the countdown.
        None if days == Some(-1) => ShareStatus::Active,
        None => match expiration_left {
            Some(left) if official_countdown(left, left_seconds).1 <= 0 => ShareStatus::Expired,
            _ => ShareStatus::Active,
        },
    }
}

/// Official `T(e)` active label (`main.1469fcd0.js`):
/// - `expiration_at == "-1"` (or forever days) -> `永久有效`;
/// - days left >= 1 -> `{N}天后过期` (official `shared-expired-days`);
/// - otherwise remaining hours -> `{N}小时后过期` (official `shared-expired-hours`).
pub fn active_expiration_label(
    expiration_at: Option<&str>,
    expiration_days: Option<i64>,
    expiration_left: Option<i64>,
    expiration_left_seconds: Option<i64>,
) -> String {
    if expiration_at == Some("-1") || expiration_days == Some(-1) {
        return ShareExpiration::Forever.display_label();
    }
    let base_days = expiration_left.or(expiration_days).unwrap_or(0);
    let (days_left, _) = official_countdown(base_days, expiration_left_seconds);
    if days_left >= 1 {
        return format!("{days_left}天后过期");
    }
    if let Some(seconds) = expiration_left_seconds.filter(|seconds| *seconds != 0) {
        let hours = (((86400 + seconds) as f64) / 3600.0).ceil() as i64;
        return format!("{}小时后过期", hours.max(1));
    }
    expiration_label(expiration_days, expiration_at)
        .unwrap_or_else(|| ShareExpiration::Forever.display_label())
}

/// Server `share_status_text` is display-only text: drop control characters,
/// trim and cap its length so it can never break layout or carry markup.
pub fn sanitize_status_text(value: Option<&str>) -> Option<String> {
    let cleaned: String = value?
        .chars()
        .filter(|character| !character.is_control())
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    let capped: String = trimmed.chars().take(128).collect();
    let capped = capped.trim_end();
    (!capped.is_empty()).then(|| capped.to_owned())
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
    let status = record_status(
        row.status_code(),
        row.expiration_days,
        row.expiration_left,
        row.expiration_left_seconds,
    );
    let expiration_display_label = if status == ShareStatus::Active {
        Some(active_expiration_label(
            row.expiration_at.as_deref(),
            row.expiration_days,
            row.expiration_left,
            row.expiration_left_seconds,
        ))
    } else {
        expiration_label(row.expiration_days, row.expiration_at.as_deref())
    };
    ShareRecord {
        id: ShareId(row.share_id.clone()),
        name: row
            .title
            .clone()
            .filter(|title| !title.is_empty())
            .unwrap_or_default(),
        status,
        expiration_display_label,
        status_label: sanitize_status_text(row.share_status_text.as_deref()),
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

#[cfg(test)]
mod tests {
    use super::{
        ShareRowWire, ShareStatus, ShareStatusCode, active_expiration_label, decode_share_list,
        record_status, row_to_record, sanitize_status_text,
    };

    #[test]
    fn share_status_truth_table_maps_all_eleven_official_codes() {
        let cases = [
            ("OK", ShareStatus::Active, "active"),
            ("PASS_CODE_EMPTY", ShareStatus::Active, "active"),
            ("PASS_CODE_ERROR", ShareStatus::Active, "active"),
            (
                "MAX_RESTORE_COUNT",
                ShareStatus::MaxRestoreCount,
                "max_restore_count",
            ),
            ("EXPIRED", ShareStatus::Expired, "expired"),
            ("DELETED", ShareStatus::Deleted, "deleted"),
            (
                "SENSITIVE_RESOURCE",
                ShareStatus::SensitiveResource,
                "sensitive_resource",
            ),
            (
                "SENSITIVE_WORD",
                ShareStatus::SensitiveWord,
                "sensitive_word",
            ),
            ("AUDITING", ShareStatus::Auditing, "auditing"),
            ("NOT_FOUND", ShareStatus::NotFound, "not_found"),
            ("PROHIBITED", ShareStatus::Prohibited, "prohibited"),
        ];
        assert_eq!(cases.len(), 11, "all official 2.16.1 share status codes");
        for (wire, status, label_key) in cases {
            let code = ShareStatusCode::from_wire(wire);
            assert!(code.is_some(), "wire code {wire} must decode");
            assert_eq!(
                record_status(code, Some(7), Some(7), Some(3600)),
                status,
                "wire code {wire} maps to {status:?}"
            );
            assert_eq!(status.label_key(), label_key, "label key for {wire}");
            assert_eq!(
                status.is_valid_link(),
                status == ShareStatus::Active,
                "valid link only for active ({wire})"
            );
        }
        assert_eq!(ShareStatusCode::from_wire("UNLISTED"), None);
        // Unknown list values keep the row and derive status from the official countdown.
        assert_eq!(
            record_status(None, Some(7), Some(7), Some(3600)),
            ShareStatus::Active
        );
        assert_eq!(
            record_status(None, Some(7), Some(0), Some(0)),
            ShareStatus::Expired
        );
        assert_eq!(
            record_status(None, Some(-1), Some(0), Some(0)),
            ShareStatus::Active
        );
    }

    #[test]
    fn lc135_a_fresh_seven_day_share_is_active() {
        let row: ShareRowWire = serde_json::from_value(serde_json::json!({
            "share_id": "SH-LC135",
            "share_status": "OK",
            "expiration_days": "7",
            "expiration_left": "7",
            "expiration_left_seconds": "-120",
            "expiration_at": "2027-01-06T00:00:00Z"
        }))
        .unwrap();
        let record = row_to_record(&row);
        assert_eq!(record.status, ShareStatus::Active);
        assert_eq!(
            record.expiration_display_label.as_deref(),
            Some("6天后过期")
        );
        // Even with zero left, OK stays active (LC-135 R1).
        assert_eq!(
            record_status(Some(ShareStatusCode::Ok), Some(7), Some(0), Some(-120)),
            ShareStatus::Active
        );
        assert_eq!(
            record_status(
                Some(ShareStatusCode::PassCodeEmpty),
                Some(7),
                Some(0),
                Some(-120)
            ),
            ShareStatus::Active
        );
        assert_eq!(
            record_status(
                Some(ShareStatusCode::PassCodeError),
                Some(7),
                Some(0),
                Some(-120)
            ),
            ShareStatus::Active
        );
    }

    #[test]
    fn lc135_the_server_word_expired_counts() {
        assert_eq!(
            record_status(Some(ShareStatusCode::Expired), Some(7), Some(7), Some(3600)),
            ShareStatus::Expired
        );
    }

    #[test]
    fn lc135_an_unlisted_status_uses_the_official_countdown() {
        // Without expiration_left an unlisted status stays active.
        assert_eq!(
            record_status(None, Some(7), None, Some(-120)),
            ShareStatus::Active
        );
        // With positive days and negative seconds correction it stays active.
        assert_eq!(
            record_status(None, Some(7), Some(7), Some(-120)),
            ShareStatus::Active
        );
        assert_eq!(
            record_status(None, Some(7), Some(1), Some(-120)),
            ShareStatus::Active
        );
        // With 0 days left and <= 0 correction it is expired.
        assert_eq!(
            record_status(None, Some(7), Some(0), Some(-120)),
            ShareStatus::Expired
        );
        assert_eq!(
            record_status(None, Some(7), Some(0), Some(0)),
            ShareStatus::Expired
        );
        assert_eq!(
            record_status(None, Some(7), Some(0), Some(3600)),
            ShareStatus::Expired
        );
        // Forever share ignores the countdown (PV3-02).
        assert_eq!(
            record_status(None, Some(-1), Some(0), Some(-120)),
            ShareStatus::Active
        );
    }

    #[test]
    fn decode_row_reads_status_text_and_active_label_formula() {
        let decoded = decode_share_list(&serde_json::json!({
            "data": [{
                "share_id": "SH1",
                "share_status": "DELETED",
                "share_status_text": " 文件已被删除\u{0001} ",
                "title": "t"
            }],
            "next_page_token": ""
        }))
        .unwrap();
        let row = decoded.data.unwrap().remove(0);
        let record = row_to_record(&row);
        assert_eq!(record.status, ShareStatus::Deleted);
        assert_eq!(record.status_label.as_deref(), Some("文件已被删除"));

        let mut wire: ShareRowWire = serde_json::from_value(serde_json::json!({
            "share_id": "SH2",
            "share_status": "OK",
            "expiration_at": "-1"
        }))
        .unwrap();
        assert_eq!(
            row_to_record(&wire).expiration_display_label.as_deref(),
            Some("永久有效")
        );
        wire.expiration_at = Some("2026-12-01T00:00:00Z".into());
        wire.expiration_left = Some(4);
        wire.expiration_left_seconds = Some(3600);
        assert_eq!(
            row_to_record(&wire).expiration_display_label.as_deref(),
            Some("4天后过期")
        );
        wire.expiration_left = Some(0);
        wire.expiration_left_seconds = Some(3600);
        assert_eq!(
            active_expiration_label(wire.expiration_at.as_deref(), None, Some(0), Some(3600)),
            "25小时后过期"
        );
        assert_eq!(
            active_expiration_label(None, Some(7), None, Some(86400)),
            "7天后过期"
        );
        assert_eq!(sanitize_status_text(Some("  ")), None);
    }
}

#[cfg(test)]
mod lc117_tests {
    use super::restore_map;
    use serde_json::json;

    #[test]
    fn lc117_a_broken_map_is_empty() {
        for value in [
            json!({}),
            json!({"trace_file_ids": ""}),
            json!({"trace_file_ids": "broken"}),
            json!({"trace_file_ids": "{\"id\": 123}"}),
        ] {
            assert!(restore_map(Some(&value)).is_empty());
        }
        assert!(restore_map(None).is_empty());
    }

    #[test]
    fn lc117_a_direct_map_is_read() {
        let value = json!({"trace_file_ids": {"old": "new"}});
        assert_eq!(
            restore_map(Some(&value)),
            vec![(
                "old".to_owned(),
                mypikpak_domain::drive::EntryId("new".to_owned())
            )]
        );
    }
}
