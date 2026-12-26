#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

use common::search::{A, coverage, open, row};
use mypikpak_core::{
    collections::works::{WorkCoverage, WorkStore, choose_cover},
    search::ports::SearchIndexStore,
};
use mypikpak_domain::drive::{EntryCategory, EntryKind};
use mypikpak_storage_sqlite::{SqliteTransferStore, migrations};
use rusqlite::{Connection, params};
use std::{
    sync::{Arc, mpsc},
    time::Duration,
};

#[path = "../../core/tests/support/budget.rs"]
mod budget_support;
#[path = "collection_work_summaries/perf.rs"]
mod perf;

#[test]
fn col_3b_work_cover_migration() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
    assert_eq!(
        conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='local_work_covers'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
    assert_eq!(migrations::MIGRATIONS.last().unwrap().version, 33);
}

#[test]
fn col_3b_storage_cover_stale_fallback() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mypikpak.sqlite3");
    let store = open(&dir);
    let mut folder = row("folder", "Film", None);
    folder.entry_kind = EntryKind::Folder;
    folder.category = EntryCategory::Folder;
    let mut image = row("image", "Film-poster.jpg", None);
    image.parent_id = Some("folder".into());
    image.category = EntryCategory::Image;
    let generation = store.begin_generation(A, 1).unwrap();
    store.insert_batch(A, generation, &[folder, image]).unwrap();
    store
        .activate_generation(A, generation, coverage(true), 1, 2, 2)
        .unwrap();
    let conn = Connection::open(path).unwrap();
    conn.execute(
        "INSERT INTO local_work_covers VALUES(?1,?2,?3,?4)",
        params![A, "folder", "removed-image", 1],
    )
    .unwrap();
    drop(conn);
    let read = store
        .read_works(A, &["folder".into()], false)
        .unwrap()
        .remove(0);
    let cover = choose_cover(
        &read.folder_name,
        &read.children,
        read.manual_cover.as_deref(),
    );
    assert_eq!(cover.entry_id.as_deref(), Some("image"));
    assert_eq!(
        cover.source,
        mypikpak_core::collections::works::CoverSource::Auto
    );
}

#[test]
fn col_3b_manual_cover_can_live_beyond_summary_sample() {
    use mypikpak_core::collections::works::{EmptyWorkProgressSource, WorkService};

    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let generation = store.begin_generation(A, 1).unwrap();
    let mut folder = row("folder", "Film", None);
    folder.entry_kind = EntryKind::Folder;
    folder.category = EntryCategory::Folder;
    let mut rows = vec![folder];
    for i in 0..201 {
        let mut child = row(&format!("a{i:03}"), "Film.mp4", None);
        child.parent_id = Some("folder".into());
        child.category = EntryCategory::Video;
        rows.push(child);
    }
    let mut poster = row("z-poster", "poster.jpg", None);
    poster.parent_id = Some("folder".into());
    poster.category = EntryCategory::Image;
    rows.push(poster);
    store.insert_batch(A, generation, &rows).unwrap();
    store
        .set_manual_cover(A, "folder", Some("z-poster"))
        .unwrap();
    let work = WorkService::new(store, Arc::new(EmptyWorkProgressSource))
        .summaries(A, &["folder".into()])
        .unwrap()
        .remove(0);
    assert!(work.counts_truncated);
    assert_eq!(work.video_count, 200);
    assert_eq!(work.image_count, 0);
    assert_eq!(work.cover.unwrap().entry_id.as_deref(), Some("z-poster"));
}

#[test]
fn col_3c_detail_single_read_transaction() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let mut folder = row("folder", "Film", None);
    folder.entry_kind = EntryKind::Folder;
    folder.category = EntryCategory::Folder;
    let mut child = row("video", "Film.mkv", None);
    child.parent_id = Some("folder".into());
    child.category = EntryCategory::Video;
    let generation = store.begin_generation(A, 1).unwrap();
    store.insert_batch(A, generation, &[folder, child]).unwrap();
    store
        .activate_generation(A, generation, coverage(true), 1, 2, 2)
        .unwrap();
    let detail = store.read_works(A, &["folder".into()], true).unwrap();
    assert_eq!(detail.len(), 1);
    assert_eq!(detail[0].children.len(), 1);
}

