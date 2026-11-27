use rusqlite::params;

use mypikpak_core::search::{escape_like_pattern, ports::IndexedRow};
use mypikpak_domain::{error::DomainError, search::SearchFilter};

use crate::store::{SqliteTransferStore, category_from};

use super::{
    labels::resolve_location_labels,
    rows::{ROW_COLUMNS, filter_clause, kind_from, storage_error},
};

fn selected_generation(
    conn: &rusqlite::Connection,
    account: &str,
) -> Result<Option<i64>, DomainError> {
    use rusqlite::OptionalExtension;
    conn.query_row(
        "SELECT generation FROM search_index_generations
         WHERE account_scope = ?1 AND state IN ('active','building')
         ORDER BY CASE state WHEN 'active' THEN 0 ELSE 1 END, generation DESC LIMIT 1",
        params![account],
        |row| row.get(0),
    )
    .optional()
    .map_err(|_| storage_error())
}

pub const FTS_CANDIDATE_LIMIT: usize = 5_000;

struct RawEntryRow {
    entry_id: String,
    parent_id: Option<String>,
    display_name: String,
    folded_name: String,
    entry_kind: String,
    category: String,
    size_bytes: Option<i64>,
    modified_at_ms: Option<i64>,
    created_at_ms: Option<i64>,
    starred: i64,
}

fn fts_phrase(folded_keyword: &str) -> String {
    format!("\"{}\"", folded_keyword.replace('"', "\"\""))
}

fn fetch_fts_candidates(
    conn: &rusqlite::Connection,
    account: &str,
    generation: i64,
    folded_keyword: &str,
) -> Result<Vec<i64>, DomainError> {
    let phrase = fts_phrase(folded_keyword);
    let mut statement = conn
        .prepare(
            "SELECT e.rowid
             FROM search_index_fts f
             JOIN search_index_entries e ON e.rowid = f.rowid
             WHERE f.search_index_fts MATCH ?1
               AND e.account_scope = ?2
               AND e.generation = ?3
             LIMIT ?4",
        )
        .map_err(|_| storage_error())?;
    let rows = statement
        .query_map(
            params![
                phrase,
                account,
                generation,
                (FTS_CANDIDATE_LIMIT + 1) as i64
            ],
            |row| row.get::<_, i64>(0),
        )
        .map_err(|_| storage_error())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|_| storage_error())
}

fn build_query_sql(
    candidate_rowids: Option<&[i64]>,
    exclude_generations: &[i64],
    filter: Option<SearchFilter>,
    has_after: bool,
) -> String {
    let rowid_clause = match candidate_rowids {
        Some(rowids) => {
            let joined = rowids
                .iter()
                .map(i64::to_string)
                .collect::<Vec<_>>()
                .join(",");
            format!("AND rowid IN ({joined})")
        }
        None => String::new(),
    };
    let exclude_clause = if exclude_generations.is_empty() {
        String::new()
    } else {
        let joined = exclude_generations
            .iter()
            .map(i64::to_string)
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "AND NOT EXISTS (SELECT 1 FROM search_index_entries b WHERE b.account_scope = search_index_entries.account_scope AND b.generation IN ({joined}) AND b.entry_id = search_index_entries.entry_id)"
        )
    };
    let filter_sql = filter.map_or(String::new(), |value| filter_clause(value).to_owned());
    let (after_clause, limit_param) = if has_after {
        (
            "AND COALESCE(modified_at, -1) <= ?4 AND (COALESCE(modified_at, -1) < ?4 OR (COALESCE(modified_at, -1) = ?4 AND entry_id > ?5))",
            "?6",
        )
    } else {
        ("", "?4")
    };
    format!(
        "SELECT {ROW_COLUMNS} FROM search_index_entries
         WHERE account_scope = ?1 AND generation = ?2
           {rowid_clause}
           {exclude_clause}
           AND folded_name LIKE '%' || ?3 || '%' ESCAPE '\\'
           {filter_sql}
           {after_clause}
         ORDER BY COALESCE(modified_at, -1) DESC, entry_id ASC
         LIMIT {limit_param}"
    )
}

