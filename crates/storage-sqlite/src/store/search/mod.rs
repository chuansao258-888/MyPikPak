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
    #[track_caller]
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
    #[track_caller]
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
    #[track_caller]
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

#[cfg(test)]
pub(crate) fn explain_query_plan(
    conn: &rusqlite::Connection,
    sql: &str,
    params: impl rusqlite::Params,
) -> String {
    let details: Vec<String> = conn
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .unwrap()
        .query_map(params, |row| row.get::<_, String>(3))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    details.join(" | ")
}

#[cfg(test)]
pub(crate) fn assert_bounded_rowid_lookup_plan(joined: &str) {
    assert!(
        joined.contains("SCAN candidate_rowids VIRTUAL TABLE")
            && joined.contains("SEARCH search_index_entries USING INTEGER PRIMARY KEY (rowid=?)"),
        "bounded candidates must loop the JSON list and probe rowid, got: {joined}"
    );
    assert!(
        !joined.contains("idx_search_entries_parent")
            && !joined.contains("idx_search_entries_sort"),
        "bounded candidates must not scan the generation range: {joined}"
    );
}
