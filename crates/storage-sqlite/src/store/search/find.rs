//! CLI-R17 `find`: single read-pool pass over the active or building generation
//! keeping only `(sort_key, entry_id)` (Ruling 3, B5, B6), plus ordered batch
//! row loading with location labels.

use std::{
    cmp::{Ordering, Reverse},
    collections::{BinaryHeap, HashMap, HashSet},
};

use rusqlite::{OptionalExtension, params, params_from_iter, types::Value};

use mypikpak_core::search::{
    escape_like_pattern,
    ports::{FindHits, FindQuery, FindSortOrder, IndexedRow},
};
use mypikpak_domain::{error::DomainError, limits};

use crate::store::SqliteTransferStore;

use super::{
    labels::resolve_location_labels,
    query::{RawEntryRow, raw_to_indexed, selected_generation},
    rows::{filter_clause, storage_error},
};

#[derive(Clone, Debug, PartialEq, Eq)]
enum FindKey {
    Size(Reverse<u64>),
    Date(Reverse<i64>),
    Name(String),
}

impl Ord for FindKey {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Size(a), Self::Size(b)) => a.cmp(b),
            (Self::Date(a), Self::Date(b)) => a.cmp(b),
            (Self::Name(a), Self::Name(b)) => a.cmp(b),
            _ => Ordering::Equal,
        }
    }
}

impl PartialOrd for FindKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RankedId {
    key: FindKey,
    entry_id: String,
}

impl Ord for RankedId {
    fn cmp(&self, other: &Self) -> Ordering {
        self.key
            .cmp(&other.key)
            .then_with(|| self.entry_id.cmp(&other.entry_id))
    }
}

impl PartialOrd for RankedId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

const FOLDER_WALK_SQL: &str = "WITH RECURSIVE tree(id, depth) AS (\
    SELECT ?3, 0 \
    UNION ALL \
    SELECT e.entry_id, t.depth + 1 \
    FROM tree t \
    CROSS JOIN search_index_entries e INDEXED BY idx_search_entries_folder \
      ON e.parent_id = t.id \
    WHERE e.account_scope = ?1 \
      AND e.generation = ?2 \
      AND e.entry_kind = 'folder' \
      AND t.depth < ?4\
) SELECT id FROM tree LIMIT ?5";

fn append_find_filters(sql: &mut String, values: &mut Vec<Value>, query: &FindQuery) {
    if let Some(filter) = query.filter {
        sql.push(' ');
        sql.push_str(filter_clause(filter));
    }
    if let Some(min_size) = query.min_size_bytes {
        let index = values.len() + 1;
        sql.push_str(&format!(
            " AND size_bytes IS NOT NULL AND size_bytes >= ?{index}"
        ));
        values.push(Value::Integer(i64::try_from(min_size).unwrap_or(i64::MAX)));
    }
    if let Some(max_size) = query.max_size_bytes {
        let index = values.len() + 1;
        sql.push_str(&format!(
            " AND size_bytes IS NOT NULL AND size_bytes <= ?{index}"
        ));
        values.push(Value::Integer(i64::try_from(max_size).unwrap_or(i64::MAX)));
    }
    if let Some(older_ms) = query.older_than_ms {
        let index = values.len() + 1;
        sql.push_str(&format!(
            " AND modified_at IS NOT NULL AND modified_at < ?{index}"
        ));
        values.push(Value::Integer(older_ms));
    }
    if let Some(newer_ms) = query.newer_than_ms {
        let index = values.len() + 1;
        sql.push_str(&format!(
            " AND modified_at IS NOT NULL AND modified_at > ?{index}"
        ));
        values.push(Value::Integer(newer_ms));
    }
    if let Some(folded_name) = query.folded_name.as_deref()
        && !folded_name.is_empty()
    {
        let index = values.len() + 1;
        sql.push_str(&format!(" AND folded_name LIKE ?{index} ESCAPE '\\'"));
        values.push(Value::Text(name_like_pattern(folded_name)));
    }
}

