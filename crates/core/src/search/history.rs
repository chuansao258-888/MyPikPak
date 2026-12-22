use std::sync::Arc;

use mypikpak_domain::{
    error::DomainError,
    search::{SearchHistoryEntry, SearchKeyword},
};

use super::{SEARCH_HISTORY_LIMIT, SearchService, fold::fold_name};

impl SearchService {
    pub(super) fn record_history_async(&self, account: &str, keyword: &SearchKeyword) {
        let Some(store) = self.store.clone() else {
            return;
        };
        let folded = fold_name(keyword.as_str());
        let submitted = keyword.as_str().to_owned();
        let epoch = crate::shared::sync::lock(&self.state)
            .history_epochs
            .get(account)
            .copied()
            .unwrap_or(0);
        let state = Arc::clone(&self.state);
        let account = account.to_owned();
        let clock = Arc::clone(&self.clock);
        self.tasks.spawn(
            "search.history-record",
            crate::shared::tasks::TaskScope::Global,
            async move {
                // The shared state lock is never held across store I/O (STU: reads
                // must not convoy on a jammed writer queue). M7-D01 is instead
                // fenced by checking the epoch before and after the write: a clear
                // that pre-dates this record skips it, and a clear that races the
                // write has its resurrected row erased by the post-write check.
                // A failed history write never changes results.
                let used_at_ms = clock.now_ms();
                let live = crate::shared::sync::lock(&state)
                    .history_epochs
                    .get(&account)
                    .copied()
                    .unwrap_or(0);
                if live != epoch {
                    return;
                }
                let record_store = Arc::clone(&store);
                let record_account = account.clone();
                let record_folded = folded.clone();
                let record_submitted = submitted.clone();
                if crate::shared::store_call::store_call(move || {
                    record_store.history_record(
                        &record_account,
                        &record_folded,
                        &record_submitted,
                        used_at_ms,
                    )
                })
                .await
                .is_err()
                {
                    return;
                }
                let live = crate::shared::sync::lock(&state)
                    .history_epochs
                    .get(&account)
                    .copied()
                    .unwrap_or(0);
                if live != epoch {
                    let remove_store = Arc::clone(&store);
                    let remove_account = account.clone();
                    let _ = crate::shared::store_call::store_call(move || {
                        remove_store.history_remove_if_used(&remove_account, &folded, used_at_ms)
                    })
                    .await;
                }
            },
        );
    }

    pub fn history_list(
        &self,
        expected_session_id: &str,
    ) -> Result<Vec<SearchHistoryEntry>, DomainError> {
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        Ok(self
            .store_ref()?
            .history_list(&account, SEARCH_HISTORY_LIMIT)?
            .into_iter()
            .map(|(keyword, last_used_at_ms)| SearchHistoryEntry {
                keyword,
                last_used_at_ms,
            })
            .collect())
    }

    pub fn history_remove(
        &self,
        expected_session_id: &str,
        keyword: &str,
    ) -> Result<Vec<String>, DomainError> {
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        let Some(keyword) = SearchKeyword::parse(keyword) else {
            return Err(DomainError::InvalidInput);
        };
        // Idempotent; never touches the index or files (M7-D01).
        self.store_ref()?
            .history_remove(&account, &fold_name(keyword.as_str()))?;
        self.history_list(expected_session_id)
            .map(|entries| entries.into_iter().map(|entry| entry.keyword).collect())
    }

    pub fn history_clear(&self, expected_session_id: &str) -> Result<(), DomainError> {
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        self.store_ref()?.history_clear(&account)?;
        let mut state = crate::shared::sync::lock(&self.state);
        *state.history_epochs.entry(account).or_insert(0) += 1;
        Ok(())
    }
}
