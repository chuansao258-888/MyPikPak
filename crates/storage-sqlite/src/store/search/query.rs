use rusqlite::params;

use mypikpak_core::search::{escape_like_pattern, ports::IndexedRow};
use mypikpak_domain::{error::DomainError, limits, search::SearchFilter};

use crate::store::{SqliteTransferStore, category_from};

use super::{
    labels::resolve_location_labels,
    rows::{ROW_COLUMNS, filter_clause, kind_from, newest_first_key, storage_error},
};

pub(super) fn selected_generation(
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

pub(super) struct RawEntryRow {
    pub(super) entry_id: String,
    pub(super) parent_id: Option<String>,
    pub(super) display_name: String,
    pub(super) folded_name: String,
    pub(super) entry_kind: String,
    pub(super) category: String,
    pub(super) size_bytes: Option<i64>,
    pub(super) content_hash: Option<String>,
    pub(super) modified_at_ms: Option<i64>,
    pub(super) created_at_ms: Option<i64>,
    pub(super) starred: i64,
    pub(super) width: Option<u32>,
    pub(super) height: Option<u32>,
}

impl RawEntryRow {
    pub(super) fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            entry_id: row.get(0)?,
            parent_id: row.get(1)?,
            display_name: row.get(2)?,
            folded_name: row.get(3)?,
            entry_kind: row.get(4)?,
            category: row.get(5)?,
            size_bytes: row.get(6)?,
            content_hash: row.get(7)?,
            modified_at_ms: row.get(8)?,
            created_at_ms: row.get(9)?,
            starred: row.get(10)?,
            width: row.get(11)?,
            height: row.get(12)?,
        })
    }
}

pub(super) fn raw_to_indexed(
    raw: RawEntryRow,
    location_label: String,
) -> Result<IndexedRow, DomainError> {
    Ok(IndexedRow {
        width: raw.width,
        height: raw.height,
        entry_id: raw.entry_id,
        parent_id: raw.parent_id,
        display_name: raw.display_name,
        folded_name: raw.folded_name,
        entry_kind: kind_from(&raw.entry_kind)?,
        category: category_from(&raw.category).map_err(|_| storage_error())?,
        size_bytes: raw.size_bytes.map(|value| value.max(0) as u64),
        content_hash: raw.content_hash,
        modified_at_ms: raw.modified_at_ms,
        created_at_ms: raw.created_at_ms,
        starred: raw.starred != 0,
        location_label,
    })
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
                (limits::SEARCH_FTS_CANDIDATE_LIMIT + 1) as i64
            ],
            |row| row.get::<_, i64>(0),
        )
        .map_err(|_| storage_error())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|_| storage_error())
}

// PERF-F14: `INDEXED BY` forces the covering name index; a LIKE '%kw%' probe
// cannot seek it, but scanning the (account_scope, generation) index range
// beats a full table scan when the keyword is 1-2 characters (below the FTS5
// trigram token length).
const NAME_INDEX_CANDIDATE_SQL: &str = r#"
    SELECT rowid FROM search_index_entries INDEXED BY search_index_entries_name
    WHERE account_scope = ?1 AND generation = ?2
      AND folded_name LIKE '%' || ?3 || '%' ESCAPE '\'
    LIMIT ?4"#;

fn fetch_name_index_candidates(
    conn: &rusqlite::Connection,
    account: &str,
    generation: i64,
    escaped_pattern: &str,
) -> Result<Vec<i64>, DomainError> {
    let mut statement = conn
        .prepare(NAME_INDEX_CANDIDATE_SQL)
        .map_err(|_| storage_error())?;
    let rows = statement
        .query_map(
            params![
                account,
                generation,
                escaped_pattern,
                (limits::SEARCH_FTS_CANDIDATE_LIMIT + 1) as i64
            ],
            |row| row.get::<_, i64>(0),
        )
        .map_err(|_| storage_error())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|_| storage_error())
}

pub(super) fn generation_is_live(
    conn: &rusqlite::Connection,
    account: &str,
    generation: i64,
) -> Result<bool, DomainError> {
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
    Ok(is_live == 1)
}

pub(super) fn collect_candidate_rowids(
    conn: &rusqlite::Connection,
    account: &str,
    generation: i64,
    folded_keyword: &str,
    escaped_pattern: &str,
) -> Result<Option<Vec<i64>>, DomainError> {
    let kw_chars = folded_keyword.chars().count();
    if kw_chars >= 3 {
        let candidates = fetch_fts_candidates(conn, account, generation, folded_keyword)?;
        if candidates.len() <= limits::SEARCH_FTS_CANDIDATE_LIMIT {
            Ok(Some(candidates))
        } else {
            Ok(None)
        }
    } else if kw_chars >= 1 {
        let candidates = fetch_name_index_candidates(conn, account, generation, escaped_pattern)?;
        if candidates.len() <= limits::SEARCH_FTS_CANDIDATE_LIMIT {
            Ok(Some(candidates))
        } else {
            Ok(None)
        }
    } else {
        Ok(None)
    }
}