// reuse-ignore: CLI control handler/adapter for build_find_sql; distinct from FindQuery
fn build_find_sql(account: &str, generation: i64, query: &FindQuery) -> (String, Vec<Value>) {
    let mut sql = String::from(
        "SELECT entry_id, parent_id, size_bytes, modified_at, folded_name
         FROM search_index_entries
         WHERE account_scope = ?1 AND generation = ?2",
    );
    let mut values = vec![Value::Text(account.to_owned()), Value::Integer(generation)];
    append_find_filters(&mut sql, &mut values, query);
    (sql, values)
}

fn build_folder_children_sql(
    account: &str,
    generation: i64,
    query: &FindQuery,
) -> (String, Vec<Value>) {
    let mut sql = String::from(
        "SELECT entry_id, parent_id, size_bytes, modified_at, folded_name
         FROM search_index_entries INDEXED BY idx_search_entries_parent
         WHERE account_scope = ?1 AND generation = ?2 AND parent_id = ?3",
    );
    let mut values = vec![
        Value::Text(account.to_owned()),
        Value::Integer(generation),
        Value::Null,
    ];
    append_find_filters(&mut sql, &mut values, query);
    (sql, values)
}

fn walk_subtree_folders(
    conn: &rusqlite::Connection,
    account: &str,
    generation: i64,
    folder_id: &str,
    walk_max: usize,
) -> Result<Option<Vec<String>>, DomainError> {
    if walk_max == 0 {
        return Ok(None);
    }
    let depth_limit = i64::try_from(limits::SEARCH_LOCATION_WALK_DEPTH_CAP).unwrap_or(64);
    let row_limit = i64::try_from(walk_max).unwrap_or(i64::MAX);
    let mut stmt = conn
        .prepare_cached(FOLDER_WALK_SQL)
        .map_err(|_| storage_error())?;
    let mut rows = stmt
        .query(params![
            account,
            generation,
            folder_id,
            depth_limit,
            row_limit
        ])
        .map_err(|_| storage_error())?;
    let mut folders = Vec::new();
    let mut seen = HashSet::new();
    while let Some(row) = rows.next().map_err(|_| storage_error())? {
        let id: String = row.get(0).map_err(|_| storage_error())?;
        if seen.insert(id.clone()) {
            folders.push(id);
        }
        if folders.len() >= walk_max {
            return Ok(None);
        }
    }
    Ok(Some(folders))
}

// reuse-ignore: converts * and ? wildcards to LIKE % and _ while escaping literals; non-wildcard inputs reuse escape_like_pattern
fn name_like_pattern(folded_name: &str) -> String {
    if !folded_name.contains(['*', '?']) {
        return format!("%{}%", escape_like_pattern(folded_name));
    }
    let mut out = String::with_capacity(folded_name.len());
    for ch in folded_name.chars() {
        match ch {
            '*' => out.push('%'),
            '?' => out.push('_'),
            '%' | '_' | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            other => out.push(other),
        }
    }
    out
}

fn is_descendant(
    conn: &rusqlite::Connection,
    account: &str,
    generation: i64,
    start_parent: Option<&str>,
    target_folder: &str,
    memo: &mut HashMap<String, bool>,
) -> Result<bool, DomainError> {
    let Some(start) = start_parent else {
        return Ok(false);
    };
    if start == target_folder {
        return Ok(true);
    }
    if let Some(&cached) = memo.get(start) {
        return Ok(cached);
    }
    let mut chain = Vec::new();
    let mut visited = HashSet::new();
    let mut current = Some(start.to_owned());
    let mut matched = false;
    for _ in 0..limits::SEARCH_LOCATION_WALK_DEPTH_CAP {
        let Some(id) = current.take() else {
            break;
        };
        if id == target_folder {
            matched = true;
            break;
        }
        if let Some(&cached) = memo.get(&id) {
            matched = cached;
            break;
        }
        if !visited.insert(id.clone()) {
            break;
        }
        chain.push(id.clone());
        let next: Option<Option<String>> = conn
            .prepare_cached(
                "SELECT parent_id FROM search_index_entries
                 WHERE account_scope = ?1 AND generation = ?2 AND entry_id = ?3",
            )
            .map_err(|_| storage_error())?
            .query_row(params![account, generation, id.as_str()], |row| row.get(0))
            .optional()
            .map_err(|_| storage_error())?;
        match next {
            Some(parent) => current = parent,
            None => break,
        }
    }
    for id in chain {
        memo.insert(id, matched);
    }
    Ok(matched)
}

