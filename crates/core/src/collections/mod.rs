pub mod works;

use crate::session::SessionService;
use mypikpak_domain::{
    collections::{
        CollectionDeletePreview, CollectionItem, CollectionMembership, CollectionNode,
        DeletedCollectionSnapshot,
    },
    error::DomainError,
};
use std::sync::Arc;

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

pub struct CollectionService {
    session: Arc<SessionService>,
    store: Arc<dyn CollectionStore>,
    works: works::WorkService,
}
impl CollectionService {
    pub fn new(
        session: Arc<SessionService>,
        store: Arc<dyn CollectionStore>,
        progress: Arc<dyn works::WorkProgressSource>,
    ) -> Self {
        Self {
            session,
            works: works::WorkService::new(store.clone(), progress),
            store,
        }
    }
    pub fn list_tree(&self, expected_session_id: &str) -> Result<Vec<CollectionNode>, DomainError> {
        self.session
            .with_committed_account(expected_session_id, None, |_, account| {
                self.store.list_tree(account)
            })
    }
    pub fn create(
        &self,
        expected_session_id: &str,
        parent_id: Option<&str>,
        name: &str,
        now_ms: i64,
    ) -> Result<CollectionNode, DomainError> {
        self.session
            .with_committed_account(expected_session_id, None, |_, account| {
                self.store.create(account, parent_id, name, now_ms)
            })
    }
    pub fn rename(
        &self,
        expected_session_id: &str,
        collection_id: &str,
        name: &str,
        now_ms: i64,
    ) -> Result<CollectionNode, DomainError> {
        self.session
            .with_committed_account(expected_session_id, None, |_, account| {
                self.store.rename(account, collection_id, name, now_ms)
            })
    }
    pub fn move_collection(
        &self,
        expected_session_id: &str,
        collection_id: &str,
        new_parent_id: Option<&str>,
        before_id: Option<&str>,
    ) -> Result<(), DomainError> {
        self.session
            .with_committed_account(expected_session_id, None, |_, account| {
                self.store
                    .move_collection(account, collection_id, new_parent_id, before_id)
            })
    }
    pub fn delete(
        &self,
        expected_session_id: &str,
        collection_id: &str,
    ) -> Result<DeletedCollectionSnapshot, DomainError> {
        self.session
            .with_committed_account(expected_session_id, None, |_, account| {
                self.store.delete(account, collection_id)
            })
    }
    pub fn restore(
        &self,
        expected_session_id: &str,
        snapshot: DeletedCollectionSnapshot,
    ) -> Result<(), DomainError> {
        self.session
            .with_committed_account(expected_session_id, None, |_, account| {
                self.store.restore(account, snapshot)
            })
    }
    pub fn delete_preview(
        &self,
        expected_session_id: &str,
        collection_id: &str,
    ) -> Result<CollectionDeletePreview, DomainError> {
        self.session
            .with_committed_account(expected_session_id, None, |_, account| {
                self.store.delete_preview(account, collection_id)
            })
    }
    pub fn list_items(
        &self,
        expected_session_id: &str,
        collection_id: &str,
        include_descendants: bool,
    ) -> Result<Vec<CollectionItem>, DomainError> {
        self.session
            .with_committed_account(expected_session_id, None, |_, account| {
                self.store
                    .list_items(account, collection_id, include_descendants)
            })
    }
    pub fn set_memberships(
        &self,
        expected_session_id: &str,
        entry_ids: &[String],
        add_collection_ids: &[String],
        remove_collection_ids: &[String],
        now_ms: i64,
    ) -> Result<(), DomainError> {
        self.session
            .with_committed_account(expected_session_id, None, |_, account| {
                self.store.set_memberships(
                    account,
                    entry_ids,
                    add_collection_ids,
                    remove_collection_ids,
                    now_ms,
                )
            })
    }
    pub fn remove_items(
        &self,
        expected_session_id: &str,
        collection_id: &str,
        entry_ids: &[String],
    ) -> Result<(), DomainError> {
        self.session
            .with_committed_account(expected_session_id, None, |_, account| {
                self.store.remove_items(account, collection_id, entry_ids)
            })
    }
    pub fn entry_memberships(
        &self,
        expected_session_id: &str,
        entry_ids: &[String],
    ) -> Result<Vec<CollectionMembership>, DomainError> {
        self.session
            .with_committed_account(expected_session_id, None, |_, account| {
                self.store.entry_memberships(account, entry_ids)
            })
    }
    pub fn purge_entries(
        &self,
        expected_session_id: &str,
        entry_ids: &[String],
    ) -> Result<(), DomainError> {
        self.session
            .with_committed_account(expected_session_id, None, |_, account| {
                self.store.purge_entries(account, entry_ids)
            })
    }
    pub fn work_summaries(
        &self,
        expected_session_id: &str,
        folder_ids: &[String],
    ) -> Result<Vec<works::WorkSummary>, DomainError> {
        self.session
            .with_committed_account(expected_session_id, None, |_, account| {
                self.works.summaries(account, folder_ids)
            })
    }
    pub fn work_detail(
        &self,
        expected_session_id: &str,
        folder_id: &str,
    ) -> Result<works::WorkDetail, DomainError> {
        self.session
            .with_committed_account(expected_session_id, None, |_, account| {
                self.works.detail(account, folder_id)
            })
    }
    pub fn set_work_cover(
        &self,
        expected_session_id: &str,
        folder_id: &str,
        image_id: Option<&str>,
    ) -> Result<Option<works::Cover>, DomainError> {
        self.session
            .with_committed_account(expected_session_id, None, |_, account| {
                self.works.set_cover(account, folder_id, image_id)
            })
    }
}
