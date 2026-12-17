#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

use common::search::{A, build, open, row};
use mypikpak_core::search::ports::SearchIndexStore;
use mypikpak_storage_sqlite::{
    SqliteTransferStore,
    migrations::{self, MIGRATIONS},
};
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
    migrations::apply(&mut db, &MIGRATIONS[..8]).unwrap();
    migrations::apply(&mut db, &MIGRATIONS[..8]).unwrap();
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

#[test]
fn active_generation_predates_0008_distinguishes_pre_and_post_migration_builds() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("mypikpak.sqlite3");
    {
        let mut db = Connection::open(&db_path).unwrap();
        migrations::apply(&mut db, &MIGRATIONS[..7]).unwrap();
        db.execute(
            "INSERT INTO search_index_generations(account_scope,generation,state,coverage,started_at,finished_at)
             VALUES (?1,1,'active','complete',100,200)",
            params![A],
        )
        .unwrap();
        db.execute(
            "INSERT INTO search_index_entries(account_scope,generation,entry_id,display_name,folded_name,entry_kind,category)
             VALUES (?1,1,'old','old','old','file','doc')",
            params![A],
        )
        .unwrap();
    }
    let store = std::sync::Arc::new(SqliteTransferStore::open(&db_path).unwrap());
    assert!(!store.recent_created_at_complete(A).unwrap());
    assert!(store.active_generation_predates_0008(A).unwrap());

    let mut post_row = row("new", "new", Some(200));
    post_row.created_at_ms = Some(300);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let g2 = store.begin_generation(A, now).unwrap();
    store.insert_batch(A, g2, &[post_row]).unwrap();
    store
        .activate_generation(A, g2, common::search::coverage(true), 1, 1, now + 1)
        .unwrap();
    assert!(store.recent_created_at_complete(A).unwrap());
    assert!(!store.active_generation_predates_0008(A).unwrap());
}

#[test]
fn active_generation_predates_0008_treats_legacy_small_and_pre_epoch_as_true() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("mypikpak.sqlite3");
    let store = std::sync::Arc::new(SqliteTransferStore::open(&db_path).unwrap());

    // 1. Legacy small timestamp (< 10^12) is treated as unknown -> predates 0008.
    let g1 = store.begin_generation(A, 100).unwrap();
    store
        .insert_batch(A, g1, &[row("legacy", "legacy", Some(200))])
        .unwrap();
    store
        .activate_generation(A, g1, common::search::coverage(true), 1, 1, 200)
        .unwrap();
    assert!(store.active_generation_predates_0008(A).unwrap());

    // 2. Epoch timestamp older than migration 0008's applied_at -> predates 0008.
    let g2 = store.begin_generation(A, 1_500_000_000_000).unwrap();
    store
        .insert_batch(A, g2, &[row("old-epoch", "old-epoch", Some(200))])
        .unwrap();
    store
        .activate_generation(
            A,
            g2,
            common::search::coverage(true),
            1,
            1,
            1_500_000_000_001,
        )
        .unwrap();
    assert!(store.active_generation_predates_0008(A).unwrap());

    // 3. Epoch timestamp >= applied_at does NOT predate 0008, even when a row lacks created_at.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let g3 = store.begin_generation(A, now).unwrap();
    store
        .insert_batch(A, g3, &[row("post-null", "post-null", None)])
        .unwrap();
    store
        .activate_generation(A, g3, common::search::coverage(true), 1, 1, now + 1)
        .unwrap();
    assert!(!store.recent_created_at_complete(A).unwrap());
    assert!(!store.active_generation_predates_0008(A).unwrap());
}
