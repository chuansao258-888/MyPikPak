use std::{sync::Arc, time::Duration};

use mypikpak_domain::error::DomainError;

use super::{SearchService, service::ServiceState};

use crate::limits::MAX_BACKGROUND_ATTEMPTS;

/// PERF-R5b's per-account cache state. `last_value` intentionally survives an
/// invalidation: this is an estimate shown in settings, not an index authority.
#[derive(Default)]
pub(super) struct CacheBytesEntry {
    pub(super) version: u64,
    pub(super) value: Option<u64>,
    pub(super) last_value: Option<u64>,
    pub(super) scheduled: bool,
}

impl SearchService {
    pub(super) fn remember_cache_bytes_service(self: &Arc<Self>) {
        *crate::shared::sync::lock(&self.cache_bytes_service) = Arc::downgrade(self);
    }

    /// Overrides the two-second debounce for deterministic tests.
    pub fn set_cache_bytes_debounce_for_test(&self, debounce: Duration) {
        self.cache_bytes_debounce_ms.store(
            debounce.as_millis().min(u128::from(u64::MAX)) as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
        // A sign-in/build-start prefetch may already be sleeping on the old
        // delay; let it re-evaluate with the new one instead of racing the test.
        self.cache_bytes_wake.notify_waiters();
    }

    pub(super) fn invalidate_cache_bytes(&self, account: &str) {
        {
            let mut state = crate::shared::sync::lock(&self.state);
            Self::invalidate_cache_bytes_locked(&mut state, account);
        }
        self.schedule_cache_bytes(account);
    }

    pub(super) fn invalidate_cache_bytes_locked(state: &mut ServiceState, account: &str) {
        let entry = state.cache_bytes.entry(account.to_owned()).or_default();
        entry.version = entry.version.wrapping_add(1);
        entry.last_value = entry.value.take().or(entry.last_value);
    }

    pub(super) fn schedule_cache_bytes(&self, account: &str) {
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let weak = crate::shared::sync::lock(&self.cache_bytes_service).clone();
        if weak.upgrade().is_none() {
            return;
        }
        let should_spawn = {
            let mut state = crate::shared::sync::lock(&self.state);
            let entry = state.cache_bytes.entry(account.to_owned()).or_default();
            if entry.scheduled {
                false
            } else {
                entry.scheduled = true;
                true
            }
        };
        if !should_spawn {
            return;
        }
        let account = account.to_owned();
        let spec = crate::shared::tasks::PollSpec::new(0).with_next_delay(|_| Some(0));
        self.tasks.spawn_poller(
            "search.cache-bytes",
            crate::shared::tasks::TaskScope::named(format!("cache-bytes:{account}")),
            spec,
            move |poll_state| {
                let weak = weak.clone();
                let account = account.clone();
                async move {
                    let Some(service) = weak.upgrade() else {
                        return crate::shared::tasks::PollTick::Stop;
                    };
                    if !service.cache_bytes_is_scheduled(&account) {
                        return crate::shared::tasks::PollTick::Stop;
                    }
                    let version = service.cache_bytes_version(&account);
                    tokio::select! {
                        _ = crate::shared::retry::sleep_for(Duration::from_millis(
                            service
                                .cache_bytes_debounce_ms
                                .load(std::sync::atomic::Ordering::Relaxed),
                        )) => {}
                        _ = service.cache_bytes_wake.notified() => {}
                    }
                    if !service.cache_bytes_is_scheduled(&account) {
                        return crate::shared::tasks::PollTick::Stop;
                    }
                    if service.cache_bytes_version(&account) == version {
                        let Ok(store) = service.store_ref().cloned() else {
                            service.finish_cache_bytes_schedule(&account);
                            return crate::shared::tasks::PollTick::Stop;
                        };
                        let scan_account = account.clone();
                        let Ok(Ok(bytes)) =
                            crate::tasks::spawn_blocking(move || store.cache_bytes(&scan_account))
                                .await
                        else {
                            service.finish_cache_bytes_schedule(&account);
                            return crate::shared::tasks::PollTick::Stop;
                        };
                        let mut state = crate::shared::sync::lock(&service.state);
                        let entry = state.cache_bytes.entry(account.clone()).or_default();
                        if entry.version == version {
                            entry.value = Some(bytes);
                            entry.last_value = Some(bytes);
                            entry.scheduled = false;
                            return crate::shared::tasks::PollTick::Stop;
                        }
                    }
                    if poll_state.tick.saturating_add(1) >= u32::from(MAX_BACKGROUND_ATTEMPTS) {
                        service.finish_cache_bytes_schedule(&account);
                        service.schedule_cache_bytes(&account);
                        return crate::shared::tasks::PollTick::Stop;
                    }
                    crate::shared::tasks::PollTick::Idle
                }
            },
        );
    }

    fn cache_bytes_version(&self, account: &str) -> u64 {
        crate::shared::sync::lock(&self.state)
            .cache_bytes
            .get(account)
            .map_or(0, |entry| entry.version)
    }

    fn cache_bytes_is_scheduled(&self, account: &str) -> bool {
        crate::shared::sync::lock(&self.state)
            .cache_bytes
            .get(account)
            .is_some_and(|entry| entry.scheduled)
    }

    fn finish_cache_bytes_schedule(&self, account: &str) {
        if let Some(entry) = crate::shared::sync::lock(&self.state)
            .cache_bytes
            .get_mut(account)
        {
            entry.scheduled = false;
        }
    }

    pub fn cache_bytes(&self, expected_session_id: &str) -> Result<Option<u64>, DomainError> {
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        {
            let state = crate::shared::sync::lock(&self.state);
            if let Some(entry) = state.cache_bytes.get(&account)
                && let Some(value) = entry.value.or(entry.last_value)
            {
                return Ok(Some(value));
            }
        }
        self.schedule_cache_bytes(&account);
        Ok(None)
    }

    pub(super) fn store_exact_cache_bytes(&self, account: &str, bytes: u64) {
        let mut state = crate::shared::sync::lock(&self.state);
        let entry = state.cache_bytes.entry(account.to_owned()).or_default();
        entry.value = Some(bytes);
        entry.last_value = Some(bytes);
        entry.scheduled = false;
    }
}
