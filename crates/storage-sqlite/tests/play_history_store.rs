use mypikpak_core::playback::ports::{PlayHistoryStore, PlayHistoryStoreError};
use mypikpak_domain::playback::{
    EntryId, HistoryClearScope, HistoryClearToken, HistoryEntry, HistoryFilter, HistoryStatus,
    HistoryWriteVerdict, MediaCategory, StreamGrant,
};
use mypikpak_storage_sqlite::SqliteTransferStore;
use rusqlite::Connection;
use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

const ACCOUNT_A: &str = "account-a";
const ACCOUNT_B: &str = "account-b";

fn open() -> (tempfile::TempDir, SqliteTransferStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("history.sqlite")).unwrap();
    (dir, store)
}
fn entry(
    id: &str,
    name: &str,
    status: HistoryStatus,
    position: u64,
    duration: u64,
    updated: i64,
) -> HistoryEntry {
    HistoryEntry {
        entry_id: EntryId(id.into()),
        entry_name: name.into(),
        category: MediaCategory::Video,
        position_ms: position,
        duration_ms: duration,
        status,
        updated_at: updated,
    }
}

#[test]
fn upsert_inserts_then_updates_one_row() {
    let (_dir, store) = open();
    assert_eq!(
        store
            .upsert(
                ACCOUNT_A,
                &entry("e", "old", HistoryStatus::Resumable, 1, 10, 1),
                0
            )
            .unwrap(),
        HistoryWriteVerdict::Recorded
    );
    assert_eq!(
        store
            .upsert(
                ACCOUNT_A,
                &entry("e", "new", HistoryStatus::Resumable, 2, 20, 2),
                0
            )
            .unwrap(),
        HistoryWriteVerdict::Recorded
    );
    let rows = store.list(ACCOUNT_A, HistoryFilter::All).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].entry_name, "new");
    assert_eq!(rows[0].position_ms, 2);
}

