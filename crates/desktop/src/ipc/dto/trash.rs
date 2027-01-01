use super::common::{BatchItemResultDto, batch_results, safe_integer};
use mypikpak_core::trash::{DeleteOutcome, EmptyResult, TrashChange, TrashListOutcome};
use mypikpak_domain::drive::{EntryCategory, EntryKind, FilterCategory, SortDirection};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::trash::{ConfirmationScope, ConfirmationTicket, TrashEntry, TrashListQuery};
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrashSubscribeChangesInputDto {
    pub expected_session_id: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TrashChangeDto {
    pub account_scope: String,
}

impl From<TrashChange> for TrashChangeDto {
    fn from(value: TrashChange) -> Self {
        Self {
            account_scope: value.account_scope,
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrashMoveInputDto {
    pub entry_ids: Vec<String>,
    pub expected_session_id: String,
    pub request_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrashListInputDto {
    #[serde(default)]
    pub(crate) filter_category: Option<FilterCategory>,
    #[serde(default)]
    pub(crate) sort_direction: Option<SortDirection>,
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    rediscover: Option<bool>,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrashSnapshotInputDto {
    #[serde(default)]
    pub(crate) filter_category: Option<FilterCategory>,
    #[serde(default)]
    pub(crate) sort_direction: Option<SortDirection>,
    pub expected_session_id: String,
}

impl From<TrashListInputDto> for TrashListQuery {
    fn from(value: TrashListInputDto) -> Self {
        Self {
            cursor: value.cursor,
            filter_category: value.filter_category.unwrap_or_default(),
            sort_direction: value.sort_direction.unwrap_or_default(),
            rediscover: value.rediscover.unwrap_or(false),
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrashRestoreInputDto {
    pub entry_ids: Vec<String>,
    #[serde(default)]
    pub(crate) target_folder_id: Option<String>,
    pub expected_session_id: String,
    pub request_id: String,
}

#[derive(Deserialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum ConfirmationScopeInputDto {
    DeleteSelected { target_ids: Vec<String> },
    EmptyAll,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrashIssueConfirmationInputDto {
    pub scope: ConfirmationScopeInputDto,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrashTokenInputDto {
    pub confirmation_token: String,
    pub expected_session_id: String,
}

#[derive(Clone, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TrashEntryDto {
    id: String,
    name: String,
    kind: EntryKind,
    category: EntryCategory,
    #[specta(type = Option<Number>)]
    size_bytes: Option<u64>,
    purge_at: Option<String>,
    original_parent_id: Option<String>,
    original_path_label: String,
    retention_label: Option<String>,
}

impl TryFrom<TrashEntry> for TrashEntryDto {
    type Error = DomainError;

    fn try_from(entry: TrashEntry) -> Result<Self, Self::Error> {
        Ok(Self {
            id: entry.id.0,
            name: entry.name,
            kind: entry.kind,
            category: entry.category,
            size_bytes: entry.size_bytes.map(safe_integer).transpose()?,
            purge_at: entry.purge_at,
            original_parent_id: entry.original_parent_id.map(|id| id.0),
            original_path_label: entry.original_path_label,
            retention_label: entry.retention_label,
        })
    }
}

#[derive(Clone, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TrashPageDto {
    items: Vec<TrashEntryDto>,
    next_cursor: Option<String>,
    #[specta(type = Number)]
    discovered_total_count: u64,
    #[specta(type = Number)]
    scope_epoch: u64,
}

impl TrashPageDto {
    /// STU-B04: continuation cursors are session-local, so a persisted
    /// snapshot paints page 1 only; the silent refresh supplies a live cursor.
    pub(crate) fn into_snapshot(mut self) -> Self {
        self.next_cursor = None;
        self
    }
}

impl TryFrom<TrashListOutcome> for TrashPageDto {
    type Error = DomainError;

    fn try_from(outcome: TrashListOutcome) -> Result<Self, Self::Error> {
        Ok(Self {
            items: outcome
                .page
                .items
                .into_iter()
                .map(TrashEntryDto::try_from)
                .collect::<Result<_, _>>()?,
            next_cursor: outcome.page.next_cursor,
            discovered_total_count: safe_integer(outcome.scope.discovered_total_count)?,
            scope_epoch: safe_integer(outcome.scope.scope_epoch)?,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum TrashRestoreResultDto {
    Restored {
        results: Vec<BatchItemResultDto>,
        target_label: String,
    },
    OriginalParentMissing {
        missing_entry_ids: Vec<String>,
        original_path_label: String,
    },
}

#[derive(Serialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum ConfirmationScopeDto {
    DeleteSelected {
        target_ids: Vec<String>,
    },
    EmptyAll {
        #[specta(type = Number)]
        discovered_total_count: u64,
        #[specta(type = Number)]
        scope_epoch: u64,
    },
}

impl TryFrom<ConfirmationScope> for ConfirmationScopeDto {
    type Error = DomainError;

    fn try_from(value: ConfirmationScope) -> Result<Self, Self::Error> {
        Ok(match value {
            ConfirmationScope::DeleteSelected { target_ids } => Self::DeleteSelected {
                target_ids: target_ids.into_iter().map(|id| id.0).collect(),
            },
            ConfirmationScope::EmptyAll {
                discovered_total_count,
                scope_epoch,
            } => Self::EmptyAll {
                discovered_total_count: safe_integer(discovered_total_count)?,
                scope_epoch: safe_integer(scope_epoch)?,
            },
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmationTicketDto {
    confirmation_token: String,
    scope: ConfirmationScopeDto,
}

impl TryFrom<ConfirmationTicket> for ConfirmationTicketDto {
    type Error = DomainError;

    fn try_from(value: ConfirmationTicket) -> Result<Self, Self::Error> {
        Ok(Self {
            confirmation_token: value.token,
            scope: value.scope_binding.try_into()?,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TrashDeleteResultDto {
    results: Vec<BatchItemResultDto>,
    #[specta(type = Number)]
    new_scope_epoch: u64,
    #[specta(type = Number)]
    remaining_total_count: u64,
}

impl TryFrom<DeleteOutcome> for TrashDeleteResultDto {
    type Error = DomainError;

    fn try_from(value: DeleteOutcome) -> Result<Self, Self::Error> {
        Ok(Self {
            results: batch_results(value.results),
            new_scope_epoch: safe_integer(value.new_scope_epoch)?,
            remaining_total_count: safe_integer(value.remaining_total_count)?,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TrashEmptyResultDto {
    #[specta(type = Number)]
    deleted_total_count: u64,
    #[specta(type = Number)]
    new_scope_epoch: u64,
}

impl TryFrom<EmptyResult> for TrashEmptyResultDto {
    type Error = DomainError;

    fn try_from(value: EmptyResult) -> Result<Self, Self::Error> {
        Ok(Self {
            deleted_total_count: safe_integer(value.deleted_total_count)?,
            new_scope_epoch: safe_integer(value.new_scope_epoch)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_domain::drive::{EntryCategory, EntryId, EntryKind};

    #[test]
    fn lc42_trash_row_exposes_purge_at_not_deleted_at() {
        let entry = TrashEntry {
            id: EntryId("t1".into()),
            name: "file.bin".into(),
            kind: EntryKind::File,
            category: EntryCategory::Other,
            size_bytes: None,
            purge_at: Some("2027-01-09T00:00:00+08:00".into()),
            original_parent_id: None,
            original_path_label: "全部文件".into(),
            retention_label: None,
        };
        let dto = TrashEntryDto::try_from(entry).unwrap();
        let json = serde_json::to_value(dto).unwrap();
        assert_eq!(
            json.get("purgeAt").and_then(|v| v.as_str()),
            Some("2027-01-09T00:00:00+08:00")
        );
        assert!(json.get("deletedAt").is_none());
    }
}
