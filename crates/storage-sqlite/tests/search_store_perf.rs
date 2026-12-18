#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

#[path = "../../core/tests/support/budget.rs"]
mod budget_support;

use budget_support::budget;
use std::sync::Arc;

use common::search::{A, build, coverage, open, row};
use mypikpak_core::search::ports::{IndexedEntry, SearchIndexStore};
use mypikpak_domain::drive::{EntryCategory, EntryKind};
use mypikpak_storage_sqlite::SqliteTransferStore;

#[test]
fn long_build_does_not_block_concurrent_search_query() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    build(&store, A, &[row("seed", "海边种子", Some(1000))]);
    let g2 = store.begin_generation(A, 2).unwrap();

    let writer_store = store.clone();
    let writer = std::thread::spawn(move || {
        for page in 0..8 {
            let entries: Vec<IndexedEntry> = (0..500)
                .map(|i| {
                    let idx = page * 500 + i;
                    row(
                        &format!("bulk-{idx}"),
                        &format!("海边批量-{idx}"),
                        Some(idx as i64),
                    )
                })
                .collect();
            writer_store
                .commit_build_page(
                    A,
                    g2,
                    &entries,
                    Some(&format!("tok-{page}")),
                    None,
                    1,
                    ((page + 1) * 500) as u64,
                )
                .unwrap();
        }
    });

    for _ in 0..10 {
        let started = std::time::Instant::now();
        let rows = store
            .query_generations(A, &[g2, 1], "海边", None, None, 50)
            .unwrap();
        let elapsed = started.elapsed();
        eprintln!("long_build_does_not_block_concurrent_search_query elapsed={elapsed:?}");
        assert!(!rows.is_empty());
        assert!(
            elapsed < budget(std::time::Duration::from_millis(200)),
            "concurrent search query took {elapsed:?}, expected < 200ms"
        );
    }

    writer.join().unwrap();
}

#[test]
fn long_write_tx_does_not_block_concurrent_search_read_or_status() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let g1 = build(&store, A, &[row("seed", "海边种子", Some(1000))]);

    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let writer_store = store.clone();
    let writer = std::thread::spawn(move || {
        writer_store
            .gate_write_tx_for_test(entered_tx, release_rx)
            .unwrap();
    });
    entered_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();

    let started = std::time::Instant::now();
    let rows = store.query_page(A, g1, "海边", None, None, 10).unwrap();
    let status = store.status(A).unwrap();
    let dir_rows = store.list_directory_entries(A, g1, None).unwrap();
    let elapsed = started.elapsed();
    release_tx.send(()).unwrap();
    eprintln!("long_write_tx_does_not_block_concurrent_search_read elapsed={elapsed:?}");

    assert_eq!(rows.len(), 1);
    assert_eq!(status.active.as_ref().unwrap().generation, g1);
    assert_eq!(dir_rows.len(), 1);
    assert!(
        elapsed < budget(std::time::Duration::from_millis(200)),
        "UI reads blocked behind writer tx for {elapsed:?}"
    );

    writer.join().unwrap();
}

#[test]
fn per_page_write_uses_single_transaction() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("mypikpak.sqlite3");
    let store = Arc::new(SqliteTransferStore::open(&db_path).unwrap());
    let g1 = store.begin_generation(A, 1).unwrap();

    let observer =
        rusqlite::Connection::open_with_flags(&db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let version_before: i64 = observer
        .pragma_query_value(None, "data_version", |r| r.get(0))
        .unwrap();

    let entries: Vec<IndexedEntry> = (0..500)
        .map(|i| row(&format!("p1-{i}"), &format!("文件-{i}"), Some(i)))
        .collect();
    store
        .commit_build_page(A, g1, &entries, Some("tok-2"), Some("sync-1"), 1, 500)
        .unwrap();

    let version_after_page: i64 = observer
        .pragma_query_value(None, "data_version", |r| r.get(0))
        .unwrap();
    assert_eq!(
        version_after_page - version_before,
        1,
        "commit_build_page must commit 500 rows in exactly 1 transaction"
    );

    let entries2: Vec<IndexedEntry> = (0..500)
        .map(|i| row(&format!("p2-{i}"), &format!("批-{i}"), Some(i)))
        .collect();
    store.insert_batch(A, g1, &entries2).unwrap();
    let version_after_batch: i64 = observer
        .pragma_query_value(None, "data_version", |r| r.get(0))
        .unwrap();
    assert_eq!(
        version_after_batch - version_after_page,
        1,
        "insert_batch must commit 500 rows in exactly 1 transaction"
    );
}

