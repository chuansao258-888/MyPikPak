use mypikpak_domain::{
    error::DomainError,
    search::{
        CoverageCompleteness, CoverageReason, SearchFilter, SearchIndexPhase, SearchIndexState,
    },
    session::AccountScope,
};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, Weak, atomic::Ordering::Relaxed},
};

use crate::{capability::CapabilityService, session::SessionService};

use super::{
    INDEX_ENTRY_LIMIT,
    builder::Building,
    drive_changes::DriveChangeSubscriber,
    incremental::changes_since::L3AccountState,
    ports::{
        GenerationState, IndexChangeObserver, IndexedEntry, SearchClock, SearchIndexSource,
        SearchIndexStore, SearchRemote,
    },
    query::assemble_state,
};

pub(super) struct ServiceState {
    pub(super) mutation_epoch: u64,
    pub(super) activations_in_flight: usize,
    pub(super) stats_cache:
        HashMap<(AccountScope, i64, String), mypikpak_domain::drive::FolderStats>,
    pub(super) reconcile_cooldowns: HashMap<(AccountScope, Option<String>), i64>,
    /// BRW-B19d: per-account reconcile fence. Bumped by every parent-less
    /// mutation (write-through, L3 apply, account clear, build activation and
    /// late build patches) and by a structural, applied reconcile commit; a
    /// non-structural reconcile commit leaves it alone, so it no longer
    /// discards other folders' in-flight reconciles.
    pub(super) reconcile_fence: HashMap<AccountScope, u64>,
    pub(super) building: Option<Building>,
    pub(super) history_epochs: HashMap<String, u64>,
    pub(super) l3: HashMap<String, L3AccountState>,
    pub(super) clear_epochs: HashMap<String, u64>,
    pub(super) suppressed_auto_builds: HashSet<AccountScope>,
    pub(super) sign_in_retried: HashSet<String>,
    pub(super) full_rebuild_attempted: HashSet<String>,
    pub(super) l2_entries: HashMap<AccountScope, HashMap<String, IndexedEntry>>,
    pub(super) skipped_entries: HashMap<AccountScope, u64>,
    pub(super) cache_bytes: HashMap<AccountScope, super::cache_bytes::CacheBytesEntry>,
    pub(super) folder_chains: super::local::FolderSnapshots,
    pub(super) recent_chains: super::recent_snapshot::RecentSnapshots,
    pub(super) entry_limit: u64,
    pub(super) drive_change_subscribers: Vec<DriveChangeSubscriber>,
    /// FB-20: accounts whose one-shot staging-row purge has finished successfully.
    pub(super) staging_purge_done: HashSet<AccountScope>,
    /// FB-20: accounts with a staging-row purge task currently in flight.
    pub(super) staging_purge_inflight: HashSet<AccountScope>,
}

impl Default for ServiceState {
    fn default() -> Self {
        Self {
            mutation_epoch: 0,
            activations_in_flight: 0,
            stats_cache: HashMap::new(),
            reconcile_cooldowns: HashMap::new(),
            reconcile_fence: HashMap::new(),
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
            folder_chains: super::local::FolderSnapshots::default(),
            recent_chains: super::recent_snapshot::RecentSnapshots::default(),
            entry_limit: INDEX_ENTRY_LIMIT,
            drive_change_subscribers: Vec::new(),
            staging_purge_done: HashSet::new(),
            staging_purge_inflight: HashSet::new(),
        }
    }
}

impl ServiceState {
    /// BRW-B19d: the account's current reconcile fence (0 before its first bump).
    pub(super) fn reconcile_fence_of(&self, account: &AccountScope) -> u64 {
        self.reconcile_fence.get(account).copied().unwrap_or(0)
    }

    /// BRW-B19d: bump the account's reconcile fence (parents and an account
    /// clear are parent-less events, so every in-flight folder reconcile of
    /// that account is superseded).
    pub(super) fn bump_reconcile_fence(&mut self, account: &AccountScope) {
        *self.reconcile_fence.entry(account.clone()).or_insert(0) += 1;
    }
}

