#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::{
    duplicates::{CancelFlag, DuplicateRulesStore, DuplicatesStore},
    search::ports::{IndexedEntry, SearchIndexStore},
};
use mypikpak_domain::{
    drive::{EntryCategory, EntryId, EntryKind},
    duplicates::{DuplicateQuery, DuplicateScope, KeepRule, KeepRuleKind, default_keep_rules},
    search::{CoverageCompleteness, CoverageSource, SearchCoverage},
};
use mypikpak_storage_sqlite::SqliteTransferStore;
use rusqlite::{Connection, params};
use std::time::Duration;

#[path = "../../core/tests/support/budget.rs"]
mod budget_support;

use budget_support::budget;

const ACCOUNT: &str = "duplicates-account";

fn setup() -> (tempfile::TempDir, SqliteTransferStore, i64) {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("duplicates.sqlite3")).unwrap();
    let generation = store.begin_generation(ACCOUNT, 1).unwrap();
    (dir, store, generation)
}

fn item(
    id: &str,
    parent: Option<&str>,
    hash: Option<&str>,
    size: Option<u64>,
    kind: EntryKind,
    category: EntryCategory,
    created: Option<i64>,
) -> IndexedEntry {
    IndexedEntry {
        width: None,
        height: None,
        entry_id: id.into(),
        parent_id: parent.map(str::to_owned),
        display_name: format!("{id}.bin"),
        folded_name: id.into(),
        entry_kind: kind,
        category,
        size_bytes: size,
        content_hash: hash.map(str::to_owned),
        modified_at_ms: None,
        created_at_ms: created,
        starred: false,
        shared: Some(false),
        uploaded: Some(false),
    }
}

fn activate(store: &SqliteTransferStore, generation: i64, rows: &[IndexedEntry]) {
    store.insert_batch(ACCOUNT, generation, rows).unwrap();
    store
        .activate_generation(
            ACCOUNT,
            generation,
            SearchCoverage {
                source: CoverageSource::Local,
                completeness: CoverageCompleteness::Complete,
                reason: None,
            },
            1,
            rows.len() as u64,
            2,
        )
        .unwrap();
}

fn query(scope: DuplicateScope) -> DuplicateQuery {
    DuplicateQuery {
        scope,
        categories: Vec::new(),
        min_size_bytes: 1,
    }
}

#[test]
fn dup_02_coverage_reported() {
    let (_dir, store, generation) = setup();
    activate(
        &store,
        generation,
        &[
            item(
                "a",
                None,
                Some("h"),
                Some(5),
                EntryKind::File,
                EntryCategory::Doc,
                Some(1),
            ),
            item(
                "b",
                None,
                None,
                Some(5),
                EntryKind::File,
                EntryCategory::Doc,
                Some(2),
            ),
        ],
    );
    let result = store
        .duplicates(ACCOUNT, &query(DuplicateScope::All), &CancelFlag::new())
        .unwrap();
    assert_eq!(result.generation, Some(generation));
    assert_eq!(result.coverage.files, 2);
    assert_eq!(result.coverage.files_with_hash, 1);
}

#[test]
fn dup_03_groups_exact_only() {
    let (_dir, store, generation) = setup();
    activate(
        &store,
        generation,
        &[
            item(
                "same-a",
                None,
                Some("same"),
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(10),
            ),
            item(
                "same-b",
                None,
                Some("same"),
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(20),
            ),
            item(
                "different-hash",
                None,
                Some("other"),
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(30),
            ),
            item(
                "different-size",
                None,
                Some("same"),
                Some(11),
                EntryKind::File,
                EntryCategory::Doc,
                Some(40),
            ),
            item(
                "zero-a",
                None,
                Some("zero"),
                Some(0),
                EntryKind::File,
                EntryCategory::Doc,
                Some(50),
            ),
            item(
                "zero-b",
                None,
                Some("zero"),
                Some(0),
                EntryKind::File,
                EntryCategory::Doc,
                Some(60),
            ),
            item(
                "null-a",
                None,
                None,
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(70),
            ),
            item(
                "null-b",
                None,
                None,
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(80),
            ),
            item(
                "folder",
                None,
                Some("same"),
                Some(10),
                EntryKind::Folder,
                EntryCategory::Folder,
                Some(90),
            ),
        ],
    );
    let result = store
        .duplicates(ACCOUNT, &query(DuplicateScope::All), &CancelFlag::new())
        .unwrap();
    assert_eq!(result.groups.len(), 1);
    assert_eq!(result.groups[0].content_hash, "same");
    assert_eq!(
        result.groups[0]
            .entries
            .iter()
            .map(|entry| entry.id.0.as_str())
            .collect::<Vec<_>>(),
        ["same-a", "same-b"]
    );
}

#[test]
fn dup_03_folder_scope_recursive() {
    let (_dir, store, generation) = setup();
    activate(
        &store,
        generation,
        &[
            item(
                "root",
                None,
                None,
                None,
                EntryKind::Folder,
                EntryCategory::Folder,
                None,
            ),
            item(
                "child",
                Some("root"),
                None,
                None,
                EntryKind::Folder,
                EntryCategory::Folder,
                None,
            ),
            item(
                "a",
                Some("child"),
                Some("h"),
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(1),
            ),
            item(
                "b",
                Some("root"),
                Some("h"),
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(2),
            ),
            item(
                "outside",
                None,
                Some("h"),
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(3),
            ),
        ],
    );
    let result = store
        .duplicates(
            ACCOUNT,
            &query(DuplicateScope::Folder {
                id: EntryId("root".into()),
                recursive: true,
            }),
            &CancelFlag::new(),
        )
        .unwrap();
    assert_eq!(result.groups.len(), 1);
    assert_eq!(result.groups[0].entries.len(), 2);
    assert!(
        result.groups[0]
            .entries
            .iter()
            .all(|entry| entry.id.0 != "outside")
    );
    assert_eq!(
        result.groups[0].entries[0].parent_path,
        "root.bin / child.bin"
    );
}

