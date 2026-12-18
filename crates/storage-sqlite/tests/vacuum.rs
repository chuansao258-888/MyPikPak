#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

use std::time::{Duration, Instant};

use common::search::{A, build, row};
use mypikpak_core::search::ports::{IndexedEntry, SearchIndexStore};
use mypikpak_storage_sqlite::SqliteTransferStore;

fn bulk_rows(count: usize) -> Vec<IndexedEntry> {
    let pad = "p".repeat(180);
    (0..count)
        .map(|i| {
            row(
                &format!("vac-{i}"),
                &format!("真空文件-{i}-{pad}"),
                Some(i as i64),
            )
        })
        .collect()
}

fn wait_until(timeout: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    cond()
}

/// `clear_account` retires generations and hands their chunked deletion to the
/// background purge worker. Wait on the persisted state until that work has
/// actually drained instead of assuming a fixed wall-clock window.
fn wait_purge_drained(path: &std::path::Path) {
    let observer = rusqlite::Connection::open(path).unwrap();
    observer.busy_timeout(Duration::from_secs(5)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let entries: i64 = observer
            .query_row(
                "SELECT COUNT(*) FROM search_index_entries WHERE account_scope = ?1",
                [A],
                |row| row.get(0),
            )
            .unwrap();
        let generations: i64 = observer
            .query_row(
                "SELECT COUNT(*) FROM search_index_generations WHERE account_scope = ?1",
                [A],
                |row| row.get(0),
            )
            .unwrap();
        if entries == 0 && generations == 0 {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "background purge did not finish (entries={entries}, generations={generations})"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn new_db_reports_incremental_auto_vacuum() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("mypikpak.sqlite3")).unwrap();
    assert_eq!(store.auto_vacuum_mode_for_test().unwrap(), 2);
}

#[test]
fn deleting_generation_shrinks_page_count_across_idle_ticks() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mypikpak.sqlite3");
    let store = std::sync::Arc::new(SqliteTransferStore::open(&path).unwrap());
    let entries = bulk_rows(20_000);
    build(&store, A, &entries);
    store.checkpoint_truncate_for_test().unwrap();
    let page_count_before = store.page_count_for_test().unwrap();

    store.clear_account(A).unwrap();
    wait_purge_drained(&path);
    assert!(
        wait_until(Duration::from_secs(5), || {
            store.freelist_count_for_test().unwrap_or(0) > 4096
        }),
        "expected freelist_count > 4096 after retiring 20k rows"
    );

    store.set_idle_checkpoint_delay_for_test(Duration::from_millis(60));
    assert!(
        wait_until(Duration::from_secs(5), || {
            store.page_count_for_test().unwrap_or(i64::MAX) < page_count_before
        }),
        "expected page_count to shrink from {page_count_before} across idle ticks"
    );
    let page_count_after = store.page_count_for_test().unwrap();
    assert!(page_count_after < page_count_before);
}

#[test]
fn idle_ticks_do_not_vacuum_while_generation_is_building() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mypikpak.sqlite3");
    let store = std::sync::Arc::new(SqliteTransferStore::open(&path).unwrap());
    let entries = bulk_rows(20_000);
    build(&store, A, &entries);
    store.clear_account(A).unwrap();
    wait_purge_drained(&path);
    assert!(
        wait_until(Duration::from_secs(5), || {
            store.freelist_count_for_test().unwrap_or(0) > 4096
        }),
        "expected freelist_count > 4096 after retiring 20k rows"
    );

    // Start a building generation before enabling short idle ticks. Wait for
    // the newly asynchronous failed-generation purge to drain so its FTS page
    // churn does not contaminate the vacuum measurement.
    store.begin_generation(A, 1_795_800_000_000).unwrap();
    assert!(
        wait_until(Duration::from_secs(5), || {
            rusqlite::Connection::open(&path)
                .and_then(|conn| {
                    conn.query_row(
                        "SELECT count(*) FROM search_index_entries WHERE account_scope=?1",
                        [A],
                        |row| row.get::<_, i64>(0),
                    )
                })
                .is_ok_and(|count| count == 0)
        }),
        "background generation purge should finish before the vacuum measurement"
    );
    store.checkpoint_truncate_for_test().unwrap();
    let page_count_before = store.page_count_for_test().unwrap();
    let freelist_before = store.freelist_count_for_test().unwrap();
    assert!(freelist_before > 4096);

    store.set_idle_checkpoint_delay_for_test(Duration::from_millis(50));
    std::thread::sleep(Duration::from_millis(300));

    assert_eq!(store.page_count_for_test().unwrap(), page_count_before);
    assert_eq!(store.freelist_count_for_test().unwrap(), freelist_before);
}

#[test]
fn legacy_db_stays_none_until_compact_after_clear() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("legacy.sqlite3");
    {
        let raw = rusqlite::Connection::open(&db_path).unwrap();
        raw.pragma_update(None, "auto_vacuum", "NONE").unwrap();
        raw.execute_batch(
            "CREATE TABLE legacy_seed (id INTEGER PRIMARY KEY, payload TEXT NOT NULL);",
        )
        .unwrap();
    }

    let store = std::sync::Arc::new(SqliteTransferStore::open(&db_path).unwrap());
    assert_eq!(store.auto_vacuum_mode_for_test().unwrap(), 0);

    let entries = bulk_rows(5_000);
    build(&store, A, &entries);
    store.checkpoint_truncate_for_test().unwrap();
    let size_before = std::fs::metadata(&db_path).unwrap().len();

    store.clear_account(A).unwrap();
    store.compact_after_clear().unwrap();

    assert_eq!(store.auto_vacuum_mode_for_test().unwrap(), 2);
    let size_after = std::fs::metadata(&db_path).unwrap().len();
    assert!(
        size_after < size_before,
        "expected legacy DB file to shrink after compact_after_clear ({size_after} < {size_before})"
    );
}
