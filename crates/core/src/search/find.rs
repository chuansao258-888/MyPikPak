//! CLI-R17 `find`: read-pool scan of the local index returning sorted ids
//! first, then batched row lookups with location labels (Ruling 3, B5, B6).

use mypikpak_domain::error::DomainError;

use super::{
    SearchService,
    ports::{FindHits, FindQuery, IndexedRow},
};

impl SearchService {
    /// Scans the account's active or building generation on the read pool and
    /// returns sorted matching entry ids only (B6). Returns `Ok(None)` when no
    /// index generation exists, never starting a build (B5).
    pub fn find_ids(
        &self,
        expected_session_id: &str,
        query: &FindQuery,
    ) -> Result<Option<FindHits>, DomainError> {
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        self.store_ref()?.find_ids(&account, query)
    }

    /// Reads one batch of `entry_ids` in caller order with location labels (B6).
    pub fn find_rows(
        &self,
        expected_session_id: &str,
        entry_ids: &[String],
    ) -> Result<Vec<IndexedRow>, DomainError> {
        if entry_ids.is_empty() {
            return Ok(Vec::new());
        }
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        self.store_ref()?.find_rows(&account, entry_ids)
    }
}
