use rusqlite::{OptionalExtension, params};

use mypikpak_core::search::ports::IndexedEntry;
use mypikpak_domain::error::DomainError;

use crate::store::{SqliteTransferStore, category_str};

use super::{
    patches::UPSERT_ENTRY_SQL,
    rows::{kind_str, storage_error},
};

impl SqliteTransferStore {
    fn search_insert_batch(
        conn: &rusqlite::Connection,
        account: &str,
        generation: i64,
        entries: &[IndexedEntry],
    ) -> Result<(), DomainError> {
        let building: i64 = conn
            .query_row(
                "SELECT 1 FROM search_index_generations
                 WHERE account_scope = ?1 AND generation = ?2 AND state = 'building'",
                params![account, generation],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map_err(|_| storage_error())?
            .unwrap_or(0);
        if building != 1 {
            // A stale builder batch after cancel/clear is dropped, never written.
            return Err(storage_error());
        }
        // Always use ON CONFLICT DO UPDATE (never INSERT OR REPLACE) so the
        // FTS5 AFTER UPDATE trigger fires and keeps external-content FTS consistent (M7-R3).
        let mut statement = match conn.prepare(UPSERT_ENTRY_SQL) {
            Ok(statement) => statement,
            Err(_) => return Err(storage_error()),
        };
        for entry in entries {
            statement
                .execute(params![
                    account,
                    generation,
                    entry.entry_id,
                    entry.parent_id,
                    entry.display_name,
                    entry.folded_name,
                    kind_str(entry.entry_kind),
                    category_str(entry.category),
                    entry
                        .size_bytes
                        .map(i64::try_from)
                        .transpose()
                        .map_err(|_| storage_error())?,
                    entry.modified_at_ms,
                    i64::from(entry.starred),
                    entry.shared.map(i64::from),
                    entry.uploaded.map(i64::from),
                ])
                .map_err(|_| storage_error())?;
        }
        Ok(())
    }

    pub(super) fn store_insert_batch(
        &self,
        account: &str,
        generation: i64,
        entries: &[IndexedEntry],
    ) -> Result<(), DomainError> {
        let account = account.to_owned();
        let entries = entries.to_vec();
        self.call_search(move |conn| {
            Self::search_insert_batch(conn, &account, generation, &entries)
        })
    }
}