/// Generation-based local index, queries and history (M7-D01). All authority
/// for generation/activation/coverage/escaping/cursors lives here (CONS-02).
pub struct SearchService {
    pub(super) foreground_gate: Arc<crate::drive::ForegroundActivityGate>,
    pub(super) capability: Arc<CapabilityService>,
    pub(super) session: Arc<SessionService>,
    pub(super) source: Option<Arc<dyn SearchIndexSource>>,
    pub(super) store: Option<Arc<dyn SearchIndexStore>>,
    pub(super) remote: Option<Arc<dyn SearchRemote>>,
    pub(super) clock: Arc<dyn SearchClock>,
    pub(super) display_store: Option<Arc<dyn crate::drive::FolderDisplayStore>>,
    pub(super) state: Arc<Mutex<ServiceState>>,
    pub(super) mutation_gate: Arc<Mutex<()>>,
    /// Serializes build starts without holding `state` across storage I/O.
    pub(super) build_start: Mutex<()>,
    pub(super) cache_bytes_service: Mutex<Weak<SearchService>>,
    pub(super) cache_bytes_debounce_ms: std::sync::atomic::AtomicU64,
    /// Wakes a pending cache-size debounce when a test overrides the delay.
    pub(super) cache_bytes_wake: tokio::sync::Notify,
    /// BRW-B19b: optional diagnostics sink (same shape as `ThumbnailService`'s
    /// DIAG-2 sink). Core has no logger; the host wires this to its log.
    pub(super) diag: Option<Arc<dyn Fn(String) + Send + Sync>>,
    pub(super) index_change_observer: Option<Arc<dyn IndexChangeObserver>>,
    pub(super) tasks: crate::shared::tasks::TaskRegistry,
}