#[test]
fn dup_03_category_and_min_size_filter() {
    let (_dir, store, generation) = setup();
    activate(
        &store,
        generation,
        &[
            item(
                "doc-a",
                None,
                Some("doc"),
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(1),
            ),
            item(
                "doc-b",
                None,
                Some("doc"),
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(2),
            ),
            item(
                "img-a",
                None,
                Some("img"),
                Some(100),
                EntryKind::File,
                EntryCategory::Image,
                Some(3),
            ),
            item(
                "img-b",
                None,
                Some("img"),
                Some(100),
                EntryKind::File,
                EntryCategory::Image,
                Some(4),
            ),
        ],
    );
    let mut filtered = query(DuplicateScope::All);
    filtered.categories = vec![EntryCategory::Image];
    filtered.min_size_bytes = 50;
    let result = store
        .duplicates(ACCOUNT, &filtered, &CancelFlag::new())
        .unwrap();
    assert_eq!(result.groups.len(), 1);
    assert_eq!(result.groups[0].content_hash, "img");
    filtered.min_size_bytes = 101;
    assert!(
        store
            .duplicates(ACCOUNT, &filtered, &CancelFlag::new())
            .unwrap()
            .groups
            .is_empty()
    );
}

#[test]
fn dup_03_order_and_cursor_stable() {
    let (_dir, store, generation) = setup();
    activate(
        &store,
        generation,
        &[
            item(
                "z1",
                None,
                Some("z"),
                Some(20),
                EntryKind::File,
                EntryCategory::Doc,
                Some(1),
            ),
            item(
                "z2",
                None,
                Some("z"),
                Some(20),
                EntryKind::File,
                EntryCategory::Doc,
                Some(2),
            ),
            item(
                "a1",
                None,
                Some("a"),
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(3),
            ),
            item(
                "a2",
                None,
                Some("a"),
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                None,
            ),
        ],
    );
    let result = store
        .duplicates(ACCOUNT, &query(DuplicateScope::All), &CancelFlag::new())
        .unwrap();
    assert_eq!(
        result
            .groups
            .iter()
            .map(|group| group.content_hash.as_str())
            .collect::<Vec<_>>(),
        ["z", "a"]
    );
    assert_eq!(
        result.groups[1]
            .entries
            .iter()
            .map(|entry| entry.id.0.as_str())
            .collect::<Vec<_>>(),
        ["a1", "a2"]
    );
    assert_eq!(
        result,
        store
            .duplicates(ACCOUNT, &query(DuplicateScope::All), &CancelFlag::new())
            .unwrap()
    );
}

#[test]
fn dup_03_collection_counts_are_aggregated() {
    let (dir, store, generation) = setup();
    activate(
        &store,
        generation,
        &[
            item(
                "a",
                None,
                Some("h"),
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(1),
            ),
            item(
                "b",
                None,
                Some("h"),
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(2),
            ),
        ],
    );
    let conn = Connection::open(dir.path().join("duplicates.sqlite3")).unwrap();
    conn.execute("INSERT INTO local_collection_items(account_scope,collection_id,entry_id,added_at) VALUES (?1,'c1','a',0),(?1,'c2','a',0)", params![ACCOUNT]).unwrap();
    let result = store
        .duplicates(ACCOUNT, &query(DuplicateScope::All), &CancelFlag::new())
        .unwrap();
    assert_eq!(result.groups[0].entries[0].in_collections, 2);
}

#[test]
fn dup_05_generation_choice_during_rebuild() {
    let (_dir, store, generation) = setup();
    activate(
        &store,
        generation,
        &[
            item(
                "a",
                None,
                Some("active"),
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(1),
            ),
            item(
                "b",
                None,
                Some("active"),
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(2),
            ),
        ],
    );
    let building = store.begin_generation(ACCOUNT, 3).unwrap();
    store
        .insert_batch(
            ACCOUNT,
            building,
            &[
                item(
                    "c",
                    None,
                    Some("building"),
                    Some(10),
                    EntryKind::File,
                    EntryCategory::Doc,
                    Some(3),
                ),
                item(
                    "d",
                    None,
                    Some("building"),
                    Some(10),
                    EntryKind::File,
                    EntryCategory::Doc,
                    Some(4),
                ),
            ],
        )
        .unwrap();
    let result = store
        .duplicates(ACCOUNT, &query(DuplicateScope::All), &CancelFlag::new())
        .unwrap();
    assert_eq!(result.generation, Some(generation));
    assert!(result.coverage.building);
    assert_eq!(result.groups[0].content_hash, "active");
}

