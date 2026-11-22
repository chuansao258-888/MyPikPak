mod cursors;

use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
};

use mypikpak_domain::{
    drive::{DriveEntryDetail, DriveListQuery, DrivePage, EntryId, FilterCategory},
    error::DomainError,
    session::AccountScope,
};

use crate::{capability::CapabilityService, session::SessionService};
use cursors::CursorChains;

pub const LIST_OPERATION: &str = "drive.list.children";
pub const GET_OPERATION: &str = "drive.item.get";

pub type DriveFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, DomainError>> + Send + 'a>>;

pub trait DriveRemote: Send + Sync {
    fn list_directory<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> DriveFuture<'a, DrivePage>;
    fn get_entry<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
    ) -> DriveFuture<'a, DriveEntryDetail>;
}

pub struct DriveService {
    capability: Arc<CapabilityService>,
    session: Arc<SessionService>,
    remote: Option<Arc<dyn DriveRemote>>,
    cursors: Mutex<CursorChains>,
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
        }
    }

    fn remote(&self, operation: &str) -> Result<&dyn DriveRemote, DomainError> {
        self.capability.require_enabled(operation)?;
        self.remote
            .as_deref()
            .ok_or(DomainError::UnsupportedCapability)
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
                    Ok((epoch, account.clone()))
                })?;
        let result = remote.get_entry(&account, id).await;
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| result)
    }
}
