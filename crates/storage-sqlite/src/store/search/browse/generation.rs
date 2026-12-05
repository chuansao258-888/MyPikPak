use super::super::{query::selected_generation, rows::storage_error};
use crate::store::SqliteTransferStore;
use mypikpak_domain::error::DomainError;
use rusqlite::params;

impl SqliteTransferStore {
    pub(in crate::store::search) fn store_recent_created_at_complete(
        &self,
        account: &str,
    ) -> Result<bool, DomainError> {
        let account = account.to_owned();
        self.call_search_read(move |conn| {
            let Some(generation) = selected_generation(conn, &account)? else {
                return Ok(false);
            };
            conn.query_row(
                "SELECT coverage = 'complete'
                       AND NOT EXISTS (
                         SELECT 1 FROM search_index_entries
                         WHERE account_scope = ?1 AND generation = ?2 AND created_at IS NULL
                       )
                 FROM search_index_generations
                 WHERE account_scope = ?1 AND generation = ?2",
                params![account, generation],
                |row| row.get(0),
            )
            .map_err(|_| storage_error())
        })
    }

    pub(in crate::store::search) fn store_active_generation_predates_0008(
        &self,
        account: &str,
    ) -> Result<bool, DomainError> {
        let account = account.to_owned();
        self.call_search_read(move |conn| {
            let Some(generation) = selected_generation(conn, &account)? else {
                return Ok(false);
            };
            conn.query_row(
                "SELECT COALESCE(
                   (SELECT COALESCE(g.finished_at, g.started_at) < ?3
                        OR COALESCE(g.finished_at, g.started_at) < m.applied_at
                    FROM search_index_generations g
                    JOIN schema_migrations m ON m.version = 8
                    WHERE g.account_scope = ?1 AND g.generation = ?2),
                   0
                 )",
                params![
                    account,
                    generation,
                    mypikpak_core::search::LEGACY_EPOCH_THRESHOLD_MS
                ],
                |row| row.get(0),
            )
            .map_err(|_| storage_error())
        })
    }
}
