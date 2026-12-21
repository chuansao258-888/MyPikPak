use rusqlite::params;

use mypikpak_core::search::ports::{
    ActiveGeneration, GenerationRecord, GenerationState, IndexPatch, IndexStatusRecord,
};
use mypikpak_core::transfers::ports::StorageError;
use mypikpak_domain::{
    error::DomainError,
    limits,
    search::{CoverageCompleteness, CoverageReason, SearchCoverage},
};

use crate::store::{SqliteTransferStore, now_ms};

use super::{
    patches::apply_patches_in_tx,
    rows::{coverage_of, state_from, storage_error},
};

impl SqliteTransferStore {
    /// Deletes at most `SEARCH_PURGE_CHUNK_ROWS` entries belonging to `failed` or
    /// `retiring` generations in one short transaction so FTS5 `AFTER DELETE`
    /// triggers never lock out UI reads or writer commits (PERF-F02).
    pub(in crate::store) fn purge_one_retired_chunk(
        conn: &mut rusqlite::Connection,
    ) -> Result<bool, StorageError> {
        let tx = conn.transaction().map_err(|_| StorageError::Failed)?;
        let deleted_entries = tx
            .execute(
                "DELETE FROM search_index_entries
                 WHERE rowid IN (
                   SELECT e.rowid
                   FROM search_index_entries e
                   JOIN search_index_generations g
                     ON g.account_scope = e.account_scope AND g.generation = e.generation
                   WHERE g.state = 'failed'
                   LIMIT ?1
                 )",
                params![limits::SEARCH_PURGE_CHUNK_ROWS],
            )
            .map_err(|_| StorageError::Failed)?;
        let deleted_gens = if deleted_entries == 0 {
            tx.execute(
                "DELETE FROM search_index_generations
                 WHERE state = 'failed'
                   AND error_code = 'retiring'
                   AND NOT EXISTS (
                     SELECT 1 FROM search_index_entries e
                     WHERE e.account_scope = search_index_generations.account_scope
                       AND e.generation = search_index_generations.generation
                   )",
                [],
            )
            .map_err(|_| StorageError::Failed)?
        } else {
            0
        };
        tx.commit().map_err(|_| StorageError::Failed)?;
        Ok(deleted_entries > 0 || deleted_gens > 0)
    }

    /// Startup recovery (M7-R4): keep `building` generations, their written
    /// entries, counters, and `resume_page_token` intact so the next sign-in
    /// resumes from the persisted page token instead of starting over.
    pub(in crate::store) fn recover_search_generations(
        _conn: &mut rusqlite::Connection,
        _now_ms: i64,
    ) -> Result<(), rusqlite::Error> {
        Ok(())
    }

