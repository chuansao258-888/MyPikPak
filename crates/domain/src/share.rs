use crate::{
    drive::{BatchItemResult, EntryId, EntryKind},
    time::CalendarDate,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveTarget {
    Landing,
    Root,
    Folder(EntryId),
}

#[derive(Clone, PartialEq, Eq)]
pub struct SharedSave {
    pub results: Vec<BatchItemResult>,
    pub created: Vec<(String, EntryId)>,
}

impl std::fmt::Debug for SharedSave {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedSave")
            .field("results", &self.results.len())
            .field("created", &"[REDACTED]")
            .finish()
    }
}

const SHARED_PREFIX: &str = "shared:";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SharedRef {
    pub handle: String,
    pub file_id: String,
}

impl SharedRef {
    pub fn new(handle: impl Into<String>, file_id: impl Into<String>) -> Option<Self> {
        let handle = handle.into();
        let file_id = file_id.into();
        if handle.is_empty() || file_id.is_empty() || handle.contains(':') || file_id.contains(':')
        {
            return None;
        }
        Some(Self { handle, file_id })
    }

    pub fn entry_id(&self) -> EntryId {
        EntryId(format!("{SHARED_PREFIX}{}:{}", self.handle, self.file_id))
    }

    pub fn parse(id: &EntryId) -> Option<Self> {
        let rest = id.0.strip_prefix(SHARED_PREFIX)?;
        let (handle, file_id) = rest.split_once(':')?;
        Self::new(handle, file_id)
    }
}