pub(super) fn exclude_generations_clause(exclude_generations: &[i64]) -> String {
    if exclude_generations.is_empty() {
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
    }
}

pub(super) fn build_query_sql(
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
    let exclude_clause = exclude_generations_clause(exclude_generations);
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

pub(super) fn execute_page_query(
    conn: &rusqlite::Connection,
    sql: &str,
    account: &str,
    generation: i64,
    escaped_pattern: &str,
    after: Option<(i64, &str)>,
    limit: i64,
) -> Result<Vec<RawEntryRow>, DomainError> {
    let mut statement = conn.prepare(sql).map_err(|_| storage_error())?;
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
            RawEntryRow::from_row,
        ),
        None => statement.query_map(
            params![account, generation, escaped_pattern, limit],
            RawEntryRow::from_row,
        ),
    }
    .map_err(|_| storage_error())?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|_| storage_error())
}

impl SqliteTransferStore {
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
        if !generation_is_live(conn, account, generation)? {
            return Ok(Vec::new());
        }
        let escaped_pattern = escape_like_pattern(folded_keyword);
        let candidate_rowids =
            collect_candidate_rowids(conn, account, generation, folded_keyword, &escaped_pattern)?;
        if let Some(rowids) = candidate_rowids.as_ref()
            && rowids.is_empty()
        {
            return Ok(Vec::new());
        }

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
            // FB-20 / GATE-C1: staging rows are never search hits.
            if mypikpak_domain::drive::is_internal_staging_name(&raw.display_name) {
                continue;
            }
            out.push(raw_to_indexed(raw, location_label)?);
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
            merged.sort_by(|a, b| newest_first_key(a).cmp(&newest_first_key(b)));
            merged.truncate(limit as usize);
            Ok(merged)
        })
    }
}

#[cfg(test)]
mod tests {
    use mypikpak_core::search::escape_like_pattern;
    use rusqlite::{Connection, params};

    use crate::migrations;

    use super::{NAME_INDEX_CANDIDATE_SQL, build_query_sql};

    /// SRC-B02: the 1-2 character candidate query must ride the covering name
    /// index. Measured on the same scale as the latency contract (50 000 rows in
    /// one generation, so the plan is the one the planner picks at 1 M, not an
    /// artefact of a tiny table). The 1 M warm threshold itself is opt-in:
    /// `crates/storage-sqlite/tests/search_name_index.rs`.
    #[test]
    fn name_index_candidate_query_uses_covering_name_index_on_50k_rows() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
        conn.execute(
            "INSERT INTO search_index_generations(account_scope, generation, state, coverage, started_at)
             VALUES ('acc', 1, 'active', 'complete', 1)",
            [],
        )
        .unwrap();
        let tx = conn.transaction().unwrap();
        let mut stmt = tx
            .prepare(
                "INSERT INTO search_index_entries(account_scope, generation, entry_id,
                   display_name, folded_name, entry_kind, category, modified_at)
                 VALUES ('acc', 1, ?1, ?2, ?2, 'file', 'doc', ?3)",
            )
            .unwrap();
        for i in 0..50_000i64 {
            stmt.execute(params![format!("id-{i:05}"), format!("名称-{i:05}"), i])
                .unwrap();
        }
        drop(stmt);
        tx.commit().unwrap();
        conn.execute_batch("ANALYZE;").unwrap();

        for keyword in ["名", "名称"] {
            let details: Vec<String> = conn
                .prepare(&format!("EXPLAIN QUERY PLAN {NAME_INDEX_CANDIDATE_SQL}"))
                .unwrap()
                .query_map(
                    params![
                        "acc",
                        1i64,
                        escape_like_pattern(keyword),
                        (mypikpak_domain::limits::SEARCH_FTS_CANDIDATE_LIMIT + 1) as i64
                    ],
                    |row| row.get::<_, String>(3),
                )
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            let joined = details.join(" | ");
            assert!(
                joined.contains("USING COVERING INDEX search_index_entries_name"),
                "keyword {keyword:?} must ride the covering name index, got: {joined}"
            );
            assert!(
                !joined
                    .to_ascii_uppercase()
                    .contains("SCAN TABLE SEARCH_INDEX_ENTRIES "),
                "keyword {keyword:?} candidate plan must not scan the table: {joined}"
            );
        }
    }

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
