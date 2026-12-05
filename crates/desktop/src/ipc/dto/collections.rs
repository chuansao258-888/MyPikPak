use super::DriveEntryDto;
use mypikpak_domain::{
    collections::{
        CollectionDeletePreview, CollectionItem, CollectionMembership, CollectionNode,
        DeletedCollectionItem, DeletedCollectionNode, DeletedCollectionSnapshot,
    },
    error::DomainError,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CollectionSessionInput {
    pub expected_session_id: String,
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
