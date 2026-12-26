use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};

use mypikpak_domain::{
    error::DomainError,
    session::AccountScope,
    time::{format_rfc3339_utc_ms, parse_rfc3339_utc_ms},
};

use crate::search::{
    DriveChange, L3_APPLY_CHUNK, L3_MAX_RETRIES, L3_RETRY_DELAY_MS, L3_SIDE_EFFECT_COALESCE_MS,
    L3_THROTTLE_MS, SearchService,
    fold::fold_name,
    merge_drive_changes,
    ports::{IndexPatch, IndexedEntry, PatchOutcome, SearchIndexSource, SearchIndexStore},
    track_max_sync_time,
};

use crate::limits::L2_MAX_ENTRIES_PER_ACCOUNT;

/// Whether an apply fires the cache/mutation invalidation and drive-change
/// publish immediately, or leaves them to the caller (S9 / PR-3: one multi-page
/// L3 run coalesces its side effects instead of firing them per page).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::search) enum ApplySideEffects {
    Now,
    Deferred,
}

#[derive(Default)]
pub(in crate::search) struct L3AccountState {
    pub(in crate::search) last_attempt_ms: Option<i64>,
    pub(in crate::search) dirty: bool,
    pub(in crate::search) in_flight: bool,
    pub(in crate::search) trailing_scheduled: bool,
}

/// Resets the L3 scheduling flags a task owns when that task is cancelled or
/// dropped before it can finish its normal reset.
struct L3FlagsGuard {
    state: Arc<Mutex<crate::search::service::ServiceState>>,
    account: AccountScope,
    in_flight: bool,
    trailing_scheduled: bool,
}

impl L3FlagsGuard {
    fn new(
        state: Arc<Mutex<crate::search::service::ServiceState>>,
        account: &AccountScope,
    ) -> Self {
        Self {
            state,
            account: account.clone(),
            in_flight: false,
            trailing_scheduled: false,
        }
    }

    fn set_in_flight(&mut self, armed: bool) {
        self.in_flight = armed;
    }

    fn set_trailing_scheduled(&mut self, armed: bool) {
        self.trailing_scheduled = armed;
    }

    fn disarm(mut self) {
        self.in_flight = false;
        self.trailing_scheduled = false;
    }
}

impl Drop for L3FlagsGuard {
    fn drop(&mut self) {
        if !self.in_flight && !self.trailing_scheduled {
            return;
        }
        let mut state = crate::shared::sync::lock(&self.state);
        if let Some(l3) = state.l3.get_mut(&self.account) {
            if self.in_flight {
                l3.in_flight = false;
            }
            if self.trailing_scheduled {
                l3.trailing_scheduled = false;
            }
        }
    }
}

impl SearchService {
    /// Applies write-through or browse-diff patches to the active generation
    /// and buffers them into any in-flight build's patch log so activation
    /// never drops concurrent mutations (M7-R3, M7A-IR-18).
    pub fn apply_changes(&self, account: &AccountScope, patches: Vec<IndexPatch>) -> PatchOutcome {
        self.apply_changes_with_sync(account, patches, None)
            .unwrap_or_default()
    }

    pub(crate) fn apply_changes_with_sync(
        &self,
        account: &AccountScope,
        patches: Vec<IndexPatch>,
        new_sync_time: Option<&str>,
    ) -> Result<PatchOutcome, DomainError> {
        let _gate = crate::shared::sync::lock(&self.mutation_gate);
        self.apply_changes_gated(account, patches, new_sync_time, ApplySideEffects::Now)
            .map(|(outcome, _)| outcome)
    }

    /// Locks the mutation gate for exactly one chunk apply, then applies with the
    /// given side-effect policy (S9 / PR-4: the gate is held per page chunk, not
    /// for the whole multi-page run).
    pub(in crate::search) fn apply_changes_chunk_gated(
        &self,
        account: &AccountScope,
        patches: Vec<IndexPatch>,
        new_sync_time: Option<&str>,
        side_effects: ApplySideEffects,
    ) -> Result<(PatchOutcome, Option<DriveChange>), DomainError> {
        let _gate = crate::shared::sync::lock(&self.mutation_gate);
        self.apply_changes_gated(account, patches, new_sync_time, side_effects)
    }

    #[doc(hidden)]
    pub fn try_lock_mutation_gate_for_test(&self) -> bool {
        self.mutation_gate.try_lock().is_ok()
    }

