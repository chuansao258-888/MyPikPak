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
        let epoch = self
            .state
            .lock()
            .unwrap()
            .history_epochs
            .get(account)
            .copied()
            .unwrap_or(0);
        let state = Arc::clone(&self.state);
        let account = account.to_owned();
        let clock = Arc::clone(&self.clock);
        tokio::spawn(async move {
            // The state lock spans the write so a concurrent clear either
            // pre-dates this record (epoch mismatch: skip) or erases it
            // afterwards. A late write can never resurrect cleared history
            // (M7-D01), and a failed history write never changes results.
            let guard = state.lock().unwrap();
            let live = guard.history_epochs.get(&account).copied().unwrap_or(0);
            if live != epoch {
                return;
            }
            let _ = store.history_record(&account, &folded, &submitted, clock.now_ms());
        });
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
        let mut state = self.state.lock().unwrap();
        *state.history_epochs.entry(account).or_insert(0) += 1;
        Ok(())
    }
}
