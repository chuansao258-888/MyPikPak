use super::works;
use mypikpak_domain::{
    collections::{
        CollectionDeletePreview, CollectionItem, CollectionMembership, CollectionNode,
        DeletedCollectionSnapshot,
    },
    error::DomainError,
};

pub trait CollectionTreeStore: Send + Sync {
    fn list_tree(&self, account: &str) -> Result<Vec<CollectionNode>, DomainError>;
    fn create(
        &self,
        account: &str,
        parent_id: Option<&str>,
        name: &str,
        now_ms: i64,
    ) -> Result<CollectionNode, DomainError>;
    fn rename(
        &self,
        account: &str,
        collection_id: &str,
        name: &str,
        now_ms: i64,
    ) -> Result<CollectionNode, DomainError>;
    fn move_collection(
        &self,
        account: &str,
        collection_id: &str,
        new_parent_id: Option<&str>,
        before_id: Option<&str>,
    ) -> Result<(), DomainError>;
}
pub trait CollectionSnapshotStore: Send + Sync {
    fn delete(
        &self,
        account: &str,
        collection_id: &str,
    ) -> Result<DeletedCollectionSnapshot, DomainError>;
    fn restore(
        &self,
        account: &str,
        snapshot: DeletedCollectionSnapshot,
    ) -> Result<(), DomainError>;
    fn delete_preview(
        &self,
        account: &str,
        collection_id: &str,
    ) -> Result<CollectionDeletePreview, DomainError>;
}
pub trait CollectionItemsStore: Send + Sync {
    fn list_items(
        &self,
        account: &str,
        collection_id: &str,
        include_descendants: bool,
    ) -> Result<Vec<CollectionItem>, DomainError>;
    fn set_memberships(
        &self,
        account: &str,
        entry_ids: &[String],
        add_collection_ids: &[String],
        remove_collection_ids: &[String],
        now_ms: i64,
    ) -> Result<(), DomainError>;
    fn remove_items(
        &self,
        account: &str,
        collection_id: &str,
        entry_ids: &[String],
    ) -> Result<(), DomainError>;
    fn entry_memberships(
        &self,
        account: &str,
        entry_ids: &[String],
    ) -> Result<Vec<CollectionMembership>, DomainError>;
    fn purge_entries(&self, account: &str, entry_ids: &[String]) -> Result<(), DomainError>;
}
pub trait CollectionStore:
    CollectionTreeStore + CollectionSnapshotStore + CollectionItemsStore + works::WorkStore
{
}
impl<T: CollectionTreeStore + CollectionSnapshotStore + CollectionItemsStore + works::WorkStore>
    CollectionStore for T
{
}
