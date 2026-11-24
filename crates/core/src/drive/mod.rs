mod cursors;
mod ledger;
mod write;

use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
};

use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveEntryDetail, DriveFacet, DriveFacetQuery, DriveListQuery, DrivePage,
        EntryId, FilterCategory, FolderCreateOutcome, RenameOutcome,
    },
    error::DomainError,
    session::AccountScope,
};

use crate::{capability::CapabilityService, session::SessionService};
use cursors::CursorChains;

pub use write::{ReconcileOutcome, WRITE_BATCH_MAX};

pub const LIST_OPERATION: &str = "drive.list.children";
pub const FACET_OPERATION: &str = "drive.list.facet";
pub const GET_OPERATION: &str = "drive.item.get";
pub const CREATE_FOLDER_OPERATION: &str = "drive.folder.create";
pub const RENAME_OPERATION: &str = "drive.entry.rename";
pub const STAR_OPERATION: &str = "drive.entry.star";
pub const MOVE_OPERATION: &str = "drive.entry.move";
pub const COPY_OPERATION: &str = "drive.entry.copy";

pub type DriveFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, DomainError>> + Send + 'a>>;

pub trait DriveRemote: Send + Sync {
    fn list_directory<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> DriveFuture<'a, DrivePage>;
    /// Read-only recent/starred facets (M7-D02); the real adapter stays gated
    /// behind `P01` evidence, so the default refuses.
    fn list_facet<'a>(
        &'a self,
        _account: &'a AccountScope,
        _query: &'a DriveFacetQuery,
    ) -> DriveFuture<'a, DrivePage> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn get_entry<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
    ) -> DriveFuture<'a, DriveEntryDetail>;
    fn create_folder<'a>(
        &'a self,
        _account: &'a AccountScope,
        _parent: Option<&'a EntryId>,
        _name: &'a str,
    ) -> DriveFuture<'a, FolderCreateOutcome> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn rename_entry<'a>(
        &'a self,
        _account: &'a AccountScope,
        _id: &'a EntryId,
        _new_name: &'a str,
    ) -> DriveFuture<'a, RenameOutcome> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn set_starred<'a>(
        &'a self,
        _account: &'a AccountScope,
        _ids: &'a [EntryId],
        _starred: bool,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn move_entries<'a>(
        &'a self,
        _account: &'a AccountScope,
        _ids: &'a [EntryId],
        _target: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn copy_entries<'a>(
        &'a self,
        _account: &'a AccountScope,
        _ids: &'a [EntryId],
        _target: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
}

pub struct DriveService {
    capability: Arc<CapabilityService>,
    session: Arc<SessionService>,
    remote: Option<Arc<dyn DriveRemote>>,
    cursors: Mutex<CursorChains<DriveListQuery>>,
    facet_cursors: Mutex<CursorChains<FacetChainKey>>,
    ledger: Mutex<ledger::WriteLedger>,
    write_gate: tokio::sync::Mutex<()>,
}

/// Facet cursor chains bind `sessionId + facet + filter + sort` independently
/// from directory chains (M7-D02).
#[derive(Clone, PartialEq, Eq)]
struct FacetChainKey {
    facet: DriveFacet,
    filter_category: FilterCategory,
    sort_field: mypikpak_domain::drive::SortField,
    sort_direction: mypikpak_domain::drive::SortDirection,
}

impl DriveService {
    pub fn new(
        capability: Arc<CapabilityService>,
        session: Arc<SessionService>,
        remote: Option<Arc<dyn DriveRemote>>,
    ) -> Self {
        Self {
            capability,
            session,
            remote,
            cursors: Mutex::default(),
            facet_cursors: Mutex::default(),
            ledger: Mutex::default(),
            write_gate: tokio::sync::Mutex::default(),
        }
    }

    pub(super) fn raw_remote(&self, operation: &str) -> Result<&dyn DriveRemote, DomainError> {
        self.capability.require_enabled(operation)?;
        self.remote
            .as_deref()
            .ok_or(DomainError::UnsupportedCapability)
    }

    fn remote(&self, operation: &str) -> Result<&dyn DriveRemote, DomainError> {
        self.raw_remote(operation)
    }