    fn search_status(
        conn: &rusqlite::Connection,
        account: &str,
    ) -> Result<IndexStatusRecord, DomainError> {
        let mut statement = match conn.prepare(
            "SELECT generation, state, coverage, coverage_reason, scanned_directories,
               indexed_entries, error_code, sync_time, last_full_build_at, resume_page_cursor
             FROM search_index_generations
             WHERE account_scope = ?1
               AND NOT (state = 'failed' AND error_code = 'retiring')
             ORDER BY generation DESC",
        ) {
            Ok(statement) => statement,
            Err(_) => return Err(storage_error()),
        };
        let rows = match statement.query_map(params![account], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, Option<i64>>(8)?,
                row.get::<_, Option<String>>(9)?,
            ))
        }) {
            Ok(rows) => rows,
            Err(_) => return Err(storage_error()),
        };
        let mut record = IndexStatusRecord::default();
        for row in rows {
            let (
                generation,
                state,
                coverage,
                reason,
                scanned,
                indexed,
                error_code,
                sync_time,
                last_full_build_at_ms,
                resume_page_token,
            ) = match row {
                Ok(values) => values,
                Err(_) => return Err(storage_error()),
            };
            let state = state_from(&state)?;
            let coverage = coverage_of(&coverage, reason.as_deref())?;
            let entry = GenerationRecord {
                generation,
                state,
                coverage,
                scanned_directories: scanned.max(0) as u64,
                indexed_entries: indexed.max(0) as u64,
                error_code,
                sync_time: sync_time.clone(),
                resume_page_token,
            };
            if record
                .latest
                .as_ref()
                .is_none_or(|latest| entry.generation > latest.generation)
            {
                record.latest = Some(entry.clone());
            }
            if entry.state == GenerationState::Active {
                record.active = Some(ActiveGeneration {
                    generation: entry.generation,
                    coverage: entry.coverage,
                    scanned_directories: entry.scanned_directories,
                    indexed_entries: entry.indexed_entries,
                    sync_time,
                    last_full_build_at_ms,
                });
            }
        }
        Ok(record)
    }

    fn search_begin(
        conn: &rusqlite::Connection,
        account: &str,
        started_at_ms: i64,
    ) -> Result<i64, DomainError> {
        // Mark stale failed generations for the background purge worker. The
        // foreground writer only performs bounded metadata updates here.
        conn.execute(
            "UPDATE search_index_generations
             SET error_code = 'retiring'
             WHERE account_scope = ?1 AND state = 'failed' AND error_code IS NOT 'retiring'",
            params![account],
        )
        .map_err(|_| storage_error())?;
        let next: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(generation), 0) + 1 FROM search_index_generations
                 WHERE account_scope = ?1",
                params![account],
                |row| row.get(0),
            )
            .map_err(|_| storage_error())?;
        conn.execute(
            "INSERT INTO search_index_generations(account_scope, generation, state, started_at)
             VALUES (?1, ?2, 'building', ?3)",
            params![account, next, started_at_ms],
        )
        .map_err(|_| storage_error())?;
        Ok(next)
    }

    fn search_fail(
        conn: &rusqlite::Connection,
        account: &str,
        generation: i64,
        error_code: &str,
        finished_at_ms: i64,
    ) -> Result<(), DomainError> {
        let changed = conn
            .execute(
                "UPDATE search_index_generations
                 SET state = 'failed', error_code = ?3, finished_at = ?4, indexed_entries = 0
                 WHERE account_scope = ?1 AND generation = ?2",
                params![account, generation, error_code, finished_at_ms],
            )
            .map_err(|_| storage_error())?;
        if changed == 1 {
            Ok(())
        } else {
            Err(storage_error())
        }
    }
}

/// SC-A2: account generation entry sum times the average row size of a strided
/// 1024-row rowid sample. `?1` account scope, `?2` sample last index (1023).
/// Each target takes the next row by primary key whatever its generation: a
/// filter there would walk row by row through a retiring generation.
const CACHE_BYTES_SQL: &str = "WITH RECURSIVE
  bounds(min_rowid, max_rowid) AS (
    SELECT (SELECT MIN(rowid) FROM search_index_entries),
           (SELECT MAX(rowid) FROM search_index_entries)
  ),
  steps(i) AS (
    SELECT 0
    UNION ALL
    SELECT i + 1 FROM steps WHERE i < ?2
  ),
  targets(rid) AS (
    SELECT bounds.min_rowid
      + ((bounds.max_rowid - bounds.min_rowid) / (?2 + 1)) * steps.i
      + ((bounds.max_rowid - bounds.min_rowid) % (?2 + 1)) * steps.i / (?2 + 1)
    FROM bounds, steps
    WHERE bounds.min_rowid IS NOT NULL
      AND bounds.max_rowid IS NOT NULL
      AND (SELECT COALESCE(SUM(indexed_entries), 0)
           FROM search_index_generations
           WHERE account_scope = ?1
             AND NOT (state = 'failed' AND error_code = 'retiring')) > 0
  ),
  sampled(row_bytes) AS (
    SELECT
      LENGTH(CAST(e.entry_id AS BLOB))
      + LENGTH(CAST(COALESCE(e.parent_id, '') AS BLOB))
      + LENGTH(CAST(e.display_name AS BLOB))
      + LENGTH(CAST(e.folded_name AS BLOB))
      + LENGTH(CAST(e.entry_kind AS BLOB))
      + LENGTH(CAST(e.category AS BLOB))
      + 32
    FROM targets t
    JOIN search_index_entries e ON e.rowid = (
      SELECT e2.rowid
      FROM search_index_entries e2 NOT INDEXED
      WHERE e2.rowid >= t.rid
      ORDER BY e2.rowid
      LIMIT 1
    )
  )
