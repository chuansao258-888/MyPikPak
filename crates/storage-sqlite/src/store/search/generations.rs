use rusqlite::params;

use mypikpak_core::search::ports::{
    ActiveGeneration, GenerationRecord, GenerationState, IndexPatch, IndexStatusRecord,
};
use mypikpak_domain::{
    error::DomainError,
    search::{CoverageCompleteness, CoverageReason, SearchCoverage},
};

use crate::store::SqliteTransferStore;

use super::{
    patches::apply_patches_in_tx,
    rows::{coverage_of, state_from, storage_error},
};

impl SqliteTransferStore {
    /// Startup recovery (M7-D01): any generation left `building` by a crash
    /// becomes `failed('interrupted')` and its rows are dropped.
    pub(in crate::store) fn recover_search_generations(
        conn: &mut rusqlite::Connection,
        now_ms: i64,
    ) -> Result<(), rusqlite::Error> {
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM search_index_entries
             WHERE EXISTS (SELECT 1 FROM search_index_generations g
                           WHERE g.account_scope = search_index_entries.account_scope
                             AND g.generation = search_index_entries.generation
                             AND g.state = 'building')",
            [],
        )?;
        tx.execute(
            "UPDATE search_index_generations
             SET state = 'failed', error_code = 'interrupted', finished_at = ?1
             WHERE state = 'building'",
            params![now_ms],
        )?;
        tx.commit()
    }

    fn search_status(
        conn: &rusqlite::Connection,
        account: &str,
    ) -> Result<IndexStatusRecord, DomainError> {
        let mut statement = match conn.prepare(
            "SELECT generation, state, coverage, coverage_reason, scanned_directories,
               indexed_entries, error_code, sync_time, last_full_build_at
             FROM search_index_generations WHERE account_scope = ?1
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
        // Failed generations are cleaned up before taking MAX(generation)+1
        // (M7-D01); the enclosing transaction guarantees both steps.
        let failed: Vec<i64> = match conn.prepare(
            "SELECT generation FROM search_index_generations
             WHERE account_scope = ?1 AND state = 'failed'",
        ) {
            Ok(mut statement) => match statement.query_map(params![account], |row| row.get(0)) {
                Ok(rows) => rows.filter_map(Result::ok).collect(),
                Err(_) => return Err(storage_error()),
            },
            Err(_) => return Err(storage_error()),
        };
        for generation in failed {
            // Delete entries explicitly before the generation so the FTS5
            // AFTER DELETE trigger fires (ON DELETE CASCADE bypasses triggers).
            conn.execute(
                "DELETE FROM search_index_entries
                 WHERE account_scope = ?1 AND generation = ?2",
                params![account, generation],
            )
            .map_err(|_| storage_error())?;
            conn.execute(
                "DELETE FROM search_index_generations
                 WHERE account_scope = ?1 AND generation = ?2",
                params![account, generation],
            )
            .map_err(|_| storage_error())?;
        }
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
        conn.execute(
            "DELETE FROM search_index_entries WHERE account_scope = ?1 AND generation = ?2",
            params![account, generation],
        )
        .map_err(|_| storage_error())?;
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

impl SqliteTransferStore {
    pub(super) fn store_clear_account(&self, account: &str) -> Result<(), DomainError> {
        let account = account.to_owned();
        self.call_search(move |conn| {
            let tx = conn.transaction().map_err(|_| storage_error())?;
            tx.execute(
                "DELETE FROM search_index_entries WHERE account_scope = ?1",
                params![account],
            )
            .map_err(|_| storage_error())?;
            tx.execute(
                "DELETE FROM search_index_generations WHERE account_scope = ?1",
                params![account],
            )
            .map_err(|_| storage_error())?;
            tx.commit().map_err(|_| storage_error())
        })
    }

    pub(super) fn store_cache_bytes(&self, account: &str) -> Result<u64, DomainError> {
        let account = account.to_owned();
        self.call_search(move |conn| {
            let bytes: i64 = conn
                .query_row(
                    "SELECT COALESCE(SUM(
                        LENGTH(CAST(entry_id AS BLOB))
                        + LENGTH(CAST(COALESCE(parent_id, '') AS BLOB))
                        + LENGTH(CAST(display_name AS BLOB))
                        + LENGTH(CAST(folded_name AS BLOB))
                        + LENGTH(CAST(entry_kind AS BLOB))
                        + LENGTH(CAST(category AS BLOB))
                        + 32
                     ), 0)
                     FROM search_index_entries
                     WHERE account_scope = ?1",
                    params![account],
                    |row| row.get(0),
                )
                .map_err(|_| storage_error())?;
            Ok(bytes.max(0) as u64)
        })
    }
}

impl SqliteTransferStore {
    pub(super) fn store_status(&self, account: &str) -> Result<IndexStatusRecord, DomainError> {
        let account = account.to_owned();
        self.call_search(move |conn| Self::search_status(conn, &account))
    }

    pub(super) fn store_begin_generation(
        &self,
        account: &str,
        started_at_ms: i64,
    ) -> Result<i64, DomainError> {
        let account = account.to_owned();
        self.call_search(move |conn| {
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
        })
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
            // delete every other generation of the account (entries cascade),
            // replay buffered write-through patches, then mark this one active
            // (M7-D01, LOGIC-03, M7-R3).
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
                    "DELETE FROM search_index_entries
                     WHERE account_scope = ?1 AND generation <> ?2",
                    params![account, generation],
                )
                .is_err()
            {
                drop(tx);
                return Err(storage_error());
            }
            if let Err(rusqlite::Error::SqliteFailure(_, Some(message))) = tx.execute(
                "DELETE FROM search_index_generations
                 WHERE account_scope = ?1 AND generation <> ?2",
                params![account, generation],
            ) {
                let _ = message;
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
                       sync_time = ?8, last_full_build_at = ?9, error_code = NULL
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
        })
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
        })
    }
}
