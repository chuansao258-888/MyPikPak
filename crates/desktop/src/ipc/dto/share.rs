use super::common::{BatchItemResultDto, required_nullable, safe_integer};
use mypikpak_domain::drive::EntryKind;
use mypikpak_domain::error::DomainError;
use mypikpak_domain::share::{
    CreatedShare, ExternalUnavailableReason, ResolveOutcome, ShareExpiration, ShareListPage,
    ShareRecord, ShareSort, ShareStatus, ShareStatusFilter,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareCreateInputDto {
    pub entry_ids: Vec<String>,
    pub expiration: ShareExpiration,
    pub require_password: bool,
    pub request_id: String,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareCopyInputDto {
    pub share_url: String,
    #[serde(default)]
    pub passcode: Option<String>,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareListInputDto {
    #[serde(default)]
    pub status_filter: ShareStatusFilter,
    #[serde(default)]
    pub sort_key: Option<ShareSort>,
    #[serde(default)]
    pub cursor: Option<String>,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareSnapshotInputDto {
    #[serde(default)]
    pub status_filter: ShareStatusFilter,
    #[serde(default)]
    pub sort_key: Option<ShareSort>,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareGetInputDto {
    pub share_id: String,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareUpdateInputDto {
    pub share_id: String,
    pub expiration: ShareExpiration,
    pub request_id: String,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareIssueInputDto {
    pub share_ids: Vec<String>,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareRevokeInputDto {
    pub confirmation_token: String,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareResolveInputDto {
    pub share_code: String,
    #[serde(default)]
    pub passcode: Option<String>,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareSaveInputDto {
    pub share_code: String,
    #[serde(default)]
    pub passcode: Option<String>,
    pub item_ids: Vec<String>,
    #[serde(deserialize_with = "required_nullable")]
    #[specta(type = Option<String>)]
    pub target_folder_id: Option<String>,
    pub request_id: String,
    pub expected_session_id: String,
}

#[derive(Clone, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ShareRecordDto {
    id: String,
    name: String,
    status: ShareStatus,
    expiration_display_label: Option<String>,
    created_at: Option<String>,
    modified_at: Option<String>,
    #[specta(type = Option<Number>)]
    size_bytes: Option<u64>,
    #[specta(type = Option<Number>)]
    view_count: Option<u64>,
    #[specta(type = Option<Number>)]
    save_count: Option<u64>,
    #[specta(type = Option<Number>)]
    follower_count: Option<u64>,
    #[specta(type = Option<Number>)]
    file_count: Option<u64>,
    /// STU-B04: snapshots written before SHR-03 `file_kind` lack this key.
    #[serde(default)]
    entry_kind: Option<EntryKind>,
}

impl TryFrom<ShareRecord> for ShareRecordDto {
    type Error = DomainError;

    fn try_from(record: ShareRecord) -> Result<Self, Self::Error> {
        Ok(Self {
            id: record.id.0,
            name: record.name,
            status: record.status,
            expiration_display_label: record.expiration_display_label,
            created_at: record.created_at,
            modified_at: record.modified_at,
            size_bytes: record.size_bytes.map(safe_integer).transpose()?,
            view_count: record.view_count.map(safe_integer).transpose()?,
            save_count: record.save_count.map(safe_integer).transpose()?,
            follower_count: record.follower_count.map(safe_integer).transpose()?,
            file_count: record.file_count.map(safe_integer).transpose()?,
            entry_kind: record.entry_kind,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ShareDetailDto {
    pub record: ShareRecordDto,
    pub share_url: String,
    pub passcode: Option<String>,
}
impl TryFrom<CreatedShare> for ShareDetailDto {
    type Error = DomainError;
    fn try_from(detail: CreatedShare) -> Result<Self, Self::Error> {
        Ok(Self {
            record: detail.record.try_into()?,
            share_url: detail.share_url,
            passcode: detail.passcode,
        })
    }
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ShareCreatedDto {
    #[serde(flatten)]
    pub detail: ShareDetailDto,
    pub clipboard_copied: bool,
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ShareUpdatedDto {
    pub record: ShareRecordDto,
}

#[derive(Serialize, Type)]
pub struct ShareCopiedDto {
    pub copied: bool,
}

#[derive(Clone, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ShareListPageDto {
    items: Vec<ShareRecordDto>,
    next_cursor: Option<String>,
    counts: Option<ShareListCountsDto>,
}
impl ShareListPageDto {
    /// STU-B04: snapshot cursors are session-local; the silent refresh sets
    /// the live continuation.
    pub(crate) fn into_snapshot(mut self) -> Self {
        self.next_cursor = None;
        self
    }
}
#[derive(Clone, Deserialize, Serialize, Type)]
struct ShareListCountsDto {
    #[specta(type = Number)]
    all: u64,
    #[specta(type = Number)]
    active: u64,
    #[specta(type = Number)]
    expired: u64,
}
impl TryFrom<ShareListPage> for ShareListPageDto {
    type Error = DomainError;
    fn try_from(value: ShareListPage) -> Result<Self, Self::Error> {
        let counts = value
            .counts
            .map(|counts| -> Result<_, DomainError> {
                Ok(ShareListCountsDto {
                    all: safe_integer(counts.all)?,
                    active: safe_integer(counts.active)?,
                    expired: safe_integer(counts.expired)?,
                })
            })
            .transpose()?;
        Ok(Self {
            items: value
                .items
                .into_iter()
                .map(ShareRecordDto::try_from)
                .collect::<Result<_, _>>()?,
            next_cursor: value.next_cursor,
            counts,
        })
    }
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ShareTicketDto {
    pub confirmation_token: String,
    pub share_ids: Vec<String>,
}
#[derive(Serialize, Type)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ShareResolveDto {
    Ok { snapshot: ExternalShareSnapshotDto },
    PasscodeRequired,
    Unavailable { reason: ExternalUnavailableReason },
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExternalShareSnapshotDto {
    title_label: Option<String>,
    items: Vec<SharedFileItemDto>,
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
struct SharedFileItemDto {
    id: String,
    name: String,
    kind: String,
    #[specta(type = Option<Number>)]
    size_bytes: Option<u64>,
}
impl TryFrom<ResolveOutcome> for ShareResolveDto {
    type Error = DomainError;
    fn try_from(outcome: ResolveOutcome) -> Result<Self, Self::Error> {
        Ok(match outcome {
            ResolveOutcome::Ok(snapshot) => Self::Ok {
                snapshot: ExternalShareSnapshotDto {
                    title_label: snapshot.title_label,
                    items: snapshot
                        .items
                        .into_iter()
                        .map(|item| -> Result<_, DomainError> {
                            Ok(SharedFileItemDto {
                                id: item.id,
                                name: item.name,
                                kind: item.kind,
                                size_bytes: item.size_bytes.map(safe_integer).transpose()?,
                            })
                        })
                        .collect::<Result<_, _>>()?,
                },
            },
            ResolveOutcome::PasscodeRequired => Self::PasscodeRequired,
            ResolveOutcome::Unavailable { reason } => Self::Unavailable { reason },
        })
    }
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ShareSavedDto {
    pub results: Vec<BatchItemResultDto>,
    pub saved_count: u32,
    pub target_path_label: String,
}
