//! STU-B01/B06: persisted first page of the Recent and Starred facets.

use mypikpak_domain::{
    drive::{DriveFacetQuery, DrivePage},
    error::DomainError,
    session::AccountScope,
};

use super::SearchService;

impl SearchService {
    /// The persisted first page of a facet for this account and query.
    /// `None` means there is no snapshot yet (never a different account).
    pub fn persisted_facet_page_for_session(
        &self,
        expected_session_id: &str,
        query: &DriveFacetQuery,
    ) -> Result<Option<DrivePage>, DomainError> {
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        self.persisted_facet_page(&account, query)
    }

    pub(crate) fn persisted_facet_page(
        &self,
        account: &AccountScope,
        query: &DriveFacetQuery,
    ) -> Result<Option<DrivePage>, DomainError> {
        let mut key = query.clone();
        key.cursor = None;
        let Some(items) = self.store_ref()?.load_facet_page_snapshot(account, &key)? else {
            return Ok(None);
        };
        if items.is_empty() {
            return Ok(None);
        }
        Ok(Some(DrivePage {
            items,
            next_cursor: None,
        }))
    }

    /// Persist only a page-1 answer; continuation pages must not replace the
    /// snapshot. Cache failures never affect the browse result, and the write
    /// never delays the answer on the writer queue.
    pub(crate) fn remember_facet_page(
        &self,
        account: &AccountScope,
        query: &DriveFacetQuery,
        page: &DrivePage,
    ) {
        if query.cursor.is_some() {
            return;
        }
        let Ok(store) = self.store_ref() else {
            return;
        };
        let store = store.clone();
        let account = account.clone();
        let query = query.clone();
        let entries = page.items.clone();
        let persist = move || {
            let _ = store.save_facet_page_snapshot(&account, &query, &entries);
        };
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => drop(handle.spawn_blocking(persist)),
            // Some blocking callers have no runtime; never panic, just write.
            Err(_) => persist(),
        }
    }
}