fn execute_page_query(
    conn: &rusqlite::Connection,
    sql: &str,
    account: &str,
    generation: i64,
    escaped_pattern: &str,
    after: Option<(i64, &str)>,
    limit: i64,
) -> Result<Vec<RawEntryRow>, DomainError> {
    let mut statement = conn.prepare(sql).map_err(|_| storage_error())?;
    let map_row = |row: &rusqlite::Row<'_>| {
        Ok(RawEntryRow {
            entry_id: row.get(0)?,
            parent_id: row.get(1)?,
            display_name: row.get(2)?,
            folded_name: row.get(3)?,
            entry_kind: row.get(4)?,
            category: row.get(5)?,
            size_bytes: row.get(6)?,
            modified_at_ms: row.get(7)?,
            created_at_ms: row.get(8)?,
            starred: row.get(9)?,
        })
    };
    let rows = match after {
        Some((after_time, after_id)) => statement.query_map(
            params![
                account,
                generation,
                escaped_pattern,
                after_time,
                after_id,
                limit
            ],
            map_row,
        ),
        None => statement.query_map(
            params![account, generation, escaped_pattern, limit],
            map_row,
        ),
    }
    .map_err(|_| storage_error())?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|_| storage_error())
}

impl SqliteTransferStore {
    pub(super) fn store_facet_entries(
        &self,
        account: &str,
        facet: mypikpak_domain::drive::DriveFacet,
        created_after_ms: Option<i64>,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        let account = account.to_owned();
        self.call_search_read(move |conn| {
            let Some(generation) = selected_generation(conn, &account)? else { return Ok(Vec::new()); };
            let predicate = match facet {
                mypikpak_domain::drive::DriveFacet::Starred => "starred = 1",
                mypikpak_domain::drive::DriveFacet::Recent => "created_at >= ?3",
            };
            let sql = format!("SELECT {ROW_COLUMNS} FROM search_index_entries WHERE account_scope=?1 AND generation=?2 AND {predicate}");
            let mut statement = conn.prepare(&sql).map_err(|_| storage_error())?;
            let map = |row: &rusqlite::Row<'_>| Ok(RawEntryRow {
                entry_id: row.get(0)?, parent_id: row.get(1)?, display_name: row.get(2)?,
                folded_name: row.get(3)?, entry_kind: row.get(4)?, category: row.get(5)?,
                size_bytes: row.get(6)?, modified_at_ms: row.get(7)?, created_at_ms: row.get(8)?, starred: row.get(9)?,
            });
            let raw = match facet {
                mypikpak_domain::drive::DriveFacet::Starred => statement.query_map(params![account, generation], map),
                mypikpak_domain::drive::DriveFacet::Recent => statement.query_map(params![account, generation, created_after_ms.unwrap_or(i64::MIN)], map),
            }.map_err(|_| storage_error())?.collect::<Result<Vec<_>, _>>().map_err(|_| storage_error())?;
            raw.into_iter().map(|raw| Ok(IndexedRow {
                entry_id: raw.entry_id, parent_id: raw.parent_id, display_name: raw.display_name,
                folded_name: raw.folded_name, entry_kind: kind_from(&raw.entry_kind)?,
                category: category_from(&raw.category).map_err(|_| storage_error())?,
                size_bytes: raw.size_bytes.map(|value| value.max(0) as u64),
                modified_at_ms: raw.modified_at_ms, created_at_ms: raw.created_at_ms,
                starred: raw.starred != 0, location_label: String::new(),
            })).collect()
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
                    |row| {
                        Ok(RawEntryRow {
                            entry_id: row.get(0)?,
                            parent_id: row.get(1)?,
                            display_name: row.get(2)?,
                            folded_name: row.get(3)?,
                            entry_kind: row.get(4)?,
                            category: row.get(5)?,
                            size_bytes: row.get(6)?,
                            modified_at_ms: row.get(7)?,
                            created_at_ms: row.get(8)?,
                            starred: row.get(9)?,
                        })
                    },
                )
                .optional()
                .map_err(|_| storage_error())?;
            raw.map(|raw| {
                Ok(IndexedRow {
                    entry_id: raw.entry_id,
                    parent_id: raw.parent_id,
                    display_name: raw.display_name,
                    folded_name: raw.folded_name,
                    entry_kind: kind_from(&raw.entry_kind)?,
                    category: category_from(&raw.category).map_err(|_| storage_error())?,
                    size_bytes: raw.size_bytes.map(|value| value.max(0) as u64),
                    modified_at_ms: raw.modified_at_ms,
                    created_at_ms: raw.created_at_ms,
                    starred: raw.starred != 0,
                    location_label: String::new(),
                })
            })
            .transpose()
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
                .query_map(params![account, generation, parent_id], |row| {
                    Ok(RawEntryRow {
                        entry_id: row.get(0)?,
                        parent_id: row.get(1)?,
                        display_name: row.get(2)?,
                        folded_name: row.get(3)?,
                        entry_kind: row.get(4)?,
                        category: row.get(5)?,
                        size_bytes: row.get(6)?,
                        modified_at_ms: row.get(7)?,
                        created_at_ms: row.get(8)?,
                        starred: row.get(9)?,
                    })
                })
                .map_err(|_| storage_error())?;
            rows.map(|row| {
                let raw = row.map_err(|_| storage_error())?;
                Ok(IndexedRow {
                    entry_id: raw.entry_id,
                    parent_id: raw.parent_id,
                    display_name: raw.display_name,
                    folded_name: raw.folded_name,
                    entry_kind: kind_from(&raw.entry_kind)?,
                    category: category_from(&raw.category).map_err(|_| storage_error())?,
                    size_bytes: raw.size_bytes.map(|value| value.max(0) as u64),
                    modified_at_ms: raw.modified_at_ms,
                    created_at_ms: raw.created_at_ms,
                    starred: raw.starred != 0,
                    location_label: String::new(),
                })
            })
            .collect()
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
            let Some(generation) = selected_generation(conn, &account)? else { return Ok(()); };
            conn.execute(
                "INSERT INTO search_folder_coverage(account_scope, generation, parent_id, complete, last_reconciled_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(account_scope, generation, parent_id) DO UPDATE SET
                   complete = excluded.complete, last_reconciled_at = excluded.last_reconciled_at",
                params![account, generation, parent, i64::from(complete), last_reconciled_at_ms],
            ).map_err(|_| storage_error())?;
            Ok(())
        })
    }
    #[allow(clippy::too_many_arguments)]
    fn search_query_page(
        conn: &rusqlite::Connection,
        account: &str,
        generation: i64,
        exclude_generations: &[i64],
        folded_keyword: &str,
        filter: Option<SearchFilter>,
        after: Option<(i64, &str)>,
        limit: u64,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        let limit = i64::try_from(limit).map_err(|_| storage_error())?;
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
        let escaped_pattern = escape_like_pattern(folded_keyword);

        let candidate_rowids = if folded_keyword.chars().count() >= 3 {
            let candidates = fetch_fts_candidates(conn, account, generation, folded_keyword)?;
            if candidates.is_empty() {
                return Ok(Vec::new());
            }
            if candidates.len() <= FTS_CANDIDATE_LIMIT {
                Some(candidates)
            } else {
                // Dense keyword (> 5000 candidates): fall back to ordered scan.
                None
            }
        } else {
            None
        };

        let sql = build_query_sql(
            candidate_rowids.as_deref(),
            exclude_generations,
            filter,
            after.is_some(),
        );
        let raw_rows = execute_page_query(
            conn,
            &sql,
            account,
            generation,
            &escaped_pattern,
            after,
            limit,
        )?;

        let parent_ids: Vec<Option<String>> =
            raw_rows.iter().map(|row| row.parent_id.clone()).collect();
        let labels = resolve_location_labels(conn, account, generation, &parent_ids)?;

        let mut out = Vec::with_capacity(raw_rows.len());
        for (raw, location_label) in raw_rows.into_iter().zip(labels) {
            out.push(IndexedRow {
                entry_id: raw.entry_id,
                parent_id: raw.parent_id,
                display_name: raw.display_name,
                folded_name: raw.folded_name,
                entry_kind: kind_from(&raw.entry_kind)?,
                category: category_from(&raw.category).map_err(|_| storage_error())?,
                size_bytes: raw.size_bytes.map(|value| value.max(0) as u64),
                modified_at_ms: raw.modified_at_ms,
                created_at_ms: raw.created_at_ms,
                starred: raw.starred != 0,
                location_label,
            });
        }
        Ok(out)
    }

    pub(super) fn store_query_page(
        &self,
        account: &str,
        generation: i64,
        folded_keyword: &str,
        filter: Option<SearchFilter>,
        after: Option<(i64, &str)>,
        limit: u64,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        let account = account.to_owned();
        let folded = folded_keyword.to_owned();
        let after = after.map(|(time, id)| (time, id.to_owned()));
        self.call_search_read(move |conn| {
            Self::search_query_page(
                conn,
                &account,
                generation,
                &[],
                &folded,
                filter,
                after.as_ref().map(|(time, id)| (*time, id.as_str())),
                limit,
            )
        })
    }

    pub(super) fn store_query_generations(
        &self,
        account: &str,
        generations: &[i64],
        folded_keyword: &str,
        filter: Option<SearchFilter>,
        after: Option<(i64, &str)>,
        limit: u64,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        if generations.is_empty() {
            return Ok(Vec::new());
        }
        let account = account.to_owned();
        let generations = generations.to_vec();
        let folded = folded_keyword.to_owned();
        let after = after.map(|(time, id)| (time, id.to_owned()));
        self.call_search_read(move |conn| {
            if generations.len() == 1 {
                return Self::search_query_page(
                    conn,
                    &account,
                    generations[0],
                    &[],
                    &folded,
                    filter,
                    after.as_ref().map(|(time, id)| (*time, id.as_str())),
                    limit,
                );
            }
            let mut merged = Vec::new();
            for (idx, &generation) in generations.iter().enumerate() {
                let rows = Self::search_query_page(
                    conn,
                    &account,
                    generation,
                    &generations[..idx],
                    &folded,
                    filter,
                    after.as_ref().map(|(time, id)| (*time, id.as_str())),
                    limit,
                )?;
                merged.extend(rows);
            }
            merged.sort_by(|a, b| {
                b.modified_at_ms
                    .unwrap_or(-1)
                    .cmp(&a.modified_at_ms.unwrap_or(-1))
                    .then_with(|| a.entry_id.cmp(&b.entry_id))
            });
            merged.truncate(limit as usize);
            Ok(merged)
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
                .query_map(params![account, generation, parent_id], |row| {
                    Ok(RawEntryRow {
                        entry_id: row.get(0)?,
                        parent_id: row.get(1)?,
                        display_name: row.get(2)?,
                        folded_name: row.get(3)?,
                        entry_kind: row.get(4)?,
                        category: row.get(5)?,
                        size_bytes: row.get(6)?,
                        modified_at_ms: row.get(7)?,
                        created_at_ms: row.get(8)?,
                        starred: row.get(9)?,
                    })
                })
                .map_err(|_| storage_error())?;
            let raw_rows = rows
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| storage_error())?;
            let mut out = Vec::with_capacity(raw_rows.len());
            for raw in raw_rows {
                out.push(IndexedRow {
                    entry_id: raw.entry_id,
                    parent_id: raw.parent_id,
                    display_name: raw.display_name,
                    folded_name: raw.folded_name,
                    entry_kind: kind_from(&raw.entry_kind)?,
                    category: category_from(&raw.category).map_err(|_| storage_error())?,
                    size_bytes: raw.size_bytes.map(|value| value.max(0) as u64),
                    modified_at_ms: raw.modified_at_ms,
                    created_at_ms: raw.created_at_ms,
                    starred: raw.starred != 0,
                    location_label: String::new(),
                });
            }
            Ok(out)
        })
    }
}

