mod entries;
mod generations;
mod history;
mod labels;
mod patches;
mod query;
mod rows;
mod store_impl;

use mypikpak_domain::error::DomainError;

use crate::store::SqliteTransferStore;

impl SqliteTransferStore {
    /// Single-writer dispatch shared by the search concerns below.
    pub(super) fn call_search<T>(
        &self,
        job: impl FnOnce(&mut rusqlite::Connection) -> Result<T, DomainError> + Send + 'static,
    ) -> Result<T, DomainError>
    where
        T: Send + 'static,
    {
        // Reuse the transfer store's single writer; index batches never
        // contend with a second connection (M7-D01).
        self.call(move |conn| Ok(job(conn)))
            .map_err(|_| rows::storage_error())?
    }
}
