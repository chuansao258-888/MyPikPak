mod common;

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
        assert!(!rows.is_empty());
        assert!(
            elapsed < std::time::Duration::from_millis(200),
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

    let writer_store = store.clone();
    let writer = std::thread::spawn(move || {
        writer_store
            .hold_write_tx_for_test(std::time::Duration::from_millis(500))
            .unwrap();
    });

    // Give the writer thread a moment to acquire BEGIN IMMEDIATE.
    std::thread::sleep(std::time::Duration::from_millis(60));

    let started = std::time::Instant::now();
    let rows = store.query_page(A, g1, "海边", None, None, 10).unwrap();
    let status = store.status(A).unwrap();
    let dir_rows = store.list_directory_entries(A, g1, None).unwrap();
    let elapsed = started.elapsed();

    assert_eq!(rows.len(), 1);
    assert_eq!(status.active.as_ref().unwrap().generation, g1);
    assert_eq!(dir_rows.len(), 1);
    assert!(
        elapsed < std::time::Duration::from_millis(200),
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
    assert!(started.elapsed() < std::time::Duration::from_millis(200));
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
    assert!(started.elapsed() < std::time::Duration::from_millis(300));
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
