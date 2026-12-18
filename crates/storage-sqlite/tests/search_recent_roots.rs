#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! BRW-B20a: the Recent facet lists added roots only — a row is hidden when
//! its parent is itself inside the window. Both Recent queries carry the
//! NOT EXISTS predicate and must keep their planned access paths (no new
//! index, no migration).

mod common;

use mypikpak_core::search::ports::{FacetPageRequest, IndexedEntry, SearchIndexStore};
use mypikpak_domain::drive::{
    DriveFacet, EntryCategory, EntryKind, FilterCategory, SortDirection, SortField,
};
use mypikpak_storage_sqlite::SqliteTransferStore;
use rusqlite::{Connection, params, params_from_iter, types::Value};
use std::sync::Arc;

const ACCOUNT: &str = "synthetic-a";
const NOW: i64 = 1_700_000_000_000;
const CUTOFF: i64 = NOW - 10_000;

/// The exact BRW-B20a predicate, kept here so the EXPLAIN assertions plan the
/// same SQL the store runs (`store/search/browse/facets.rs`).
const ROOTS_ONLY: &str = "NOT EXISTS (SELECT 1 FROM search_index_entries p \
    WHERE p.account_scope = e.account_scope AND p.generation = e.generation \
    AND p.entry_id = e.parent_id AND p.created_at >= ?3)";

fn entry(
    id: &str,
    name: &str,
    kind: EntryKind,
    parent: Option<&str>,
    created: i64,
) -> IndexedEntry {
    IndexedEntry {
        width: None,
        height: None,
        entry_id: id.into(),
        parent_id: parent.map(str::to_owned),
        display_name: name.into(),
        folded_name: name.to_lowercase(),
        entry_kind: kind,
        category: if kind == EntryKind::Folder {
            EntryCategory::Folder
        } else {
            EntryCategory::Doc
        },
        size_bytes: None,
        content_hash: None,
        modified_at_ms: Some(created),
        created_at_ms: Some(created),
        starred: false,
        shared: Some(false),
        uploaded: Some(false),
    }
}

fn open_conn(path: &std::path::Path) -> Connection {
    let conn = Connection::open(path).unwrap();
    // Statements with the facet collation only prepare once it is registered.
    conn.create_collation("mypikpak_natural_ci", |_a, _b| std::cmp::Ordering::Equal)
        .unwrap();
    conn
}

