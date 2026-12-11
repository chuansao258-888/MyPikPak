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
    #[serde(default)]
    pub page_token: Option<String>,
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
    pub event_id: String,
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
    #[specta(type = Number)]
    pub play_seconds: u64,
    #[specta(type = Number)]
    pub play_duration: u64,
    pub updated_time: String,
    pub thumbnail: Option<String>,
    pub available: bool,
}

impl From<HistoryEntry> for HistoryEntryDto {
    fn from(value: HistoryEntry) -> Self {
        Self {
            event_id: String::new(),
            entry_id: value.entry_id.0,
            entry_name: value.entry_name,
            category: value.category,
            position_ms: value.position_ms,
            duration_ms: value.duration_ms,
            status: value.status,
            updated_at: value.updated_at,
            play_seconds: value.position_ms / 1_000,
            play_duration: value.duration_ms / 1_000,
            updated_time: String::new(),
            thumbnail: None,
            available: value.status != HistoryStatus::Unavailable,
        }
    }
}

impl HistoryEntryDto {
    pub fn from_server(value: mypikpak_domain::playback::ServerPlayEvent) -> Self {
        let entry_id = value
            .entry
            .as_ref()
            .map(|entry| entry.entry_id.0.clone())
            .unwrap_or(value.file_id);
        let entry_name = value
            .entry
            .as_ref()
            .map(|entry| entry.entry_name.clone())
            .unwrap_or_else(|| "文件不可用".into());
        let category = value
            .entry
            .as_ref()
            .map(|entry| entry.category)
            .unwrap_or(MediaCategory::Video);
        let updated_at = mypikpak_domain::time::parse_rfc3339_utc_ms(Some(&value.updated_time))
            .unwrap_or_default();
        Self {
            event_id: value.event_id,
            entry_id,
            entry_name,
            category,
            position_ms: value.play_seconds.saturating_mul(1_000),
            duration_ms: value.play_duration.saturating_mul(1_000),
            status: if value.unavailable {
                HistoryStatus::Unavailable
            } else {
                HistoryStatus::Resumable
            },
            updated_at,
            play_seconds: value.play_seconds,
            play_duration: value.play_duration,
            updated_time: value.updated_time,
            thumbnail: value.thumbnail,
            available: !value.unavailable,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlayHistoryListResultDto {
    pub entries: Vec<HistoryEntryDto>,
    pub next_cursor: Option<HistoryCursorDto>,
    #[serde(default)]
    pub next_page_token: Option<String>,
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlayHistoryIssueClearTokenInputDto {
    pub scope: HistoryClearScope,
    pub expected_session_id: String,
}

#[derive(Clone, Debug, Serialize, Type)]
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

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlayHistoryDeleteInputDto {
    pub entry_ids: Vec<String>,
    pub expected_session_id: String,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlayHistoryClearResultDto {
    pub entries: Vec<HistoryEntryDto>,
    #[serde(default)]
    pub next_page_token: Option<String>,
    #[specta(type = Number)]
    pub history_clear_epoch: u64,
}