#[test]
#[ignore = "perf: 1M-row index, 20k duplicate groups"]
fn dup_03_1m_rows_under_budget() {
    let (dir, store, generation) = setup();
    drop(store);
    let path = dir.path().join("duplicates.sqlite3");
    let mut conn = Connection::open(&path).unwrap();
    let tx = conn.transaction().unwrap();
    {
        let mut insert = tx.prepare("INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes,content_hash) VALUES (?1,?2,?3,NULL,?3,?3,'file','doc',1024,?4)").unwrap();
        for index in 0..1_000_000u32 {
            let hash = format!("hash-{:05}", index % 20_000);
            insert
                .execute(params![
                    ACCOUNT,
                    generation,
                    format!("row-{index:07}"),
                    hash
                ])
                .unwrap();
        }
    }
    tx.commit().unwrap();
    drop(conn);
    let store = SqliteTransferStore::open(&path).unwrap();
    let started = std::time::Instant::now();
    let result = store
        .duplicates(ACCOUNT, &query(DuplicateScope::All), &CancelFlag::new())
        .unwrap();
    let elapsed = started.elapsed();
    assert_eq!(result.groups.len(), 20_000);
    let conn = Connection::open(path).unwrap();
    let mut plan = conn.prepare("EXPLAIN QUERY PLAN SELECT content_hash,size_bytes,COUNT(*) FROM search_index_entries WHERE account_scope=?1 AND generation=?2 AND entry_kind='file' AND content_hash IS NOT NULL AND size_bytes>0 GROUP BY content_hash,size_bytes").unwrap();
    let details = plan
        .query_map(params![ACCOUNT, generation], |row| row.get::<_, String>(3))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
        .join(" | ");
    assert!(
        details.contains("idx_search_entries_content_hash"),
        "query plan did not use duplicate index: {details}"
    );
    assert!(
        details.contains("COVERING INDEX idx_search_entries_content_hash"),
        "duplicate aggregate should be covered by the hash index: {details}"
    );
    eprintln!("dup_03_1m_rows_under_budget plan: {details}");
    let mut actual_plan = conn
        .prepare(
            "EXPLAIN QUERY PLAN WITH duplicate_groups AS (
           SELECT e.content_hash,e.size_bytes FROM search_index_entries e
             INDEXED BY idx_search_entries_content_hash
           WHERE e.account_scope=?1 AND e.generation=?2 AND e.entry_kind='file'
             AND e.content_hash IS NOT NULL AND e.size_bytes>0 AND e.size_bytes>=?3
           GROUP BY e.content_hash,e.size_bytes HAVING COUNT(*)>1
         ), membership_counts AS (
           SELECT entry_id,COUNT(*) AS memberships FROM local_collection_items
           WHERE account_scope=?1 GROUP BY entry_id
         )
         SELECT e.entry_id,e.parent_id,e.display_name,e.content_hash,e.size_bytes,
                e.modified_at,e.created_at,e.starred,COALESCE(mc.memberships,0)
         FROM duplicate_groups g
         CROSS JOIN search_index_entries e INDEXED BY idx_search_entries_content_hash_rows
         LEFT JOIN membership_counts mc ON mc.entry_id=e.entry_id
         WHERE e.account_scope=?1 AND e.generation=?2 AND e.entry_kind='file'
           AND e.content_hash=g.content_hash AND e.size_bytes=g.size_bytes",
        )
        .unwrap();
    let actual_details = actual_plan
        .query_map(params![ACCOUNT, generation, 1], |row| {
            row.get::<_, String>(3)
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
        .join(" | ");
    eprintln!("dup_03_1m_rows_under_budget actual plan: {actual_details}");
    assert!(
        elapsed <= budget(Duration::from_secs(2)),
        "query took {elapsed:?}"
    );
    eprintln!("dup_03_1m_rows_under_budget: {elapsed:?}");

    // LC-129: folder scope on a 1M-row index stays under 50 ms.
    let conn = Connection::open(dir.path().join("duplicates.sqlite3")).unwrap();
    conn.execute(
        "INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes,content_hash) VALUES (?1,?2,'lc129-folder',NULL,'lc129-folder','lc129-folder','folder','folder',NULL,NULL)",
        params![ACCOUNT, generation],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes,content_hash) VALUES (?1,?2,'lc129-a','lc129-folder','lc129-a','lc129-a','file','doc',1024,'lc129-hash'),(?1,?2,'lc129-b','lc129-folder','lc129-b','lc129-b','file','doc',1024,'lc129-hash')",
        params![ACCOUNT, generation],
    )
    .unwrap();
    drop(conn);
    let folder_started = std::time::Instant::now();
    let folder_result = store
        .duplicates(
            ACCOUNT,
            &query(DuplicateScope::Folder {
                id: EntryId("lc129-folder".into()),
                recursive: true,
            }),
            &CancelFlag::new(),
        )
        .unwrap();
    let folder_elapsed = folder_started.elapsed();
    assert_eq!(folder_result.groups.len(), 1);
    assert_eq!(folder_result.coverage.files, 2);
    assert_eq!(folder_result.coverage.files_with_hash, 2);
    assert!(
        folder_elapsed <= budget(Duration::from_millis(50)),
        "folder query took {folder_elapsed:?}"
    );
    eprintln!("dup_03_1m_rows_under_budget folder: {folder_elapsed:?}");

    // LC-129: a folder holding most of the index (900k files across subfolders)
    // stays under 1.5 s.
    let mut conn = Connection::open(dir.path().join("duplicates.sqlite3")).unwrap();
    let tx = conn.transaction().unwrap();
    {
        let mut insert_folder = tx.prepare(
            "INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes,content_hash) VALUES (?1,?2,?3,?4,?3,?3,'folder','folder',NULL,NULL)"
        ).unwrap();
        insert_folder
            .execute(params![
                ACCOUNT,
                generation,
                "lc129-big",
                Option::<&str>::None
            ])
            .unwrap();
        for bucket in 0..90u32 {
            insert_folder
                .execute(params![
                    ACCOUNT,
                    generation,
                    format!("lc129-big-{bucket:02}"),
                    "lc129-big"
                ])
                .unwrap();
        }
        let mut update_parent = tx.prepare(
            "UPDATE search_index_entries SET parent_id=?1 WHERE account_scope=?2 AND generation=?3 AND entry_id=?4"
        ).unwrap();
        for index in 0..900_000u32 {
            // The crawl writes folder by folder, so the files of one folder lie together.
            let bucket = index / 10_000;
            update_parent
                .execute(params![
                    format!("lc129-big-{bucket:02}"),
                    ACCOUNT,
                    generation,
                    format!("row-{index:07}")
                ])
                .unwrap();
        }
    }
    tx.commit().unwrap();
    drop(conn);
    let big_started = std::time::Instant::now();
    let big_result = store
        .duplicates(
            ACCOUNT,
            &query(DuplicateScope::Folder {
                id: EntryId("lc129-big".into()),
                recursive: true,
            }),
            &CancelFlag::new(),
        )
        .unwrap();
    let big_elapsed = big_started.elapsed();
    assert_eq!(big_result.coverage.files, 900_000);
    assert_eq!(big_result.coverage.files_with_hash, 900_000);
    assert_eq!(big_result.groups.len(), 20_000);
    assert!(
        big_elapsed <= budget(Duration::from_millis(1500)),
        "large folder query took {big_elapsed:?}"
    );
    eprintln!("dup_03_1m_rows_under_budget large folder: {big_elapsed:?}");
}

