use mypikpak_domain::{
    error::DomainError,
    search::{
        CoverageCompleteness, CoverageReason, SearchFilter, SearchIndexPhase, SearchIndexState,
    },
    session::AccountScope,
};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, atomic::Ordering::Relaxed},
};

use crate::{capability::CapabilityService, session::SessionService};

use super::{
    INDEX_ENTRY_LIMIT,
    builder::Building,
    drive_changes::DriveChangeSubscriber,
    incremental::changes_since::L3AccountState,
    ports::{
        GenerationState, IndexedEntry, SearchClock, SearchIndexSource, SearchIndexStore,
        SearchRemote,
    },
    query::assemble_state,
};

/// PERF-R5: memoizes the per-account `cache_bytes` estimate in memory so
/// `settings_get` does not run a full index scan when the index is unchanged.
/// `version` is bumped after each committed index write and compared before
/// storing a lazily computed value so a racing recompute never caches stale bytes.
#[derive(Default)]
pub(super) struct CacheBytesEntry {
    pub(super) version: u64,
    pub(super) value: Option<u64>,
}

pub(super) struct ServiceState {
    pub(super) building: Option<Building>,
    pub(super) history_epochs: HashMap<String, u64>,
    pub(super) l3: HashMap<String, L3AccountState>,
    pub(super) clear_epochs: HashMap<String, u64>,
    pub(super) suppressed_auto_builds: HashSet<AccountScope>,
    pub(super) sign_in_retried: HashSet<String>,
    pub(super) full_rebuild_attempted: HashSet<String>,
    pub(super) l2_entries: HashMap<AccountScope, HashMap<String, IndexedEntry>>,
    pub(super) skipped_entries: HashMap<AccountScope, u64>,
    pub(super) cache_bytes: HashMap<AccountScope, CacheBytesEntry>,
    pub(super) entry_limit: u64,
    pub(super) drive_change_subscribers: Vec<DriveChangeSubscriber>,
}

