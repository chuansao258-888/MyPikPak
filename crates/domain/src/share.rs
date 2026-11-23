#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ShareId(pub String);

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum ShareExpiration {
    Forever,
    Days { days: u16 },
}

impl ShareExpiration {
    pub fn display_label(&self) -> String {
        match self {
            Self::Forever => "永久有效".into(),
            Self::Days { days } => format!("{days} 天"),
        }
    }
    pub fn valid(&self) -> bool {
        matches!(self, Self::Forever | Self::Days { days: 1..=365 })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, specta::Type)]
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