/// Folder-scoped recursion must walk children by `parent_id` (scope outer, index inner).
/// Without statistics SQLite otherwise scans every account row per recursion step,
/// which is quadratic on large folders (plan-time check 2026-12-06: leaf 21 ms -> 0 ms,
/// a 200k-row tree did not finish in 10 min unpinned vs 949 ms pinned).
#[test]
fn dup_03_folder_scope_recursion_walks_children_by_parent_index() {
    let (dir, _store, generation) = setup();
    let conn = Connection::open(dir.path().join("duplicates.sqlite3")).unwrap();
    let mut plan = conn
        .prepare(
            "EXPLAIN QUERY PLAN WITH RECURSIVE scope(id,depth) AS (
               SELECT ?3,0
               UNION
               SELECT e.entry_id,s.depth+1 FROM scope s
               CROSS JOIN search_index_entries e INDEXED BY idx_search_entries_parent
               WHERE e.account_scope=?1 AND e.generation=?2 AND e.parent_id=s.id AND s.depth<64
             ) SELECT count(*) FROM scope",
        )
        .unwrap();
    let details = plan
        .query_map(params![ACCOUNT, generation, "root"], |row| {
            row.get::<_, String>(3)
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
        .join(" | ");
    assert!(
        details.contains("USING INDEX idx_search_entries_parent (account_scope=? AND generation=? AND parent_id=?)"),
        "{details}"
    );
    let scan_s = details.find("SCAN s").expect("scope is iterated");
    let search_e = details.find("SEARCH e").expect("children are searched");
    assert!(scan_s < search_e, "scope must be the outer loop: {details}");
}

#[test]
fn duplicates_path_resolution_avoids_full_generation_scan() {
    let (_dir, store, generation) = setup();
    activate(
        &store,
        generation,
        &[
            item(
                "wanted-parent",
                None,
                None,
                None,
                EntryKind::Folder,
                EntryCategory::Folder,
                None,
            ),
            item(
                "wanted-child",
                Some("wanted-parent"),
                None,
                None,
                EntryKind::Folder,
                EntryCategory::Folder,
                None,
            ),
            item(
                "unrelated-parent",
                None,
                None,
                None,
                EntryKind::Folder,
                EntryCategory::Folder,
                None,
            ),
            item(
                "unrelated-child",
                Some("unrelated-parent"),
                None,
                None,
                EntryKind::Folder,
                EntryCategory::Folder,
                None,
            ),
            item(
                "dup-a",
                Some("wanted-child"),
                Some("same"),
                Some(9),
                EntryKind::File,
                EntryCategory::Doc,
                Some(1),
            ),
            item(
                "dup-b",
                Some("wanted-child"),
                Some("same"),
                Some(9),
                EntryKind::File,
                EntryCategory::Doc,
                Some(2),
            ),
            item(
                "other-file",
                Some("unrelated-child"),
                Some("unique"),
                Some(3),
                EntryKind::File,
                EntryCategory::Doc,
                Some(3),
            ),
        ],
    );
    let result = store
        .duplicates(ACCOUNT, &query(DuplicateScope::All), &CancelFlag::new())
        .unwrap();
    let group = result
        .groups
        .iter()
        .find(|group| group.content_hash == "same")
        .unwrap();
    assert!(
        group
            .entries
            .iter()
            .all(|entry| entry.parent_path == "wanted-parent.bin / wanted-child.bin")
    );
}

#[test]
fn duplicates_entries_scope_large_id_list_succeeds() {
    let (_dir, store, generation) = setup();
    let rows = (0..1_200)
        .map(|index| {
            item(
                &format!("entry-{index}"),
                None,
                Some("shared"),
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(index),
            )
        })
        .collect::<Vec<_>>();
    activate(&store, generation, &rows);
    let ids = rows
        .iter()
        .map(|row| EntryId(row.entry_id.clone()))
        .collect();
    let result = store
        .duplicates(
            ACCOUNT,
            &query(DuplicateScope::Entries(ids)),
            &CancelFlag::new(),
        )
        .unwrap();
    assert_eq!(result.groups.len(), 1);
    assert_eq!(result.groups[0].entries.len(), 1_200);
}

#[test]
fn duplicates_groups_are_not_fragmented() {
    let (_dir, store, generation) = setup();
    let rows = [
        item(
            "a1",
            None,
            Some("hash-a"),
            Some(4),
            EntryKind::File,
            EntryCategory::Doc,
            Some(1),
        ),
        item(
            "b1",
            None,
            Some("hash-b"),
            Some(8),
            EntryKind::File,
            EntryCategory::Doc,
            Some(2),
        ),
        item(
            "a2",
            None,
            Some("hash-a"),
            Some(4),
            EntryKind::File,
            EntryCategory::Doc,
            Some(3),
        ),
        item(
            "b2",
            None,
            Some("hash-b"),
            Some(8),
            EntryKind::File,
            EntryCategory::Doc,
            Some(4),
        ),
    ];
    activate(&store, generation, &rows);
    let result = store
        .duplicates(ACCOUNT, &query(DuplicateScope::All), &CancelFlag::new())
        .unwrap();
    assert_eq!(result.groups.len(), 2);
    for group in result.groups {
        assert_eq!(
            group.entries.len(),
            2,
            "group {} was split",
            group.content_hash
        );
    }
}

#[test]
fn lc110_folders_carry_parent_work_and_single_file() {
    let (dir, store, generation) = setup();
    let folder = |id: &str, parent: Option<&str>| {
        item(
            id,
            parent,
            None,
            None,
            EntryKind::Folder,
            EntryCategory::Folder,
            None,
        )
    };
    activate(
        &store,
        generation,
        &[
            folder("top", None),
            folder("work", Some("top")),
            folder("deep", Some("work")),
            folder("lone", Some("top")),
            item(
                "a",
                Some("deep"),
                Some("same"),
                Some(10),
                EntryKind::File,
                EntryCategory::Video,
                Some(1),
            ),
            item(
                "b",
                Some("lone"),
                Some("same"),
                Some(10),
                EntryKind::File,
                EntryCategory::Video,
                Some(2),
            ),
            item(
                "extra",
                Some("work"),
                Some("unique"),
                Some(3),
                EntryKind::File,
                EntryCategory::Doc,
                Some(3),
            ),
        ],
    );
    let conn = Connection::open(dir.path().join("duplicates.sqlite3")).unwrap();
    conn.execute(
        "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,discovered_at,updated_at)
         VALUES (?1,'work','top','scraped',1,0,0),(?1,'deep','top','scraped',0,0,0)",
        params![ACCOUNT],
    )
    .unwrap();
    let result = store
        .duplicates(ACCOUNT, &query(DuplicateScope::All), &CancelFlag::new())
        .unwrap();
    assert_eq!(result.groups.len(), 1);
    assert_eq!(
        result
            .folders
            .iter()
            .map(|folder| (
                folder.id.0.as_str(),
                folder.parent_id.as_ref().map(|id| id.0.as_str()),
                folder.is_work,
                folder.single_file,
            ))
            .collect::<Vec<_>>(),
        [
            ("deep", Some("work"), false, true),
            ("lone", Some("top"), false, true),
            ("top", None, false, false),
            ("work", Some("top"), true, false),
        ]
    );
}

#[test]
fn lc110_the_folder_walk_uses_the_primary_key() {
    let (dir, _store, generation) = setup();
    let conn = Connection::open(dir.path().join("duplicates.sqlite3")).unwrap();
    let sql = format!(
        "EXPLAIN QUERY PLAN {}",
        SqliteTransferStore::duplicate_folder_walk_sql()
    );
    let mut plan = conn.prepare(&sql).unwrap();
    let details = plan
        .query_map(params![ACCOUNT, generation, r#"["folder"]"#], |row| {
            row.get::<_, String>(3)
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
        .join(" | ");
    assert!(
        !details.contains("idx_search_entries_parent"),
        "folder walk used the parent index: {details}"
    );
    assert!(
        details
            .matches(
                "USING INDEX sqlite_autoindex_search_index_entries_1 (account_scope=? AND generation=? AND entry_id=?)"
            )
            .count()
            >= 2,
        "both recursive steps must use the primary key: {details}"
    );
}

#[test]
fn lc110_a_parent_circle_ends() {
    let (_dir, store, generation) = setup();
    activate(
        &store,
        generation,
        &[
            item(
                "a",
                Some("b"),
                None,
                None,
                EntryKind::Folder,
                EntryCategory::Folder,
                None,
            ),
            item(
                "b",
                Some("a"),
                None,
                None,
                EntryKind::Folder,
                EntryCategory::Folder,
                None,
            ),
            item(
                "copy-a",
                Some("a"),
                Some("same"),
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(1),
            ),
            item(
                "copy-b",
                None,
                Some("same"),
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(2),
            ),
        ],
    );
    let result = store
        .duplicates(ACCOUNT, &query(DuplicateScope::All), &CancelFlag::new())
        .unwrap();
    assert_eq!(result.groups.len(), 1);
    assert_eq!(
        result
            .folders
            .iter()
            .map(|folder| folder.id.0.as_str())
            .collect::<Vec<_>>(),
        ["a", "b"]
    );
}

#[test]
fn lc110_an_invisible_work_is_no_work() {
    let (_dir, store, generation) = setup();
    activate(
        &store,
        generation,
        &[
            item(
                "folder",
                None,
                None,
                None,
                EntryKind::Folder,
                EntryCategory::Folder,
                None,
            ),
            item(
                "a",
                Some("folder"),
                Some("same"),
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(1),
            ),
            item(
                "b",
                None,
                Some("same"),
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(2),
            ),
        ],
    );
    let conn = Connection::open(_dir.path().join("duplicates.sqlite3")).unwrap();
    conn.execute(
        "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,discovered_at,updated_at)
         VALUES (?1,'folder','folder','scraped',0,0,0)",
        params![ACCOUNT],
    )
    .unwrap();
    let result = store
        .duplicates(ACCOUNT, &query(DuplicateScope::All), &CancelFlag::new())
        .unwrap();
    let folder = result
        .folders
        .iter()
        .find(|folder| folder.id.0 == "folder")
        .unwrap();
    assert!(!folder.is_work);
}

#[test]
fn lc110_rules_are_saved_per_account() {
    let (dir, store, _generation) = setup();
    let rules = vec![
        KeepRule::in_folder(KeepRuleKind::KeepFolder, "folder", "电影"),
        KeepRule::plain(KeepRuleKind::DeleteCopyName),
    ];
    store.set_keep_rules(ACCOUNT, &rules).unwrap();
    assert_eq!(store.keep_rules(ACCOUNT).unwrap(), rules);
    assert_eq!(
        store.keep_rules("another-account").unwrap(),
        default_keep_rules()
    );
    drop(store);

    let reopened = SqliteTransferStore::open(&dir.path().join("duplicates.sqlite3")).unwrap();
    assert_eq!(reopened.keep_rules(ACCOUNT).unwrap(), rules);
    reopened.set_keep_rules(ACCOUNT, &[]).unwrap();
    assert_eq!(reopened.keep_rules(ACCOUNT).unwrap(), Vec::new());
}

#[test]
fn lc110_an_unreadable_row_gives_the_default() {
    let (dir, store, _generation) = setup();
    store
        .set_keep_rules(ACCOUNT, &[KeepRule::plain(KeepRuleKind::DeleteCopyName)])
        .unwrap();
    drop(store);
    let conn = Connection::open(dir.path().join("duplicates.sqlite3")).unwrap();
    conn.execute(
        "UPDATE duplicate_keep_rules SET rules_json='not json' WHERE account_scope=?1",
        params![ACCOUNT],
    )
    .unwrap();
    drop(conn);
    let reopened = SqliteTransferStore::open(&dir.path().join("duplicates.sqlite3")).unwrap();
    assert_eq!(reopened.keep_rules(ACCOUNT).unwrap(), default_keep_rules());
    drop(reopened);
    let conn = Connection::open(dir.path().join("duplicates.sqlite3")).unwrap();
    conn.execute(
        "UPDATE duplicate_keep_rules SET rules_json=x'ff' WHERE account_scope=?1",
        params![ACCOUNT],
    )
    .unwrap();
    drop(conn);
    let reopened = SqliteTransferStore::open(&dir.path().join("duplicates.sqlite3")).unwrap();
    assert_eq!(reopened.keep_rules(ACCOUNT).unwrap(), default_keep_rules());
}

fn seed_duplicate_groups(store: &SqliteTransferStore, generation: i64, groups: usize) {
    let mut entries = Vec::with_capacity(groups * 2);
    for group in 0..groups {
        let hash = format!("lc123-hash-{group:05}");
        entries.push(item(
            &format!("lc123-a-{group:05}"),
            None,
            Some(&hash),
            Some(1024 + group as u64),
            EntryKind::File,
            EntryCategory::Video,
            Some(group as i64),
        ));
        entries.push(item(
            &format!("lc123-b-{group:05}"),
            None,
            Some(&hash),
            Some(1024 + group as u64),
            EntryKind::File,
            EntryCategory::Video,
            Some(group as i64 + 1),
        ));
    }
    activate(store, generation, &entries);
}

#[test]
fn lc123_a_stopped_search_ends_soon() {
    let (_dir, store, generation) = setup();
    seed_duplicate_groups(&store, generation, 100);

    // Pre-cancelled flag returns immediately without reading.
    let pre = CancelFlag::new();
    pre.cancel();
    let started = std::time::Instant::now();
    assert_eq!(
        store.duplicates(ACCOUNT, &query(DuplicateScope::All), &pre),
        Err(mypikpak_domain::error::DomainError::Cancelled)
    );
    assert!(started.elapsed() < Duration::from_millis(200));

    // Mid-flight cancel stops the query via the SQLite progress handler.
    let (_big_dir, big_store, big_gen) = setup();
    seed_duplicate_groups(&big_store, big_gen, 8_000);
    let mid = CancelFlag::new();
    let trigger = mid.clone();
    let cancel_thread = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1));
        trigger.cancel();
    });
    let mid_started = std::time::Instant::now();
    let outcome = big_store.duplicates(ACCOUNT, &query(DuplicateScope::All), &mid);
    cancel_thread.join().unwrap();
    assert!(
        mid_started.elapsed() < Duration::from_secs(2),
        "stopped search took too long: {:?}",
        mid_started.elapsed()
    );
    assert_eq!(outcome, Err(mypikpak_domain::error::DomainError::Cancelled));
}

