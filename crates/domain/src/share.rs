use crate::{drive::EntryKind, time::CalendarDate};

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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ShareStatus {
    Active,
    Expired,
    Revoked,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareRecord {
    pub id: ShareId,
    pub name: String,
    pub status: ShareStatus,
    pub expiration_display_label: Option<String>,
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareListPage {
    pub items: Vec<ShareRecord>,
    pub next_cursor: Option<String>,
    pub counts: Option<ShareListCounts>,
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
}