#[test]
fn wal_and_normal_synchronous_are_configured() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("mypikpak.sqlite3");
    let store = Arc::new(SqliteTransferStore::open(&db_path).unwrap());
    assert_eq!(store.synchronous_mode_for_test().unwrap(), 1);
    let observer = rusqlite::Connection::open(&db_path).unwrap();
    let journal_mode: String = observer
        .pragma_query_value(None, "journal_mode", |r| r.get(0))
        .unwrap();
    assert_eq!(journal_mode.to_ascii_lowercase(), "wal");
}

#[test]
fn chunked_generation_deletion_keeps_searches_answerable_and_finishes() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("mypikpak.sqlite3");
    let store = Arc::new(SqliteTransferStore::open(&db_path).unwrap());

    let g1 = store.begin_generation(A, 1).unwrap();
    for chunk in 0..50 {
        let entries: Vec<IndexedEntry> = (0..500)
            .map(|i| {
                let idx = chunk * 500 + i;
                row(&format!("old-{idx}"), &format!("旧代文件-{idx}"), Some(idx))
            })
            .collect();
        store.insert_batch(A, g1, &entries).unwrap();
    }
    store
        .activate_generation(A, g1, coverage(true), 1, 25_000, 2)
        .unwrap();

    let g2 = store.begin_generation(A, 3).unwrap();
    store
        .insert_batch(A, g2, &[row("fresh", "新代目标", Some(99_999))])
        .unwrap();
    store
        .activate_generation(A, g2, coverage(true), 1, 1, 4)
        .unwrap();

    // Searches against g2 work immediately and g1 is immediately invisible.
    let started = std::time::Instant::now();
    let hits = store.query_page(A, g2, "新代", None, None, 10).unwrap();
    let elapsed = started.elapsed();
    eprintln!("chunked_generation_deletion query elapsed={elapsed:?}");
    assert!(elapsed < budget(std::time::Duration::from_millis(200)));
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].entry_id, "fresh");
    assert!(
        store
            .query_page(A, g1, "", None, None, 10)
            .unwrap()
            .is_empty()
    );

    // Wait for background chunked deletion to finish removing g1's 25,000 rows + gen row.
    let observer =
        rusqlite::Connection::open_with_flags(&db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        let remaining_entries: i64 = observer
            .query_row(
                "SELECT COUNT(*) FROM search_index_entries WHERE account_scope = ?1 AND generation = ?2",
                rusqlite::params![A, g1],
                |r| r.get(0),
            )
            .unwrap();
        let remaining_gens: i64 = observer
            .query_row(
                "SELECT COUNT(*) FROM search_index_generations WHERE account_scope = ?1 AND generation = ?2",
                rusqlite::params![A, g1],
                |r| r.get(0),
            )
            .unwrap();
        if remaining_entries == 0 && remaining_gens == 0 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "chunked purge did not finish in time (entries={remaining_entries}, gens={remaining_gens})"
        );
        // Keep verifying searches stay responsive mid-purge.
        let mid_hits = store.query_page(A, g2, "新代", None, None, 10).unwrap();
        assert_eq!(mid_hits.len(), 1);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn folder_preview_query_is_batched_and_bounded_to_three_media_rows_per_parent() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let mut entries = Vec::new();
    for parent in ["folder-a", "folder-b"] {
        for index in 0..1_000 {
            entries.push(IndexedEntry {
                width: None,
                height: None,
                entry_id: format!("{parent}-media-{index:04}"),
                parent_id: Some(parent.into()),
                display_name: format!("media-{index}.jpg"),
                folded_name: format!("media-{index}.jpg"),
                entry_kind: EntryKind::File,
                category: if index % 2 == 0 {
                    EntryCategory::Image
                } else {
                    EntryCategory::Video
                },
                size_bytes: Some(1),
                content_hash: None,
                modified_at_ms: Some(index),
                created_at_ms: Some(index),
                starred: false,
                shared: Some(false),
                uploaded: Some(false),
            });
        }
    }
    build(&store, A, &entries);

    let started = std::time::Instant::now();
    let rows = store
        .preview_children(A, &["folder-a".into(), "folder-b".into()], 3)
        .unwrap();
    let elapsed = started.elapsed();
    eprintln!("folder_preview_query elapsed={elapsed:?}");
    assert!(elapsed < budget(std::time::Duration::from_millis(300)));
    assert_eq!(rows.len(), 6);
    assert_eq!(
        rows.iter()
            .filter(|(parent, _)| parent == "folder-a")
            .count(),
        3
    );
    assert_eq!(
        rows.iter()
            .filter(|(parent, _)| parent == "folder-b")
            .count(),
        3
    );
}