#[test]
fn lc123_the_connection_works_after_a_stop() {
    let (_dir, store, generation) = setup();
    seed_duplicate_groups(&store, generation, 50);

    let cancel = CancelFlag::new();
    cancel.cancel();
    assert_eq!(
        store.duplicates(ACCOUNT, &query(DuplicateScope::All), &cancel),
        Err(mypikpak_domain::error::DomainError::Cancelled)
    );

    // Exercise every connection in the read pool concurrently afterwards.
    let pool_size = mypikpak_domain::limits::STORE_READ_POOL_SIZE;
    let store = std::sync::Arc::new(store);
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(pool_size));
    let mut handles = Vec::with_capacity(pool_size);
    for _ in 0..pool_size {
        let store = store.clone();
        let barrier = barrier.clone();
        handles.push(std::thread::spawn(move || {
            barrier.wait();
            let result = store
                .duplicates(ACCOUNT, &query(DuplicateScope::All), &CancelFlag::new())
                .unwrap();
            assert_eq!(result.groups.len(), 50);
        }));
    }
    for handle in handles {
        handle.join().unwrap();
    }
}

#[test]
fn lc129_folder_scope_coverage_counts_only_the_scope() {
    let (_dir, store, generation) = setup();
    activate(
        &store,
        generation,
        &[
            item(
                "root",
                None,
                None,
                None,
                EntryKind::Folder,
                EntryCategory::Folder,
                None,
            ),
            item(
                "child",
                Some("root"),
                None,
                None,
                EntryKind::Folder,
                EntryCategory::Folder,
                None,
            ),
            // Two hashed files and one unhashed file in root/child subtree.
            item(
                "r-hashed",
                Some("root"),
                Some("h1"),
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(1),
            ),
            item(
                "r-unhashed",
                Some("root"),
                None,
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(2),
            ),
            item(
                "c-hashed",
                Some("child"),
                Some("h1"),
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(3),
            ),
            // Outside files that must NOT be counted in folder/entries coverage.
            item(
                "out-1",
                None,
                Some("h2"),
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(4),
            ),
            item(
                "out-2",
                None,
                None,
                Some(10),
                EntryKind::File,
                EntryCategory::Doc,
                Some(5),
            ),
        ],
    );

    let recursive = store
        .duplicates(
            ACCOUNT,
            &query(DuplicateScope::Folder {
                id: EntryId("root".into()),
                recursive: true,
            }),
            &CancelFlag::new(),
        )
        .unwrap();
    assert_eq!(recursive.coverage.files, 3);
    assert_eq!(recursive.coverage.files_with_hash, 2);

    let non_recursive = store
        .duplicates(
            ACCOUNT,
            &query(DuplicateScope::Folder {
                id: EntryId("root".into()),
                recursive: false,
            }),
            &CancelFlag::new(),
        )
        .unwrap();
    assert_eq!(non_recursive.coverage.files, 2);
    assert_eq!(non_recursive.coverage.files_with_hash, 1);

    let entries = store
        .duplicates(
            ACCOUNT,
            &query(DuplicateScope::Entries(vec![
                EntryId("r-hashed".into()),
                EntryId("r-unhashed".into()),
                EntryId("r-hashed".into()),
                EntryId("root".into()),
            ])),
            &CancelFlag::new(),
        )
        .unwrap();
    assert_eq!(entries.coverage.files, 2);
    assert_eq!(entries.coverage.files_with_hash, 1);

    let empty = store
        .duplicates(
            ACCOUNT,
            &query(DuplicateScope::Entries(Vec::new())),
            &CancelFlag::new(),
        )
        .unwrap();
    assert_eq!(empty.coverage.files, 0);
    assert_eq!(empty.coverage.files_with_hash, 0);
    assert!(empty.groups.is_empty());
}