    #[doc(hidden)]
    pub fn l3_busy_for_test(&self, account: &str) -> bool {
        crate::shared::sync::lock(&self.state)
            .l3
            .get(account)
            .is_some_and(|l3| l3.in_flight || l3.trailing_scheduled)
    }

    /// Locked apply. `Deferred` still writes data (patch log, L2, store and
    /// watermark) per call but skips the invalidation/publish side effects and
    /// hands back the computed [`DriveChange`] so an L3 run can coalesce them.
    pub(in crate::search) fn apply_changes_gated(
        &self,
        account: &AccountScope,
        patches: Vec<IndexPatch>,
        new_sync_time: Option<&str>,
        side_effects: ApplySideEffects,
    ) -> Result<(PatchOutcome, Option<DriveChange>), DomainError> {
        let deferred = side_effects == ApplySideEffects::Deferred;
        if !deferred && !patches.is_empty() {
            self.invalidate_mutation(account);
        }
        let change = self.drive_change_for_patches(account, &patches);
        let observer_parents =
            affected_parents_before_patches(self.store.as_deref(), account, &patches);
        let has_active = self
            .store
            .as_ref()
            .and_then(|store| store.status(account).ok())
            .is_some_and(|status| status.active.is_some());
        // Push to the building patch log FIRST under `self.state` lock so
        // activation/late-replay cannot finish between the active write and
        // log registration (M7A-IR-18).
        {
            let mut state = crate::shared::sync::lock(&self.state);
            if let Some(build) = state
                .building
                .as_ref()
                .filter(|build| &build.account == account)
            {
                crate::shared::sync::lock(&build.patch_log).extend(patches.clone());
            }
            if !has_active {
                let l2 = state.l2_entries.entry(account.clone()).or_default();
                apply_l2_patches(l2, &patches);
                if let Some(observer) = &self.index_change_observer {
                    observer.patches_applied(account, &observer_parents);
                }
            }
        }
        let outcome = if let Some(store) = self.store.as_ref() {
            store.apply_active_patches(account, &patches, new_sync_time)
        } else {
            Ok(PatchOutcome::default())
        };
        if !deferred && !patches.is_empty() {
            self.invalidate_mutation(account);
        }
        let outcome = outcome?;
        if outcome.applied
            && !patches.is_empty()
            && let Some(observer) = &self.index_change_observer
        {
            observer.patches_applied(account, &observer_parents);
        }
        if deferred {
            return Ok((outcome, change.filter(|_| outcome.applied)));
        }
        if outcome.applied {
            self.invalidate_cache_bytes(account);
            if let Some(change) = change {
                self.publish_drive_change(change);
            }
        }
        Ok((outcome, None))
    }

    /// Fires the coalesced side effects collected by an L3 run (PR-3): a single
    /// mutation invalidation, cache-byte clear and merged drive-change publish.
    fn flush_l3_side_effects(
        &self,
        account: &AccountScope,
        dirty: bool,
        applied: bool,
        change: Option<DriveChange>,
    ) {
        if dirty {
            self.invalidate_mutation(account);
        }
        if applied {
            self.invalidate_cache_bytes(account);
            if let Some(change) = change {
                self.publish_drive_change(change);
            }
        }
    }

    /// Triggered when the desktop workspace window gains focus (M7-R4):
    /// requests one L3 `list_changes_since` pass through the shared one-second
    /// throttle. No periodic timer or polling is installed.
    /// The host awaits this on its own async runtime (window events arrive on
    /// the UI thread, which has no Tokio reactor). Uses the session that is
    /// current now; does nothing while signed out.
    pub async fn on_app_focused(self: &Arc<Self>) {
        let Ok(projection) = self.session.restore_or_get_session().await else {
            return;
        };
        if let Some(snapshot) = projection.session {
            self.on_app_focused_for_session(&snapshot.session_id);
        }
    }

    pub fn on_app_focused_for_session(self: &Arc<Self>, expected_session_id: &str) {
        let Ok(account) = self.with_account(expected_session_id, |_, account| Ok(account.clone()))
        else {
            return;
        };
        let Some(store) = self.store.as_ref() else {
            return;
        };
        let Ok(status) = store.status(&account) else {
            return;
        };
        let Some(active) = status.active else {
            return;
        };
        if active.sync_time.is_none() {
            return;
        }
        self.trigger_l3_for_account(&account);
    }

