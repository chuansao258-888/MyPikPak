use super::DriveEntryDto;
use mypikpak_domain::{
    collections::{CollectionItem, CollectionMembership, CollectionNode},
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
    pub created_at_ms: i64,
    #[specta(type = Number)]
    pub updated_at_ms: i64,
}
impl TryFrom<CollectionNode> for CollectionNodeDto {
    type Error = DomainError;
    fn try_from(v: CollectionNode) -> Result<Self, DomainError> {
        if v.item_count > 9_007_199_254_740_991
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
