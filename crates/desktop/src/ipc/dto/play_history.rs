use mypikpak_domain::playback::{
    EntryId, HistoryClearScope, HistoryEntry, HistoryFilter, HistoryStatus, MediaCategory,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlayHistoryListInputDto {
    pub filter: HistoryFilter,
    pub after: Option<HistoryCursorDto>,
    pub expected_session_id: String,
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlayHistorySnapshotInputDto {
    pub filter: HistoryFilter,
    pub expected_session_id: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoryCursorDto {
    #[specta(type = Number)]
    pub updated_at: i64,
    pub entry_id: String,
}

impl From<HistoryCursorDto> for mypikpak_domain::playback::HistoryCursor {
    fn from(value: HistoryCursorDto) -> Self {
        Self {
            updated_at: value.updated_at,
            entry_id: EntryId(value.entry_id),
        }
    }
}

impl From<mypikpak_domain::playback::HistoryCursor> for HistoryCursorDto {
    fn from(value: mypikpak_domain::playback::HistoryCursor) -> Self {
        Self {
            updated_at: value.updated_at,
            entry_id: value.entry_id.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntryDto {
    pub entry_id: String,
    pub entry_name: String,
    pub category: MediaCategory,
    #[specta(type = Number)]
    pub position_ms: u64,
    #[specta(type = Number)]
    pub duration_ms: u64,
    pub status: HistoryStatus,
    #[specta(type = Number)]
    pub updated_at: i64,
}

impl From<HistoryEntry> for HistoryEntryDto {
    fn from(value: HistoryEntry) -> Self {
        Self {
            entry_id: value.entry_id.0,
            entry_name: value.entry_name,
            category: value.category,
            position_ms: value.position_ms,
            duration_ms: value.duration_ms,
            status: value.status,
            updated_at: value.updated_at,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlayHistoryListResultDto {
    pub entries: Vec<HistoryEntryDto>,
    pub next_cursor: Option<HistoryCursorDto>,
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlayHistoryIssueClearTokenInputDto {
    pub scope: HistoryClearScope,
    pub expected_session_id: String,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlayHistoryClearTokenDto {
    pub token: String,
    pub scope: HistoryClearScope,
    #[specta(type = Number)]
    pub affected_count: u64,
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlayHistoryClearInputDto {
    pub scope: HistoryClearScope,
    pub token: String,
    pub expected_session_id: String,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlayHistoryClearResultDto {
    pub entries: Vec<HistoryEntryDto>,
    #[specta(type = Number)]
    pub history_clear_epoch: u64,
}