    /// FB-20 / W1219-PR-16: runs the scrape-staging row purge once per account
    /// in the background (never on the startup read path). The done flag is
    /// only set after every purge succeeds inside the task, so a transient
    /// store error is retried on the next trigger.
    // reuse-ignore: one-shot staging-row purge scheduling and retry; on_sign_in starts/resumes index builds, distinct responsibility
    pub(crate) fn maybe_spawn_staging_purge(self: &Arc<Self>, account: &AccountScope) {
        let Ok(store) = self.store_ref().cloned() else {
            return;
        };
        {
            let mut state = crate::shared::sync::lock(&self.state);
            if state.staging_purge_done.contains(account)
                || !state.staging_purge_inflight.insert(account.clone())
            {
                return;
            }
        }
        let account = account.clone();
        let service = Arc::clone(self);
        self.tasks.spawn(
            "search.staging-purge",
            crate::shared::tasks::TaskScope::Global,
            async move {
                struct InflightGuard {
                    state: Arc<Mutex<crate::search::service::ServiceState>>,
                    account: AccountScope,
                }
                impl Drop for InflightGuard {
                    fn drop(&mut self) {
                        crate::shared::sync::lock(&self.state)
                            .staging_purge_inflight
                            .remove(&self.account);
                    }
                }
                let _inflight = InflightGuard {
                    state: Arc::clone(&service.state),
                    account: account.clone(),
                };
                let status_store = Arc::clone(&store);
                let status_account = account.clone();
                let Ok(Ok(status)) =
                    crate::tasks::spawn_blocking(move || status_store.status(&status_account))
                        .await
                else {
                    return;
                };
                let mut generations: Vec<i64> = Vec::new();
                if let Some(active) = status.active.as_ref() {
                    generations.push(active.generation);
                }
                if let Some(latest) = status.latest.as_ref()
                    && latest.state == crate::search::ports::GenerationState::Building
                    && !generations.contains(&latest.generation)
                {
                    generations.push(latest.generation);
                }
                for generation in generations {
                    let store = Arc::clone(&store);
                    let account = account.clone();
                    let Ok(Ok(_)) = crate::tasks::spawn_blocking(move || {
                        store.purge_internal_staging(&account, generation)
                    })
                    .await
                    else {
                        return;
                    };
                }
                crate::shared::sync::lock(&service.state)
                    .staging_purge_done
                    .insert(account);
            },
        );
    }

    /// Forced scene sync uses the official ten-minute look-back and never
    /// advances the persisted watermark.
    pub fn force_l3_for_account(self: &Arc<Self>, account: &AccountScope) {
        let account = account.clone();
        let service = Arc::clone(self);
        self.tasks.spawn(
            "search.l3.force",
            crate::shared::tasks::TaskScope::Global,
            async move {
                let _ = service.force_l3_once(&account).await;
            },
        );
    }

    pub async fn force_l3_for_session(
        self: &Arc<Self>,
        expected_session_id: &str,
    ) -> Result<(), DomainError> {
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        let (done, answer) = tokio::sync::oneshot::channel();
        let service = Arc::clone(self);
        self.tasks.spawn(
            "search.l3.force",
            crate::shared::tasks::TaskScope::Global,
            async move {
                let _ = done.send(service.force_l3_once(&account).await);
            },
        );
        match answer.await {
            Ok(result) => result,
            Err(_) => Ok(()),
        }
    }

    async fn force_l3_once(self: &Arc<Self>, account: &AccountScope) -> Result<(), DomainError> {
        let (Some(source), Some(store)) = (self.source.clone(), self.store.clone()) else {
            return Ok(());
        };
        let Some((session_id, epoch)) = self.current_session_for(account).await else {
            return Ok(());
        };
        let look_back = format_rfc3339_utc_ms(self.clock.now_ms().saturating_sub(10 * 60 * 1_000));
        let result = self
            .l3_sync_once(
                &source,
                &store,
                (&session_id, epoch, account),
                &look_back,
                false,
            )
            .await;
        if let Err(error) = result {
            // LC-7: op and code, no names or ids.
            self.diag_line(format!(
                "op=search.l3.force code={}",
                crate::transfers::stable_code(error)
            ));
        }
        result
    }

    /// Marks the account pending-dirty after a write operation and triggers L3
    /// incremental sync (subject to the 1 s throttle).
    pub fn mark_dirty_and_trigger_l3(self: &Arc<Self>, account: &AccountScope) {
        {
            let _gate = crate::shared::sync::lock(&self.mutation_gate);
            self.invalidate_mutation(account);
        }
        {
            let mut state = crate::shared::sync::lock(&self.state);
            let entry = state.l3.entry(account.clone()).or_default();
            entry.dirty = true;
        }
        self.trigger_l3_for_account(account);
    }

