use rusqlite::{params, params_from_iter, types::Value};

use mypikpak_core::search::ports::{FacetPageRequest, FacetPageRows, IndexedRow};
use mypikpak_domain::{
    drive::{DriveFacet, FilterCategory, SortDirection, SortField},
    error::DomainError,
};

use crate::store::{FACET_NAME_COLLATION, SqliteTransferStore};

use super::{
    query::{RawEntryRow, raw_to_indexed, selected_generation},
    rows::{ROW_COLUMNS, storage_error},
};

/// Host parameters per batched id read; well under SQLite's smallest limit.
const ENTRIES_BY_IDS_CHUNK: usize = 400;

/// Category order used by `drive_sort::compare_entries`'s tie-breaker.
const CATEGORY_RANK_SQL: &str = "CASE category \
    WHEN 'folder' THEN 0 WHEN 'video' THEN 1 WHEN 'image' THEN 2 \
    WHEN 'audio' THEN 3 WHEN 'doc' THEN 4 WHEN 'archive' THEN 5 ELSE 6 END";

impl SqliteTransferStore {
    pub(super) fn store_recent_created_at_complete(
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

    pub(super) fn store_active_generation_predates_0008(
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

    pub(super) fn store_facet_entries(
        &self,
        account: &str,
        facet: mypikpak_domain::drive::DriveFacet,
        created_after_ms: Option<i64>,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        let account = account.to_owned();
        self.call_search_read(move |conn| {
            let Some(generation) = selected_generation(conn, &account)? else {
                return Ok(Vec::new());
            };
            let predicate = match facet {
                mypikpak_domain::drive::DriveFacet::Starred => "starred = 1",
                mypikpak_domain::drive::DriveFacet::Recent => "created_at >= ?3",
            };
            let sql = format!(
                "SELECT {ROW_COLUMNS} FROM search_index_entries WHERE account_scope=?1 AND generation=?2 AND {predicate}"
            );
            let mut statement = conn.prepare(&sql).map_err(|_| storage_error())?;
            let raw = match facet {
                mypikpak_domain::drive::DriveFacet::Starred => {
                    statement.query_map(params![account, generation], RawEntryRow::from_row)
                }
                mypikpak_domain::drive::DriveFacet::Recent => statement.query_map(
                    params![account, generation, created_after_ms.unwrap_or(i64::MIN)],
                    RawEntryRow::from_row,
                ),
            }
            .map_err(|_| storage_error())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| storage_error())?;
            raw.into_iter()
                .map(|row| raw_to_indexed(row, String::new()))
                .collect()
        })
    }

    /// BRW-B17: one bounded facet page computed in SQL. The `ORDER BY` is the
    /// exact `drive_sort::compare_entries(..., folders_first = true)` order:
    /// folders first, primary key + direction, category rank, natural name,
    /// entry id. Name comparison rides [`FACET_NAME_COLLATION`].
    pub(super) fn store_facet_page(
        &self,
        account: &str,
        request: &FacetPageRequest,
    ) -> Result<FacetPageRows, DomainError> {
        let account = account.to_owned();
        let request = request.clone();
        self.call_search_read(move |conn| {
            let Some(generation) = selected_generation(conn, &account)? else {
                return Ok(FacetPageRows {
                    rows: Vec::new(),
                    has_more: false,
                    generation: None,
                });
            };
            if request
                .expected_generation
                .is_some_and(|expected| expected != generation)
            {
                return Err(DomainError::InvalidCursor);
            }
            let mut values = vec![Value::Text(account), Value::Integer(generation)];
            let mut predicates = vec![
                "account_scope = ?1".to_owned(),
                "generation = ?2".to_owned(),
            ];
            match request.facet {
                DriveFacet::Recent => {
                    values.push(Value::Integer(request.created_after_ms.unwrap_or(i64::MIN)));
                    predicates.push(format!("created_at >= ?{}", values.len()));
                }
                DriveFacet::Starred => predicates.push("starred = 1".to_owned()),
            }
            match request.filter_category {
                FilterCategory::All => {}
                FilterCategory::Folder => predicates.push("entry_kind = 'folder'".to_owned()),
                FilterCategory::File => predicates.push("entry_kind = 'file'".to_owned()),
                FilterCategory::Video => predicates.push("category = 'video'".to_owned()),
            }
            let direction = match request.sort_direction {
                SortDirection::Asc => "ASC",
                SortDirection::Desc => "DESC",
            };
            // Rust `Option` orders `None < Some`, so ASC puts nulls first and
            // DESC (the reversed comparison) puts them last.
            let nulls = match request.sort_direction {
                SortDirection::Asc => "FIRST",
                SortDirection::Desc => "LAST",
            };
            let primary = match request.sort_field {
                SortField::Name => {
                    format!("display_name COLLATE {FACET_NAME_COLLATION} {direction}")
                }
                SortField::ModifiedAt => format!("modified_at {direction} NULLS {nulls}"),
                SortField::SizeBytes => format!("size_bytes {direction} NULLS {nulls}"),
            };
            let limit_placeholder = values.len() + 1;
            let offset_placeholder = values.len() + 2;
            let sql = format!(
                "SELECT {ROW_COLUMNS} FROM search_index_entries
                 WHERE {predicates}
                 ORDER BY (entry_kind = 'file') ASC, {primary}, \
                          {CATEGORY_RANK_SQL} ASC, \
                          display_name COLLATE {FACET_NAME_COLLATION} ASC, entry_id ASC
                 LIMIT ?{limit_placeholder} OFFSET ?{offset_placeholder}",
                predicates = predicates.join(" AND "),
            );
            let limit = request.limit;
            values.push(Value::Integer(
                i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX),
            ));
            values.push(Value::Integer(
                i64::try_from(request.offset).unwrap_or(i64::MAX),
            ));
            let mut statement = conn.prepare(&sql).map_err(|_| storage_error())?;
            let mut rows: Vec<IndexedRow> = statement
                .query_map(params_from_iter(values), RawEntryRow::from_row)
                .map_err(|_| storage_error())?
                .map(|raw| {
                    raw.map_err(|_| storage_error())
                        .and_then(|raw| raw_to_indexed(raw, String::new()))
                })
                .collect::<Result<_, _>>()?;
            let has_more = rows.len() > limit;
            rows.truncate(limit);
            Ok(FacetPageRows {
                rows,
                has_more,
                generation: Some(generation),
            })
        })
    }

