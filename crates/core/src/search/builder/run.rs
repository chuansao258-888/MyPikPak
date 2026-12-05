use std::sync::atomic::Ordering::Relaxed;

use crate::search::{SearchService, builder::BuildRun, query::error_code};
use mypikpak_domain::{error::DomainError, time::format_rfc3339_utc_ms};

impl SearchService {
    pub(super) async fn run_build(&self, build: BuildRun) -> bool {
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