    /// Triggers L3 incremental sync for `account` if an active generation with
    /// a `sync_time` watermark exists, respecting the 1 s throttle and single
    /// in-flight + at-most-one trailing run per account (M7A-IR-13).
    pub fn trigger_l3_for_account(self: &Arc<Self>, account: &AccountScope) {
        let Some(source) = self.source.as_ref().cloned() else {
            return;
        };
        let Some(store) = self.store.as_ref().cloned() else {
            return;
        };
        let Ok(status) = store.status(account) else {
            return;
        };
        let Some(active) = status.active else {
            return;
        };
        if active.sync_time.is_none() {
            return;
        }

        let now = self.monotonic_ms();
        let mut trailing_delay_ms: Option<u32> = None;
        {
            let mut state = crate::shared::sync::lock(&self.state);
            let l3 = state.l3.entry(account.clone()).or_default();
            if l3.in_flight {
                l3.dirty = true;
                return;
            }
            if let Some(last) = l3.last_attempt_ms {
                let elapsed = now.saturating_sub(last);
                if elapsed < L3_THROTTLE_MS {
                    l3.dirty = true;
                    if l3.trailing_scheduled {
                        return;
                    }
                    l3.trailing_scheduled = true;
                    trailing_delay_ms = Some((L3_THROTTLE_MS - elapsed) as u32);
                }
            }
            if trailing_delay_ms.is_none() {
                l3.dirty = false;
                l3.in_flight = true;
                l3.last_attempt_ms = Some(now);
            }
        }

        if let Some(delay_ms) = trailing_delay_ms {
            self.spawn_trailing_l3(source, store, account.clone(), delay_ms);
        } else {
            self.spawn_immediate_l3(source, store, account.clone());
        }
    }

    fn spawn_immediate_l3(
        self: &Arc<Self>,
        source: Arc<dyn SearchIndexSource>,
        store: Arc<dyn SearchIndexStore>,
        account: AccountScope,
    ) {
        let service = Arc::clone(self);
        let mut guard = L3FlagsGuard::new(Arc::clone(&service.state), &account);
        guard.set_in_flight(true);
        self.tasks.spawn(
            "search.l3.immediate",
            crate::shared::tasks::TaskScope::Global,
            async move {
                let guard = guard;
                let mut should_follow_up = false;
                if let Some((session_id, epoch)) = service.current_session_for(&account).await
                    && let Some(sync_time) = store
                        .status(&account)
                        .ok()
                        .and_then(|record| record.active)
                        .and_then(|active| active.sync_time)
                {
                    should_follow_up = service
                        .run_l3_with_retries(
                            &source,
                            &store,
                            &session_id,
                            epoch,
                            &account,
                            &sync_time,
                        )
                        .await;
                }
                service.finish_l3_run(source, store, account, should_follow_up);
                guard.disarm();
            },
        );
    }

    fn spawn_trailing_l3(
        self: &Arc<Self>,
        source: Arc<dyn SearchIndexSource>,
        store: Arc<dyn SearchIndexStore>,
        account: AccountScope,
        delay_ms: u32,
    ) {
        let service = Arc::clone(self);
        let mut guard = L3FlagsGuard::new(Arc::clone(&service.state), &account);
        guard.set_trailing_scheduled(true);
        self.tasks.spawn(
            "search.l3.trailing",
            crate::shared::tasks::TaskScope::Global,
            async move {
                let mut guard = guard;
                if delay_ms > 0 {
                    service.clock.sleep(delay_ms).await;
                }
                let Some((session_id, epoch)) = service.current_session_for(&account).await else {
                    let mut state = crate::shared::sync::lock(&service.state);
                    if let Some(l3) = state.l3.get_mut(&account) {
                        l3.trailing_scheduled = false;
                    }
                    guard.set_trailing_scheduled(false);
                    return;
                };
                {
                    let mut state = crate::shared::sync::lock(&service.state);
                    let l3 = state.l3.entry(account.clone()).or_default();
                    l3.trailing_scheduled = false;
                    guard.set_trailing_scheduled(false);
                    if l3.in_flight {
                        l3.dirty = true;
                        return;
                    }
                    l3.dirty = false;
                    l3.in_flight = true;
                    guard.set_in_flight(true);
                    l3.last_attempt_ms = Some(service.monotonic_ms());
                }
                let mut should_follow_up = false;
                if let Some(sync_time) = store
                    .status(&account)
                    .ok()
                    .and_then(|record| record.active)
                    .and_then(|active| active.sync_time)
                {
                    should_follow_up = service
                        .run_l3_with_retries(
                            &source,
                            &store,
                            &session_id,
                            epoch,
                            &account,
                            &sync_time,
                        )
                        .await;
                }
                service.finish_l3_run(source, store, account, should_follow_up);
                guard.disarm();
            },
        );
    }