impl EntryId {
    pub fn is_shared(&self) -> bool {
        SharedRef::parse(self).is_some()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ShareId(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum SharePresetDays {
    Seven = 7,
    Fourteen = 14,
    Thirty = 30,
}

impl SharePresetDays {
    pub const fn as_u16(self) -> u16 {
        self as u16
    }

    pub const fn as_i64(self) -> i64 {
        self as i64
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum ShareExpiration {
    Forever,
    Preset { days: SharePresetDays },
    Custom { date: CalendarDate },
}

impl ShareExpiration {
    pub fn display_label(&self) -> String {
        match self {
            Self::Forever => "永久有效".into(),
            Self::Preset { days } => format!("{} 天", days.as_u16()),
            Self::Custom { date } => format!("{}年{}月{}日", date.year, date.month, date.day),
        }
    }

    pub fn valid_on(&self, today: CalendarDate) -> bool {
        match self {
            Self::Forever | Self::Preset { .. } => true,
            Self::Custom { date } => date.is_valid() && *date >= today,
        }
    }

    /// Official My Shares active-status wording (`T(e)` in the 2.16.1 renderer):
    /// `永久有效` / `{N}天后过期` / custom date.
    pub fn status_label(&self) -> String {
        match self {
            Self::Forever => "永久有效".into(),
            Self::Preset { days } => format!("{}天后过期", days.as_u16()),
            Self::Custom { date } => format!("{}年{}月{}日", date.year, date.month, date.day),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ShareStatus {
    Active,
    Expired,
    Deleted,
    Revoked,
    Auditing,
    SensitiveResource,
    SensitiveWord,
    MaxRestoreCount,
    NotFound,
    Prohibited,
}

impl ShareStatus {
    /// FB-14/15: only an active share exposes a usable link.
    pub const fn is_valid_link(self) -> bool {
        matches!(self, Self::Active)
    }

    /// Stable wording key shared by the truth table and the UI fallbacks.
    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Expired => "expired",
            Self::Deleted => "deleted",
            Self::Revoked => "revoked",
            Self::Auditing => "auditing",
            Self::SensitiveResource => "sensitive_resource",
            Self::SensitiveWord => "sensitive_word",
            Self::MaxRestoreCount => "max_restore_count",
            Self::NotFound => "not_found",
            Self::Prohibited => "prohibited",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareRecord {
    pub id: ShareId,
    pub name: String,
    pub status: ShareStatus,
    pub expiration_display_label: Option<String>,
    /// Sanitized server `share_status_text` (FB-13); empty values stay `None`.
    pub status_label: Option<String>,
    pub created_at: Option<String>,
    pub modified_at: Option<String>,
    pub size_bytes: Option<u64>,
    pub view_count: Option<u64>,
    pub save_count: Option<u64>,
    pub follower_count: Option<u64>,
    pub file_count: Option<u64>,
    /// SHR-03 `file_kind` when the server states it; `None` means the UI
    /// falls back to its name/count inference.
    pub entry_kind: Option<EntryKind>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct CreatedShare {
    pub record: ShareRecord,
    pub share_url: String,
    pub passcode: Option<String>,
}
impl std::fmt::Debug for CreatedShare {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CreatedShare")
            .field("record", &self.record)
            .field("share_url", &"[REDACTED]")
            .field("passcode", &self.passcode.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
}
pub type ShareDetail = CreatedShare;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ShareStatusFilter {
    #[default]
    All,
    Active,
    Expired,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareListCounts {
    pub all: u64,
    pub active: u64,
    pub expired: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareListQuery {
    pub cursor: Option<String>,
    pub filter: ShareStatusFilter,
    pub sort: ShareSort,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ShareSort {
    #[default]
    Created,
    Modified,
}
/// PR-9 / FB-16: list-carried link data kept internal to the provider/core
/// boundary. It never enters DTOs, snapshots or logs, and every `Debug` redacts
/// both fields like `CreatedShare`.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ShareListLink {
    pub share_url: String,
    pub pass_code: Option<String>,
}

impl std::fmt::Debug for ShareListLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShareListLink")
            .field("share_url", &"[REDACTED]")
            .field("pass_code", &self.pass_code.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ShareListPage {
    pub items: Vec<ShareRecord>,
    pub next_cursor: Option<String>,
    pub counts: Option<ShareListCounts>,
    /// Internal link cache seed (FB-16); never serialized into DTOs/snapshots.
    pub links: std::collections::HashMap<ShareId, ShareListLink>,
}

impl std::fmt::Debug for ShareListPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShareListPage")
            .field("items", &self.items)
            .field("next_cursor", &self.next_cursor)
            .field("counts", &self.counts)
            .field("links", &self.links.len())
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedFileItem {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub size_bytes: Option<u64>,
}
#[derive(Clone, PartialEq, Eq)]
pub struct ExternalShareSnapshot {
    pub handle: Option<String>,
    pub title_label: Option<String>,
    pub items: Vec<SharedFileItem>,
}

impl std::fmt::Debug for ExternalShareSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExternalShareSnapshot")
            .field("item_count", &self.items.len())
            .finish()
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ExternalUnavailableReason {
    Expired,
    Revoked,
    NotFound,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolveOutcome {
    Ok(ExternalShareSnapshot),
    PasscodeRequired,
    Unavailable { reason: ExternalUnavailableReason },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmationTicket {
    pub token: String,
    pub share_ids: Vec<ShareId>,
}

#[cfg(test)]
mod tests {
    use super::{ShareExpiration, SharePresetDays};
    use crate::time::CalendarDate;

    #[test]
    fn display_labels_match_variants() {
        assert_eq!(ShareExpiration::Forever.display_label(), "永久有效");
        assert_eq!(
            ShareExpiration::Preset {
                days: SharePresetDays::Seven
            }
            .display_label(),
            "7 天"
        );
        assert_eq!(
            ShareExpiration::Preset {
                days: SharePresetDays::Fourteen
            }
            .display_label(),
            "14 天"
        );
        assert_eq!(
            ShareExpiration::Preset {
                days: SharePresetDays::Thirty
            }
            .display_label(),
            "30 天"
        );
        assert_eq!(
            ShareExpiration::Custom {
                date: CalendarDate::new(2026, 11, 27)
            }
            .display_label(),
            "2026年11月27日"
        );
    }

    #[test]
    fn custom_date_validation_rejects_past_and_invalid_and_accepts_today_or_later() {
        let today = CalendarDate::new(2026, 11, 27);
        assert!(ShareExpiration::Forever.valid_on(today));
        assert!(
            ShareExpiration::Preset {
                days: SharePresetDays::Seven
            }
            .valid_on(today)
        );
        assert!(
            ShareExpiration::Custom { date: today }.valid_on(today),
            "today is valid"
        );
        assert!(
            ShareExpiration::Custom {
                date: CalendarDate::new(2026, 11, 28)
            }
            .valid_on(today)
        );
        assert!(
            !ShareExpiration::Custom {
                date: CalendarDate::new(2026, 11, 26)
            }
            .valid_on(today),
            "past date must be rejected"
        );
        assert!(
            !ShareExpiration::Custom {
                date: CalendarDate::new(2026, 2, 29)
            }
            .valid_on(CalendarDate::new(2026, 1, 1)),
            "invalid calendar date must be rejected"
        );
    }

    #[test]
    fn lc116_a_shared_id_survives_the_round_trip_and_refuses_colons() {
        let reference = super::SharedRef::new("handle-1", "file-2").unwrap();
        let id = reference.entry_id();
        assert!(id.is_shared());
        assert_eq!(super::SharedRef::parse(&id), Some(reference));

        let plain = crate::drive::EntryId("file-2".into());
        assert!(!plain.is_shared());
        assert_eq!(super::SharedRef::parse(&plain), None);

        assert_eq!(super::SharedRef::new("bad:handle", "file-2"), None);
        assert_eq!(super::SharedRef::new("handle-1", "bad:file"), None);
        assert_eq!(super::SharedRef::new("", "file-2"), None);
        assert_eq!(super::SharedRef::new("handle-1", ""), None);

        let colon_id = crate::drive::EntryId("shared:handle-1:bad:file".into());
        assert!(!colon_id.is_shared());
        assert_eq!(super::SharedRef::parse(&colon_id), None);

        let missing_part = crate::drive::EntryId("shared:only-handle".into());
        assert!(!missing_part.is_shared());
        assert_eq!(super::SharedRef::parse(&missing_part), None);
    }
}
