use mypikpak_domain::error::DomainError;

use super::{
    SearchService,
    ports::{NameCheckItem, NamesTakenResult, SiblingNames},
};

/// BRN-05: one batch may cover at most this many entries (the UI batch cap is
/// also 500), which bounds the read-only sibling lookup.
pub const SIBLING_NAMES_MAX_IDS: usize = mypikpak_domain::limits::API_PAGE_SCAN_ITEMS as usize;

impl SearchService {
    /// Read-only sibling lookup over the local index for batch rename conflict
    /// checks (BRN-05). Reads use the store's WAL read pool; no provider call.
    pub fn sibling_names(
        &self,
        expected_session_id: &str,
        entry_ids: &[String],
    ) -> Result<Vec<SiblingNames>, DomainError> {
        if entry_ids.is_empty()
            || entry_ids.len() > SIBLING_NAMES_MAX_IDS
            || entry_ids.iter().any(|entry_id| entry_id.trim().is_empty())
        {
            return Err(DomainError::InvalidInput);
        }
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        self.store_ref()?.sibling_names(&account, entry_ids)
    }

    /// NAM-2: exact-name lookups in one folder of the local index for the
    /// name cards and upload check. Read pool only; no provider call.
    pub fn names_taken(
        &self,
        expected_session_id: &str,
        parent_id: Option<&str>,
        rename_entry_id: Option<&str>,
        items: &[NameCheckItem],
    ) -> Result<NamesTakenResult, DomainError> {
        if items.is_empty() || items.len() > mypikpak_domain::limits::SEARCH_NAMES_TAKEN_MAX_ITEMS {
            return Err(DomainError::InvalidInput);
        }
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        self.store_ref()?
            .names_taken(&account, parent_id, rename_entry_id, items)
    }
}