    fn finish_l3_run(
        self: &Arc<Self>,
        source: Arc<dyn SearchIndexSource>,
        store: Arc<dyn SearchIndexStore>,
        account: AccountScope,
        succeeded: bool,
    ) {
        let trailing_delay_ms = {
            let mut state = crate::shared::sync::lock(&self.state);
            let Some(l3) = state.l3.get_mut(&account) else {
                return;
            };
            l3.in_flight = false;
            if succeeded && l3.dirty && !l3.trailing_scheduled {
                l3.trailing_scheduled = true;
                let elapsed = l3.last_attempt_ms.map_or(L3_THROTTLE_MS, |last| {
                    self.monotonic_ms().saturating_sub(last)
                });
                Some(L3_THROTTLE_MS.saturating_sub(elapsed).max(0) as u32)
            } else {
                None
            }
        };
        if let Some(delay_ms) = trailing_delay_ms {
            self.spawn_trailing_l3(source, store, account, delay_ms);
        }
    }

    pub(super) async fn current_session_for(
        &self,
        account: &AccountScope,
    ) -> Option<(String, u64)> {
        let event = {
            let mut sub = self.session.observe_commits();
            sub.recv().await?
        };
        let snapshot = event.projection.session?;
        if &snapshot.account_scope != account {
            return None;
        }
        self.session
            .with_committed_account(&snapshot.session_id, None, |epoch, live| {
                (live == account)
                    .then_some((snapshot.session_id.clone(), epoch))
                    .ok_or(DomainError::SessionChanged)
            })
            .ok()
    }

    pub(super) fn is_session_live(
        &self,
        session_id: &str,
        epoch: u64,
        account: &AccountScope,
    ) -> bool {
        self.session
            .with_committed_account(session_id, Some(epoch), |_, live| {
                (live == account)
                    .then_some(())
                    .ok_or(DomainError::SessionChanged)
            })
            .is_ok()
    }

    async fn run_l3_with_retries(
        self: &Arc<Self>,
        source: &Arc<dyn SearchIndexSource>,
        store: &Arc<dyn SearchIndexStore>,
        session_id: &str,
        epoch: u64,
        account: &AccountScope,
        initial_sync_time: &str,
    ) -> bool {
        struct ClockSleeper<'a>(&'a dyn crate::search::SearchClock);

