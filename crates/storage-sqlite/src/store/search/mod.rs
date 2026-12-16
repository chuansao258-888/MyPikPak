mod browse;
mod entries;
mod generations;
mod history;
pub(super) mod labels;
mod patches;
mod query;
mod rows;
mod siblings;
mod sorted_page;
mod store_impl;

use mypikpak_domain::error::DomainError;

use crate::store::{SqliteTransferStore, StoreLane};

impl SqliteTransferStore {
    /// Single-writer dispatch shared by the search write concerns below.
    pub(in crate::store) fn call_search<T>(
        &self,
        job: impl FnOnce(&mut rusqlite::Connection) -> Result<T, DomainError> + Send + 'static,
    ) -> Result<T, DomainError>
    where
        T: Send + 'static,
    {
        // Reuse the transfer store's single writer; index batches never
        // contend with a second writer connection (M7-D01, PERF-F02).
        self.dispatch(StoreLane::WriteForeground, move |conn| Ok(job(conn)))
            .map_err(|_| rows::storage_error())?
    }

    /// STU-B05: builder batches are background work; a queued foreground write
    /// is always admitted first.
    pub(in crate::store) fn call_search_background<T>(
        &self,
        job: impl FnOnce(&mut rusqlite::Connection) -> Result<T, DomainError> + Send + 'static,
    ) -> Result<T, DomainError>
    where
        T: Send + 'static,
    {
        self.dispatch(StoreLane::WriteBackground, move |conn| Ok(job(conn)))
            .map_err(|_| rows::storage_error())?
    }

    /// Read-only WAL dispatch for UI-facing search/status/directory reads so
    /// they never queue behind the single writer thread (PERF-F02).
    pub(in crate::store) fn call_search_read<T>(
        &self,
        job: impl FnOnce(&rusqlite::Connection) -> Result<T, DomainError> + Send + 'static,
    ) -> Result<T, DomainError>
    where
        T: Send + 'static,
    {
        self.dispatch(StoreLane::Read, move |conn| Ok(job(conn)))
            .map_err(|_| rows::storage_error())?
    }
}