SELECT
  (SELECT COALESCE(SUM(indexed_entries), 0)
   FROM search_index_generations
   WHERE account_scope = ?1
     AND NOT (state = 'failed' AND error_code = 'retiring')),
  (SELECT COALESCE(AVG(row_bytes), 0) FROM sampled)";

impl SqliteTransferStore {
    pub(super) fn store_clear_account(&self, account: &str) -> Result<(), DomainError> {
        let account = account.to_owned();
        let finished_at = now_ms() as i64;
        self.call_search(move |conn| {
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(|_| storage_error())?;
            tx.execute(
                "UPDATE search_index_generations
                 SET state = 'failed',
                     error_code = 'retiring',
                     finished_at = COALESCE(finished_at, ?2),
                     indexed_entries = 0
                 WHERE account_scope = ?1",
                params![account, finished_at],
            )
            .map_err(|_| storage_error())?;
            // STU-B06: persisted facet pages and network page snapshots are
            // this account's local data.
            tx.execute(
                "DELETE FROM drive_facet_page_snapshots WHERE account_scope = ?1",
                params![account],
            )
            .map_err(|_| storage_error())?;
            tx.execute(
                "DELETE FROM page_snapshots WHERE account_scope = ?1",
                params![account],
            )
            .map_err(|_| storage_error())?;
            tx.commit().map_err(|_| storage_error())
        })?;
        self.notify_purge();
        Ok(())
    }

    /// Test guard for SC-A2: EXPLAIN QUERY PLAN of the cache-bytes query.
    #[doc(hidden)]
    pub fn cache_bytes_query_plan_for_test(&self, account: &str) -> Result<String, DomainError> {
        let account = account.to_owned();
        self.call_search_read(move |conn| {
            let plan: Vec<String> = conn
                .prepare(&format!("EXPLAIN QUERY PLAN {CACHE_BYTES_SQL}"))
                .map_err(|_| storage_error())?
                .query_map(
                    params![account, limits::SEARCH_CACHE_BYTES_SAMPLE_ROWS - 1],
                    |row| row.get::<_, String>(3),
                )
                .map_err(|_| storage_error())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| storage_error())?;
            Ok(plan.join(" | "))
        })
    }

    pub(super) fn store_cache_bytes(&self, account: &str) -> Result<u64, DomainError> {
        let account = account.to_owned();
        self.call_search_read(move |conn| {
            let (entries, average_row_bytes): (i64, f64) = conn
                .query_row(
                    CACHE_BYTES_SQL,
                    params![account, limits::SEARCH_CACHE_BYTES_SAMPLE_ROWS - 1],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .map_err(|_| storage_error())?;
            if entries <= 0 || !average_row_bytes.is_finite() || average_row_bytes <= 0.0 {
                return Ok(0);
            }
            let bytes = (entries as f64 * average_row_bytes).round();
            if bytes <= 0.0 {
                return Ok(0);
            }
            Ok(bytes.min(u64::MAX as f64) as u64)
        })
    }
}

impl SqliteTransferStore {
    pub(super) fn store_status(&self, account: &str) -> Result<IndexStatusRecord, DomainError> {
        let account = account.to_owned();
        self.call_search_read(move |conn| Self::search_status(conn, &account))
    }

    pub(super) fn store_begin_generation(
        &self,
        account: &str,
        started_at_ms: i64,
    ) -> Result<i64, DomainError> {
        let account = account.to_owned();
        let generation = self.call_search(move |conn| {
            let tx = match conn.transaction() {
                Ok(tx) => tx,
                Err(_) => return Err(storage_error()),
            };
            match Self::search_begin(&tx, &account, started_at_ms) {
                Ok(generation) => tx
                    .commit()
                    .map(|()| generation)
                    .map_err(|_| storage_error()),
                Err(error) => {
                    drop(tx);
                    Err(error)
                }
            }
        })?;
        self.notify_purge();
        Ok(generation)
    }