        impl crate::shared::retry::Sleeper for ClockSleeper<'_> {
            fn sleep<'a>(
                &'a self,
                delay_ms: u64,
            ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
                self.0.sleep(delay_ms as u32)
            }
        }

        let retry_policy = mypikpak_domain::retry::RetryPolicy {
            max_attempts: u32::from(L3_MAX_RETRIES) + 1,
            initial_delay_ms: u64::from(L3_RETRY_DELAY_MS),
            max_delay_ms: u64::from(L3_RETRY_DELAY_MS),
            multiplier_x10: 10,
            jitter: false,
            honor_retry_after: false,
        };
        struct L3RetryState<'a> {
            service: &'a Arc<SearchService>,
            source: &'a Arc<dyn SearchIndexSource>,
            store: &'a Arc<dyn SearchIndexStore>,
            session_id: &'a str,
            epoch: u64,
            account: &'a AccountScope,
            initial_sync_time: &'a str,
            first: bool,
        }

        let sleeper = ClockSleeper(self.clock.as_ref());
        let mut retry_state = L3RetryState {
            service: self,
            source,
            store,
            session_id,
            epoch,
            account,
            initial_sync_time,
            first: true,
        };
        let result: Result<(), DomainError> = crate::shared::retry::run_retry(
            &retry_policy,
            false,
            &sleeper,
            &mut retry_state,
            |state: &mut L3RetryState<'_>| {
                Box::pin(async move {
                    let service = state.service;
                    let source = state.source;
                    let store = state.store;
                    let session_id = state.session_id;
                    let epoch = state.epoch;
                    let account = state.account;
                    if !state.first {
                        if !service.is_session_live(session_id, epoch, account) {
                            return Err(DomainError::SessionChanged);
                        }
                        let mut l3_state = crate::shared::sync::lock(&service.state);
                        if let Some(l3) = l3_state.l3.get_mut(account) {
                            l3.last_attempt_ms = Some(service.monotonic_ms());
                        }
                    }
                    state.first = false;
                    if !service.is_session_live(session_id, epoch, account) {
                        return Err(DomainError::SessionChanged);
                    }
                    let current_sync_time = store
                        .status(account)
                        .ok()
                        .and_then(|record| record.active)
                        .and_then(|active| active.sync_time)
                        .unwrap_or_else(|| state.initial_sync_time.to_owned());
                    service
                        .l3_sync_once(
                            source,
                            store,
                            (session_id, epoch, account),
                            &current_sync_time,
                            true,
                        )
                        .await
                })
            },
            |error| match error {
                DomainError::UnsupportedCapability
                | DomainError::AuthDenied
                | DomainError::AuthExpired
                | DomainError::SessionChanged
                | DomainError::PermissionDenied => mypikpak_domain::http::HttpClass::InvalidInput,
                _ => mypikpak_domain::http::HttpClass::Retryable {
                    retry_after_ms: None,
                },
            },
        )
        .await;
        result.is_ok()
    }

    /// SC-A3: runs one L3 chunk apply off the tokio worker threads. The
    /// mutation gate is still taken per chunk inside the blocking task.
    async fn apply_changes_chunk_offloaded(
        self: &Arc<Self>,
        account: &AccountScope,
        patches: Vec<IndexPatch>,
        new_sync_time: Option<&str>,
    ) -> Result<(PatchOutcome, Option<DriveChange>), DomainError> {
        let service = Arc::clone(self);
        let account = account.clone();
        let new_sync_time = new_sync_time.map(str::to_owned);
        crate::tasks::spawn_blocking(move || {
            service.apply_changes_chunk_gated(
                &account,
                patches,
                new_sync_time.as_deref(),
                ApplySideEffects::Deferred,
            )
        })
        .await
        .map_err(|_| DomainError::StorageFailed)?
    }

    async fn l3_sync_once(
        self: &Arc<Self>,
        source: &Arc<dyn SearchIndexSource>,
        _store: &Arc<dyn SearchIndexStore>,
        session: (&str, u64, &AccountScope),
        sync_time: &str,
        advance_watermark: bool,
    ) -> Result<(), DomainError> {
        let (session_id, epoch, account) = session;
        let started_ms = self.monotonic_ms();
        let mut page_token: Option<String> = None;
        let mut seen: HashSet<Option<String>> = HashSet::new();
        let mut events: usize = 0;
        let mut patches_total: usize = 0;
        let mut pages: usize = 0;
        let mut applied_any = false;
        // D9c (S9): watermark = MAX over pages by parsed instant, keeping the
        // original string of the greatest. A page without a parseable
        // sync_time never lowers or clears it. Replaces M7A-IR-14's first-page
        // rule (superseded per the official last-page-per-page write).
        let mut watermark: Option<(i64, String)> = None;
        // PR-3: coalesce invalidate_mutation / publish_drive_change to at most
        // once per L3_SIDE_EFFECT_COALESCE_MS within one run, always once after
        // the last page. The watermark still advances per page.
        let mut last_fire_ms = started_ms;
        let mut pending: Option<DriveChange> = None;
        let mut pending_dirty = false;
        let mut pending_applied = false;

        let outcome: Result<(), DomainError> = async {
            loop {
                if !self.is_session_live(session_id, epoch, account) {
                    return Err(DomainError::SessionChanged);
                }
                if !seen.insert(page_token.clone()) {
                    return Err(DomainError::DriveInvalidResponse);
                }
                let page = source
                    .list_changes_since(account, sync_time, page_token.as_deref())
                    .await?;
                // The session may change while the page was in flight: never
                // apply a page after it did (the old single apply re-checked
                // here too).
                if !self.is_session_live(session_id, epoch, account) {
                    return Err(DomainError::SessionChanged);
                }
                pages += 1;
                track_max_sync_time(&mut watermark, page.sync_time.as_deref());
                events += page.items.len();

                let mut page_patches: Vec<IndexPatch> = Vec::with_capacity(page.items.len());
                for item in page.items {
                    if item.trashed {
                        page_patches.push(IndexPatch::Delete(item.entry.id.0));
                    } else {
                        page_patches.push(IndexPatch::Upsert(IndexedEntry {
                            width: item.entry.width,
                            height: item.entry.height,
                            entry_id: item.entry.id.0,
                            parent_id: item.parent_id.map(|id| id.0),
                            display_name: item.entry.name.clone(),
                            folded_name: fold_name(&item.entry.name),
                            entry_kind: item.entry.kind,
                            category: item.entry.category,
                            size_bytes: item.entry.size_bytes,
                            content_hash: item.entry.content_hash.clone(),
                            modified_at_ms: parse_rfc3339_utc_ms(item.entry.modified_at.as_deref()),
                            created_at_ms: parse_rfc3339_utc_ms(item.created_at.as_deref()),
                            starred: item.entry.starred,
                            shared: Some(item.shared),
                            uploaded: Some(item.uploaded),
                        }));
                    }
                }
                patches_total += page_patches.len();

                // D9b: apply this page as it lands, chunked at <= L3_APPLY_CHUNK
                // patches per call (PR-9), passing the running-max watermark only
                // on the page's last chunk so a partial-page failure keeps the
                // watermark at the max of the fully applied pages.
                let page_watermark = advance_watermark
                    .then(|| watermark.as_ref().map(|(_, s)| s.as_str()))
                    .flatten();
                if page_patches.is_empty() {
                    // A contentless page still commits the running watermark
                    // (matching the old single-apply behaviour) without marking
                    // the run dirty.
                    let (result, _change) = self
                        .apply_changes_chunk_offloaded(account, Vec::new(), page_watermark)
                        .await?;
                    applied_any |= result.applied;
                } else {
                    let mut chunks = page_patches.chunks(L3_APPLY_CHUNK).peekable();
                    while let Some(chunk) = chunks.next() {
                        let is_last = chunks.peek().is_none();
                        let (result, change) = self
                            .apply_changes_chunk_offloaded(
                                account,
                                chunk.to_vec(),
                                if is_last { page_watermark } else { None },
                            )
                            .await?;
                        applied_any |= result.applied;
                        pending_applied |= result.applied;
                        pending_dirty = true;
                        if let Some(change) = change {
                            pending = Some(match pending.take() {
                                Some(prev) => merge_drive_changes(prev, change),
                                None => change,
                            });
                        }
                    }
                }

                // PR-3: once the 2s window elapses, fire the coalesced effects.
                let now_ms = self.monotonic_ms();
                if now_ms.saturating_sub(last_fire_ms) >= L3_SIDE_EFFECT_COALESCE_MS {
                    self.flush_l3_side_effects(
                        account,
                        pending_dirty,
                        pending_applied,
                        pending.take(),
                    );
                    pending_dirty = false;
                    pending_applied = false;
                    last_fire_ms = now_ms;
                }

                let Some(next) = page.next_token else {
                    break;
                };
                if seen.contains(&Some(next.clone())) {
                    return Err(DomainError::DriveInvalidResponse);
                }
                page_token = Some(next);
            }
            Ok(())
        }
        .await;

        // Always flush once for the effects collected since the last fire
        // (PR-3), even when the run ended early on an error after page k.
        self.flush_l3_side_effects(account, pending_dirty, pending_applied, pending.take());

        outcome?;

        // BRW-B19b: one debug line per L3 run, no names/ids.
        self.diag_line(format!(
            "l3 events={events} patches={patches_total} applied={applied_any} pages={pages} elapsed_ms={}",
            self.monotonic_ms().saturating_sub(started_ms),
        ));
        Ok(())
    }
}

