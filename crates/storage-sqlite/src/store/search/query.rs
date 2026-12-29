use rusqlite::{params, params_from_iter, types::Value};

use mypikpak_core::search::{escape_like_pattern, keyword_variants, ports::IndexedRow};
use mypikpak_domain::{error::DomainError, limits, search::SearchFilter};

use crate::store::{SqliteTransferStore, category_from};

use super::{
    labels::resolve_location_labels,
    rows::{ROW_COLUMNS, filter_clause, kind_from, newest_first_key, storage_error},
};

pub(in crate::store) fn selected_generation(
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
    (location_label, ancestor_ids): (String, Vec<String>),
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
        ancestor_ids,
    })
}

/// One query's folded keyword and its SC-C1 variants in raw and
/// `LIKE`-escaped form, computed once next to the candidate lookup.
pub(super) struct KeywordPattern {
    folded: String,
    variants: Vec<String>,
    escaped: Vec<String>,
}

impl KeywordPattern {
    pub(super) fn new(folded_keyword: &str) -> Self {
        let variants = keyword_variants(folded_keyword);
        let escaped = variants
            .iter()
            .map(|variant| escape_like_pattern(variant))
            .collect();
        Self {
            folded: folded_keyword.to_owned(),
            variants,
            escaped,
        }
    }

    pub(super) fn folded(&self) -> &str {
        &self.folded
    }

    pub(super) fn variants(&self) -> &[String] {
        &self.variants
    }

    pub(super) fn is_multi_variant(&self) -> bool {
        self.escaped.len() > 1
    }

    fn escaped_single(&self) -> &str {
        self.escaped.first().map_or("", String::as_str)
    }

    pub(super) fn like_param(&self) -> String {
        if self.is_multi_variant() {
            json_string_array(&self.escaped)
        } else {
            self.escaped_single().to_owned()
        }
    }
}

fn json_string_array(values: &[String]) -> String {
    let mut out = String::from("[");
    for (index, value) in values.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push('"');
        for ch in value.chars() {
            match ch {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                ch if (ch as u32) < 0x20 => {
                    out.push_str(&format!("\\u{:04x}", ch as u32));
                }
                ch => out.push(ch),
            }
        }
        out.push('"');
    }
    out.push(']');
    out
}

/// The row filters shared by every keyword page statement: hidden generations,
/// the SC-C2 name match and the category filter, in that order.
pub(super) fn row_filters_sql(
    exclude_generations: &[i64],
    filter: Option<SearchFilter>,
    pattern: &KeywordPattern,
) -> String {
    format!(
        "{}\n           {}\n           {}",
        exclude_generations_clause(exclude_generations),
        name_filter_sql(pattern),
        filter.map_or("", filter_clause)
    )
}

fn name_filter_sql(pattern: &KeywordPattern) -> &'static str {
    if pattern.is_multi_variant() {
        "AND EXISTS (SELECT 1 FROM json_each(?3) AS variants WHERE folded_name LIKE '%' || variants.value || '%' ESCAPE '\\')"
    } else {
        "AND folded_name LIKE '%' || ?3 || '%' ESCAPE '\\'"
    }
}

