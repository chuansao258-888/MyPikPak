use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering::Relaxed},
};

use mypikpak_domain::{error::DomainError, search::SearchIndexState, session::AccountScope};

use crate::search::{
    SearchService,
    ports::{GenerationState, IndexPatch, SearchIndexSource, SearchIndexStore},
};

pub(in crate::search) struct Building {
    pub(in crate::search) account: AccountScope,
    pub(in crate::search) generation: i64,
    pub(in crate::search) cancel: Arc<AtomicBool>,
    pub(in crate::search) patch_log: Arc<Mutex<Vec<IndexPatch>>>,
}

pub(in crate::search) struct BuildRun {
    pub(in crate::search) source: Arc<dyn SearchIndexSource>,
    pub(in crate::search) store: Arc<dyn SearchIndexStore>,
    pub(in crate::search) session_id: String,
    pub(in crate::search) account: AccountScope,
    pub(in crate::search) epoch: u64,
    pub(in crate::search) clear_epoch: u64,
    pub(in crate::search) generation: i64,
    pub(in crate::search) resume_page_token: Option<String>,
    pub(in crate::search) initial_scanned: u64,
    pub(in crate::search) initial_indexed: u64,
    pub(in crate::search) initial_sync_time: Option<String>,
    pub(in crate::search) cancel: Arc<AtomicBool>,
    pub(in crate::search) patch_log: Arc<Mutex<Vec<IndexPatch>>>,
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
        crate::shared::sync::lock(&self.state)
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
        let _start = crate::shared::sync::lock(&self.build_start);
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        // Idempotent: cancel only fences the in-flight generation; the
        // previous active generation keeps serving (M7-D01).
        let pending = crate::shared::sync::lock(&self.state)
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
                .fail_generation(&account, generation, "cancelled", self.clock.now_ms())
                .is_ok()
            {
                self.invalidate_cache_bytes(&account);
            }
        }
        self.status_snapshot(expected_session_id)
    }

    pub(in crate::search) fn start_build(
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
        let _start = crate::shared::sync::lock(&self.build_start);
        let clear_epoch = {
            let state = crate::shared::sync::lock(&self.state);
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
            let gen_id = store.begin_generation(&account, self.clock.now_ms())?;
            (gen_id, None, 0, 0, None, true)
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let patch_log = Arc::new(Mutex::new(Vec::new()));
        let mut state = crate::shared::sync::lock(&self.state);
        // Re-check after the unlocked I/O: a clear moved the account on, or a
        // concurrent start won while this one was reading the store.
        if state.building.is_some()
            || state.clear_epochs.get(&account).copied().unwrap_or(0) != clear_epoch
        {
            drop(state);
            if invalidated {
                let _ =
                    store.fail_generation(&account, generation, "cancelled", self.clock.now_ms());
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
        self.tasks.spawn(
            "search.build",
            crate::shared::tasks::TaskScope::Global,
            async move {
                let activated = service.run_build(build).await;
                let _gate = crate::shared::sync::lock(&service.mutation_gate);
                let mut invalidated = false;
                let late_outcome = if activated {
                    // M7A-IR-18 holds on the mutation gate: every direct-patch
                    // site takes this gate around its own apply, so replaying the
                    // logged patches here can never be overwritten by an older
                    // direct patch. The state lock stays out of the store call so
                    // directory reads never convoy on the writer queue.
                    let late_patches = std::mem::take(&mut *crate::shared::sync::lock(&patch_log));
                    if late_patches.is_empty() {
                        None
                    } else {
                        Some(store.apply_active_patches(&account, &late_patches, None))
                    }
                } else {
                    // Failed/cancelled build: discard the log because those patches
                    // were already applied to the active generation.
                    crate::shared::sync::lock(&patch_log).clear();
                    None
                };
                let mut state = crate::shared::sync::lock(&service.state);
                if let Some(outcome) = late_outcome {
                    state.mutation_epoch = state.mutation_epoch.wrapping_add(1);
                    // BRW-B19d: late build patches are a parent-less mutation; the
                    // write-then-bump order above is kept.
                    state.bump_reconcile_fence(&account);
                    state.stats_cache.clear();
                    state
                        .reconcile_cooldowns
                        .retain(|(scope, _), _| scope != &account);
                    if outcome.is_ok_and(|outcome| outcome.applied) {
                        Self::invalidate_cache_bytes_locked(&mut state, &account);
                        invalidated = true;
                    }
                }
                if activated {
                    state.l2_entries.remove(&account);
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
            },
        );
        Ok(())
    }

    pub(super) fn is_fenced(&self, build: &BuildRun) -> bool {
        build.cancel.load(Relaxed)
            || crate::shared::sync::lock(&self.state)
                .clear_epochs
                .get(&build.account)
                .copied()
                .unwrap_or(0)
                != build.clear_epoch
    }
}
