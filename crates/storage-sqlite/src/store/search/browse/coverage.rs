use super::{ROW_COLUMNS, RawEntryRow, raw_to_indexed, selected_generation, storage_error};
use crate::store::SqliteTransferStore;
use mypikpak_core::search::ports::IndexedRow;
use mypikpak_domain::error::DomainError;
use rusqlite::params;

const FOLDER_STATS_SQL: &str = "WITH RECURSIVE tree(entry_id, entry_kind, size_bytes, depth) AS (
                       SELECT entry_id, entry_kind, size_bytes, 1
                       FROM search_index_entries INDEXED BY idx_search_entries_parent
                       WHERE account_scope = ?1 AND generation = ?2 AND parent_id = ?3
                       UNION ALL
                       SELECT c.entry_id, c.entry_kind, c.size_bytes, t.depth + 1
                       FROM tree t CROSS JOIN search_index_entries c INDEXED BY idx_search_entries_parent
                       WHERE c.account_scope = ?1 AND c.generation = ?2 AND c.parent_id = t.entry_id AND t.depth < 128
                       LIMIT ?4
                     )
                     SELECT entry_kind, size_bytes FROM tree";

impl SqliteTransferStore {
    pub(in crate::store::search) fn store_folder_stats(
        &self,
        account: &str,
        folder_id: &str,
        max_rows: u64,
        timeout_ms: u64,
    ) -> Result<Option<mypikpak_domain::drive::FolderStats>, DomainError> {
        use rusqlite::OptionalExtension;
        use std::time::Duration;

        let account = account.to_owned();
        let folder_id = folder_id.to_owned();
        self.call_search_read(move |conn| {
            let Some(generation) = selected_generation(conn, &account)? else {
                return Ok(None);
            };
            let exists: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM search_index_entries
                     WHERE account_scope = ?1 AND generation = ?2 AND entry_id = ?3",
                    params![account, generation, folder_id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|_| storage_error())?;
            if exists.is_none() {
                return Ok(None);
            }

            let deadline = crate::store::monotonic_now() + Duration::from_millis(timeout_ms);

            let limit = max_rows.min((i64::MAX - 1) as u64).saturating_add(1) as i64;
            let mut statement = conn
                .prepare(FOLDER_STATS_SQL)
                .map_err(|_| storage_error())?;

            let mut rows = statement
                .query(params![account, generation, folder_id, limit])
                .map_err(|_| storage_error())?;

            let mut folder_count: u64 = 0;
            let mut file_count: u64 = 0;
            let mut total_size_bytes: u64 = 0;
            let mut visited: u64 = 0;
            let mut partial = false;

            while let Some(row) = rows.next().map_err(|_| storage_error())? {
                if visited >= max_rows || crate::store::monotonic_now() >= deadline {
                    partial = true;
                    break;
                }
                visited += 1;
                let kind: String = row.get(0).map_err(|_| storage_error())?;
                let size_bytes: Option<i64> = row.get(1).map_err(|_| storage_error())?;
                if kind == "folder" {
                    folder_count += 1;
                } else {
                    file_count += 1;
                    if let Some(size) = size_bytes {
                        total_size_bytes = total_size_bytes.saturating_add(size.max(0) as u64);
                    }
                }
            }

            Ok(Some(mypikpak_domain::drive::FolderStats {
                folder_count,
                file_count,
                total_size_bytes,
                partial,
            }))
        })
    }

    pub(in crate::store::search) fn store_folder_coverage(
        &self,
        account: &str,
        parent_id: Option<&str>,
    ) -> Result<mypikpak_core::search::ports::FolderCoverage, DomainError> {
        use rusqlite::OptionalExtension;
        let account = account.to_owned();
        let parent = parent_id.unwrap_or("").to_owned();
        self.call_search_read(move |conn| {
            let Some(generation) = selected_generation(conn, &account)? else {
                return Ok(Default::default());
            };
            let generation_complete: bool = conn
                .query_row(
                    "SELECT coverage = 'complete' FROM search_index_generations
                 WHERE account_scope = ?1 AND generation = ?2",
                    params![account, generation],
                    |row| row.get(0),
                )
                .map_err(|_| storage_error())?;
            let row = conn
                .query_row(
                    "SELECT complete, last_reconciled_at FROM search_folder_coverage
                 WHERE account_scope = ?1 AND generation = ?2 AND parent_id = ?3",
                    params![account, generation, parent],
                    |row| Ok((row.get::<_, i64>(0)? != 0, row.get::<_, Option<i64>>(1)?)),
                )
                .optional()
                .map_err(|_| storage_error())?;
            Ok(mypikpak_core::search::ports::FolderCoverage {
                complete: generation_complete || row.as_ref().is_some_and(|value| value.0),
                last_reconciled_at_ms: row.and_then(|value| value.1),
            })
        })
    }