#[cfg(test)]
mod tests {
    use rusqlite::{Connection, params};

    use crate::migrations;

    use super::build_query_sql;

    #[test]
    fn explain_real_build_query_sql_uses_sort_index_range_for_cursor() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
        conn.execute(
            "INSERT INTO search_index_generations(account_scope, generation, state, coverage, started_at)
             VALUES ('acc', 1, 'active', 'complete', 1)",
            [],
        )
        .unwrap();
        {
            let tx = conn.transaction().unwrap();
            let mut stmt = tx
                .prepare(
                    "INSERT INTO search_index_entries(account_scope, generation, entry_id,
                       parent_id, display_name, folded_name, entry_kind, category, modified_at)
                     VALUES ('acc', 1, ?1, NULL, ?2, ?2, 'file', 'doc', ?3)",
                )
                .unwrap();
            for i in 0..50_000i64 {
                stmt.execute(params![format!("id-{i:05}"), format!("ab-item-{i:05}"), i])
                    .unwrap();
            }
            drop(stmt);
            tx.commit().unwrap();
        }
        conn.execute_batch("ANALYZE;").unwrap();

        let first_page_sql = format!(
            "EXPLAIN QUERY PLAN {}",
            build_query_sql(None, &[], None, false)
        );
        let first_details: Vec<String> = conn
            .prepare(&first_page_sql)
            .unwrap()
            .query_map(params!["acc", 1i64, "ab", 50i64], |row| {
                row.get::<_, String>(3)
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let first_joined = first_details.join(" | ");
        assert!(
            first_joined.contains("idx_search_entries_sort"),
            "expected idx_search_entries_sort in first page plan, got: {first_joined}"
        );
        assert!(
            !first_joined
                .to_ascii_uppercase()
                .contains("TEMP B-TREE FOR ORDER BY"),
            "unexpected temp B-tree for ORDER BY: {first_joined}"
        );

        let cursor_sql = format!(
            "EXPLAIN QUERY PLAN {}",
            build_query_sql(None, &[], None, true)
        );
        let cursor_details: Vec<String> = conn
            .prepare(&cursor_sql)
            .unwrap()
            .query_map(
                params!["acc", 1i64, "ab", 25_000i64, "id-25000", 50i64],
                |row| row.get::<_, String>(3),
            )
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let cursor_joined = cursor_details.join(" | ");
        assert!(
            cursor_joined.contains("idx_search_entries_sort"),
            "expected idx_search_entries_sort in cursor plan, got: {cursor_joined}"
        );
        assert!(
            !cursor_joined
                .to_ascii_uppercase()
                .contains("TEMP B-TREE FOR ORDER BY"),
            "unexpected temp B-tree for ORDER BY in cursor plan: {cursor_joined}"
        );
        // M7A-IR-06: the redundant `COALESCE(modified_at, -1) <= ?4` bound gives
        // SQLite a range constraint on the sort index (`>?` in DESC index order).
        assert!(
            cursor_joined
                .contains("idx_search_entries_sort (account_scope=? AND generation=? AND <expr>")
                || cursor_joined.contains("<?")
                || cursor_joined.contains(">?"),
            "expected range constraint on idx_search_entries_sort, got: {cursor_joined}"
        );
    }
}