#[test]
fn lc129_folder_scope_respects_filters_and_64_level_cap() {
    let (_dir, store, generation) = setup();
    let mut rows = vec![item(
        "f-0",
        None,
        None,
        None,
        EntryKind::Folder,
        EntryCategory::Folder,
        None,
    )];
    for depth in 1..=65 {
        rows.push(item(
            &format!("f-{depth}"),
            Some(&format!("f-{}", depth - 1)),
            None,
            None,
            EntryKind::Folder,
            EntryCategory::Folder,
            None,
        ));
    }
    rows.extend([
        // Depth 1 (direct child of f-0)
        item(
            "d1-vid",
            Some("f-0"),
            Some("h-vid"),
            Some(100),
            EntryKind::File,
            EntryCategory::Video,
            Some(1),
        ),
        item(
            "d1-doc",
            Some("f-0"),
            Some("h-doc"),
            Some(10),
            EntryKind::File,
            EntryCategory::Doc,
            Some(2),
        ),
        // Depth 64 (inside 64-level cap: f-63 has depth 63, file inside f-63 has depth 64)
        item(
            "d64-vid",
            Some("f-63"),
            Some("h-vid"),
            Some(100),
            EntryKind::File,
            EntryCategory::Video,
            Some(3),
        ),
        // Depth 65 (outside 64-level cap: f-64 has depth 64, file inside f-64 has depth 65)
        item(
            "d65-vid",
            Some("f-64"),
            Some("h-vid"),
            Some(100),
            EntryKind::File,
            EntryCategory::Video,
            Some(4),
        ),
        // Another doc inside f-1 for recursive vs non-recursive check
        item(
            "d2-doc",
            Some("f-1"),
            Some("h-doc"),
            Some(10),
            EntryKind::File,
            EntryCategory::Doc,
            Some(5),
        ),
        // Small file pair that min_size_bytes filters out
        item(
            "small-a",
            Some("f-0"),
            Some("h-small"),
            Some(5),
            EntryKind::File,
            EntryCategory::Video,
            Some(6),
        ),
        item(
            "small-b",
            Some("f-0"),
            Some("h-small"),
            Some(5),
            EntryKind::File,
            EntryCategory::Video,
            Some(7),
        ),
    ]);
    activate(&store, generation, &rows);

    let mut recursive_q = query(DuplicateScope::Folder {
        id: EntryId("f-0".into()),
        recursive: true,
    });
    recursive_q.categories = vec![EntryCategory::Video];
    recursive_q.min_size_bytes = 50;
    let recursive = store
        .duplicates(ACCOUNT, &recursive_q, &CancelFlag::new())
        .unwrap();
    assert_eq!(recursive.groups.len(), 1);
    assert_eq!(recursive.groups[0].content_hash, "h-vid");
    assert_eq!(
        recursive.groups[0]
            .entries
            .iter()
            .map(|e| e.id.0.as_str())
            .collect::<Vec<_>>(),
        ["d1-vid", "d64-vid"]
    );

    // Non-recursive sees only direct children of f-0 (no doc pair, only small-a/small-b).
    let non_recursive = store
        .duplicates(
            ACCOUNT,
            &query(DuplicateScope::Folder {
                id: EntryId("f-0".into()),
                recursive: false,
            }),
            &CancelFlag::new(),
        )
        .unwrap();
    assert_eq!(non_recursive.groups.len(), 1);
    assert_eq!(non_recursive.groups[0].content_hash, "h-small");

    // Recursive without filters finds all three groups ordered by freed bytes desc, then hash asc.
    let all_recursive = store
        .duplicates(
            ACCOUNT,
            &query(DuplicateScope::Folder {
                id: EntryId("f-0".into()),
                recursive: true,
            }),
            &CancelFlag::new(),
        )
        .unwrap();
    assert_eq!(
        all_recursive
            .groups
            .iter()
            .map(|g| g.content_hash.as_str())
            .collect::<Vec<_>>(),
        ["h-vid", "h-doc", "h-small"]
    );
}

