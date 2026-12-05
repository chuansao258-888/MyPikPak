use mypikpak_domain::{
    error::DomainError,
    playback::{HistoryCursor, HistoryEntry, HistoryFilter, HistoryPage},
};

use super::record::HistoryService;

impl HistoryService {
    pub fn list(
        &self,
        expected_session_id: &str,
        filter: HistoryFilter,
    ) -> Result<Vec<HistoryEntry>, DomainError> {
        let (account, epoch) = self.fence(expected_session_id)?;
        let page = self
            .store
            .list_page(&account, filter, None)
            .map_err(|_| DomainError::StorageFailed)?;
        self.refence(expected_session_id, epoch)?;
        Ok(page.entries)
    }

    pub fn list_page(
        &self,
        expected_session_id: &str,
        filter: HistoryFilter,
        after: Option<HistoryCursor>,
    ) -> Result<HistoryPage, DomainError> {
        let (account, epoch) = self.fence(expected_session_id)?;
        let page = self
            .store
            .list_page(&account, filter, after)
            .map_err(|_| DomainError::StorageFailed)?;
        self.refence(expected_session_id, epoch)?;
        Ok(page)
    }

    pub fn mark_unavailable(
        &self,
        expected_session_id: &str,
        entry_id: &str,
    ) -> Result<(), DomainError> {
        let (account, epoch) = self.fence(expected_session_id)?;
        self.store
            .mark_unavailable(&account, entry_id)
            .map_err(|_| DomainError::StorageFailed)?;
        self.refence(expected_session_id, epoch)
    }

    pub fn mark_available(
        &self,
        expected_session_id: &str,
        entry_id: &str,
    ) -> Result<(), DomainError> {
        let (account, epoch) = self.fence(expected_session_id)?;
        self.store
            .mark_available(&account, entry_id)
            .map_err(|_| DomainError::StorageFailed)?;
        self.refence(expected_session_id, epoch)
    }
}