fn sort_key(
    order: FindSortOrder,
    size_bytes: Option<i64>,
    modified_at_ms: Option<i64>,
    folded_name: String,
) -> FindKey {
    match order {
        FindSortOrder::Size => FindKey::Size(Reverse(size_bytes.unwrap_or(0).max(0) as u64)),
        FindSortOrder::Date => FindKey::Date(Reverse(modified_at_ms.unwrap_or(-1))),
        FindSortOrder::Name => FindKey::Name(folded_name),
    }
}

struct FindRanker {
    sort: FindSortOrder,
    cap: usize,
    use_heap: bool,
    keep_limit: usize,
    heap: BinaryHeap<RankedId>,
    list: Vec<RankedId>,
}

impl FindRanker {
    // reuse-ignore: constructor of FindRanker reading limits::SEARCH_FIND_HEAP_CAP_THRESHOLD
    fn new(sort: FindSortOrder, cap: usize) -> Self {
        Self {
            sort,
            cap,
            use_heap: cap < limits::SEARCH_FIND_HEAP_CAP_THRESHOLD,
            keep_limit: cap.saturating_add(1),
            heap: BinaryHeap::new(),
            list: Vec::new(),
        }
    }

    fn push(&mut self, row: &rusqlite::Row<'_>, entry_id: String) -> Result<(), DomainError> {
        let size_bytes: Option<i64> = row.get(2).map_err(|_| storage_error())?;
        let modified_at_ms: Option<i64> = row.get(3).map_err(|_| storage_error())?;
        let folded_name: String = if self.sort == FindSortOrder::Name {
            row.get(4).map_err(|_| storage_error())?
        } else {
            String::new()
        };
        let item = RankedId {
            key: sort_key(self.sort, size_bytes, modified_at_ms, folded_name),
            entry_id,
        };
        if self.use_heap {
            if self.heap.len() < self.keep_limit {
                self.heap.push(item);
            } else if let Some(worst) = self.heap.peek()
                && item < *worst
            {
                self.heap.pop();
                self.heap.push(item);
            }
        } else {
            self.list.push(item);
        }
        Ok(())
    }

    fn finish(mut self) -> FindHits {
        let mut ranked = if self.use_heap {
            self.heap.into_sorted_vec()
        } else {
            self.list.sort_unstable();
            self.list
        };
        let more = ranked.len() > self.cap;
        if more {
            ranked.truncate(self.cap);
        }
        let entry_ids = ranked.into_iter().map(|item| item.entry_id).collect();
        FindHits { entry_ids, more }
    }
}

fn find_ids_in_conn(
    conn: &rusqlite::Connection,
    account: &str,
    generation: i64,
    query: &FindQuery,
    folder_walk_max: usize,
) -> Result<FindHits, DomainError> {
    let mut ranker = FindRanker::new(query.sort, query.limit);

    if let Some(folder_id) = query.folder_id.as_deref()
        && let Some(folders) =
            walk_subtree_folders(conn, account, generation, folder_id, folder_walk_max)?
    {
        let (sql, mut values) = build_folder_children_sql(account, generation, query);
        let mut statement = conn.prepare(&sql).map_err(|_| storage_error())?;
        for parent_id in folders {
            values[2] = Value::Text(parent_id);
            let mut rows = statement
                .query(params_from_iter(values.iter()))
                .map_err(|_| storage_error())?;
            while let Some(row) = rows.next().map_err(|_| storage_error())? {
                let entry_id: String = row.get(0).map_err(|_| storage_error())?;
                if entry_id == folder_id {
                    continue;
                }
                ranker.push(row, entry_id)?;
            }
        }
        return Ok(ranker.finish());
    }

    let (sql, values) = build_find_sql(account, generation, query);
    let mut statement = conn.prepare(&sql).map_err(|_| storage_error())?;
    let mut rows = statement
        .query(params_from_iter(values.iter()))
        .map_err(|_| storage_error())?;
    let mut memo: HashMap<String, bool> = HashMap::new();
    while let Some(row) = rows.next().map_err(|_| storage_error())? {
        let entry_id: String = row.get(0).map_err(|_| storage_error())?;
        if let Some(folder_id) = query.folder_id.as_deref() {
            if entry_id == folder_id {
                continue;
            }
            let parent_id: Option<String> = row.get(1).map_err(|_| storage_error())?;
            if !is_descendant(
                conn,
                account,
                generation,
                parent_id.as_deref(),
                folder_id,
                &mut memo,
            )? {
                continue;
            }
        }
        ranker.push(row, entry_id)?;
    }
    Ok(ranker.finish())
}

