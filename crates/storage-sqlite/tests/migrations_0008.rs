mod common;

use common::search::{A, build, open, row};
use mypikpak_core::search::ports::SearchIndexStore;
use mypikpak_storage_sqlite::migrations::{self, MIGRATIONS};
use rusqlite::{Connection, params};

#[test]
fn migration_0008_adds_created_at_and_folder_coverage_idempotently() {
    let mut db = Connection::open_in_memory().unwrap();
    migrations::apply(&mut db, &MIGRATIONS[..7]).unwrap();
    db.execute(
        "INSERT INTO search_index_generations(account_scope,generation,state,coverage,started_at)
         VALUES ('a',1,'active','complete',1)",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO search_index_entries(account_scope,generation,entry_id,display_name,folded_name,entry_kind,category)
         VALUES ('a',1,'old','old','old','file','doc')", [],
    ).unwrap();
    migrations::apply(&mut db, MIGRATIONS).unwrap();
    migrations::apply(&mut db, MIGRATIONS).unwrap();
    assert_eq!(
        db.query_row("SELECT MAX(version) FROM schema_migrations", [], |row| row
            .get::<_, i64>(
            0
        ))
        .unwrap(),
        8
    );
    assert_eq!(
        db.query_row(
            "SELECT created_at FROM search_index_entries WHERE entry_id='old'",
            [],
            |row| row.get::<_, Option<i64>>(0)
        )
        .unwrap(),
        None
    );
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM search_folder_coverage", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn children_coverage_and_created_at_round_trip_use_parent_index() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let mut child = row("child", "File 2", Some(200));
    child.parent_id = Some("folder".into());
    child.created_at_ms = Some(123);
    build(&store, A, &[child]);

    store
        .mark_folder_coverage(A, Some("folder"), true, Some(456))
        .unwrap();
    let coverage = store.folder_coverage(A, Some("folder")).unwrap();
    assert!(coverage.complete);
    assert_eq!(coverage.last_reconciled_at_ms, Some(456));
    let children = store.children(A, Some("folder")).unwrap();
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].created_at_ms, Some(123));

    let db = Connection::open(dir.path().join("mypikpak.sqlite3")).unwrap();
    db.execute_batch("ANALYZE").unwrap();
    let details = db.prepare(
        "EXPLAIN QUERY PLAN SELECT entry_id FROM search_index_entries INDEXED BY idx_search_entries_parent
         WHERE account_scope=?1 AND generation=?2 AND parent_id IS ?3",
    ).unwrap().query_map(params![A, 1_i64, "folder"], |row| row.get::<_, String>(3))
        .unwrap().collect::<Result<Vec<_>, _>>().unwrap().join(" | ");
    assert!(
        details.contains("idx_search_entries_parent"),
        "query plan: {details}"
    );
}