fn affected_parents(patches: &[IndexPatch]) -> Vec<String> {
    let mut parents = Vec::new();
    for patch in patches {
        match patch {
            IndexPatch::Upsert(entry) => parents.extend(entry.parent_id.iter().cloned()),
            IndexPatch::Move {
                entry_id,
                parent_id,
                ..
            } => {
                parents.push(entry_id.clone());
                parents.extend(parent_id.iter().cloned());
            }
            IndexPatch::ReconcileParent { parent_id, .. } => {
                parents.extend(parent_id.iter().cloned())
            }
            IndexPatch::Delete(entry_id) => parents.push(entry_id.clone()),
            _ => {}
        }
    }
    parents.sort();
    parents.dedup();
    parents
}

fn affected_parents_before_patches(
    store: Option<&dyn SearchIndexStore>,
    account: &str,
    patches: &[IndexPatch],
) -> Vec<String> {
    let mut parents = affected_parents(patches);
    let Some(store) = store else { return parents };
    for entry_id in patches.iter().filter_map(|patch| match patch {
        IndexPatch::Upsert(entry) => Some(entry.entry_id.as_str()),
        IndexPatch::Move { entry_id, .. } | IndexPatch::Delete(entry_id) => Some(entry_id.as_str()),
        _ => None,
    }) {
        if let Ok(Some(entry)) = store.entry(account, entry_id)
            && let Some(parent_id) = entry.parent_id
        {
            parents.push(parent_id);
        }
    }
    parents.sort();
    parents.dedup();
    parents
}

