use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering::Relaxed},
};

use mypikpak_domain::{
    error::DomainError, search::SearchIndexState, session::AccountScope,
    time::format_rfc3339_utc_ms,
};

use super::{
    SearchService,
    ports::{GenerationState, IndexPatch, SearchIndexSource, SearchIndexStore},
    query::error_code,
};

pub(super) struct Building {
    pub(super) account: AccountScope,
    pub(super) generation: i64,
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) patch_log: Arc<Mutex<Vec<IndexPatch>>>,
}

pub(super) struct BuildRun {
    pub(super) source: Arc<dyn SearchIndexSource>,
    pub(super) store: Arc<dyn SearchIndexStore>,
    pub(super) session_id: String,
    pub(super) account: AccountScope,
    pub(super) epoch: u64,
    pub(super) clear_epoch: u64,
    pub(super) generation: i64,
    pub(super) resume_page_token: Option<String>,
    pub(super) initial_scanned: u64,
    pub(super) initial_indexed: u64,
    pub(super) initial_sync_time: Option<String>,
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) patch_log: Arc<Mutex<Vec<IndexPatch>>>,
}

impl SearchService {
    pub fn rebuild(
        self: &Arc<Self>,
        expected_session_id: &str,
    ) -> Result<SearchIndexState, DomainError> {
        self.capability
            .require_enabled(crate::drive::LIST_OPERATION)?;
        if self.source.is_none() || self.store.is_none() {
            return Err(DomainError::UnsupportedCapability);
        }
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        self.state
            .lock()
            .unwrap()
            .suppressed_auto_builds
            .remove(&account);
        self.start_build(expected_session_id)?;
        self.status_snapshot(expected_session_id)
    }

    pub fn cancel_rebuild(
        &self,
        expected_session_id: &str,
    ) -> Result<SearchIndexState, DomainError> {
        // Serialize with a build start so a cancel racing start_build still
        // sees the new `building` entry (the state lock no longer covers I/O).
        let _start = self.build_start.lock().unwrap();
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        // Idempotent: cancel only fences the in-flight generation; the
        // previous active generation keeps serving (M7-D01).
        let pending = self
            .state
            .lock()
            .unwrap()
            .building
            .as_ref()
            .filter(|build| build.account == account)
            .map(|build| (build.generation, build.cancel.clone()));
        if let Some((generation, flag)) = pending {
            flag.store(true, Relaxed);
            // Fail the new generation now; the builder's late batches and
            // activation attempt are fenced by the same flag.
            if self
                .store_ref()?
                .fail_generation(&account, generation, "cancelled", self.now_ms())
                .is_ok()
            {
                self.invalidate_cache_bytes(&account);
            }
        }
        self.status_snapshot(expected_session_id)
    }

