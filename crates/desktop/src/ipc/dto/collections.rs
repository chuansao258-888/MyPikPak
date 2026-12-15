use super::{DriveEntryDto, common::required_nullable};
use mypikpak_core::collections::works::{
    Cover, CoverSource, WorkCoverage, WorkDetail, WorkProgress, WorkSummary,
};
use mypikpak_domain::{
    collections::{
        CollectionDeletePreview, CollectionItem, CollectionMembership, CollectionNode,
        DeletedCollectionItem, DeletedCollectionNode, DeletedCollectionSnapshot,
    },
    error::DomainError,
    playback::HistoryStatus,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CollectionSessionInput {
    pub expected_session_id: String,
}
/// COL-3g-4: workspace-window cover read of an image entry's original bytes.
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CollectionWorkCoverImageInput {
    pub expected_session_id: String,
    pub entry_id: String,
    #[serde(default)]
    pub modified_at: Option<String>,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CollectionCreateInput {
    pub expected_session_id: String,
    pub parent_id: Option<String>,
    pub name: String,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CollectionRenameInput {
    pub expected_session_id: String,
    pub collection_id: String,
    pub name: String,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CollectionIdInput {
    pub expected_session_id: String,
    pub collection_id: String,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CollectionListItemsInput {
    pub expected_session_id: String,
    pub collection_id: String,
    pub include_descendants: bool,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CollectionMoveInput {
    pub expected_session_id: String,
    pub collection_id: String,
    pub new_parent_id: Option<String>,
    pub before_id: Option<String>,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CollectionRestoreInput {
    pub expected_session_id: String,
    pub snapshot: DeletedCollectionSnapshotDto,
}
#[derive(Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeletedCollectionNodeDto {
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    #[specta(type = Number)]
    pub created_at: i64,
    #[specta(type = Number)]
    pub updated_at: i64,
    #[specta(type = Number)]
    pub sort_key: i64,
}
#[derive(Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeletedCollectionItemDto {
    pub collection_id: String,
    pub entry_id: String,
    #[specta(type = Number)]
    pub added_at: i64,
}
#[derive(Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DeletedCollectionSnapshotDto {
    pub root: DeletedCollectionNodeDto,
    pub descendants: Vec<DeletedCollectionNodeDto>,
    pub items: Vec<DeletedCollectionItemDto>,
}
impl From<DeletedCollectionNode> for DeletedCollectionNodeDto {
    fn from(v: DeletedCollectionNode) -> Self {
        Self {
            id: v.id,
            parent_id: v.parent_id,
            name: v.name,
            created_at: v.created_at,
            updated_at: v.updated_at,
            sort_key: v.sort_key,
        }
    }
}
impl From<DeletedCollectionNodeDto> for DeletedCollectionNode {
    fn from(v: DeletedCollectionNodeDto) -> Self {
        Self {
            id: v.id,
            parent_id: v.parent_id,
            name: v.name,
            created_at: v.created_at,
            updated_at: v.updated_at,
            sort_key: v.sort_key,
        }
    }
}
impl From<DeletedCollectionItem> for DeletedCollectionItemDto {
    fn from(v: DeletedCollectionItem) -> Self {
        Self {
            collection_id: v.collection_id,
            entry_id: v.entry_id,
            added_at: v.added_at,
        }
    }
}
impl From<DeletedCollectionItemDto> for DeletedCollectionItem {
    fn from(v: DeletedCollectionItemDto) -> Self {
        Self {
            collection_id: v.collection_id,
            entry_id: v.entry_id,
            added_at: v.added_at,
        }
    }
}
impl From<DeletedCollectionSnapshot> for DeletedCollectionSnapshotDto {
    fn from(v: DeletedCollectionSnapshot) -> Self {
        Self {
            root: v.root.into(),
            descendants: v.descendants.into_iter().map(Into::into).collect(),
            items: v.items.into_iter().map(Into::into).collect(),
        }
    }
}
impl From<DeletedCollectionSnapshotDto> for DeletedCollectionSnapshot {
    fn from(v: DeletedCollectionSnapshotDto) -> Self {
        Self {
            root: v.root.into(),
            descendants: v.descendants.into_iter().map(Into::into).collect(),
            items: v.items.into_iter().map(Into::into).collect(),
        }
    }
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CollectionDeletePreviewDto {
    #[specta(type = Number)]
    pub descendants: u64,
    #[specta(type = Number)]
    pub distinct_items: u64,
}
impl From<CollectionDeletePreview> for CollectionDeletePreviewDto {
    fn from(v: CollectionDeletePreview) -> Self {
        Self {
            descendants: v.descendants,
            distinct_items: v.distinct_items,
        }
    }
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CollectionEntriesInput {
    pub expected_session_id: String,
    pub entry_ids: Vec<String>,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CollectionRemoveInput {
    pub expected_session_id: String,
    pub collection_id: String,
    pub entry_ids: Vec<String>,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CollectionSetInput {
    pub expected_session_id: String,
    pub entry_ids: Vec<String>,
    pub add_collection_ids: Vec<String>,
    pub remove_collection_ids: Vec<String>,
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CollectionNodeDto {
    pub collection_id: String,
    pub parent_id: Option<String>,
    pub name: String,
    #[specta(type = Number)]
    pub item_count: u64,
    #[specta(type = Number)]
    pub direct_item_count: u64,
    #[specta(type = Number)]
    pub created_at_ms: i64,
    #[specta(type = Number)]
    pub updated_at_ms: i64,
}
impl TryFrom<CollectionNode> for CollectionNodeDto {
    type Error = DomainError;
    fn try_from(v: CollectionNode) -> Result<Self, DomainError> {
        if v.item_count > 9_007_199_254_740_991
            || v.direct_item_count > 9_007_199_254_740_991
            || v.created_at_ms.unsigned_abs() > 9_007_199_254_740_991
            || v.updated_at_ms.unsigned_abs() > 9_007_199_254_740_991
        {
            return Err(DomainError::StorageFailed);
        }
        Ok(Self {
            collection_id: v.collection_id,
            parent_id: v.parent_id,
            name: v.name,
            item_count: v.item_count,
            direct_item_count: v.direct_item_count,
            created_at_ms: v.created_at_ms,
            updated_at_ms: v.updated_at_ms,
        })
    }
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CollectionItemDto {
    pub entry_id: String,
    #[specta(type = Number)]
    pub added_at_ms: i64,
    pub entry: Option<DriveEntryDto>,
}
impl TryFrom<CollectionItem> for CollectionItemDto {
    type Error = DomainError;
    fn try_from(v: CollectionItem) -> Result<Self, DomainError> {
        if v.added_at_ms.unsigned_abs() > 9_007_199_254_740_991 {
            return Err(DomainError::StorageFailed);
        }
        Ok(Self {
            entry_id: v.entry_id,
            added_at_ms: v.added_at_ms,
            entry: v.entry.map(TryInto::try_into).transpose()?,
        })
    }
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CollectionMembershipDto {
    pub entry_id: String,
    pub collection_ids: Vec<String>,
}
impl From<CollectionMembership> for CollectionMembershipDto {
    fn from(v: CollectionMembership) -> Self {
        Self {
            entry_id: v.entry_id,
            collection_ids: v.collection_ids,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum WorkCoverageDto {
    Complete,
    Partial,
    None,
}
impl From<WorkCoverage> for WorkCoverageDto {
    fn from(v: WorkCoverage) -> Self {
        match v {
            WorkCoverage::Complete => Self::Complete,
            WorkCoverage::Partial => Self::Partial,
            WorkCoverage::None => Self::None,
        }
    }
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum WorkCoverSourceDto {
    Manual,
    Auto,
    VideoFrame,
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkCoverDto {
    pub entry_id: String,
    pub modified_at: Option<String>,
    pub source: WorkCoverSourceDto,
}
impl TryFrom<Cover> for WorkCoverDto {
    type Error = DomainError;
    fn try_from(v: Cover) -> Result<Self, DomainError> {
        Ok(Self {
            entry_id: v.entry_id.ok_or(DomainError::StorageFailed)?,
            modified_at: v.modified_at,
            source: match v.source {
                CoverSource::Manual => WorkCoverSourceDto::Manual,
                CoverSource::Auto => WorkCoverSourceDto::Auto,
                CoverSource::VideoFrame => WorkCoverSourceDto::VideoFrame,
                CoverSource::None => return Err(DomainError::StorageFailed),
            },
        })
    }
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkProgressDto {
    pub entry_id: String,
    #[specta(type=Number)]
    pub position_ms: u64,
    #[specta(type=Number)]
    pub duration_ms: u64,
    #[specta(type=Number)]
    pub updated_at_ms: i64,
}
impl From<WorkProgress> for WorkProgressDto {
    fn from(v: WorkProgress) -> Self {
        Self {
            entry_id: v.entry_id,
            position_ms: v.position_ms,
            duration_ms: v.duration_ms,
            updated_at_ms: v.updated_at_ms,
        }
    }
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkSummaryDto {
    pub folder_id: String,
    pub coverage: WorkCoverageDto,
    pub is_work: bool,
    #[specta(type=Number)]
    pub video_count: usize,
    #[specta(type=Number)]
    pub image_count: usize,
    #[specta(type=Number)]
    pub subtitle_count: usize,
    pub counts_truncated: bool,
    pub cover: Option<WorkCoverDto>,
    pub first_video_id: Option<String>,
    pub resume: Option<WorkProgressDto>,
}
impl TryFrom<WorkSummary> for WorkSummaryDto {
    type Error = DomainError;
    fn try_from(v: WorkSummary) -> Result<Self, DomainError> {
        Ok(Self {
            folder_id: v.folder_id,
            coverage: v.coverage.into(),
            is_work: v.is_work,
            video_count: v.video_count,
            image_count: v.image_count,
            subtitle_count: v.subtitle_count,
            counts_truncated: v.counts_truncated,
            cover: v.cover.map(TryInto::try_into).transpose()?,
            first_video_id: v.first_video_id,
            resume: v.resume.map(Into::into),
        })
    }
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkHistoryDto {
    #[specta(type=Number)]
    pub position_ms: u64,
    #[specta(type=Number)]
    pub duration_ms: u64,
    pub status: HistoryStatus,
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkVideoDto {
    pub entry: DriveEntryDto,
    pub subtitle_entry_ids: Vec<String>,
    pub history: Option<WorkHistoryDto>,
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkDetailDto {
    pub folder_id: String,
    pub coverage: WorkCoverageDto,
    pub cover: Option<WorkCoverDto>,
    #[specta(type=Number)]
    pub total_size_bytes: u64,
    pub videos: Vec<WorkVideoDto>,
    pub stills: Vec<DriveEntryDto>,
    pub subfolders: Vec<DriveEntryDto>,
    pub others: Vec<DriveEntryDto>,
    pub also_in: Vec<String>,
}
impl TryFrom<WorkDetail> for WorkDetailDto {
    type Error = DomainError;
    fn try_from(v: WorkDetail) -> Result<Self, DomainError> {
        Ok(Self {
            folder_id: v.folder_id,
            coverage: v.coverage.into(),
            cover: v.cover.map(TryInto::try_into).transpose()?,
            total_size_bytes: v.total_size_bytes,
            videos: v
                .videos
                .into_iter()
                .map(|video| {
                    Ok(WorkVideoDto {
                        entry: video.entry.try_into()?,
                        subtitle_entry_ids: video.subtitle_entry_ids,
                        history: video.history.map(|history| WorkHistoryDto {
                            position_ms: history.position_ms,
                            duration_ms: history.duration_ms,
                            status: history.status,
                        }),
                    })
                })
                .collect::<Result<_, DomainError>>()?,
            stills: v
                .stills
                .into_iter()
                .map(TryInto::try_into)
                .collect::<Result<_, DomainError>>()?,
            subfolders: v
                .subfolders
                .into_iter()
                .map(TryInto::try_into)
                .collect::<Result<_, DomainError>>()?,
            others: v
                .others
                .into_iter()
                .map(TryInto::try_into)
                .collect::<Result<_, DomainError>>()?,
            also_in: v.also_in,
        })
    }
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CollectionWorkSummariesInput {
    pub expected_session_id: String,
    pub folder_ids: Vec<String>,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CollectionWorkDetailInput {
    pub expected_session_id: String,
    pub folder_id: String,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CollectionSetWorkCoverInput {
    pub expected_session_id: String,
    pub folder_id: String,
    #[serde(deserialize_with = "required_nullable")]
    #[specta(type = Option<String>)]
    pub image_entry_id: Option<String>,
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CollectionSetWorkCoverOutput {
    pub cover: Option<WorkCoverDto>,
}

#[cfg(test)]
mod tests {
    use mypikpak_core::collections::works::{WorkCoverage, WorkProgress, WorkSummary};

    use super::WorkSummaryDto;

    #[test]
    fn work_summary_resume_dto_serializes_updated_at_ms() {
        let summary = WorkSummary {
            folder_id: "w1".to_owned(),
            coverage: WorkCoverage::Complete,
            is_work: true,
            video_count: 1,
            image_count: 0,
            subtitle_count: 0,
            counts_truncated: false,
            cover: None,
            first_video_id: Some("video".to_owned()),
            resume: Some(WorkProgress {
                entry_id: "video".to_owned(),
                position_ms: 120_000,
                duration_ms: 1_000_000,
                updated_at_ms: 1_766_000_000_123,
            }),
        };
        let dto = WorkSummaryDto::try_from(summary).unwrap();
        let json = serde_json::to_value(&dto).unwrap();
        assert_eq!(json["resume"]["updatedAtMs"], 1_766_000_000_123i64);
    }
}