    pub(super) fn store_entry(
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
    pub(super) fn store_entries_by_ids(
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

    pub(super) fn store_children(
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

    pub(super) fn store_preview_children(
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

    pub(super) fn store_folder_stats(
        &self,
        account: &str,
        folder_id: &str,
        max_rows: u64,
        timeout_ms: u64,
    ) -> Result<Option<mypikpak_domain::drive::FolderStats>, DomainError> {
        use rusqlite::OptionalExtension;
        use std::time::{Duration, Instant};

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

            let deadline = Instant::now() + Duration::from_millis(timeout_ms);

            let limit = max_rows.min((i64::MAX - 1) as u64).saturating_add(1) as i64;
            let mut statement = conn
                .prepare(
                    "WITH RECURSIVE tree(entry_id, entry_kind, size_bytes, depth) AS (
                       SELECT entry_id, entry_kind, size_bytes, 1
                       FROM search_index_entries INDEXED BY idx_search_entries_parent
                       WHERE account_scope = ?1 AND generation = ?2 AND parent_id = ?3
                       UNION ALL
                       SELECT c.entry_id, c.entry_kind, c.size_bytes, t.depth + 1
                       FROM search_index_entries c INDEXED BY idx_search_entries_parent
                       JOIN tree t ON c.parent_id = t.entry_id
                       WHERE c.account_scope = ?1 AND c.generation = ?2 AND t.depth < 128
                       LIMIT ?4
                     )
                     SELECT entry_kind, size_bytes FROM tree",
                )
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
                if visited >= max_rows || Instant::now() >= deadline {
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

    pub(super) fn store_folder_coverage(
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

    pub(super) fn store_mark_folder_coverage(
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

    pub(super) fn store_mark_generation_folder_coverage(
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
                "SELECT {ROW_COLUMNS} FROM search_index_entries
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
                out.push(raw_to_indexed(raw, String::new())?);
            }
            Ok(out)
        })
    }
}