    pub(in crate::store::search) fn store_mark_folder_coverage(
        &self,
        account: &str,
        parent_id: Option<&str>,
        complete: bool,
        last_reconciled_at_ms: Option<i64>,
    ) -> Result<(), DomainError> {
        let account = account.to_owned();
        let parent = parent_id.unwrap_or("").to_owned();
        self.call_search(move |conn| {
            let Some(generation) = selected_generation(conn, &account)? else {
                return Ok(());
            };
            conn.execute(
                "INSERT INTO search_folder_coverage(account_scope, generation, parent_id, complete, last_reconciled_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(account_scope, generation, parent_id) DO UPDATE SET
                   complete = excluded.complete, last_reconciled_at = excluded.last_reconciled_at",
                params![
                    account,
                    generation,
                    parent,
                    i64::from(complete),
                    last_reconciled_at_ms
                ],
            )
            .map_err(|_| storage_error())?;
            Ok(())
        })
    }

    pub(in crate::store::search) fn store_mark_generation_folder_coverage(
        &self,
        account: &str,
        generation: i64,
        parent_id: Option<&str>,
        complete: bool,
        last_reconciled_at_ms: Option<i64>,
    ) -> Result<(), DomainError> {
        let account = account.to_owned();
        let parent = parent_id.unwrap_or("").to_owned();
        self.call_search(move |conn| {
            let building: bool = conn
                .query_row(
                    "SELECT state = 'building' FROM search_index_generations
                     WHERE account_scope = ?1 AND generation = ?2",
                    params![account, generation],
                    |row| row.get(0),
                )
                .map_err(|_| storage_error())?;
            if !building {
                return Err(storage_error());
            }
            conn.execute(
                "INSERT INTO search_folder_coverage(account_scope, generation, parent_id, complete, last_reconciled_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(account_scope, generation, parent_id) DO UPDATE SET
                   complete = excluded.complete, last_reconciled_at = excluded.last_reconciled_at",
                params![account, generation, parent, i64::from(complete), last_reconciled_at_ms],
            )
            .map_err(|_| storage_error())?;
            Ok(())
        })
    }

    /// Reads direct children of `parent_id` for `(account, generation)` on the
    /// read-only WAL pool using `idx_search_entries_parent` (PERF-F02 / DRV-R2 prep).
    pub fn list_directory_entries(
        &self,
        account: &str,
        generation: i64,
        parent_id: Option<&str>,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        let account = account.to_owned();
        let parent_id = parent_id.map(str::to_owned);
        self.call_search_read(move |conn| {
            let is_live: i64 = conn
                .query_row(
                    "SELECT EXISTS(
                       SELECT 1 FROM search_index_generations
                       WHERE account_scope = ?1 AND generation = ?2 AND state IN ('building', 'active')
                     )",
                    params![account, generation],
                    |row| row.get(0),
                )
                .map_err(|_| storage_error())?;
            if is_live != 1 {
                return Ok(Vec::new());
            }
            let sql = format!(
                "SELECT {ROW_COLUMNS} FROM search_index_entries INDEXED BY idx_search_entries_parent
                 WHERE account_scope = ?1 AND generation = ?2 AND parent_id IS ?3"
            );
            let mut statement = conn.prepare(&sql).map_err(|_| storage_error())?;
            let rows = statement
                .query_map(params![account, generation, parent_id], RawEntryRow::from_row)
                .map_err(|_| storage_error())?;
            let raw_rows = rows
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| storage_error())?;
            let mut out = Vec::with_capacity(raw_rows.len());
            for raw in raw_rows {
                out.push(raw_to_indexed(raw, Default::default())?);
            }
            Ok(out)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::FOLDER_STATS_SQL;
    use crate::store::search::{
        assert_parent_index_plan, explain_query_plan, sc_a6_parent_index_fixture,
    };

    /// SC-A6: folder statistics walk the tree first and probe
    /// `idx_search_entries_parent` with account, generation and parent_id
    /// bound. Production databases have no sqlite_stat1, so the fixture runs
    /// without ANALYZE.
    #[test]
    fn sc_a6_folder_stats_walk_parent_index() {
        let conn = sc_a6_parent_index_fixture();
        let joined = explain_query_plan(
            &conn,
            FOLDER_STATS_SQL,
            rusqlite::params!["a", 1_i64, "root", 1000_i64],
        );
        assert_parent_index_plan(&joined);
    }
}