impl SqliteTransferStore {
    // reuse-ignore: CLI control handler/adapter for store_find_ids; distinct from query_local
    pub(in crate::store::search) fn store_find_ids(
        &self,
        account: &str,
        query: &FindQuery,
    ) -> Result<Option<FindHits>, DomainError> {
        let account = account.to_owned();
        let query = query.clone();
        self.call_search_read(move |conn| {
            let Some(generation) = selected_generation(conn, &account)? else {
                return Ok(None);
            };
            find_ids_in_conn(
                conn,
                &account,
                generation,
                &query,
                limits::SEARCH_FIND_FOLDER_WALK_MAX,
            )
            .map(Some)
        })
    }

    pub(in crate::store::search) fn store_find_rows(
        &self,
        account: &str,
        entry_ids: &[String],
    ) -> Result<Vec<IndexedRow>, DomainError> {
        let raws = self.read_raw_entries_with_generation(account, entry_ids)?;
        if raws.is_empty() {
            return Ok(Vec::new());
        }
        let mut by_id: HashMap<String, RawEntryRow> = raws
            .into_iter()
            .map(|raw| (raw.entry_id.clone(), raw))
            .collect();
        let mut ordered = Vec::with_capacity(by_id.len());
        for id in entry_ids {
            if let Some(raw) = by_id.remove(id) {
                ordered.push(raw);
            }
        }
        let account = account.to_owned();
        self.call_search_read(move |conn| {
            let Some(generation) = selected_generation(conn, &account)? else {
                return Ok(Vec::new());
            };
            let parent_ids: Vec<Option<String>> =
                ordered.iter().map(|raw| raw.parent_id.clone()).collect();
            let labels = resolve_location_labels(conn, &account, generation, &parent_ids)?;
            ordered
                .into_iter()
                .zip(labels)
                .map(|(raw, label)| raw_to_indexed(raw, label))
                .collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::search::{
        active_generation_conn, explain_query_plan, sc_a6_parent_index_fixture,
    };
    use std::time::{Duration, Instant};

    #[test]
    fn cli_r17_find_has_its_plan_line() {
        let conn = sc_a6_parent_index_fixture();
        let query = FindQuery {
            folder_id: Some("d0".to_owned()),
            folded_name: Some("d0".to_owned()),
            filter: None,
            min_size_bytes: Some(10),
            max_size_bytes: None,
            older_than_ms: None,
            newer_than_ms: None,
            sort: FindSortOrder::Size,
            limit: 100,
        };
        let (sql, values) = build_find_sql("a", 1, &query);
        let plan = explain_query_plan(&conn, &sql, params_from_iter(values.iter()));
        assert!(
            plan.contains("search_index_entries")
                && plan.contains("account_scope=? AND generation=?"),
            "find must bind account_scope and generation on the primary key prefix: {plan}"
        );
        assert!(
            !plan.contains("SCAN search_index_entries"),
            "find must not full-scan across accounts/generations: {plan}"
        );

        let pattern_query = FindQuery {
            folded_name: Some("*.mkv".to_owned()),
            ..query
        };
        let (pat_sql, pat_values) = build_find_sql("a", 1, &pattern_query);
        let pat_plan = explain_query_plan(&conn, &pat_sql, params_from_iter(pat_values.iter()));
        assert!(
            pat_plan.contains("account_scope=? AND generation=?"),
            "pattern find must keep the same plan prefix: {pat_plan}"
        );
    }

    #[test]
    fn cli_r17_find_by_a_pattern() {
        let conn = active_generation_conn();
        for (id, name) in [
            ("1", "movie.mkv"),
            ("2", "movie.mkv.bak"),
            ("3", "100%_a[1].mkv"),
            ("4", "1000xa[1].mkv"),
            ("5", "ep1.mkv"),
            ("6", "ep12.mkv"),
        ] {
            conn.execute(
                "INSERT INTO search_index_entries(
                    account_scope, generation, entry_id, parent_id, display_name,
                    folded_name, entry_kind, category, size_bytes, modified_at
                 ) VALUES ('a', 1, ?1, NULL, ?2, ?2, 'file', 'video', 100, 1000)",
                params![id, name],
            )
            .unwrap();
        }
        let run_name = |pat: &str| -> Vec<String> {
            let query = FindQuery {
                folder_id: None,
                folded_name: Some(pat.to_owned()),
                filter: None,
                min_size_bytes: None,
                max_size_bytes: None,
                older_than_ms: None,
                newer_than_ms: None,
                sort: FindSortOrder::Name,
                limit: 100,
            };
            let (sql, values) = build_find_sql("a", 1, &query);
            let mut stmt = conn.prepare(&sql).unwrap();
            let mut rows = stmt.query(params_from_iter(values.iter())).unwrap();
            let mut ids = Vec::new();
            while let Some(row) = rows.next().unwrap() {
                ids.push(row.get::<_, String>(0).unwrap());
            }
            ids.sort();
            ids
        };
        assert_eq!(run_name("*.mkv"), vec!["1", "3", "4", "5", "6"]);
        assert_eq!(run_name("ep?.mkv"), vec!["5"]);
        assert_eq!(run_name("100%_a[1].mkv"), vec!["3"]);
        assert_eq!(run_name("movie.mkv"), vec!["1", "2"]);
    }

    #[test]
    fn cli_r17_find_in_a_small_folder_reads_only_it() {
        let conn = active_generation_conn();
        let depth_limit = i64::try_from(limits::SEARCH_LOCATION_WALK_DEPTH_CAP).unwrap_or(64);
        let walk_plan = explain_query_plan(
            &conn,
            FOLDER_WALK_SQL,
            params!["a", 1_i64, "root", depth_limit, 2000_i64],
        );
        assert!(
            walk_plan.contains("idx_search_entries_folder"),
            "folder walk must use idx_search_entries_folder: {walk_plan}"
        );
        let query = FindQuery {
            folder_id: Some("root".to_owned()),
            folded_name: Some("*.mkv".to_owned()),
            filter: None,
            min_size_bytes: Some(10),
            max_size_bytes: None,
            older_than_ms: None,
            newer_than_ms: None,
            sort: FindSortOrder::Size,
            limit: 100,
        };
        let (child_sql, mut child_values) = build_folder_children_sql("a", 1, &query);
        child_values[2] = Value::Text("root".to_owned());
        let child_plan =
            explain_query_plan(&conn, &child_sql, params_from_iter(child_values.iter()));
        assert!(
            child_plan.contains("idx_search_entries_parent"),
            "children read must use idx_search_entries_parent: {child_plan}"
        );
    }

    #[test]
    fn cli_r17_both_ways_of_find_give_the_same() {
        let conn = active_generation_conn();
        let entries = [
            ("root", None, "Root", "root", "folder", "other", None, 100),
            (
                "sub1",
                Some("root"),
                "Sub1",
                "sub1",
                "folder",
                "other",
                None,
                200,
            ),
            (
                "sub2",
                Some("sub1"),
                "Sub2",
                "sub2",
                "folder",
                "other",
                None,
                300,
            ),
            (
                "other", None, "Other", "other", "folder", "other", None, 400,
            ),
            (
                "f1",
                Some("root"),
                "Alpha.mkv",
                "alpha.mkv",
                "file",
                "video",
                Some(500),
                1000,
            ),
            (
                "f2",
                Some("sub1"),
                "Beta.mkv",
                "beta.mkv",
                "file",
                "video",
                Some(900),
                2000,
            ),
            (
                "f3",
                Some("sub2"),
                "Gamma.txt",
                "gamma.txt",
                "file",
                "doc",
                Some(100),
                3000,
            ),
            (
                "f4",
                Some("sub2"),
                "Delta.mkv",
                "delta.mkv",
                "file",
                "video",
                Some(700),
                1500,
            ),
            (
                "f5",
                Some("other"),
                "Outside.mkv",
                "outside.mkv",
                "file",
                "video",
                Some(9999),
                9999,
            ),
        ];
        for (id, parent, name, folded, kind, cat, size, mtime) in entries {
            conn.execute(
                "INSERT INTO search_index_entries(
                    account_scope, generation, entry_id, parent_id, display_name,
                    folded_name, entry_kind, category, size_bytes, modified_at
                 ) VALUES ('a', 1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![id, parent, name, folded, kind, cat, size, mtime],
            )
            .unwrap();
        }
        for sort in [
            FindSortOrder::Size,
            FindSortOrder::Date,
            FindSortOrder::Name,
        ] {
            for (name, limit) in [(Some("*.mkv".to_owned()), 10), (None, 2), (None, 100)] {
                let query = FindQuery {
                    folder_id: Some("root".to_owned()),
                    folded_name: name,
                    filter: None,
                    min_size_bytes: None,
                    max_size_bytes: None,
                    older_than_ms: None,
                    newer_than_ms: None,
                    sort,
                    limit,
                };
                let walked = find_ids_in_conn(&conn, "a", 1, &query, 100).unwrap();
                let scanned = find_ids_in_conn(&conn, "a", 1, &query, 0).unwrap();
                assert_eq!(walked, scanned, "sort={sort:?} limit={limit}");
                assert!(
                    !walked.entry_ids.iter().any(|id| id == "root" || id == "f5"),
                    "must exclude folder itself and outside rows: {walked:?}"
                );
            }
        }
    }

    #[test]
    #[ignore = "perf: 1M-row find (CLI-R17, B12); run with cargo test -p mypikpak-storage-sqlite --lib cli_perf_find_1m -- --ignored"]
    fn cli_perf_find_1m() {
        let mut conn = active_generation_conn();
        let tx = conn.transaction().unwrap();
        {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO search_index_entries(
                        account_scope, generation, entry_id, parent_id, display_name,
                        folded_name, entry_kind, category, size_bytes, modified_at
                     ) VALUES ('a', 1, ?1, NULL, ?2, ?2, 'file', 'video', ?3, ?4)",
                )
                .unwrap();
            for i in 0..1_000_000_i64 {
                let id = format!("f-{i}");
                let name = format!("video-{i}.mkv");
                stmt.execute(params![id, name, i * 1024, 1_700_000_000_000_i64 + i])
                    .unwrap();
            }
        }
        tx.commit().unwrap();

        let query = FindQuery {
            folder_id: None,
            folded_name: Some("9999".to_owned()),
            filter: None,
            min_size_bytes: Some(500_000 * 1024),
            max_size_bytes: None,
            older_than_ms: None,
            newer_than_ms: None,
            sort: FindSortOrder::Size,
            limit: 100,
        };
        let (sql, values) = build_find_sql("a", 1, &query);
        let plan = explain_query_plan(&conn, &sql, params_from_iter(values.iter()));
        assert!(
            plan.contains("account_scope=? AND generation=?"),
            "unexpected plan: {plan}"
        );

        let started = Instant::now();
        let mut stmt = conn.prepare(&sql).unwrap();
        let mut rows = stmt.query(params_from_iter(values.iter())).unwrap();
        let mut hits = BinaryHeap::new();
        while let Some(row) = rows.next().unwrap() {
            let entry_id: String = row.get(0).unwrap();
            let size_bytes: Option<i64> = row.get(2).unwrap();
            let item = RankedId {
                key: sort_key(FindSortOrder::Size, size_bytes, None, String::new()),
                entry_id,
            };
            if hits.len() < 101 {
                hits.push(item);
            } else if let Some(worst) = hits.peek()
                && item < *worst
            {
                hits.pop();
                hits.push(item);
            }
        }
        let elapsed = started.elapsed();
        assert!(!hits.is_empty());
        assert!(
            elapsed <= crate::store::budget_support::budget(Duration::from_secs(3)),
            "1M find took {elapsed:?} (budget 3 s)"
        );
    }
}