#[test]
fn col_3_set_cover_rejects_non_child() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let generation = store.begin_generation(A, 1).unwrap();
    let mut parent = row("folder", "Film", None);
    parent.entry_kind = EntryKind::Folder;
    parent.category = EntryCategory::Folder;
    let mut child = row("image", "poster.jpg", None);
    child.parent_id = Some("folder".into());
    child.category = EntryCategory::Image;
    let mut unrelated = row("other", "other.jpg", None);
    unrelated.category = EntryCategory::Image;
    store
        .insert_batch(A, generation, &[parent, child, unrelated])
        .unwrap();
    store
        .activate_generation(A, generation, coverage(true), 1, 3, 2)
        .unwrap();
    assert!(store.set_manual_cover(A, "folder", Some("other")).is_err());
    store.set_manual_cover(A, "folder", Some("image")).unwrap();
    let read = store.read_works(A, &["folder".into()], false).unwrap();
    assert_eq!(read[0].manual_cover.as_deref(), Some("image"));
}

#[test]
fn col_3b_set_cover_priority_write() {
    use mypikpak_core::transfers::ports::StorageError;

    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let mut folder = row("folder", "Film", None);
    folder.entry_kind = EntryKind::Folder;
    folder.category = EntryCategory::Folder;
    let mut image = row("image", "Film-poster.jpg", None);
    image.parent_id = Some("folder".into());
    image.category = EntryCategory::Image;
    let generation = store.begin_generation(A, 1).unwrap();
    store.insert_batch(A, generation, &[folder, image]).unwrap();
    store
        .activate_generation(A, generation, coverage(true), 1, 2, 2)
        .unwrap();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let gate_store = store.clone();
    let gate = std::thread::spawn(move || {
        gate_store
            .submit_background_for_test(move |conn| {
                let tx = conn
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|_| StorageError::Failed)?;
                entered_tx.send(()).map_err(|_| StorageError::Failed)?;
                release_rx
                    .recv_timeout(Duration::from_secs(10))
                    .map_err(|_| StorageError::Failed)?;
                tx.commit().map_err(|_| StorageError::Failed)
            })
            .unwrap();
    });
    entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let background_store = store.clone();
    let (background_tx, background_rx) = mpsc::channel();
    let background = std::thread::spawn(move || {
        background_store
            .submit_background_for_test(move |conn| {
                let saved: bool = conn
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM local_work_covers WHERE account_scope=?1 AND folder_id='folder' AND image_entry_id='image')",
                        params![A],
                        |row| row.get(0),
                    )
                    .map_err(|_| StorageError::Failed)?;
                background_tx.send(saved).unwrap();
                Ok(())
            })
            .unwrap();
    });
    let foreground_store = store.clone();
    let (foreground_tx, foreground_rx) = mpsc::channel();
    let foreground = std::thread::spawn(move || {
        foreground_store
            .set_manual_cover(A, "folder", Some("image"))
            .unwrap();
        foreground_tx.send(()).unwrap();
    });
    // Both jobs are queued behind the held writer; the foreground job must be
    // admitted first when the writer is released.
    std::thread::sleep(Duration::from_millis(100));
    release_tx.send(()).unwrap();
    foreground_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let written_first = background_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    foreground.join().unwrap();
    background.join().unwrap();
    gate.join().unwrap();
    assert!(
        written_first,
        "the queued cover write must run before background work"
    );
    let read = store.read_works(A, &["folder".into()], false).unwrap();
    assert_eq!(read[0].manual_cover.as_deref(), Some("image"));
}