impl crate::shared::tasks::WithTasks for SearchService {
    fn task_registry_mut(&mut self) -> &mut crate::shared::tasks::TaskRegistry {
        &mut self.tasks
    }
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
            foreground_gate: Arc::new(crate::drive::ForegroundActivityGate::default()),
            capability,
            session,
            source,
            store,
            remote,
            clock,
            display_store: None,
            state: Arc::new(Mutex::new(ServiceState::default())),
            mutation_gate: Arc::new(Mutex::new(())),
            build_start: Mutex::new(()),
            cache_bytes_service: Mutex::new(Weak::new()),
            cache_bytes_debounce_ms: std::sync::atomic::AtomicU64::new(2_000),
            cache_bytes_wake: tokio::sync::Notify::new(),
            diag: None,
            index_change_observer: None,
            tasks: crate::shared::tasks::TaskRegistry::default(),
        }
    }

    /// BRW-B19b: installs the optional diagnostics sink (reconcile / L3 debug
    /// lines). Without it nothing is measured or emitted.
    pub fn with_diag(mut self, sink: Arc<dyn Fn(String) + Send + Sync>) -> Self {
        self.diag = Some(sink);
        self
    }

    pub fn with_index_change_observer(mut self, observer: Arc<dyn IndexChangeObserver>) -> Self {
        self.index_change_observer = Some(observer);
        self
    }

    pub(super) fn diag_line(&self, message: impl Into<std::borrow::Cow<'static, str>>) {
        if let Some(sink) = &self.diag {
            sink(message.into().into_owned());
        }
    }

    pub fn with_foreground_gate(mut self, gate: Arc<crate::drive::ForegroundActivityGate>) -> Self {
        self.foreground_gate = gate;
        self
    }

    pub fn with_display_store(
        mut self,
        display_store: Arc<dyn crate::drive::FolderDisplayStore>,
    ) -> Self {
        self.display_store = Some(display_store);
        self
    }

    pub(super) fn invalidate_mutation(&self, account: &AccountScope) {
        let mut state = crate::shared::sync::lock(&self.state);
        state.mutation_epoch = state.mutation_epoch.wrapping_add(1);
        // BRW-B19d: a parent-less mutation fences every in-flight reconcile.
        state.bump_reconcile_fence(account);
        state.stats_cache.clear();
        state
            .reconcile_cooldowns
            .retain(|(scope, _), _| scope != account);
    }

    pub(super) fn monotonic_ms(&self) -> i64 {
        self.clock.monotonic_ms()
    }

    pub(super) fn entry_limit(&self) -> u64 {
        crate::shared::sync::lock(&self.state).entry_limit
    }

    /// Overrides the entry limit for fast deterministic boundary tests.
    pub fn set_entry_limit_for_test(&self, limit: u64) {
        crate::shared::sync::lock(&self.state).entry_limit = limit;
    }

    /// TRF-U06 test seam: the recorded reconcile-cooldown stamp for a folder
    /// scope, as the `lr1:` continuation guard reads it.
    pub fn reconcile_cooldown_for_test(
        &self,
        account: &AccountScope,
        parent_id: Option<&str>,
    ) -> Option<i64> {
        crate::shared::sync::lock(&self.state)
            .reconcile_cooldowns
            .get(&(account.clone(), parent_id.map(str::to_owned)))
            .copied()
    }

    pub fn skipped_entries_for_account(&self, account: &str) -> u64 {
        crate::shared::sync::lock(&self.state)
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
        self.remember_cache_bytes_service();
        let Ok(account) = self.with_account(expected_session_id, |_, account| Ok(account.clone()))
        else {
            return;
        };
        // FB-20: schedule the one-shot background purge of scrape staging rows.
        self.maybe_spawn_staging_purge(&account);
        if self.source.is_none() || self.is_auto_build_suppressed(&account) {
            return;
        }
        let Ok(store) = self.store_ref() else {
            return;
        };
        let Ok(record) = store.status(&account) else {
            return;
        };
        self.schedule_cache_bytes(&account);
        let should_start = if let Some(active) = record.active.as_ref() {
            let partial_under_limit = active.coverage.completeness == CoverageCompleteness::Partial
                && active.coverage.reason == Some(CoverageReason::Limit)
                && active.indexed_entries < self.entry_limit();
            let missing_created_at = !store.recent_created_at_complete(&account).unwrap_or(true)
                && store
                    .active_generation_predates_0008(&account)
                    .unwrap_or(false);
            if partial_under_limit || missing_created_at {
                crate::shared::sync::lock(&self.state)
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
                Some((GenerationState::Failed, _)) => crate::shared::sync::lock(&self.state)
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
        self.remember_cache_bytes_service();
        let snapshot = self.status_snapshot(expected_session_id)?;
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        let record = self.store_ref()?.status(&account)?;
        let build_live = crate::shared::sync::lock(&self.state)
            .building
            .as_ref()
            .is_some_and(|build| build.account == account);
        // FB-20: schedule the one-shot background purge of scrape staging rows.
        self.maybe_spawn_staging_purge(&account);
        let needs_resume = record
            .latest
            .as_ref()
            .is_some_and(|latest| latest.state == GenerationState::Building)
            && !build_live;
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
                && crate::shared::sync::lock(&self.state)
                    .full_rebuild_attempted
                    .insert(expected_session_id.to_owned())
            {
                let _ = self.start_build(expected_session_id);
                return self.status_snapshot(expected_session_id);
            }
            // BA-10: an L3 run while a build is still registered (including
            // its async activation finalization) is redundant and can race
            // the activation; let the build's own catch-up serve.
            if active.sync_time.is_some() && !build_live {
                self.trigger_l3_for_account(&account);
            }
        }
        Ok(snapshot)
    }

    /// Cancels any in-flight build for this account, fences late batches,
    /// deletes only this account's index generations/entries, and suppresses
    /// automatic rebuilds until an explicit `rebuild`.
    pub fn clear_account(&self, expected_session_id: &str) -> Result<u64, DomainError> {
        // STU-B03: serialize with a build start without holding the state lock
        // across storage I/O.
        let _start = crate::shared::sync::lock(&self.build_start);
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        {
            let mut state = crate::shared::sync::lock(&self.state);
            *state.clear_epochs.entry(account.clone()).or_insert(0) += 1;
            state.suppressed_auto_builds.insert(account.clone());
            state.l3.remove(&account);
            state.l2_entries.remove(&account);
            if let Some(build) = state.building.as_ref().filter(|b| b.account == account) {
                build.cancel.store(true, Relaxed);
                state.building = None;
            }
        }
        let _gate = crate::shared::sync::lock(&self.mutation_gate);
        self.invalidate_mutation(&account);
        let cleared = self.store_ref()?.clear_account(&account);
        self.invalidate_mutation(&account);
        cleared?;
        self.invalidate_cache_bytes(&account);
        self.store_ref()?.compact_after_clear()?;
        let bytes = self.store_ref()?.cache_bytes(&account)?;
        self.store_exact_cache_bytes(&account, bytes);
        Ok(bytes)
    }

    pub(super) fn is_auto_build_suppressed(&self, account: &str) -> bool {
        crate::shared::sync::lock(&self.state)
            .suppressed_auto_builds
            .contains(account)
    }

    /// Read-only snapshot of the stored index state; never starts a build or
    /// touches rebuild timestamps (CLI-R16).
    // reuse-ignore: stored index snapshot without starting a build; status may start one
    pub fn status_snapshot(
        &self,
        expected_session_id: &str,
    ) -> Result<SearchIndexState, DomainError> {
        self.status_snapshot_with_updated_at(expected_session_id)
            .map(|(state, _)| state)
    }

    /// Read-only snapshot of the stored index state along with the active
    /// generation's `sync_time` watermark (CLI-R16, CLI-R17).
    // reuse-ignore: returns the same stored snapshot plus active sync_time without a second store read
    pub fn status_snapshot_with_updated_at(
        &self,
        expected_session_id: &str,
    ) -> Result<(SearchIndexState, Option<String>), DomainError> {
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        let record = self.store_ref()?.status(&account)?;
        let building = crate::shared::sync::lock(&self.state)
            .building
            .as_ref()
            .is_some_and(|build| build.account == account);
        let updated_at = record
            .active
            .as_ref()
            .and_then(|active| active.sync_time.clone());
        Ok((
            assemble_state(&record, building, self.local_supported_filters()),
            updated_at,
        ))
    }
}
