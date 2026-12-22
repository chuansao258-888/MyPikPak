use std::sync::Arc;

use mypikpak_domain::error::DomainError;

use super::ThumbnailService;

impl ThumbnailService {
    /// In-memory half of a cache clear: drop the LRU rows and retire the
    /// account's in-flight requests and background prepares.
    // reuse-ignore: moved unchanged; clears memory, tokens.rs only drops a registration
    fn clear_account_memory(&self, account_id: &str) {
        crate::shared::sync::lock(&self.mem_cache).clear_account(account_id);
        {
            let mut active = crate::shared::sync::lock(&self.active_tokens);
            let keys: Vec<(String, String)> = active
                .keys()
                .filter(|(acct, _)| acct == account_id)
                .cloned()
                .collect();
            for key in keys {
                if let Some(tokens) = active.remove(&key) {
                    for (_registration, token) in tokens {
                        token.cancel();
                    }
                }
            }
        }
        // THC-B13: forget the account's tickets; their tasks finish on their
        // own, bounded by the fetch-side wait.
        crate::shared::sync::lock(&self.link_prepares).retain(|(acct, _, _), _| acct != account_id);
    }

    /// THC-B12 (TL-PR-10): logout half of the clear — drop the account's
    /// prepare tickets, the provider's harvested links and the persisted
    /// rows. The store delete runs on the foreground writer (user action).
    pub fn clear_links(&self, account_id: &str) {
        crate::shared::sync::lock(&self.link_prepares).retain(|(acct, _, _), _| acct != account_id);
        if let Some(remote) = &self.remote {
            remote.clear_links(&account_id.to_owned());
        }
        if let Some(store) = &self.link_store {
            let _ = store.clear_account(account_id);
        }
    }

    /// THC-B09a: async variant of [`Self::clear_links`] for async callers
    /// (logout, cache clear): the provider and store deletes are SQLite
    /// writes, so they run on a blocking worker.
    pub async fn clear_links_async(&self, account_id: &str) {
        crate::shared::sync::lock(&self.link_prepares).retain(|(acct, _, _), _| acct != account_id);
        let remote = self.remote.clone();
        let store = self.link_store.clone();
        let account = account_id.to_owned();
        let _ = crate::tasks::spawn_blocking(move || {
            if let Some(remote) = remote {
                remote.clear_links(&account);
            }
            if let Some(store) = store {
                let _ = store.clear_account(&account);
            }
        })
        .await;
    }

    pub fn clear_account(&self, account_id: &str) -> Result<u64, DomainError> {
        self.clear_account_memory(account_id);
        self.clear_links(account_id);
        match &self.disk_cache {
            Some(disk) => disk.clear_account(account_id),
            None => Ok(0),
        }
    }

    pub fn clear_account_for_session(&self, expected_session_id: &str) -> Result<u64, DomainError> {
        let account =
            self.session
                .with_committed_account(expected_session_id, None, |_, acct| Ok(acct.to_owned()))?;
        self.clear_account(&account)
    }

    /// THC-B09a: same clear, but the disk traversal runs on a blocking worker so
    /// async callers never hold a tokio worker thread.
    pub async fn clear_account_for_session_async(
        &self,
        expected_session_id: &str,
    ) -> Result<u64, DomainError> {
        let account =
            self.session
                .with_committed_account(expected_session_id, None, |_, acct| Ok(acct.to_owned()))?;
        self.clear_account_memory(&account);
        self.clear_links_async(&account).await;
        match self.disk_cache.as_ref().map(Arc::clone) {
            Some(disk) => {
                let account_id = account.clone();
                crate::tasks::spawn_blocking(move || disk.clear_account(&account_id))
                    .await
                    .map_err(|_| DomainError::StorageFailed)?
            }
            None => Ok(0),
        }
    }

    pub fn cache_bytes_for_session(&self, expected_session_id: &str) -> Result<u64, DomainError> {
        let account =
            self.session
                .with_committed_account(expected_session_id, None, |_, acct| Ok(acct.to_owned()))?;
        Ok(self.cache_bytes(&account))
    }

    /// THC-B09a: same size query, measured on a blocking worker.
    pub async fn cache_bytes_for_session_async(
        &self,
        expected_session_id: &str,
    ) -> Result<u64, DomainError> {
        let account =
            self.session
                .with_committed_account(expected_session_id, None, |_, acct| Ok(acct.to_owned()))?;
        match self.disk_cache.as_ref().map(Arc::clone) {
            Some(disk) => {
                let account_id = account.clone();
                let bytes = crate::tasks::spawn_blocking(move || disk.account_bytes(&account_id))
                    .await
                    .map_err(|_| DomainError::StorageFailed)?;
                Ok(bytes)
            }
            None => Ok(0),
        }
    }

    pub fn cache_bytes(&self, account_id: &str) -> u64 {
        self.disk_cache
            .as_ref()
            .map_or(0, |disk| disk.account_bytes(account_id))
    }
}