#[test]
fn wal_exceeds_64mib_then_idle_checkpoint_shrinks_and_preserves_data() {
    const WAL_LIMIT: u64 = 64 * 1024 * 1024;
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("mypikpak.sqlite3");
    let wal_path = dir.path().join("mypikpak.sqlite3-wal");
    let store = Arc::new(SqliteTransferStore::open(&db_path).unwrap());
    store.set_idle_checkpoint_delay_for_test(std::time::Duration::from_millis(80));

    // Hold a read snapshot on an external connection so PASSIVE checkpoints
    // cannot reset the WAL while we write > 64 MiB of frames.
    let mut reader =
        rusqlite::Connection::open_with_flags(&db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let tx = reader.transaction().unwrap();
    let _ = tx
        .query_row("SELECT COUNT(*) FROM search_index_generations", [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap();

    let g1 = store.begin_generation(A, 1).unwrap();
    let pad = "x".repeat(400);
    let mut total = 0u64;
    let mut page = 0u64;
    while std::fs::metadata(&wal_path).map(|m| m.len()).unwrap_or(0) <= WAL_LIMIT + 1024 * 1024 {
        let entries: Vec<IndexedEntry> = (0..500)
            .map(|i| {
                let idx = page * 500 + i;
                row(
                    &format!("wal-{idx}"),
                    &format!("文件-{idx}-{pad}"),
                    Some(idx as i64),
                )
            })
            .collect();
        total += entries.len() as u64;
        store
            .commit_build_page(
                A,
                g1,
                &entries,
                Some(&format!("tok-{page}")),
                None,
                1,
                total,
            )
            .unwrap();
        page += 1;
        assert!(page < 400, "WAL did not exceed 64 MiB within 200k rows");
    }
    store
        .activate_generation(A, g1, coverage(true), 1, total, 2)
        .unwrap();
    let peak_wal = std::fs::metadata(&wal_path).unwrap().len();
    assert!(
        peak_wal > WAL_LIMIT,
        "expected peak WAL > 64 MiB, got {peak_wal}"
    );

    // Release the external snapshot and wait for the idle TRUNCATE checkpoint.
    tx.finish().unwrap();
    drop(reader);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        if std::fs::metadata(&wal_path).map(|m| m.len()).unwrap_or(0) <= WAL_LIMIT {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let after_idle_wal = std::fs::metadata(&wal_path).map(|m| m.len()).unwrap_or(0);
    assert!(
        after_idle_wal <= WAL_LIMIT,
        "expected WAL <= 64 MiB after idle checkpoint, got {after_idle_wal}"
    );
    assert_eq!(
        store.status(A).unwrap().active.unwrap().indexed_entries,
        total
    );
    assert_eq!(
        store
            .entry(A, &format!("wal-{}", total - 1))
            .unwrap()
            .map(|r| r.entry_id),
        Some(format!("wal-{}", total - 1))
    );

    // Read-pool connections must release snapshots immediately so a subsequent
    // TRUNCATE checkpoint completes with busy == 0.
    let _ = store.query_page(A, g1, "文件", None, None, 10).unwrap();
    let _ = store.status(A).unwrap();
    let (busy, _, _) = store.checkpoint_truncate_for_test().unwrap();
    assert_eq!(busy, 0, "read-pool connections must not hold snapshots");

    // Shutdown checkpoint also truncates WAL cleanly.
    drop(store);
    let after_shutdown_wal = std::fs::metadata(&wal_path).map(|m| m.len()).unwrap_or(0);
    assert!(
        after_shutdown_wal <= WAL_LIMIT,
        "expected WAL <= 64 MiB after shutdown, got {after_shutdown_wal}"
    );
}

#[test]
fn idle_checkpoint_busy_does_not_spin_and_succeeds_after_reader_releases() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("mypikpak.sqlite3");
    let wal_path = dir.path().join("mypikpak.sqlite3-wal");
    let store = Arc::new(SqliteTransferStore::open(&db_path).unwrap());
    let idle_delay = std::time::Duration::from_millis(80);
    store.set_idle_checkpoint_delay_for_test(idle_delay);

    // Hold a read snapshot on an external connection so TRUNCATE returns busy.
    let mut reader =
        rusqlite::Connection::open_with_flags(&db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let tx = reader.transaction().unwrap();
    let _ = tx
        .query_row("SELECT COUNT(*) FROM search_index_generations", [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap();

    // Perform a write so the writer loop marks `dirty = true`.
    let g1 = store.begin_generation(A, 1_795_800_000_000).unwrap();
    store
        .insert_batch(A, g1, &[row("busy-1", "busy-1", Some(1))])
        .unwrap();
    store
        .activate_generation(A, g1, coverage(true), 1, 1, 1_795_800_000_001)
        .unwrap();

    // Wait 3 idle periods while the reader holds the snapshot.
    std::thread::sleep(idle_delay * 3 + std::time::Duration::from_millis(20));
    let attempts_while_busy = store.idle_checkpoint_attempts_for_test();
    assert!(
        (1..=4).contains(&attempts_while_busy),
        "expected 1..=4 idle checkpoint attempts within 3 idle periods (no spin), got {attempts_while_busy}"
    );
    assert!(
        std::fs::metadata(&wal_path).map(|m| m.len()).unwrap_or(0) > 0,
        "expected WAL to remain non-empty while reader holds snapshot"
    );

    // Release the reader and wait for the idle checkpoint to succeed.
    tx.finish().unwrap();
    drop(reader);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(7);
    while std::time::Instant::now() < deadline {
        if std::fs::metadata(&wal_path).map(|m| m.len()).unwrap_or(0) == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert_eq!(
        std::fs::metadata(&wal_path).map(|m| m.len()).unwrap_or(0),
        0,
        "expected idle TRUNCATE checkpoint to truncate WAL after reader released"
    );
    let attempts_after_release = store.idle_checkpoint_attempts_for_test();
    let (busy_after, _, _) = store.checkpoint_truncate_for_test().unwrap();
    assert_eq!(
        busy_after, 0,
        "expected TRUNCATE to succeed after reader released"
    );

    // Once succeeded (`dirty = false`), sleeping further idle periods must not keep retrying.
    std::thread::sleep(idle_delay * 2 + std::time::Duration::from_millis(20));
    assert_eq!(
        store.idle_checkpoint_attempts_for_test(),
        attempts_after_release,
        "expected no extra idle checkpoint attempts after WAL was truncated"
    );
}

#[test]
fn inherited_wal_from_unclean_exit_is_truncated_on_idle_without_writes() {
    const MIN_WAL_BYTES: u64 = 4 * 1024 * 1024;
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("mypikpak.sqlite3");
    let wal_path = dir.path().join("mypikpak.sqlite3-wal");

    // Initialize schema first, then drop the store cleanly so no background threads remain.
    let init_store = SqliteTransferStore::open(&db_path).unwrap();
    drop(init_store);

    // Simulate a prior process that wrote > 4 MiB to the WAL and exited without
    // a clean close/checkpoint (wal_autocheckpoint=0 + mem::forget skips close-time
    // checkpointing while leaving no active transaction lock).
    let raw_conn = rusqlite::Connection::open(&db_path).unwrap();
    raw_conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    raw_conn
        .pragma_update(None, "wal_autocheckpoint", 0)
        .unwrap();
    raw_conn
        .execute_batch(
            "CREATE TABLE IF NOT EXISTS wal_seed (id INTEGER PRIMARY KEY, payload TEXT NOT NULL);",
        )
        .unwrap();
    let pad = "x".repeat(4096);
    for batch in 0..2000 {
        raw_conn
            .execute(
                "INSERT INTO wal_seed (id, payload) VALUES (?1, ?2)",
                rusqlite::params![batch, &pad],
            )
            .unwrap();
        if batch % 200 == 199
            && std::fs::metadata(&wal_path).map(|m| m.len()).unwrap_or(0) >= MIN_WAL_BYTES
        {
            break;
        }
    }
    let inherited_wal = std::fs::metadata(&wal_path).map(|m| m.len()).unwrap_or(0);
    assert!(
        inherited_wal >= MIN_WAL_BYTES,
        "expected inherited WAL >= {MIN_WAL_BYTES} bytes, got {inherited_wal}"
    );
    std::mem::forget(raw_conn);

    // Reopen the store, configure a short idle delay, and perform NO writes.
    let store = SqliteTransferStore::open(&db_path).unwrap();
    store.set_idle_checkpoint_delay_for_test(std::time::Duration::from_millis(80));

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        if std::fs::metadata(&wal_path).map(|m| m.len()).unwrap_or(0) == 0
            && store.idle_checkpoint_attempts_for_test() >= 1
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }

    let final_wal = std::fs::metadata(&wal_path).map(|m| m.len()).unwrap_or(0);
    let attempts = store.idle_checkpoint_attempts_for_test();
    assert_eq!(
        final_wal, 0,
        "expected inherited WAL ({inherited_wal} bytes) to be truncated to 0 without writes, got {final_wal}"
    );
    assert!(
        attempts >= 1,
        "expected idle_checkpoint_attempts >= 1, got {attempts}"
    );
}