fn fts_phrase(variants: &[String]) -> String {
    variants
        .iter()
        .map(|variant| format!("\"{}\"", variant.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" OR ")
}

const FTS_CANDIDATE_SQL: &str = r#"
    SELECT e.rowid
    FROM search_index_fts f
    JOIN search_index_entries e ON e.rowid = f.rowid
    WHERE f.search_index_fts MATCH ?1
      AND e.account_scope = ?2
      AND e.generation = ?3
    LIMIT ?4"#;

fn fetch_fts_candidates(
    conn: &rusqlite::Connection,
    account: &str,
    generation: i64,
    variants: &[String],
) -> Result<Vec<i64>, DomainError> {
    let phrase = fts_phrase(variants);
    let mut statement = conn
        .prepare(FTS_CANDIDATE_SQL)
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
    pattern: &KeywordPattern,
) -> Result<Option<Vec<i64>>, DomainError> {
    let kw_chars = pattern.folded().chars().count();
    if kw_chars >= 3 {
        let candidates = fetch_fts_candidates(conn, account, generation, pattern.variants())?;
        if candidates.len() <= limits::SEARCH_FTS_CANDIDATE_LIMIT {
            Ok(Some(candidates))
        } else {
            Ok(None)
        }
    } else if kw_chars >= 1 {
        let candidates =
            fetch_name_index_candidates(conn, account, generation, pattern.escaped_single())?;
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

pub(super) fn candidate_rowids_json(rowids: &[i64]) -> String {
    format!(
        "[{}]",
        rowids
            .iter()
            .map(i64::to_string)
            .collect::<Vec<_>>()
            .join(",")
    )
}

/// FB-09b: bounded candidates are joined from a JSON rowid array and looked up
/// by rowid primary key. Embedding `rowid IN (literal list)` made SQLite scan
/// the whole `(account_scope, generation)` index range and test the list per
/// row (0.5 s warm, 6.6 s cold for 792 candidates on the real 1.07 M-row index).
pub(super) fn build_query_sql(
    candidate_rowids: Option<&[i64]>,
    exclude_generations: &[i64],
    filter: Option<SearchFilter>,
    has_after: bool,
    pattern: &KeywordPattern,
) -> String {
    let row_filters = row_filters_sql(exclude_generations, filter, pattern);
    let (after_clause, limit_param, candidate_param) = if has_after {
        (
            "AND COALESCE(modified_at, -1) <= ?4 AND (COALESCE(modified_at, -1) < ?4 OR (COALESCE(modified_at, -1) = ?4 AND entry_id > ?5))",
            "?6",
            "?7",
        )
    } else {
        ("", "?4", "?5")
    };
    let from_clause = if candidate_rowids.is_some() {
        format!(
            "FROM json_each({candidate_param}) AS candidate_rowids
             CROSS JOIN search_index_entries
             ON search_index_entries.rowid = candidate_rowids.value"
        )
    } else {
        "FROM search_index_entries".to_owned()
    };
    format!(
        "SELECT {ROW_COLUMNS} {from_clause}
         WHERE account_scope = ?1 AND generation = ?2
           {row_filters}
           {after_clause}
         ORDER BY COALESCE(modified_at, -1) DESC, entry_id ASC
         LIMIT {limit_param}"
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn execute_page_query(
    conn: &rusqlite::Connection,
    sql: &str,
    account: &str,
    generation: i64,
    name_pattern: &str,
    after: Option<(i64, &str)>,
    limit: i64,
    candidate_rowids: Option<&[i64]>,
) -> Result<Vec<RawEntryRow>, DomainError> {
    let mut values = vec![
        Value::Text(account.to_owned()),
        Value::Integer(generation),
        Value::Text(name_pattern.to_owned()),
    ];
    if let Some((after_time, after_id)) = after {
        values.push(Value::Integer(after_time));
        values.push(Value::Text(after_id.to_owned()));
    }
    values.push(Value::Integer(limit));
    if let Some(rowids) = candidate_rowids {
        values.push(Value::Text(candidate_rowids_json(rowids)));
    }
    let mut statement = conn.prepare(sql).map_err(|_| storage_error())?;
    let rows = statement
        .query_map(params_from_iter(values), RawEntryRow::from_row)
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
        let pattern = KeywordPattern::new(folded_keyword);
        let candidate_rowids = collect_candidate_rowids(conn, account, generation, &pattern)?;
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
            &pattern,
        );
        let like_param = pattern.like_param();
        let raw_rows = execute_page_query(
            conn,
            &sql,
            account,
            generation,
            &like_param,
            after,
            limit,
            candidate_rowids.as_deref(),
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

    use super::{
        FTS_CANDIDATE_SQL, KeywordPattern, NAME_INDEX_CANDIDATE_SQL, build_query_sql, fts_phrase,
        name_filter_sql,
    };
    use crate::store::search::rows::ROW_COLUMNS;
    use crate::store::search::sorted_page::build_bounded_candidates_sql;
    use crate::store::search::{assert_bounded_rowid_lookup_plan, explain_query_plan};

    /// STU-B02 / FB-09b: production databases carry no `sqlite_stat1` (the store
    /// never runs ANALYZE). The FTS table must stay the outer loop: scan the
    /// MATCH result, then look every rowid up by primary key. If the planner
    /// ever flips to entries-outer it probes the FTS virtual table once per row
    /// (> 10 s at the 1.07 M-row real index).
    #[test]
    fn fts_candidate_query_scans_fts_first_then_rowid_lookup_without_analyze() {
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
                       display_name, folded_name, entry_kind, category, modified_at)
                     VALUES ('acc', 1, ?1, ?2, ?2, 'file', 'video', ?3)",
                )
                .unwrap();
            for i in 0..20_000i64 {
                stmt.execute(params![format!("id-{i:05}"), format!("海边视频-{i:05}"), i])
                    .unwrap();
            }
            drop(stmt);
            tx.commit().unwrap();
        }

        let joined = explain_query_plan(
            &conn,
            FTS_CANDIDATE_SQL,
            params![
                "\"海边视频\"".to_owned(),
                "acc",
                1i64,
                (mypikpak_domain::limits::SEARCH_FTS_CANDIDATE_LIMIT + 1) as i64
            ],
        );
        let fts_pos = joined.find("SCAN f VIRTUAL TABLE INDEX 0:M1");
        let rowid_pos = joined.find("SEARCH e USING INTEGER PRIMARY KEY (rowid=?)");
        assert!(
            fts_pos.is_some() && rowid_pos.is_some(),
            "expected FTS MATCH scan then rowid primary-key lookup, got: {joined}"
        );
        assert!(
            fts_pos < rowid_pos,
            "FTS virtual table must be the outer loop, got: {joined}"
        );
        assert!(
            !joined.contains("idx_search_entries_parent"),
            "candidate query must not scan entries and probe FTS per row: {joined}"
        );
    }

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

    /// FB-09b / STU-B02: a bounded candidate set must be fetched by rowid
    /// primary key from the JSON list, never by scanning the generation range
    /// and testing `rowid IN (...)` per row (measured 0.5 s warm / 6.6 s cold
    /// for 792 candidates on the real 1.07 M-row index without ANALYZE).
    #[test]
    fn bounded_candidate_query_looks_up_each_rowid_by_primary_key_without_analyze() {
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
                       display_name, folded_name, entry_kind, category, modified_at)
                     VALUES ('acc', 1, ?1, ?2, ?2, 'file', 'video', ?3)",
                )
                .unwrap();
            for i in 0..20_000i64 {
                stmt.execute(params![format!("id-{i:05}"), format!("1080p-{i:05}"), i])
                    .unwrap();
            }
            drop(stmt);
            tx.commit().unwrap();
        }

        for has_after in [false, true] {
            let pattern = KeywordPattern::new("1080");
            let sql = build_query_sql(Some(&[1, 2, 3]), &[], None, has_after, &pattern);
            let mut values: Vec<rusqlite::types::Value> = vec![
                rusqlite::types::Value::Text("acc".to_owned()),
                rusqlite::types::Value::Integer(1),
                rusqlite::types::Value::Text("1080".to_owned()),
            ];
            if has_after {
                values.push(rusqlite::types::Value::Integer(0));
                values.push(rusqlite::types::Value::Text("id-00000".to_owned()));
            }
            values.push(rusqlite::types::Value::Integer(50));
            values.push(rusqlite::types::Value::Text("[1,2,3]".to_owned()));
            let joined = explain_query_plan(&conn, &sql, rusqlite::params_from_iter(values));
            assert_bounded_rowid_lookup_plan(&joined);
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

        let pattern = KeywordPattern::new("ab");
        let first_page_sql = format!(
            "EXPLAIN QUERY PLAN {}",
            build_query_sql(None, &[], None, false, &pattern)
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
            build_query_sql(None, &[], None, true, &pattern)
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

    /// SC-C2: a one-variant keyword keeps the exact pre-SC-C SQL bytes for
    /// both the unbounded and bounded final filters.
    #[test]
    fn sc_c2_single_variant_sql_is_unchanged() {
        let pattern = KeywordPattern::new("stars");
        assert!(!pattern.is_multi_variant());
        assert_eq!(pattern.like_param(), "stars");
        assert_eq!(
            fts_phrase(pattern.variants()),
            "\"stars\"",
            "single FTS phrase is unchanged"
        );
        assert_eq!(
            name_filter_sql(&pattern),
            "AND folded_name LIKE '%' || ?3 || '%' ESCAPE '\\'"
        );
        let legacy_query = format!(
            "SELECT {ROW_COLUMNS} FROM json_each(?5) AS candidate_rowids\n             CROSS JOIN search_index_entries\n             ON search_index_entries.rowid = candidate_rowids.value\n         WHERE account_scope = ?1 AND generation = ?2\n           \n           AND folded_name LIKE '%' || ?3 || '%' ESCAPE '\\'\n           \n           \n         ORDER BY COALESCE(modified_at, -1) DESC, entry_id ASC\n         LIMIT ?4"
        );
        assert_eq!(
            build_query_sql(Some(&[1, 2, 3]), &[], None, false, &pattern),
            legacy_query
        );
        let legacy_bounded = format!(
            "SELECT {ROW_COLUMNS} FROM json_each(?4) AS candidate_rowids\n         CROSS JOIN search_index_entries\n         ON search_index_entries.rowid = candidate_rowids.value\n         WHERE account_scope = ?1 AND generation = ?2\n           \n           AND folded_name LIKE '%' || ?3 || '%' ESCAPE '\\'\n           "
        );
        assert_eq!(
            build_bounded_candidates_sql(&[], None, &pattern),
            legacy_bounded
        );
    }

    /// SC-C2: a multi-variant keyword still drives FTS first and fetches the
    /// bounded candidates by rowid primary key; the unbounded path keeps the
    /// sort index.
    #[test]
    fn sc_c2_plan_uses_fts_and_rowid_lookup() {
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
                       display_name, folded_name, entry_kind, category, modified_at)
                     VALUES ('acc', 1, ?1, ?2, ?2, 'file', 'video', ?3)",
                )
                .unwrap();
            for i in 0..20_000i64 {
                stmt.execute(params![
                    format!("id-{i:05}"),
                    format!("stars-299 clip-{i:05}"),
                    i
                ])
                .unwrap();
            }
            drop(stmt);
            tx.commit().unwrap();
        }

        let pattern = KeywordPattern::new("stars299");
        assert!(pattern.is_multi_variant());
        let phrase = fts_phrase(pattern.variants());
        assert!(
            phrase.contains(" OR "),
            "multi phrase joins variants: {phrase}"
        );
        let joined = explain_query_plan(
            &conn,
            FTS_CANDIDATE_SQL,
            params![
                phrase,
                "acc",
                1i64,
                (mypikpak_domain::limits::SEARCH_FTS_CANDIDATE_LIMIT + 1) as i64
            ],
        );
        let fts_pos = joined.find("SCAN f VIRTUAL TABLE INDEX 0:M1");
        let rowid_pos = joined.find("SEARCH e USING INTEGER PRIMARY KEY (rowid=?)");
        assert!(
            fts_pos.is_some() && rowid_pos.is_some() && fts_pos < rowid_pos,
            "expected FTS MATCH scan then rowid primary-key lookup, got: {joined}"
        );

        let bounded_sql = build_query_sql(Some(&[1, 2, 3]), &[], None, false, &pattern);
        let bounded_joined = explain_query_plan(
            &conn,
            &bounded_sql,
            params!["acc", 1i64, pattern.like_param(), 50i64, "[1,2,3]"],
        );
        assert_bounded_rowid_lookup_plan(&bounded_joined);

        let unbounded_sql = build_query_sql(None, &[], None, false, &pattern);
        let unbounded_joined = explain_query_plan(
            &conn,
            &unbounded_sql,
            params!["acc", 1i64, pattern.like_param(), 50i64],
        );
        assert!(
            unbounded_joined.contains("idx_search_entries_sort"),
            "unbounded multi-variant filter still rides the sort index, got: {unbounded_joined}"
        );
    }
}
