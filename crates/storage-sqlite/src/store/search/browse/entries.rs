use super::super::{
    query::{RawEntryRow, raw_to_indexed, selected_generation},
    rows::{ROW_COLUMNS, storage_error},
};
use crate::store::SqliteTransferStore;
use mypikpak_core::search::ports::IndexedRow;
use mypikpak_domain::error::DomainError;
use rusqlite::{params, params_from_iter, types::Value};

/// Host parameters per batched id read; well under SQLite's smallest limit.
const ENTRIES_BY_IDS_CHUNK: usize = 400;

impl SqliteTransferStore {
    pub(in crate::store::search) fn store_entry(
        &self,
        account: &str,
        entry_id: &str,
    ) -> Result<Option<IndexedRow>, DomainError> {
        use rusqlite::OptionalExtension;
        let account = account.to_owned();
        let entry_id = entry_id.to_owned();
        self.call_search_read(move |conn| {
            let Some(generation) = selected_generation(conn, &account)? else {
                return Ok(None);
            };
            let raw = conn
                .query_row(
                    &format!(
                        "SELECT {ROW_COLUMNS} FROM search_index_entries
                 WHERE account_scope=?1 AND generation=?2 AND entry_id=?3"
                    ),
                    params![account, generation, entry_id],
                    RawEntryRow::from_row,
                )
                .optional()
                .map_err(|_| storage_error())?;
            raw.map(|row| raw_to_indexed(row, String::new()))
                .transpose()
        })
    }

    /// BRW-B08a: one batched read of a Recent page's entry ids in the selected
    /// generation. Chunked to stay under SQLite's host-parameter limit.
    pub(in crate::store::search) fn store_entries_by_ids(
        &self,
        account: &str,
        entry_ids: &[String],
    ) -> Result<Vec<IndexedRow>, DomainError> {
        if entry_ids.is_empty() {
            return Ok(Vec::new());
        }
        let account = account.to_owned();
        let entry_ids = entry_ids.to_vec();
        self.call_search_read(move |conn| {
            let Some(generation) = selected_generation(conn, &account)? else {
                return Ok(Vec::new());
            };
            let mut out = Vec::with_capacity(entry_ids.len());
            for chunk in entry_ids.chunks(ENTRIES_BY_IDS_CHUNK) {
                let placeholders = (0..chunk.len())
                    .map(|index| format!("?{}", index + 3))
                    .collect::<Vec<_>>()
                    .join(",");
                let sql = format!(
                    "SELECT {ROW_COLUMNS} FROM search_index_entries
                     WHERE account_scope = ?1 AND generation = ?2 AND entry_id IN ({placeholders})"
                );
                let mut values = Vec::with_capacity(chunk.len() + 2);
                values.push(Value::Text(account.clone()));
                values.push(Value::Integer(generation));
                values.extend(chunk.iter().cloned().map(Value::Text));
                let mut statement = conn.prepare(&sql).map_err(|_| storage_error())?;
                let rows = statement
                    .query_map(params_from_iter(values), RawEntryRow::from_row)
                    .map_err(|_| storage_error())?;
                for raw in rows {
                    let raw = raw.map_err(|_| storage_error())?;
                    out.push(raw_to_indexed(raw, String::new())?);
                }
            }
            Ok(out)
        })
    }

    pub(in crate::store::search) fn store_children(
        &self,
        account: &str,
        parent_id: Option<&str>,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        let account = account.to_owned();
        let parent_id = parent_id.map(str::to_owned);
        self.call_search_read(move |conn| {
            let Some(generation) = selected_generation(conn, &account)? else {
                return Ok(Vec::new());
            };
            let mut statement = conn
                .prepare(&format!(
                    "SELECT {ROW_COLUMNS} FROM search_index_entries INDEXED BY idx_search_entries_parent
                     WHERE account_scope = ?1 AND generation = ?2 AND parent_id IS ?3"
                ))
                .map_err(|_| storage_error())?;
            let rows = statement
                .query_map(params![account, generation, parent_id], RawEntryRow::from_row)
                .map_err(|_| storage_error())?;
            rows.map(|row| raw_to_indexed(row.map_err(|_| storage_error())?, String::new()))
                .collect()
        })
    }

    pub(in crate::store::search) fn store_preview_children(
        &self,
        account: &str,
        parent_ids: &[String],
        limit: usize,
    ) -> Result<Vec<(String, IndexedRow)>, DomainError> {
        if parent_ids.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let account = account.to_owned();
        let parent_ids = parent_ids.to_vec();
        self.call_search_read(move |conn| {
            let tx = conn.unchecked_transaction().map_err(|_| storage_error())?;
            let Some(generation) = selected_generation(&tx, &account)? else {
                return Ok(Vec::new());
            };
            let mut out = Vec::new();
            {
                let mut statement = tx
                    .prepare(
                        "SELECT entry_id, category, modified_at FROM search_index_entries
                     WHERE account_scope = ?1 AND generation = ?2 AND parent_id = ?3
                       AND entry_kind = 'file' AND category IN ('image', 'video')
                     ORDER BY entry_id LIMIT ?4",
                    )
                    .map_err(|_| storage_error())?;
                for parent_id in parent_ids {
                    let rows = statement
                        .query_map(
                            params![
                                account,
                                generation,
                                parent_id,
                                limit.min(i64::MAX as usize) as i64
                            ],
                            |row| {
                                Ok((
                                    row.get::<_, String>(0)?,
                                    row.get::<_, String>(1)?,
                                    row.get::<_, Option<i64>>(2)?,
                                ))
                            },
                        )
                        .map_err(|_| storage_error())?;
                    for row in rows {
                        let (entry_id, category, modified_at_ms) =
                            row.map_err(|_| storage_error())?;
                        let indexed = IndexedRow {
                            width: None,
                            height: None,
                            entry_id,
                            parent_id: Some(parent_id.clone()),
                            display_name: String::new(),
                            folded_name: String::new(),
                            entry_kind: mypikpak_domain::drive::EntryKind::File,
                            category: crate::store::category_from(&category)
                                .map_err(|_| storage_error())?,
                            size_bytes: None,
                            content_hash: None,
                            modified_at_ms,
                            created_at_ms: None,
                            starred: false,
                            location_label: String::new(),
                        };
                        out.push((parent_id.clone(), indexed));
                    }
                }
            }
            tx.commit().map_err(|_| storage_error())?;
            Ok(out)
        })
    }
}