#[test]
fn upsert_with_older_epoch_returns_stale_and_writes_nothing() {
    let (_dir, store) = open();
    store
        .upsert(
            ACCOUNT_A,
            &entry("e", "keep", HistoryStatus::Resumable, 1, 10, 1),
            0,
        )
        .unwrap();
    store.clear(ACCOUNT_A, &HistoryClearScope::All).unwrap();
    assert_eq!(
        store
            .upsert(
                ACCOUNT_A,
                &entry("e", "stale", HistoryStatus::Resumable, 2, 10, 2),
                0
            )
            .unwrap(),
        HistoryWriteVerdict::StaleEpoch
    );
    assert!(
        store
            .list(ACCOUNT_A, HistoryFilter::All)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn list_orders_by_updated_at_desc_and_filters_all_resumable_unavailable() {
    let (_dir, store) = open();
    store
        .upsert(
            ACCOUNT_A,
            &entry("old", "old", HistoryStatus::Unavailable, 0, 0, 1),
            0,
        )
        .unwrap();
    store
        .upsert(
            ACCOUNT_A,
            &entry("new", "new", HistoryStatus::Resumable, 2, 10, 3),
            0,
        )
        .unwrap();
    assert_eq!(
        store
            .list(ACCOUNT_A, HistoryFilter::All)
            .unwrap()
            .iter()
            .map(|e| e.entry_id.0.as_str())
            .collect::<Vec<_>>(),
        ["new", "old"]
    );
    assert_eq!(
        store
            .list(ACCOUNT_A, HistoryFilter::Resumable)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        store
            .list(ACCOUNT_A, HistoryFilter::Unavailable)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn list_is_account_scoped() {
    let (_dir, store) = open();
    store
        .upsert(
            ACCOUNT_A,
            &entry("e", "a", HistoryStatus::Resumable, 1, 2, 1),
            0,
        )
        .unwrap();
    store
        .upsert(
            ACCOUNT_B,
            &entry("e", "b", HistoryStatus::Resumable, 1, 2, 1),
            0,
        )
        .unwrap();
    assert_eq!(
        store.list(ACCOUNT_A, HistoryFilter::All).unwrap()[0].entry_name,
        "a"
    );
    assert_eq!(
        store.list(ACCOUNT_B, HistoryFilter::All).unwrap()[0].entry_name,
        "b"
    );
}

#[test]
fn mark_unavailable_and_back_to_resumable() {
    let (_dir, store) = open();
    store
        .upsert(
            ACCOUNT_A,
            &entry("e", "e", HistoryStatus::Resumable, 1, 2, 1),
            0,
        )
        .unwrap();
    store.mark_unavailable(ACCOUNT_A, "e").unwrap();
    assert_eq!(
        store
            .list(ACCOUNT_A, HistoryFilter::Unavailable)
            .unwrap()
            .len(),
        1
    );
    store
        .upsert(
            ACCOUNT_A,
            &entry("e", "e", HistoryStatus::Resumable, 1, 2, 2),
            0,
        )
        .unwrap();
    assert_eq!(
        store
            .list(ACCOUNT_A, HistoryFilter::Resumable)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn clear_entry_removes_only_that_row_and_bumps_epoch() {
    let (_dir, store) = open();
    store
        .upsert(
            ACCOUNT_A,
            &entry("one", "1", HistoryStatus::Resumable, 1, 2, 1),
            0,
        )
        .unwrap();
    store
        .upsert(
            ACCOUNT_A,
            &entry("two", "2", HistoryStatus::Resumable, 1, 2, 1),
            0,
        )
        .unwrap();
    assert_eq!(
        store
            .clear(ACCOUNT_A, &HistoryClearScope::Entry(EntryId("one".into())))
            .unwrap(),
        (1, 1)
    );
    assert_eq!(store.list(ACCOUNT_A, HistoryFilter::All).unwrap().len(), 1);
}

#[test]
fn clear_all_removes_only_this_account_and_bumps_epoch() {
    let (_dir, store) = open();
    store
        .upsert(
            ACCOUNT_A,
            &entry("a", "a", HistoryStatus::Resumable, 1, 2, 1),
            0,
        )
        .unwrap();
    store
        .upsert(
            ACCOUNT_B,
            &entry("b", "b", HistoryStatus::Resumable, 1, 2, 1),
            0,
        )
        .unwrap();
    assert_eq!(
        store.clear(ACCOUNT_A, &HistoryClearScope::All).unwrap(),
        (1, 1)
    );
    assert_eq!(store.list(ACCOUNT_B, HistoryFilter::All).unwrap().len(), 1);
}

#[test]
fn clear_failure_rolls_back_rows_and_epoch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.sqlite");
    {
        let mut db = Connection::open(&path).unwrap();
        mypikpak_storage_sqlite::migrations::apply(
            &mut db,
            mypikpak_storage_sqlite::migrations::MIGRATIONS,
        )
        .unwrap();
        db.execute("INSERT INTO play_history(account_scope,entry_id,entry_name,category,status,position_ms,duration_ms,session_epoch,updated_at) VALUES ('account-a','e','e','video','resumable',1,2,0,1)", []).unwrap();
        db.execute("CREATE TRIGGER fail_history_delete BEFORE DELETE ON play_history BEGIN SELECT RAISE(ABORT, 'synthetic'); END", []).unwrap();
    }
    let store = SqliteTransferStore::open(&path).unwrap();
    assert_eq!(
        store.clear(ACCOUNT_A, &HistoryClearScope::All),
        Err(PlayHistoryStoreError::Failed)
    );
    assert_eq!(store.epoch(ACCOUNT_A).unwrap(), 0);
    assert_eq!(store.list(ACCOUNT_A, HistoryFilter::All).unwrap().len(), 1);
}

#[test]
fn clear_of_missing_entry_still_bumps_epoch_once() {
    let (_dir, store) = open();
    assert_eq!(
        store
            .clear(
                ACCOUNT_A,
                &HistoryClearScope::Entry(EntryId("missing".into()))
            )
            .unwrap(),
        (0, 1)
    );
    assert_eq!(store.epoch(ACCOUNT_A).unwrap(), 1);
}

#[test]
fn epoch_defaults_to_zero() {
    let (_dir, store) = open();
    assert_eq!(store.epoch(ACCOUNT_A).unwrap(), 0);
}

#[test]
fn domain_secret_types_are_redacted_in_debug() {
    let grant = StreamGrant::new("https://secret.example/stream".into());
    let token = HistoryClearToken::new("secret-token".into());
    let grant_debug = format!("{grant:?}");
    let token_debug = format!("{token:?}");
    assert!(!grant_debug.contains("secret.example"));
    assert!(!token_debug.contains("secret-token"));
}

#[test]
fn fb_1c_history_video_only_in_all_filters() {
    let (_dir, store) = open();
    store
        .upsert(
            ACCOUNT_A,
            &entry("vid-live", "v", HistoryStatus::Resumable, 7, 60, 1),
            0,
        )
        .unwrap();
    store
        .upsert(
            ACCOUNT_A,
            &entry("vid-head", "v", HistoryStatus::Resumable, 0, 60, 2),
            0,
        )
        .unwrap();
    store
        .upsert(
            ACCOUNT_A,
            &HistoryEntry {
                category: MediaCategory::Image,
                ..entry("img", "i", HistoryStatus::Resumable, 0, 0, 3)
            },
            0,
        )
        .unwrap();
    let resumable = store.list(ACCOUNT_A, HistoryFilter::Resumable).unwrap();
    assert_eq!(
        resumable
            .iter()
            .map(|e| e.entry_id.0.as_str())
            .collect::<Vec<_>>(),
        ["vid-live"],
        "only videos with a saved position are resumable"
    );
    assert_eq!(store.list(ACCOUNT_A, HistoryFilter::All).unwrap().len(), 2);
}

#[test]
fn fb_1c_history_video_only_paging_skips_legacy_media_rows_before_limit() {
    use mypikpak_core::playback::ports::PLAY_HISTORY_PAGE_SIZE;

    let (_dir, store) = open();
    for index in 0..(PLAY_HISTORY_PAGE_SIZE + 3) {
        store
            .upsert(
                ACCOUNT_A,
                &entry(
                    &format!("video-{index:03}"),
                    "video",
                    HistoryStatus::Resumable,
                    1,
                    2,
                    index as i64,
                ),
                0,
            )
            .unwrap();
    }
    for (id, category, updated_at) in [
        ("legacy-image", MediaCategory::Image, 10_000),
        ("legacy-audio", MediaCategory::Audio, 9_999),
    ] {
        store
            .upsert(
                ACCOUNT_A,
                &HistoryEntry {
                    category,
                    ..entry(id, id, HistoryStatus::Resumable, 1, 2, updated_at)
                },
                0,
            )
            .unwrap();
    }

    let first = store
        .list_page(ACCOUNT_A, HistoryFilter::All, None)
        .unwrap();
    assert_eq!(first.entries.len(), PLAY_HISTORY_PAGE_SIZE);
    assert!(
        first
            .entries
            .iter()
            .all(|row| row.category == MediaCategory::Video)
    );
    let second = store
        .list_page(ACCOUNT_A, HistoryFilter::All, first.next_cursor)
        .unwrap();
    assert_eq!(second.entries.len(), 3);
    assert!(second.next_cursor.is_none());
    assert!(
        second
            .entries
            .iter()
            .all(|row| row.category == MediaCategory::Video)
    );
}

#[test]
fn opt_p03_history_pages_stable() {
    let (_dir, store) = open();
    for index in 0..451 {
        store
            .upsert(
                ACCOUNT_A,
                &entry(
                    &format!("entry-{index:04}"),
                    "history",
                    HistoryStatus::Resumable,
                    1,
                    2,
                    (index / 3) as i64,
                ),
                0,
            )
            .unwrap();
    }
    let mut cursor = None;
    let mut collected = Vec::new();
    loop {
        let page = store
            .list_page(ACCOUNT_A, HistoryFilter::All, cursor)
            .unwrap();
        assert!(page.entries.len() <= 200);
        collected.extend(page.entries.iter().map(|entry| entry.entry_id.0.clone()));
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    let all = store.list(ACCOUNT_A, HistoryFilter::All).unwrap();
    assert_eq!(collected.len(), 451);
    assert_eq!(
        collected
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len(),
        451
    );
    assert_eq!(
        collected,
        all.iter()
            .map(|entry| entry.entry_id.0.clone())
            .collect::<Vec<_>>()
    );
}

#[test]
fn opt_p02_history_list_not_blocked_by_writer() {
    let (dir, store) = open();
    let path = dir.path().join("history.sqlite");
    let store = Arc::new(store);
    let external = Connection::open(path).unwrap();
    external.busy_timeout(Duration::from_secs(2)).unwrap();
    external.execute_batch("BEGIN IMMEDIATE").unwrap();

    let writer_store = Arc::clone(&store);
    let writer = thread::spawn(move || {
        writer_store.upsert(
            ACCOUNT_A,
            &entry("blocked", "blocked", HistoryStatus::Resumable, 1, 2, 1),
            0,
        )
    });
    thread::sleep(Duration::from_millis(40));

    let started = Instant::now();
    let page = store
        .list_page(ACCOUNT_A, HistoryFilter::All, None)
        .unwrap();
    assert!(started.elapsed() < Duration::from_millis(300));
    assert!(page.entries.is_empty());

    external.execute_batch("ROLLBACK").unwrap();
    writer.join().unwrap().unwrap();
}