#[test]
fn brw_b20a_recent_hides_descendants_of_added_folder() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("index.sqlite");
    let store = Arc::new(SqliteTransferStore::open(&path).unwrap());
    // Adding one folder refreshes `created_at` on its whole subtree; the child
    // of an old folder is a root of its own addition.
    let rows = [
        entry("root-new", "Added", EntryKind::Folder, None, NOW),
        entry(
            "child-1",
            "a.txt",
            EntryKind::File,
            Some("root-new"),
            NOW - 1,
        ),
        entry(
            "child-2",
            "b.txt",
            EntryKind::File,
            Some("root-new"),
            NOW - 2,
        ),
        entry(
            "child-3",
            "c.txt",
            EntryKind::File,
            Some("root-new"),
            NOW - 3,
        ),
        entry(
            "grand-1",
            "d.txt",
            EntryKind::File,
            Some("child-1"),
            NOW - 4,
        ),
        entry("old-dir", "Old", EntryKind::Folder, None, 1),
        entry(
            "old-child",
            "e.txt",
            EntryKind::File,
            Some("old-dir"),
            NOW - 5,
        ),
    ];
    let g = store.begin_generation(ACCOUNT, NOW).unwrap();
    store.insert_batch(ACCOUNT, g, &rows).unwrap();
    store
        .activate_generation(
            ACCOUNT,
            g,
            common::search::coverage(true),
            2,
            rows.len() as u64,
            NOW,
        )
        .unwrap();

    // store_facet_entries shape (the un-paged Recent read).
    let conn = open_conn(&path);
    let entries_sql = format!(
        "SELECT entry_id FROM search_index_entries e WHERE account_scope=?1 AND generation=?2 \
         AND created_at >= ?3 AND {ROOTS_ONLY}"
    );
    let entries: Vec<String> = conn
        .prepare(&entries_sql)
        .unwrap()
        .query_map(params![ACCOUNT, g, CUTOFF], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        {
            let mut sorted = entries.clone();
            sorted.sort();
            sorted
        },
        vec!["old-child".to_owned(), "root-new".to_owned()],
        "BRW-B20a: only the added folder and the child of an old folder are recent"
    );

    // store_facet_page shape, exercised through the store itself.
    let mut paged = Vec::new();
    let mut offset = 0usize;
    loop {
        let part = store
            .facet_page(
                ACCOUNT,
                &FacetPageRequest {
                    facet: DriveFacet::Recent,
                    created_after_ms: Some(CUTOFF),
                    filter_category: FilterCategory::All,
                    sort_field: SortField::Name,
                    sort_direction: SortDirection::Asc,
                    offset,
                    limit: 10,
                    expected_generation: Some(g),
                },
            )
            .unwrap();
        paged.extend(part.rows.iter().map(|row| row.entry_id.clone()));
        if !part.has_more {
            break;
        }
        offset += part.rows.len();
    }
    paged.sort();
    assert_eq!(
        paged,
        vec!["old-child".to_owned(), "root-new".to_owned()],
        "BRW-B20a: the paged Recent read hides subtree rows too"
    );

    // BRW-B20a plan lines (EXPLAIN 2026-12-10): outer rides the Recent index,
    // the correlated parent probe rides the entries PK index.
    assert_recent_plan(
        &plan_lines(&conn, &entries_sql, bind(ACCOUNT, g, CUTOFF, &[])),
        "store_facet_entries",
    );
    let page_sql = format!(
        "SELECT entry_id FROM search_index_entries e WHERE account_scope = ?1 AND generation = ?2 \
         AND created_at >= ?3 AND {ROOTS_ONLY} \
         ORDER BY (entry_kind = 'file') ASC, display_name COLLATE mypikpak_natural_ci ASC, \
         CASE category WHEN 'folder' THEN 0 WHEN 'video' THEN 1 WHEN 'image' THEN 2 \
         WHEN 'audio' THEN 3 WHEN 'doc' THEN 4 WHEN 'archive' THEN 5 ELSE 6 END ASC, \
         display_name COLLATE mypikpak_natural_ci ASC, entry_id ASC LIMIT ?4 OFFSET ?5"
    );
    assert_recent_plan(
        &plan_lines(&conn, &page_sql, bind(ACCOUNT, g, CUTOFF, &[10, 0])),
        "store_facet_page",
    );
}

fn bind(account: &str, generation: i64, cutoff: i64, extra: &[i64]) -> Vec<Value> {
    let mut values = vec![
        Value::Text(account.to_owned()),
        Value::Integer(generation),
        Value::Integer(cutoff),
    ];
    values.extend(extra.iter().copied().map(Value::Integer));
    values
}

fn plan_lines(conn: &Connection, sql: &str, values: Vec<Value>) -> Vec<String> {
    let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
    stmt.query_map(params_from_iter(values), |row| row.get::<_, String>(3))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}

fn assert_recent_plan(lines: &[String], label: &str) {
    let joined = lines.join(" | ");
    assert!(
        lines.iter().any(|line| line
            .contains("SEARCH e USING INDEX idx_search_entries_facet_recent")
            && line.contains("(account_scope=? AND generation=? AND created_at>?")),
        "{label}: outer must ride the Recent index, got: {joined}"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("CORRELATED SCALAR SUBQUERY")),
        "{label}: the parent probe must be a correlated subquery, got: {joined}"
    );
    assert!(
        lines.iter().any(|line| line.contains("SEARCH p USING")
            && line.contains("sqlite_autoindex_search_index_entries_1")
            && line.contains("(account_scope=? AND generation=? AND entry_id=?)")),
        "{label}: the parent probe must ride the entries PK index, got: {joined}"
    );
}
