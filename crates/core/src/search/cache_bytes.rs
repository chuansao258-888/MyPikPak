use std::{sync::Arc, time::Duration};

use mypikpak_domain::{error::DomainError, session::AccountScope};

use super::{SearchService, service::ServiceState};

const MAX_BACKGROUND_ATTEMPTS: u8 = 2;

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
        *self.cache_bytes_service.lock().unwrap() = Arc::downgrade(self);
    }

    /// Overrides the two-second debounce for deterministic tests.
    pub fn set_cache_bytes_debounce_for_test(&self, debounce: Duration) {
        self.cache_bytes_debounce_ms.store(
            debounce.as_millis().min(u128::from(u64::MAX)) as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
    }

    pub(super) fn invalidate_cache_bytes(&self, account: &str) {
        {
            let mut state = self.state.lock().unwrap();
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
        let weak = self.cache_bytes_service.lock().unwrap().clone();
        if weak.upgrade().is_none() {
            return;
        }
        let should_spawn = {
            let mut state = self.state.lock().unwrap();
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
        tokio::spawn(async move {
            if let Some(service) = weak.upgrade() {
                service.recompute_cache_bytes(account).await;
            }
        });
    }

    async fn recompute_cache_bytes(&self, account: AccountScope) {
        for _ in 0..MAX_BACKGROUND_ATTEMPTS {
            if !self.cache_bytes_is_scheduled(&account) {
                return;
            }
            let version = self.cache_bytes_version(&account);
            tokio::time::sleep(Duration::from_millis(
                self.cache_bytes_debounce_ms
                    .load(std::sync::atomic::Ordering::Relaxed),
            ))
            .await;
            if !self.cache_bytes_is_scheduled(&account) {
                return;
            }
            if self.cache_bytes_version(&account) != version {
                continue;
            }
            let Ok(store) = self.store_ref().cloned() else {
                self.finish_cache_bytes_schedule(&account);
                return;
            };
            let scan_account = account.clone();
            let Ok(Ok(bytes)) =
                tokio::task::spawn_blocking(move || store.cache_bytes(&scan_account)).await
            else {
                self.finish_cache_bytes_schedule(&account);
                return;
            };
            let mut state = self.state.lock().unwrap();
            let entry = state.cache_bytes.entry(account.clone()).or_default();
            if entry.version == version {
                entry.value = Some(bytes);
                entry.last_value = Some(bytes);
                entry.scheduled = false;
                return;
            }
        }
        self.finish_cache_bytes_schedule(&account);
        self.schedule_cache_bytes(&account);
    }

    fn cache_bytes_version(&self, account: &str) -> u64 {
        self.state
            .lock()
            .unwrap()
            .cache_bytes
            .get(account)
            .map_or(0, |entry| entry.version)
    }

    fn cache_bytes_is_scheduled(&self, account: &str) -> bool {
        self.state
            .lock()
            .unwrap()
            .cache_bytes
            .get(account)
            .is_some_and(|entry| entry.scheduled)
    }

    fn finish_cache_bytes_schedule(&self, account: &str) {
        if let Some(entry) = self.state.lock().unwrap().cache_bytes.get_mut(account) {
            entry.scheduled = false;
        }
    }

    pub fn cache_bytes(&self, expected_session_id: &str) -> Result<u64, DomainError> {
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        let version = {
            let state = self.state.lock().unwrap();
            if let Some(entry) = state.cache_bytes.get(&account) {
                if let Some(value) = entry.value.or(entry.last_value) {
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
        if entry.version == version {
            entry.value = Some(bytes);
            entry.last_value = Some(bytes);
            entry.scheduled = false;
        }
        Ok(bytes)
    }

    pub(super) fn store_exact_cache_bytes(&self, account: &str, bytes: u64) {
        let mut state = self.state.lock().unwrap();
        let entry = state.cache_bytes.entry(account.to_owned()).or_default();
        entry.value = Some(bytes);
        entry.last_value = Some(bytes);
        entry.scheduled = false;
    }
}
