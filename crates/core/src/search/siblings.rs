use mypikpak_domain::error::DomainError;

use super::{SearchService, ports::SiblingNames};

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
}
