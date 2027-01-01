mod browse;
mod entries;
mod find;
mod generations;
mod history;
pub(super) mod labels;
mod patches;
mod query;
pub use browse::entries_named_sql;
pub(super) use query::selected_generation;
mod rows;
mod siblings;
mod sorted_page;
mod store_impl;

use mypikpak_domain::error::DomainError;

use crate::store::{SqliteTransferStore, StoreLane};

pub(in crate::store::search) fn read_raw_entries_by_ids(
    conn: &rusqlite::Connection,
    account: &str,
    generation: i64,
    entry_ids: &[String],
) -> Result<Vec<query::RawEntryRow>, DomainError> {
    let mut out = Vec::with_capacity(entry_ids.len());
    for chunk in entry_ids.chunks(mypikpak_domain::limits::SQL_IN_CHUNK_ROWS) {
        let placeholders = rows::in_placeholders(3, chunk.len());
        let sql = format!(
            "SELECT {} FROM search_index_entries
             WHERE account_scope = ?1 AND generation = ?2 AND entry_id IN ({placeholders})",
            rows::ROW_COLUMNS
        );
        let values = rows::account_generation_values(account, generation, chunk);
        let mut statement = conn.prepare(&sql).map_err(|_| rows::storage_error())?;
        let fetched = statement
            .query_map(
                rusqlite::params_from_iter(values.iter()),
                query::RawEntryRow::from_row,
            )
            .map_err(|_| rows::storage_error())?;
        for raw in fetched {
            let raw = raw.map_err(|_| rows::storage_error())?;
            if !mypikpak_domain::drive::is_internal_staging_name(&raw.display_name) {
                out.push(raw);
            }
        }
    }
    Ok(out)
}

impl SqliteTransferStore {
    pub(in crate::store::search) fn read_raw_entries_with_generation(
        &self,
        account: &str,
        entry_ids: &[String],
    ) -> Result<Vec<query::RawEntryRow>, DomainError> {
        if entry_ids.is_empty() {
            return Ok(Vec::new());
        }
        let account = account.to_owned();
        let entry_ids = entry_ids.to_vec();
        self.call_search_read(move |conn| {
            let Some(generation) = selected_generation(conn, &account)? else {
                return Ok(Vec::new());
            };
            read_raw_entries_by_ids(conn, &account, generation, &entry_ids)
        })
    }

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

#[cfg(test)]
pub(crate) fn active_generation_conn() -> rusqlite::Connection {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::apply(&mut conn, crate::migrations::MIGRATIONS).unwrap();
    conn.execute_batch(
        "INSERT INTO search_index_generations(account_scope, generation, state, coverage, started_at)
         VALUES ('a', 1, 'active', 'complete', 1);",
    )
    .unwrap();
    conn
}

/// SC-A6 fixture: one active generation with a root folder of 200 folders and
/// one file each. Production databases have no sqlite_stat1, so it runs
/// without ANALYZE.
#[cfg(test)]
pub(crate) fn sc_a6_parent_index_fixture() -> rusqlite::Connection {
    let mut conn = active_generation_conn();
    let tx = conn.transaction().unwrap();
    tx.execute(
        "INSERT INTO search_index_entries(account_scope, generation, entry_id, parent_id, display_name, folded_name, entry_kind, category)
         VALUES ('a', 1, 'root', NULL, 'root', 'root', 'folder', 'folder')",
        [],
    )
    .unwrap();
    for i in 0..200 {
        let folder = format!("d{i}");
        tx.execute(
            "INSERT INTO search_index_entries(account_scope, generation, entry_id, parent_id, display_name, folded_name, entry_kind, category)
             VALUES ('a', 1, ?1, 'root', ?1, ?1, 'folder', 'folder')",
            rusqlite::params![folder],
        )
        .unwrap();
        let file = format!("{folder}-f");
        tx.execute(
            "INSERT INTO search_index_entries(account_scope, generation, entry_id, parent_id, display_name, folded_name, entry_kind, category)
             VALUES ('a', 1, ?1, ?2, ?1, ?1, 'file', 'video')",
            rusqlite::params![file, folder],
        )
        .unwrap();
    }
    tx.commit().unwrap();
    conn
}

/// SC-A6: recursive steps walk the tree first and bind account, generation
/// and parent_id on `idx_search_entries_parent`.
#[cfg(test)]
pub(crate) fn assert_parent_index_plan(joined: &str) {
    assert!(
        joined.contains(
            "idx_search_entries_parent (account_scope=? AND generation=? AND parent_id=?)"
        ),
        "recursive step must bind account, generation and parent_id: {joined}"
    );
    assert!(
        joined.split(" | ").all(|line| !line
            .trim_end()
            .ends_with("idx_search_entries_parent (account_scope=? AND generation=?)")),
        "recursive step must not read the whole generation: {joined}"
    );
}
