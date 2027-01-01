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

// reuse-ignore: CLI control handler/adapter for build_find_sql; distinct from FindQuery
fn build_find_sql(account: &str, generation: i64, query: &FindQuery) -> (String, Vec<Value>) {
    let mut sql = String::from(
        "SELECT entry_id, parent_id, size_bytes, modified_at, folded_name
         FROM search_index_entries
         WHERE account_scope = ?1 AND generation = ?2",
    );
    let mut values = vec![Value::Text(account.to_owned()), Value::Integer(generation)];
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
        values.push(Value::Text(format!(
            "%{}%",
            escape_like_pattern(folded_name)
        )));
    }
    (sql, values)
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
            let (sql, values) = build_find_sql(&account, generation, &query);
            let mut statement = conn.prepare(&sql).map_err(|_| storage_error())?;
            let mut rows = statement
                .query(params_from_iter(values.iter()))
                .map_err(|_| storage_error())?;
            let mut memo: HashMap<String, bool> = HashMap::new();
            let cap = query.limit;
            let use_heap = cap < limits::SEARCH_FIND_HEAP_CAP_THRESHOLD;
            let keep_limit = cap.saturating_add(1);
            let mut heap: BinaryHeap<RankedId> = BinaryHeap::new();
            let mut list: Vec<RankedId> = Vec::new();

            while let Some(row) = rows.next().map_err(|_| storage_error())? {
                let entry_id: String = row.get(0).map_err(|_| storage_error())?;
                if let Some(folder_id) = query.folder_id.as_deref() {
                    if entry_id == folder_id {
                        continue;
                    }
                    let parent_id: Option<String> = row.get(1).map_err(|_| storage_error())?;
                    if !is_descendant(
                        conn,
                        &account,
                        generation,
                        parent_id.as_deref(),
                        folder_id,
                        &mut memo,
                    )? {
                        continue;
                    }
                }
                let size_bytes: Option<i64> = row.get(2).map_err(|_| storage_error())?;
                let modified_at_ms: Option<i64> = row.get(3).map_err(|_| storage_error())?;
                let folded_name: String = if query.sort == FindSortOrder::Name {
                    row.get(4).map_err(|_| storage_error())?
                } else {
                    String::new()
                };
                let item = RankedId {
                    key: sort_key(query.sort, size_bytes, modified_at_ms, folded_name),
                    entry_id,
                };
                if use_heap {
                    if heap.len() < keep_limit {
                        heap.push(item);
                    } else if let Some(worst) = heap.peek()
                        && item < *worst
                    {
                        heap.pop();
                        heap.push(item);
                    }
                } else {
                    list.push(item);
                }
            }

            let mut ranked = if use_heap {
                heap.into_sorted_vec()
            } else {
                list.sort_unstable();
                list
            };
            let more = ranked.len() > cap;
            if more {
                ranked.truncate(cap);
            }
            let entry_ids = ranked.into_iter().map(|item| item.entry_id).collect();
            Ok(Some(FindHits { entry_ids, more }))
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