    pub(super) fn start_build(
        self: &Arc<Self>,
        expected_session_id: &str,
    ) -> Result<(), DomainError> {
        let source = self
            .source
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?
            .clone();
        let store = Arc::clone(self.store_ref()?);
        let (session_id, account, epoch) =
            self.session
                .with_committed_account(expected_session_id, None, |epoch, account| {
                    Ok((expected_session_id.to_owned(), account.clone(), epoch))
                })?;
        let _start = self.build_start.lock().unwrap();
        let clear_epoch = {
            let state = self.state.lock().unwrap();
            if state.building.is_some() {
                // Single flight: an ongoing build (any account) keeps its status.
                return Ok(());
            }
            state.clear_epochs.get(&account).copied().unwrap_or(0)
        };
        // STU-B03: storage I/O (status/begin_generation) runs without the
        // service state lock, so a page read never waits for a build to start.
        let existing_building = store.status(&account)?.latest.filter(|latest| {
            latest.state == GenerationState::Building
                && (latest.resume_page_token.is_some() || latest.indexed_entries > 0)
        });
        let (
            generation,
            resume_page_token,
            initial_scanned,
            initial_indexed,
            initial_sync_time,
            invalidated,
        ) = if let Some(existing) = existing_building {
            (
                existing.generation,
                existing.resume_page_token,
                existing.scanned_directories,
                existing.indexed_entries,
                existing.sync_time,
                false,
            )
        } else {
            let gen_id = store.begin_generation(&account, self.now_ms())?;
            (gen_id, None, 0, 0, None, true)
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let patch_log = Arc::new(Mutex::new(Vec::new()));
        let mut state = self.state.lock().unwrap();
        // Re-check after the unlocked I/O: a clear moved the account on, or a
        // concurrent start won while this one was reading the store.
        if state.building.is_some()
            || state.clear_epochs.get(&account).copied().unwrap_or(0) != clear_epoch
        {
            drop(state);
            if invalidated {
                let _ = store.fail_generation(&account, generation, "cancelled", self.now_ms());
            }
            return Ok(());
        }
        if invalidated {
            Self::invalidate_cache_bytes_locked(&mut state, &account);
        }
        state.building = Some(Building {
            account: account.clone(),
            generation,
            cancel: cancel.clone(),
            patch_log: patch_log.clone(),
        });
        drop(state);
        if invalidated {
            self.schedule_cache_bytes(&account);
        }
        let build = BuildRun {
            source,
            store: store.clone(),
            session_id,
            account: account.clone(),
            epoch,
            clear_epoch,
            generation,
            resume_page_token,
            initial_scanned,
            initial_indexed,
            initial_sync_time,
            cancel,
            patch_log: patch_log.clone(),
        };
        let service = Arc::clone(self);
        tokio::spawn(async move {
            let activated = service.run_build(build).await;
            let _gate = service.mutation_gate.lock().unwrap();
            let mut state = service.state.lock().unwrap();
            let mut invalidated = false;
            if activated {
                // Replay late patches and clear `building` inside one state-lock
                // section so an older logged patch can never overwrite a newer
                // direct one (M7A-IR-18).
                let late_patches = std::mem::take(&mut *patch_log.lock().unwrap());
                if !late_patches.is_empty() {
                    let outcome = store.apply_active_patches(&account, &late_patches, None);
                    state.mutation_epoch = state.mutation_epoch.wrapping_add(1);
                    state.stats_cache.clear();
                    state
                        .reconcile_cooldowns
                        .retain(|(scope, _), _| scope != &account);
                    if outcome.is_ok_and(|outcome| outcome.applied) {
                        Self::invalidate_cache_bytes_locked(&mut state, &account);
                        invalidated = true;
                    }
                }
                state.l2_entries.remove(&account);
            } else {
                // Failed/cancelled build: discard the log because those patches
                // were already applied to the active generation.
                patch_log.lock().unwrap().clear();
            }
            if state
                .building
                .as_ref()
                .is_some_and(|build| build.generation == generation)
            {
                state.building = None;
            }
            drop(state);
            if invalidated {
                service.schedule_cache_bytes(&account);
            }
        });
        Ok(())
    }

    pub(super) fn is_fenced(&self, build: &BuildRun) -> bool {
        build.cancel.load(Relaxed)
            || self
                .state
                .lock()
                .unwrap()
                .clear_epochs
                .get(&build.account)
                .copied()
                .unwrap_or(0)
                != build.clear_epoch
    }

    async fn run_build(&self, build: BuildRun) -> bool {
        let outcome = self.build_pass(&build).await;
        let now = self.now_ms();
        match outcome {
            Ok((scanned, indexed, coverage, mut sync_time)) => {
                // On a resumed build, catch up via L3 from the persisted
                // initial page-1 `sync_time` before activation so offline/
                // between-page changes are never missed (PERF-F11).
                let mut catchup_patches = Vec::new();
                if build.resume_page_token.is_some()
                    && let Some(initial_sync_time) = sync_time.clone()
                {
                    match self.run_resume_catchup(&build, &initial_sync_time).await {
                        Ok((patches, catchup_sync_time)) => {
                            catchup_patches = patches;
                            if catchup_sync_time.is_some() {
                                sync_time = catchup_sync_time;
                            }
                        }
                        Err(reason) => {
                            if !build.cancel.load(Relaxed)
                                && build
                                    .store
                                    .fail_generation(&build.account, build.generation, reason, now)
                                    .is_ok()
                            {
                                self.invalidate_cache_bytes(&build.account);
                            }
                            return false;
                        }
                    }
                }
                let sync_time = sync_time.or_else(|| Some(format_rfc3339_utc_ms(now)));

                // Activation runs once more behind the session fence so a
                // stale generation can never become visible (LOGIC-03).
                let fenced = self
                    .session
                    .with_committed_account(&build.session_id, Some(build.epoch), |_, live| {
                        (live == &build.account)
                            .then_some(())
                            .ok_or(DomainError::SessionChanged)
                    })
                    .is_ok();
                if !fenced || self.is_fenced(&build) {
                    if build
                        .store
                        .fail_generation(&build.account, build.generation, "cancelled", now)
                        .is_ok()
                    {
                        self.invalidate_cache_bytes(&build.account);
                    }
                    false
                } else {
                    let mut patches = catchup_patches;
                    patches.extend(std::mem::take(&mut *build.patch_log.lock().unwrap()));
                    {
                        let mut state = self.state.lock().unwrap();
                        state.activations_in_flight += 1;
                        state.mutation_epoch = state.mutation_epoch.wrapping_add(1);
                        state.stats_cache.clear();
                        state
                            .reconcile_cooldowns
                            .retain(|(scope, _), _| scope != &build.account);
                    }
                    let activation = build.store.activate_generation_with_sync(
                        &build.account,
                        build.generation,
                        coverage,
                        scanned,
                        indexed,
                        now,
                        sync_time.as_deref(),
                        now,
                        &patches,
                    );
                    {
                        let mut state = self.state.lock().unwrap();
                        state.activations_in_flight -= 1;
                        state.mutation_epoch = state.mutation_epoch.wrapping_add(1);
                        state.stats_cache.clear();
                        state
                            .reconcile_cooldowns
                            .retain(|(scope, _), _| scope != &build.account);
                    }
                    if let Err(error) = activation {
                        if build
                            .store
                            .fail_generation(
                                &build.account,
                                build.generation,
                                error_code(&error),
                                now,
                            )
                            .is_ok()
                        {
                            self.invalidate_cache_bytes(&build.account);
                        }
                        false
                    } else {
                        self.invalidate_cache_bytes(&build.account);
                        true
                    }
                }
            }
            Err(reason) => {
                // An explicit cancel already failed the generation with its
                // own code; never overwrite it with a late error.
                if !build.cancel.load(Relaxed)
                    && build
                        .store
                        .fail_generation(&build.account, build.generation, reason, now)
                        .is_ok()
                {
                    self.invalidate_cache_bytes(&build.account);
                }
                false
            }
        }
    }
}