#[test]
fn lc129_folder_and_entries_plan_lines_avoid_hash_scan() {
    let (dir, _store, generation) = setup();
    let conn = Connection::open(dir.path().join("duplicates.sqlite3")).unwrap();
    let explain = |sql: String, third: &str| {
        let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        stmt.query_map(params![ACCOUNT, generation, third, 1i64], |row| {
            row.get::<_, String>(3)
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
        .join(" | ")
    };

    let recursive = explain(
        SqliteTransferStore::duplicate_recursive_folder_sql(),
        "root",
    );
    assert!(
        recursive.contains(
            "USING INDEX idx_search_entries_folder (account_scope=? AND generation=? AND parent_id=?)"
        ),
        "recursive folder must walk folders by folder index: {recursive}"
    );
    assert!(
        recursive.contains(
            "USING INDEX idx_search_entries_parent (account_scope=? AND generation=? AND parent_id=?)"
        ),
        "recursive folder aggregate must read files by parent index: {recursive}"
    );
    assert!(
        recursive.contains(
            "USING COVERING INDEX idx_search_entries_content_hash_rows (account_scope=? AND generation=? AND content_hash=? AND size_bytes=?)"
        ),
        "recursive folder rows must seek by covering hash-rows index: {recursive}"
    );
    assert!(
        !recursive.contains("SCAN e")
            && !recursive.contains("COVERING INDEX idx_search_entries_content_hash)"),
        "recursive folder must not scan all entries or hash index: {recursive}"
    );

    let direct = explain(SqliteTransferStore::duplicate_direct_folder_sql(), "root");
    assert!(
        direct.contains(
            "USING INDEX idx_search_entries_parent (account_scope=? AND generation=? AND parent_id=?)"
        ),
        "direct folder aggregate must use parent index: {direct}"
    );
    assert!(
        direct.contains(
            "USING INDEX idx_search_entries_content_hash (account_scope=? AND generation=? AND content_hash=? AND size_bytes=?)"
        ),
        "direct folder rows must seek by hash and size: {direct}"
    );
    assert!(
        !direct.contains("SCAN e")
            && !direct.contains("COVERING INDEX idx_search_entries_content_hash"),
        "direct folder must not scan hash index: {direct}"
    );

    let entries = explain(SqliteTransferStore::duplicate_entries_sql(), r#"["a","b"]"#);
    assert!(
        entries.contains(
            "USING INDEX sqlite_autoindex_search_index_entries_1 (account_scope=? AND generation=? AND entry_id=?)"
        ),
        "chosen entries aggregate must join by primary key: {entries}"
    );
    assert!(
        entries.contains(
            "USING INDEX idx_search_entries_content_hash (account_scope=? AND generation=? AND content_hash=? AND size_bytes=?)"
        ),
        "chosen entries rows must seek by hash and size: {entries}"
    );
    assert!(
        !entries.contains("SCAN e")
            && !entries.contains("COVERING INDEX idx_search_entries_content_hash"),
        "chosen entries must not scan hash index: {entries}"
    );
}

#[test]
fn lc129_r1b_single_pass_matches_r1_on_fixture() {
    let (_dir, store, generation) = setup();
    let folder = |id: &str, parent: Option<&str>| {
        item(
            id,
            parent,
            None,
            None,
            EntryKind::Folder,
            EntryCategory::Folder,
            None,
        )
    };
    activate(
        &store,
        generation,
        &[
            folder("scope-root", None),
            folder("nested-a", Some("scope-root")),
            folder("nested-b", Some("nested-a")),
            folder("other-root", None),
            // Duplicate video pair across nested folders (above min size)
            item(
                "vid-1",
                Some("scope-root"),
                Some("h-vid"),
                Some(200),
                EntryKind::File,
                EntryCategory::Video,
                Some(10),
            ),
            item(
                "vid-2",
                Some("nested-b"),
                Some("h-vid"),
                Some(200),
                EntryKind::File,
                EntryCategory::Video,
                Some(20),
            ),
            // Same fingerprint, different size (must NOT group with vid-1/vid-2)
            item(
                "vid-diff-size",
                Some("nested-a"),
                Some("h-vid"),
                Some(250),
                EntryKind::File,
                EntryCategory::Video,
                Some(30),
            ),
            // Single file at start, middle, and end in hash order (must be dropped)
            item(
                "single-aaa",
                Some("scope-root"),
                Some("aaa-single"),
                Some(300),
                EntryKind::File,
                EntryCategory::Video,
                Some(40),
            ),
            item(
                "single-mmm",
                Some("nested-a"),
                Some("mmm-single"),
                Some(300),
                EntryKind::File,
                EntryCategory::Video,
                Some(50),
            ),
            item(
                "single-zzz",
                Some("nested-b"),
                Some("zzz-single"),
                Some(300),
                EntryKind::File,
                EntryCategory::Video,
                Some(60),
            ),
            // Duplicate video below min_size_bytes (must be filtered out)
            item(
                "tiny-1",
                Some("scope-root"),
                Some("h-tiny"),
                Some(10),
                EntryKind::File,
                EntryCategory::Video,
                Some(70),
            ),
            item(
                "tiny-2",
                Some("nested-a"),
                Some("h-tiny"),
                Some(10),
                EntryKind::File,
                EntryCategory::Video,
                Some(80),
            ),
            // Duplicate doc (must be filtered out by Video category filter)
            item(
                "doc-1",
                Some("scope-root"),
                Some("h-doc"),
                Some(500),
                EntryKind::File,
                EntryCategory::Doc,
                Some(90),
            ),
            item(
                "doc-2",
                Some("nested-b"),
                Some("h-doc"),
                Some(500),
                EntryKind::File,
                EntryCategory::Doc,
                Some(100),
            ),
            // Files outside the folder sharing hashes with inside files
            item(
                "out-vid",
                Some("other-root"),
                Some("h-vid"),
                Some(200),
                EntryKind::File,
                EntryCategory::Video,
                Some(110),
            ),
            item(
                "out-single",
                None,
                Some("mmm-single"),
                Some(300),
                EntryKind::File,
                EntryCategory::Video,
                Some(120),
            ),
        ],
    );

    let mut q = query(DuplicateScope::Folder {
        id: EntryId("scope-root".into()),
        recursive: true,
    });
    q.categories = vec![EntryCategory::Video];
    q.min_size_bytes = 100;

    let r1 = store
        .duplicates_recursive_mode(ACCOUNT, &q, &CancelFlag::new(), false)
        .unwrap();
    let r1b = store
        .duplicates_recursive_mode(ACCOUNT, &q, &CancelFlag::new(), true)
        .unwrap();

    assert_eq!(r1b, r1);
    assert_eq!(r1b.groups.len(), 1);
    assert_eq!(r1b.groups[0].content_hash, "h-vid");
    assert_eq!(r1b.groups[0].size_bytes, 200);
    assert_eq!(
        r1b.groups[0]
            .entries
            .iter()
            .map(|entry| entry.id.0.as_str())
            .collect::<Vec<_>>(),
        ["vid-1", "vid-2"]
    );
}

#[test]
fn lc129_r1b_plan_uses_hash_rows_without_temp_btree() {
    let (dir, _store, generation) = setup();
    let conn = Connection::open(dir.path().join("duplicates.sqlite3")).unwrap();
    let sql = format!(
        "EXPLAIN QUERY PLAN {}",
        SqliteTransferStore::duplicate_large_recursive_folder_sql()
    );
    let mut stmt = conn.prepare(&sql).unwrap();
    let details = stmt
        .query_map(params![ACCOUNT, generation, "root", 1i64], |row| {
            row.get::<_, String>(3)
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
        .join(" | ");
    assert!(
        details.contains("idx_search_entries_content_hash_rows"),
        "single-pass query must use idx_search_entries_content_hash_rows: {details}"
    );
    assert!(
        !details.contains("USE TEMP B-TREE FOR ORDER BY"),
        "single-pass query must not use a temp b-tree for ORDER BY: {details}"
    );
}
