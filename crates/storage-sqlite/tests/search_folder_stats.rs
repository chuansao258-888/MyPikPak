#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::sync::Arc;

use mypikpak_core::search::ports::{IndexedEntry, SearchIndexStore};
use mypikpak_domain::{
    drive::{EntryCategory, EntryKind, FolderStats},
    search::{CoverageCompleteness, CoverageSource, SearchCoverage},
};
use mypikpak_storage_sqlite::SqliteTransferStore;
use rusqlite::{Connection, params};

const ACCOUNT: &str = "synthetic-folder-stats";

fn open(dir: &tempfile::TempDir) -> (Arc<SqliteTransferStore>, std::path::PathBuf) {
    let path = dir.path().join("mypikpak.sqlite3");
    let store = Arc::new(SqliteTransferStore::open(&path).expect("store opens"));
    (store, path)
}

fn complete_coverage() -> SearchCoverage {
    SearchCoverage {
        source: CoverageSource::Local,
        completeness: CoverageCompleteness::Complete,
        reason: None,
    }
}

fn folder(id: &str, parent_id: Option<&str>, name: &str) -> IndexedEntry {
    IndexedEntry {
        width: None,
        height: None,
        entry_id: id.into(),
        parent_id: parent_id.map(str::to_owned),
        display_name: name.into(),
        folded_name: name.to_lowercase(),
        entry_kind: EntryKind::Folder,
        category: EntryCategory::Folder,
        size_bytes: None,
        content_hash: None,
        modified_at_ms: Some(1_000),
        created_at_ms: Some(900),
        starred: false,
        shared: None,
        uploaded: None,
    }
}

fn file(id: &str, parent_id: Option<&str>, name: &str, size_bytes: Option<u64>) -> IndexedEntry {
    IndexedEntry {
        width: None,
        height: None,
        entry_id: id.into(),
        parent_id: parent_id.map(str::to_owned),
        display_name: name.into(),
        folded_name: name.to_lowercase(),
        entry_kind: EntryKind::File,
        category: EntryCategory::Doc,
        size_bytes,
        content_hash: None,
        modified_at_ms: Some(1_000),
        created_at_ms: Some(900),
        starred: false,
        shared: None,
        uploaded: None,
    }
}

#[test]
fn recursive_folder_stats_sums_nested_descendants_and_uses_parent_index() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = open(&dir);

    let generation = store.begin_generation(ACCOUNT, 100).unwrap();
    store
        .insert_batch(
            ACCOUNT,
            generation,
            &[
                folder("root-a", None, "RootA"),
                folder("empty-dir", None, "Empty"),
                file("top-file", Some("root-a"), "a.txt", Some(150)),
                folder("sub-1", Some("root-a"), "Sub1"),
                file("sub-file-1", Some("sub-1"), "b.bin", Some(350)),
                folder("sub-2", Some("sub-1"), "Sub2"),
                file("deep-file", Some("sub-2"), "c.bin", Some(500)),
                // Sibling outside root-a must not be counted.
                file("other-file", None, "other.txt", Some(9_999)),
            ],
        )
        .unwrap();
    store
        .activate_generation(ACCOUNT, generation, complete_coverage(), 200, 1, 200)
        .unwrap();

    // Nested folder stats: 2 subfolders (sub-1, sub-2), 3 files (150 + 350 + 500 = 1000).
    let stats = store
        .folder_stats(ACCOUNT, "root-a", 2_000_000, 3_000)
        .unwrap();
    assert_eq!(
        stats,
        Some(FolderStats {
            folder_count: 2,
            file_count: 3,
            total_size_bytes: 1_000,
            partial: false,
        })
    );

    // Empty folder returns zeroed stats (Some), not None.
    assert_eq!(
        store
            .folder_stats(ACCOUNT, "empty-dir", 2_000_000, 3_000)
            .unwrap(),
        Some(FolderStats {
            folder_count: 0,
            file_count: 0,
            total_size_bytes: 0,
            partial: false,
        })
    );

    // Missing folder returns None.
    assert_eq!(
        store
            .folder_stats(ACCOUNT, "non-existent", 2_000_000, 3_000)
            .unwrap(),
        None
    );

    // Partial cutoff when max_rows is smaller than descendant count (5 descendants total).
    let partial = store
        .folder_stats(ACCOUNT, "root-a", 2, 3_000)
        .unwrap()
        .expect("partial stats");
    assert!(partial.partial);
    assert_eq!(partial.folder_count + partial.file_count, 2);

    // Partial cutoff when timeout_ms = 0.
    let timed_out = store
        .folder_stats(ACCOUNT, "root-a", 2_000_000, 0)
        .unwrap()
        .expect("timed out stats");
    assert!(timed_out.partial);

    // Verify the recursive CTE uses idx_search_entries_parent.
    let conn = Connection::open(path).unwrap();
    let mut stmt = conn
        .prepare(
            "EXPLAIN QUERY PLAN
             WITH RECURSIVE tree(entry_id, entry_kind, size_bytes, depth) AS (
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
        .unwrap();
    let plan: Vec<String> = stmt
        .query_map(params![ACCOUNT, generation, "root-a", 100i64], |row| {
            row.get::<_, String>(3)
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let joined = plan.join("\n");
    assert!(
        joined.contains("idx_search_entries_parent"),
        "expected idx_search_entries_parent in query plan, got: {joined}"
    );
}