    pub async fn list_directory(
        &self,
        expected_session_id: &str,
        mut query: DriveListQuery,
    ) -> Result<DrivePage, DomainError> {
        let remote = self.remote(LIST_OPERATION)?;
        if expected_session_id.trim().is_empty()
            || query
                .parent_id
                .as_ref()
                .is_some_and(|id| id.0.trim().is_empty())
            || query
                .cursor
                .as_ref()
                .is_some_and(|cursor| cursor.trim().is_empty())
            || matches!(
                (&query.parent_id, query.filter_category),
                (None, FilterCategory::File) | (Some(_), FilterCategory::Video)
            )
        {
            return Err(DomainError::InvalidInput);
        }

        let cursor = query.cursor.take();
        let (epoch, account, continuation) =
            self.session
                .with_committed_account(expected_session_id, None, |epoch, account| {
                    let mut chains = self.cursors.lock().unwrap();
                    chains.select_session(expected_session_id);
                    self.facet_cursors
                        .lock()
                        .unwrap()
                        .select_session(expected_session_id);
                    let continuation = cursor
                        .as_deref()
                        .map(|cursor| chains.resolve(&query, cursor))
                        .transpose()?;
                    Ok((epoch, account.clone(), continuation))
                })?;
        let scope = query.clone();
        query.cursor = continuation.as_ref().map(|(_, upstream)| upstream.clone());
        let result = remote.list_directory(&account, &query).await;

        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| {
                let mut chains = self.cursors.lock().unwrap();
                let chain = continuation.map(|(id, _)| id);
                chains.check_live(chain)?;
                let mut page = result?;
                page.next_cursor = page
                    .next_cursor
                    .map(|upstream| chains.issue(scope, chain, upstream))
                    .transpose()?;
                Ok(page)
            })
    }

    /// Read-only recent/starred continuous browse with cursor chains bound to
    /// `sessionId + facet + filter + sort`, independent of directory chains
    /// (M7-D02, FE-D10).
    pub async fn list_facet(
        &self,
        expected_session_id: &str,
        mut query: DriveFacetQuery,
    ) -> Result<DrivePage, DomainError> {
        let remote = self.remote(FACET_OPERATION)?;
        if expected_session_id.trim().is_empty()
            || query
                .cursor
                .as_ref()
                .is_some_and(|cursor| cursor.trim().is_empty())
        {
            return Err(DomainError::InvalidInput);
        }
        let key = FacetChainKey {
            facet: query.facet,
            filter_category: query.filter_category,
            sort_field: query.sort_field,
            sort_direction: query.sort_direction,
        };
        let cursor = query.cursor.take();
        let (epoch, account, continuation) =
            self.session
                .with_committed_account(expected_session_id, None, |epoch, account| {
                    self.cursors
                        .lock()
                        .unwrap()
                        .select_session(expected_session_id);
                    let mut chains = self.facet_cursors.lock().unwrap();
                    chains.select_session(expected_session_id);
                    let continuation = cursor
                        .as_deref()
                        .map(|cursor| chains.resolve(&key, cursor))
                        .transpose()?;
                    Ok((epoch, account.clone(), continuation))
                })?;
        query.cursor = continuation.as_ref().map(|(_, upstream)| upstream.clone());
        let result = remote.list_facet(&account, &query).await;

        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| {
                let mut chains = self.facet_cursors.lock().unwrap();
                let chain = continuation.map(|(id, _)| id);
                chains.check_live(chain)?;
                let mut page = result?;
                page.next_cursor = page
                    .next_cursor
                    .map(|upstream| chains.issue(key.clone(), chain, upstream))
                    .transpose()?;
                Ok(page)
            })
    }

    pub async fn get_entry(
        &self,
        expected_session_id: &str,
        id: &EntryId,
    ) -> Result<DriveEntryDetail, DomainError> {
        let remote = self.remote(GET_OPERATION)?;
        if expected_session_id.trim().is_empty() || id.0.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account) =
            self.session
                .with_committed_account(expected_session_id, None, |epoch, account| {
                    self.cursors
                        .lock()
                        .unwrap()
                        .select_session(expected_session_id);
                    self.facet_cursors
                        .lock()
                        .unwrap()
                        .select_session(expected_session_id);
                    Ok((epoch, account.clone()))
                })?;
        let result = remote.get_entry(&account, id).await;
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| result)
    }

    pub async fn list_folders(
        &self,
        expected_session_id: &str,
        parent_id: Option<EntryId>,
        cursor: Option<String>,
    ) -> Result<DrivePage, DomainError> {
        self.list_directory(
            expected_session_id,
            DriveListQuery {
                parent_id,
                cursor,
                filter_category: FilterCategory::Folder,
                sort_field: mypikpak_domain::drive::SortField::Name,
                sort_direction: mypikpak_domain::drive::SortDirection::Asc,
                folders_first: true,
            },
        )
        .await
    }
}

impl DriveService {
    pub async fn create_folder(
        &self,
        expected_session_id: &str,
        request_id: &str,
        parent_id: Option<EntryId>,
        name: String,
    ) -> Result<FolderCreateOutcome, DomainError> {
        write::create_folder(self, expected_session_id, request_id, parent_id, name).await
    }

    pub async fn rename_entry(
        &self,
        expected_session_id: &str,
        request_id: &str,
        entry_id: EntryId,
        new_name: String,
    ) -> Result<RenameOutcome, DomainError> {
        write::rename_entry(self, expected_session_id, request_id, entry_id, new_name).await
    }

    pub async fn set_starred(
        &self,
        expected_session_id: &str,
        request_id: &str,
        entry_ids: Vec<EntryId>,
        starred: bool,
    ) -> Result<Vec<BatchItemResult>, DomainError> {
        write::set_starred(self, expected_session_id, request_id, entry_ids, starred).await
    }

    pub async fn move_entries(
        &self,
        expected_session_id: &str,
        request_id: &str,
        entry_ids: Vec<EntryId>,
        target: Option<EntryId>,
    ) -> Result<Vec<BatchItemResult>, DomainError> {
        write::move_entries(self, expected_session_id, request_id, entry_ids, target).await
    }

    pub async fn copy_entries(
        &self,
        expected_session_id: &str,
        request_id: &str,
        entry_ids: Vec<EntryId>,
        target: Option<EntryId>,
    ) -> Result<Vec<BatchItemResult>, DomainError> {
        write::copy_entries(self, expected_session_id, request_id, entry_ids, target).await
    }

    pub async fn reconcile_mutation(
        &self,
        expected_session_id: &str,
        receipt: &mypikpak_domain::drive::MutationReceiptId,
    ) -> Result<ReconcileOutcome, DomainError> {
        write::reconcile(self, expected_session_id, receipt).await
    }

    pub async fn pending_receipt(
        &self,
        expected_session_id: &str,
        request_id: &str,
    ) -> Result<mypikpak_domain::drive::MutationReceiptId, DomainError> {
        write::pending_receipt(self, expected_session_id, request_id).await
    }
}