pub(in crate::search) fn apply_l2_patches(
    l2: &mut std::collections::HashMap<String, IndexedEntry>,
    patches: &[IndexPatch],
) {
    for patch in patches {
        match patch {
            IndexPatch::Upsert(entry) => {
                if l2.contains_key(&entry.entry_id) || l2.len() < L2_MAX_ENTRIES_PER_ACCOUNT {
                    l2.insert(entry.entry_id.clone(), entry.clone());
                }
            }
            IndexPatch::Delete(entry_id) => {
                l2.remove(entry_id);
            }
            IndexPatch::Rename {
                entry_id,
                display_name,
                folded_name,
                modified_at_ms,
            } => {
                if let Some(entry) = l2.get_mut(entry_id) {
                    entry.display_name = display_name.clone();
                    entry.folded_name = folded_name.clone();
                    if let Some(ts) = modified_at_ms {
                        entry.modified_at_ms = Some(*ts);
                    }
                }
            }
            IndexPatch::SetStarred { entry_id, starred } => {
                if let Some(entry) = l2.get_mut(entry_id) {
                    entry.starred = *starred;
                }
            }
            IndexPatch::SetCreatedAt {
                entry_id,
                created_at_ms,
            } => {
                if let Some(entry) = l2.get_mut(entry_id) {
                    entry.created_at_ms = Some(*created_at_ms);
                }
            }
            IndexPatch::Move {
                entry_id,
                parent_id,
                display_name,
                folded_name,
            } => {
                if let Some(entry) = l2.get_mut(entry_id) {
                    entry.parent_id = parent_id.clone();
                    if let Some(name) = display_name {
                        entry.display_name = name.clone();
                    }
                    if let Some(folded) = folded_name {
                        entry.folded_name = folded.clone();
                    }
                }
            }
            IndexPatch::ReconcileParent { parent_id, entries } => {
                let keep: HashSet<&str> = entries.iter().map(|e| e.entry_id.as_str()).collect();
                l2.retain(|_, existing| {
                    existing.parent_id != *parent_id || keep.contains(existing.entry_id.as_str())
                });
                for entry in entries {
                    if l2.contains_key(&entry.entry_id) || l2.len() < L2_MAX_ENTRIES_PER_ACCOUNT {
                        l2.insert(entry.entry_id.clone(), entry.clone());
                    }
                }
            }
        }
    }
    if l2.len() > L2_MAX_ENTRIES_PER_ACCOUNT {
        let excess = l2.len() - L2_MAX_ENTRIES_PER_ACCOUNT;
        let evict: Vec<String> = l2.keys().take(excess).cloned().collect();
        for entry_id in evict {
            l2.remove(&entry_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::tasks::test_support::cancel_pending_task;

    #[tokio::test]
    async fn trailing_flag_reset_on_cancel() {
        let state = Arc::new(Mutex::new(crate::search::service::ServiceState::default()));
        let account = "acc-trailing".to_owned();
        {
            let mut locked = crate::shared::sync::lock(&state);
            locked.l3.insert(
                account.clone(),
                L3AccountState {
                    trailing_scheduled: true,
                    ..Default::default()
                },
            );
        }
        let mut guard = L3FlagsGuard::new(Arc::clone(&state), &account);
        guard.set_trailing_scheduled(true);
        cancel_pending_task("l3-trailing", guard).await;
        {
            let locked = crate::shared::sync::lock(&state);
            let l3 = locked.l3.get(&account).expect("l3 state");
            assert!(
                !l3.trailing_scheduled,
                "cancelled trailing task resets trailing_scheduled"
            );
            assert!(!l3.in_flight);
        }

        {
            let mut locked = crate::shared::sync::lock(&state);
            let l3 = locked.l3.get_mut(&account).expect("l3 state");
            l3.in_flight = true;
        }
        let mut guard = L3FlagsGuard::new(Arc::clone(&state), &account);
        guard.set_in_flight(true);
        cancel_pending_task("l3-immediate", guard).await;
        let locked = crate::shared::sync::lock(&state);
        let l3 = locked.l3.get(&account).expect("l3 state");
        assert!(!l3.in_flight, "cancelled in-flight task resets in_flight");
    }
}
