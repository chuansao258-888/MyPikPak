use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use mypikpak_domain::{
    error::DomainError,
    search::{SearchFilter, SearchIndexPhase, SearchIndexState},
    session::AccountScope,
};

use crate::{capability::CapabilityService, session::SessionService};

use super::{
    builder::Building,
    incremental::changes_since::L3AccountState,
    ports::{SearchClock, SearchIndexSource, SearchIndexStore, SearchRemote},
    query::assemble_state,
};

#[derive(Default)]
pub(super) struct ServiceState {
    pub(super) building: Option<Building>,
    pub(super) history_epochs: HashMap<String, u64>,
    pub(super) l3: HashMap<String, L3AccountState>,
}

/// Generation-based local index, queries and history (M7-D01). All authority
/// for generation/activation/coverage/escaping/cursors lives here (CONS-02).
pub struct SearchService {
    pub(super) capability: Arc<CapabilityService>,
    pub(super) session: Arc<SessionService>,
    pub(super) source: Option<Arc<dyn SearchIndexSource>>,
    pub(super) store: Option<Arc<dyn SearchIndexStore>>,
    pub(super) remote: Option<Arc<dyn SearchRemote>>,
    pub(super) clock: Arc<dyn SearchClock>,
    pub(super) state: Arc<Mutex<ServiceState>>,
}

impl SearchService {
    pub fn new(
        capability: Arc<CapabilityService>,
        session: Arc<SessionService>,
        source: Option<Arc<dyn SearchIndexSource>>,
        store: Option<Arc<dyn SearchIndexStore>>,
        remote: Option<Arc<dyn SearchRemote>>,
        clock: Arc<dyn SearchClock>,
    ) -> Self {
        Self {
            capability,
            session,
            source,
            store,
            remote,
            clock,
            state: Arc::new(Mutex::new(ServiceState::default())),
        }
    }

    pub(super) fn now_ms(&self) -> i64 {
        self.clock.now_ms()
    }

    pub(super) fn with_account<T>(
        &self,
        expected_session_id: &str,
        read: impl FnOnce(u64, &AccountScope) -> Result<T, DomainError>,
    ) -> Result<T, DomainError> {
        if expected_session_id.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        self.session
            .with_committed_account(expected_session_id, None, read)
    }

    pub(super) fn store_ref(&self) -> Result<&Arc<dyn SearchIndexStore>, DomainError> {
        self.store.as_ref().ok_or(DomainError::StorageFailed)
    }

    fn local_supported_filters(&self) -> Vec<SearchFilter> {
        let mut filters = vec![
            SearchFilter::Starred,
            SearchFilter::Audio,
            SearchFilter::Image,
            SearchFilter::Video,
            SearchFilter::Folder,
        ];
        if self
            .source
            .as_ref()
            .is_some_and(|source| source.supports_shared())
        {
            filters.push(SearchFilter::Shared);
        }
        if self
            .source
            .as_ref()
            .is_some_and(|source| source.supports_uploaded())
        {
            filters.push(SearchFilter::Uploaded);
        }
        filters
    }

    pub fn status(
        self: &Arc<Self>,
        expected_session_id: &str,
    ) -> Result<SearchIndexState, DomainError> {
        let snapshot = self.status_snapshot(expected_session_id)?;
        if snapshot.phase == SearchIndexPhase::NotBuilt && self.source.is_some() {
            // First entry auto-builds once in the background and never blocks
            // browsing; a failed build is not auto-retried (M7-D01).
            let _ = self.start_build(expected_session_id);
            return self.status_snapshot(expected_session_id);
        }
        if self.source.is_some()
            && let Ok(account) =
                self.with_account(expected_session_id, |_, account| Ok(account.clone()))
            && let Ok(record) = self.store_ref()?.status(&account)
            && let Some(active) = record.active
        {
            if self.should_full_rebuild(active.last_full_build_at_ms) {
                let _ = self.start_build(expected_session_id);
                return self.status_snapshot(expected_session_id);
            }
            if active.sync_time.is_some() {
                self.trigger_l3_for_account(&account);
            }
        }
        Ok(snapshot)
    }

    pub(super) fn status_snapshot(
        &self,
        expected_session_id: &str,
    ) -> Result<SearchIndexState, DomainError> {
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        let record = self.store_ref()?.status(&account)?;
        let building = self
            .state
            .lock()
            .unwrap()
            .building
            .as_ref()
            .is_some_and(|build| build.account == account);
        Ok(assemble_state(
            &record,
            building,
            self.local_supported_filters(),
        ))
    }
}