impl Default for ServiceState {
    fn default() -> Self {
        Self {
            building: None,
            history_epochs: HashMap::new(),
            l3: HashMap::new(),
            clear_epochs: HashMap::new(),
            suppressed_auto_builds: HashSet::new(),
            sign_in_retried: HashSet::new(),
            full_rebuild_attempted: HashSet::new(),
            l2_entries: HashMap::new(),
            skipped_entries: HashMap::new(),
            cache_bytes: HashMap::new(),
            entry_limit: INDEX_ENTRY_LIMIT,
            drive_change_subscribers: Vec::new(),
        }
    }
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
    pub(super) display_store: Option<Arc<dyn crate::drive::FolderDisplayStore>>,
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
            display_store: None,
            state: Arc::new(Mutex::new(ServiceState::default())),
        }
    }

    pub fn with_display_store(
        mut self,
        display_store: Arc<dyn crate::drive::FolderDisplayStore>,
    ) -> Self {
        self.display_store = Some(display_store);
        self
    }

    pub(super) fn now_ms(&self) -> i64 {
        self.clock.now_ms()
    }

    pub(super) fn monotonic_ms(&self) -> i64 {
        self.clock.monotonic_ms()
    }

    pub(super) fn entry_limit(&self) -> u64 {
        self.state.lock().unwrap().entry_limit
    }

    /// Overrides the entry limit for fast deterministic boundary tests.
    pub fn set_entry_limit_for_test(&self, limit: u64) {
        self.state.lock().unwrap().entry_limit = limit;
    }

    pub fn skipped_entries_for_account(&self, account: &str) -> u64 {
        self.state
            .lock()
            .unwrap()
            .skipped_entries
            .get(account)
            .copied()
            .unwrap_or(0)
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

    /// Called after sign-in (M7-R4): automatically starts the first full build
    /// or resumes an interrupted `building` generation in the background.
    pub fn on_sign_in(self: &Arc<Self>, expected_session_id: &str) {
        let Ok(account) = self.with_account(expected_session_id, |_, account| Ok(account.clone()))
        else {
            return;
        };
        if self.source.is_none() || self.is_auto_build_suppressed(&account) {
            return;
        }
        let Ok(store) = self.store_ref() else {
            return;
        };
        let Ok(record) = store.status(&account) else {
            return;
        };
        let should_start = if let Some(active) = record.active.as_ref() {
            let partial_under_limit = active.coverage.completeness == CoverageCompleteness::Partial
                && active.coverage.reason == Some(CoverageReason::Limit)
                && active.indexed_entries < self.entry_limit();
            let missing_created_at = !store.recent_created_at_complete(&account).unwrap_or(true)
                && store
                    .active_generation_predates_0008(&account)
                    .unwrap_or(false);
            if partial_under_limit || missing_created_at {
                self.state
                    .lock()
                    .unwrap()
                    .sign_in_retried
                    .insert(expected_session_id.to_owned())
            } else {
                false
            }
        } else {
            match record
                .latest
                .as_ref()
                .map(|latest| (latest.state, latest.error_code.as_deref()))
            {
                None | Some((GenerationState::Building, _)) => true,
                Some((GenerationState::Failed, Some("cancelled"))) => false,
                Some((GenerationState::Failed, _)) => self
                    .state
                    .lock()
                    .unwrap()
                    .sign_in_retried
                    .insert(expected_session_id.to_owned()),
                Some((GenerationState::Active, _)) => false,
            }
        };
        if should_start {
            let _ = self.start_build(expected_session_id);
        }
    }

    pub fn status(
        self: &Arc<Self>,
        expected_session_id: &str,
    ) -> Result<SearchIndexState, DomainError> {
        let snapshot = self.status_snapshot(expected_session_id)?;
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        let record = self.store_ref()?.status(&account)?;
        let needs_resume = record
            .latest
            .as_ref()
            .is_some_and(|latest| latest.state == GenerationState::Building)
            && !self
                .state
                .lock()
                .unwrap()
                .building
                .as_ref()
                .is_some_and(|build| build.account == account);
        if (snapshot.phase == SearchIndexPhase::NotBuilt || needs_resume)
            && self.source.is_some()
            && !self.is_auto_build_suppressed(&account)
        {
            // First entry auto-builds once (or resumes an interrupted build) in
            // the background and never blocks browsing; a failed build is not
            // auto-retried (M7-D01, M7-R4).
            let _ = self.start_build(expected_session_id);
            return self.status_snapshot(expected_session_id);
        }
        if self.source.is_some()
            && let Some(active) = record.active
        {
            // PERF-R3 D3 review: a full/upgrade rebuild is attempted at most once
            // per sign-in, so a failing rebuild never re-triggers on every
            // status poll (legacy "unknown" build times make this branch hot).
            if self.should_full_rebuild(active.last_full_build_at_ms)
                && self
                    .state
                    .lock()
                    .unwrap()
                    .full_rebuild_attempted
                    .insert(expected_session_id.to_owned())
            {
                let _ = self.start_build(expected_session_id);
                return self.status_snapshot(expected_session_id);
            }
            if active.sync_time.is_some() {
                self.trigger_l3_for_account(&account);
            }
        }
        Ok(snapshot)
    }

    pub(super) fn invalidate_cache_bytes(&self, account: &str) {
        let mut state = self.state.lock().unwrap();
        Self::invalidate_cache_bytes_locked(&mut state, account);
    }

    pub(super) fn invalidate_cache_bytes_locked(state: &mut ServiceState, account: &str) {
        let entry = state.cache_bytes.entry(account.to_owned()).or_default();
        entry.version = entry.version.wrapping_add(1);
        entry.value = None;
    }

    pub fn cache_bytes(&self, expected_session_id: &str) -> Result<u64, DomainError> {
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        let start_version = {
            let state = self.state.lock().unwrap();
            if let Some(entry) = state.cache_bytes.get(&account) {
                if let Some(value) = entry.value {
                    return Ok(value);
                }
                entry.version
            } else {
                0
            }
        };
        let bytes = self.store_ref()?.cache_bytes(&account)?;
        let mut state = self.state.lock().unwrap();
        let entry = state.cache_bytes.entry(account).or_default();
        if entry.version == start_version {
            entry.value = Some(bytes);
        }
        Ok(bytes)
    }

    /// Cancels any in-flight build for this account, fences late batches,
    /// deletes only this account's index generations/entries, and suppresses
    /// automatic rebuilds until an explicit `rebuild`.
    pub fn clear_account(&self, expected_session_id: &str) -> Result<u64, DomainError> {
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        {
            let mut state = self.state.lock().unwrap();
            *state.clear_epochs.entry(account.clone()).or_insert(0) += 1;
            state.suppressed_auto_builds.insert(account.clone());
            state.l3.remove(&account);
            state.l2_entries.remove(&account);
            if let Some(build) = state.building.as_ref().filter(|b| b.account == account) {
                build.cancel.store(true, Relaxed);
                state.building = None;
            }
        }
        self.store_ref()?.clear_account(&account)?;
        let post_clear_version = {
            let mut state = self.state.lock().unwrap();
            Self::invalidate_cache_bytes_locked(&mut state, &account);
            state.cache_bytes.get(&account).map_or(0, |e| e.version)
        };
        self.store_ref()?.compact_after_clear()?;
        let bytes = self.store_ref()?.cache_bytes(&account)?;
        let mut state = self.state.lock().unwrap();
        let entry = state.cache_bytes.entry(account).or_default();
        if entry.version == post_clear_version {
            entry.value = Some(bytes);
        }
        Ok(bytes)
    }

    pub(super) fn is_auto_build_suppressed(&self, account: &str) -> bool {
        self.state
            .lock()
            .unwrap()
            .suppressed_auto_builds
            .contains(account)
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