    pub(super) fn store_activate_generation(
        &self,
        account: &str,
        generation: i64,
        coverage: SearchCoverage,
        scanned_directories: u64,
        indexed_entries: u64,
        finished_at_ms: i64,
    ) -> Result<(), DomainError> {
        self.store_activate_generation_with_sync(
            account,
            generation,
            coverage,
            scanned_directories,
            indexed_entries,
            finished_at_ms,
            None,
            None,
            &[],
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn store_activate_generation_with_sync(
        &self,
        account: &str,
        generation: i64,
        coverage: SearchCoverage,
        scanned_directories: u64,
        indexed_entries: u64,
        finished_at_ms: i64,
        sync_time: Option<&str>,
        last_full_build_at_ms: Option<i64>,
        patches: &[IndexPatch],
    ) -> Result<(), DomainError> {
        let account = account.to_owned();
        let sync_time = sync_time.map(str::to_owned);
        let patches = patches.to_vec();
        self.call_search(move |conn| {
            // One BEGIN IMMEDIATE transaction swaps visibility atomically:
            // mark every other generation of the account `retiring` (entries
            // are purged asynchronously in background chunks), replay buffered
            // write-through patches, then mark this one active (M7-D01,
            // LOGIC-03, M7-R3, PERF-F02).
            let tx = match conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            {
                Ok(tx) => tx,
                Err(_) => return Err(storage_error()),
            };
            let building: i64 = match tx.query_row(
                "SELECT state = 'building' FROM search_index_generations
                 WHERE account_scope = ?1 AND generation = ?2",
                params![account, generation],
                |row| row.get::<_, i64>(0),
            ) {
                Ok(value) => value,
                Err(rusqlite::Error::QueryReturnedNoRows) => 0,
                Err(_) => return Err(storage_error()),
            };
            if building != 1 {
                drop(tx);
                return Err(storage_error());
            }
            if tx
                .execute(
                    "UPDATE search_index_generations
                     SET state = 'failed',
                         error_code = 'retiring',
                         finished_at = COALESCE(finished_at, ?3),
                         indexed_entries = 0
                     WHERE account_scope = ?1 AND generation <> ?2",
                    params![account, generation, finished_at_ms],
                )
                .is_err()
            {
                drop(tx);
                return Err(storage_error());
            }
            if !patches.is_empty()
                && let Err(error) = apply_patches_in_tx(&tx, &account, generation, &patches)
            {
                drop(tx);
                return Err(error);
            }
            let changed = tx
                .execute(
                    "UPDATE search_index_generations
                     SET state = 'active', coverage = ?3, coverage_reason = ?4,
                       scanned_directories = ?5, indexed_entries = ?6, finished_at = ?7,
                       sync_time = COALESCE(?8, sync_time), last_full_build_at = ?9,
                       error_code = NULL, resume_page_cursor = NULL
                     WHERE account_scope = ?1 AND generation = ?2 AND state = 'building'",
                    params![
                        account,
                        generation,
                        match coverage.completeness {
                            CoverageCompleteness::Complete => "complete",
                            _ => "partial",
                        },
                        matches!(coverage.reason, Some(CoverageReason::Limit)).then_some("limit"),
                        i64::try_from(scanned_directories).unwrap_or(i64::MAX),
                        i64::try_from(indexed_entries).unwrap_or(i64::MAX),
                        finished_at_ms,
                        sync_time,
                        last_full_build_at_ms
                    ],
                )
                .map_err(|_| storage_error());
            match changed {
                Ok(1) => tx.commit().map_err(|_| storage_error()),
                Ok(_) => {
                    drop(tx);
                    Err(storage_error())
                }
                Err(error) => {
                    drop(tx);
                    Err(error)
                }
            }
        })?;
        self.notify_purge();
        Ok(())
    }

    pub(super) fn store_fail_generation(
        &self,
        account: &str,
        generation: i64,
        error_code: &str,
        finished_at_ms: i64,
    ) -> Result<(), DomainError> {
        let account = account.to_owned();
        let error_code = error_code.to_owned();
        self.call_search(move |conn| {
            let tx = match conn.transaction() {
                Ok(tx) => tx,
                Err(_) => return Err(storage_error()),
            };
            match Self::search_fail(&tx, &account, generation, &error_code, finished_at_ms) {
                Ok(()) => tx.commit().map_err(|_| storage_error()),
                Err(error) => {
                    drop(tx);
                    Err(error)
                }
            }
        })?;
        self.notify_purge();
        Ok(())
    }
}
