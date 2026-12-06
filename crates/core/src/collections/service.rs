use crate::session::SessionService;
use mypikpak_domain::{
    collections::{
        CollectionDeletePreview, CollectionItem, CollectionMembership, CollectionNode,
        DeletedCollectionSnapshot,
    },
    error::DomainError,
};
use std::sync::Arc;

use super::ports::CollectionStore;
use super::works;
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
    fn account_epoch(&self, expected_session_id: &str) -> Result<(u64, String), DomainError> {
        self.session
            .with_committed_account(expected_session_id, None, |epoch, account| {
                Ok((epoch, account.to_string()))
            })
    }

    fn refence(
        &self,
        expected_session_id: &str,
        epoch: u64,
        account: &str,
    ) -> Result<(), DomainError> {
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, current| {
                if current == account {
                    Ok(())
                } else {
                    Err(DomainError::SessionChanged)
                }
            })
    }

    pub fn list_tree(&self, expected_session_id: &str) -> Result<Vec<CollectionNode>, DomainError> {
        let (epoch, account) = self.account_epoch(expected_session_id)?;
        let result = self.store.list_tree(&account)?;
        self.refence(expected_session_id, epoch, &account)?;
        Ok(result)
    }
    pub fn create(
        &self,
        expected_session_id: &str,
        parent_id: Option<&str>,
        name: &str,
        now_ms: i64,
    ) -> Result<CollectionNode, DomainError> {
        let (epoch, account) = self.account_epoch(expected_session_id)?;
        let result = self.store.create(&account, parent_id, name, now_ms)?;
        self.refence(expected_session_id, epoch, &account)?;
        Ok(result)
    }
    pub fn rename(
        &self,
        expected_session_id: &str,
        collection_id: &str,
        name: &str,
        now_ms: i64,
    ) -> Result<CollectionNode, DomainError> {
        let (epoch, account) = self.account_epoch(expected_session_id)?;
        let result = self.store.rename(&account, collection_id, name, now_ms)?;
        self.refence(expected_session_id, epoch, &account)?;
        Ok(result)
    }
    pub fn move_collection(
        &self,
        expected_session_id: &str,
        collection_id: &str,
        new_parent_id: Option<&str>,
        before_id: Option<&str>,
    ) -> Result<(), DomainError> {
        let (epoch, account) = self.account_epoch(expected_session_id)?;
        self.store
            .move_collection(&account, collection_id, new_parent_id, before_id)?;
        self.refence(expected_session_id, epoch, &account)
    }
    pub fn delete(
        &self,
        expected_session_id: &str,
        collection_id: &str,
    ) -> Result<DeletedCollectionSnapshot, DomainError> {
        let (epoch, account) = self.account_epoch(expected_session_id)?;
        let result = self.store.delete(&account, collection_id)?;
        self.refence(expected_session_id, epoch, &account)?;
        Ok(result)
    }
    pub fn restore(
        &self,
        expected_session_id: &str,
        snapshot: DeletedCollectionSnapshot,
    ) -> Result<(), DomainError> {
        let (epoch, account) = self.account_epoch(expected_session_id)?;
        self.store.restore(&account, snapshot)?;
        self.refence(expected_session_id, epoch, &account)
    }
    pub fn delete_preview(
        &self,
        expected_session_id: &str,
        collection_id: &str,
    ) -> Result<CollectionDeletePreview, DomainError> {
        let (epoch, account) = self.account_epoch(expected_session_id)?;
        let result = self.store.delete_preview(&account, collection_id)?;
        self.refence(expected_session_id, epoch, &account)?;
        Ok(result)
    }
    pub fn list_items(
        &self,
        expected_session_id: &str,
        collection_id: &str,
        include_descendants: bool,
    ) -> Result<Vec<CollectionItem>, DomainError> {
        let (epoch, account) = self.account_epoch(expected_session_id)?;
        let result = self
            .store
            .list_items(&account, collection_id, include_descendants)?;
        self.refence(expected_session_id, epoch, &account)?;
        Ok(result)
    }
    pub fn set_memberships(
        &self,
        expected_session_id: &str,
        entry_ids: &[String],
        add_collection_ids: &[String],
        remove_collection_ids: &[String],
        now_ms: i64,
    ) -> Result<(), DomainError> {
        let (epoch, account) = self.account_epoch(expected_session_id)?;
        self.store.set_memberships(
            &account,
            entry_ids,
            add_collection_ids,
            remove_collection_ids,
            now_ms,
        )?;
        self.refence(expected_session_id, epoch, &account)
    }
    pub fn remove_items(
        &self,
        expected_session_id: &str,
        collection_id: &str,
        entry_ids: &[String],
    ) -> Result<(), DomainError> {
        let (epoch, account) = self.account_epoch(expected_session_id)?;
        self.store
            .remove_items(&account, collection_id, entry_ids)?;
        self.refence(expected_session_id, epoch, &account)
    }
    pub fn entry_memberships(
        &self,
        expected_session_id: &str,
        entry_ids: &[String],
    ) -> Result<Vec<CollectionMembership>, DomainError> {
        let (epoch, account) = self.account_epoch(expected_session_id)?;
        let result = self.store.entry_memberships(&account, entry_ids)?;
        self.refence(expected_session_id, epoch, &account)?;
        Ok(result)
    }
    pub fn purge_entries(
        &self,
        expected_session_id: &str,
        entry_ids: &[String],
    ) -> Result<(), DomainError> {
        let (epoch, account) = self.account_epoch(expected_session_id)?;
        self.store.purge_entries(&account, entry_ids)?;
        self.refence(expected_session_id, epoch, &account)
    }
    pub fn work_summaries(
        &self,
        expected_session_id: &str,
        folder_ids: &[String],
    ) -> Result<Vec<works::WorkSummary>, DomainError> {
        let (epoch, account) = self.account_epoch(expected_session_id)?;
        let result = self.works.summaries(&account, folder_ids)?;
        self.refence(expected_session_id, epoch, &account)?;
        Ok(result)
    }
    pub fn work_detail(
        &self,
        expected_session_id: &str,
        folder_id: &str,
    ) -> Result<works::WorkDetail, DomainError> {
        let (epoch, account) = self.account_epoch(expected_session_id)?;
        let result = self.works.detail(&account, folder_id)?;
        self.refence(expected_session_id, epoch, &account)?;
        Ok(result)
    }
    pub fn set_work_cover(
        &self,
        expected_session_id: &str,
        folder_id: &str,
        image_id: Option<&str>,
    ) -> Result<Option<works::Cover>, DomainError> {
        let (epoch, account) = self.account_epoch(expected_session_id)?;
        let result = self.works.set_cover(&account, folder_id, image_id)?;
        self.refence(expected_session_id, epoch, &account)?;
        Ok(result)
    }
}
