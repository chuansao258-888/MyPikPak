//! R59-B: a superseded directory reconcile is a silent cancellation that
//! re-serves the folder's local rows, supersession is scoped to one
//! (account, parent) folder, and a partial crawl never reconciles (it would
//! delete the rows it did not see).

mod search_common;

use std::sync::{Arc, atomic::Ordering::Relaxed};

use mypikpak_core::drive::DriveRemote;
use mypikpak_core::search::{ListedEntry, ObservedDriveRemote, SearchIndexStore};
use mypikpak_domain::drive::{DriveListQuery, DrivePage, EntryId, EntryKind};
use mypikpak_domain::search::SearchIndexPhase;
use search_common::incremental::{Harness, ProgrammableSource, StubDriveRemote, make_entry};
use tokio::sync::oneshot;

#[tokio::test]
async fn superseded_mid_crawl_stops_silently_and_keeps_local_rows() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().extend([
        ListedEntry {
            entry: make_entry("folder", "Folder", EntryKind::Folder, None),
            parent_id: None,
            created_at: None,
            shared: false,
            uploaded: false,
            trashed: false,
        },
        ListedEntry {
            entry: make_entry("leaf", "leaf.txt", EntryKind::File, None),
            parent_id: Some(EntryId("folder".into())),
            created_at: None,
            shared: false,
            uploaded: false,
            trashed: false,
        },
    ]);
    let h = Harness::new(source);
    let sid = h.login("acc-mid-crawl").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);

    let inner = Arc::new(StubDriveRemote::default());
    inner.list_pages.lock().unwrap().push_back(Ok(DrivePage {
        items: vec![make_entry("fresh", "fresh.txt", EntryKind::File, None)],
        next_cursor: Some("p2".into()),
    }));
    let (release_tx, release_rx) = oneshot::channel();
    *inner.list_gate.lock().unwrap() = Some(release_rx);

    let observed = Arc::new(ObservedDriveRemote::new(inner.clone(), h.service.clone()));
    let account = "acc-mid-crawl".to_owned();
    let first = observed
        .list_directory(&account, &DriveListQuery::default())
        .await
        .unwrap();
    let stale_cursor = first.next_cursor.expect("reconcile cursor");

    let crawler = {
        let observed = Arc::clone(&observed);
        let account = account.clone();
        tokio::spawn(async move {
            observed
                .list_directory(
                    &account,
                    &DriveListQuery {
                        cursor: Some(stale_cursor),
                        ..Default::default()
                    },
                )
                .await
        })
    };
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    assert_eq!(inner.list_calls.load(Relaxed), 1, "first page is in flight");

    // Re-open the SAME folder mid-crawl, releasing the crawl right after its
    // first page arrives; the newer page-1 read supersedes the reconcile.
    let _ = observed
        .list_directory(&account, &DriveListQuery::default())
        .await
        .unwrap();
    let _ = release_tx.send(());
    let page = crawler
        .await
        .expect("crawler task")
        .expect("superseded reconcile is not an error");
    // R59-B-F1: the cancellation re-serves the folder's current local rows —
    // never an empty page, which the UI would reconcile as "folder is empty".
    assert_eq!(
        page.items
            .iter()
            .map(|entry| entry.id.0.clone())
            .collect::<Vec<_>>(),
        vec!["folder"]
    );
    assert_eq!(page.next_cursor, None);
    assert_eq!(
        inner.list_calls.load(Relaxed),
        1,
        "the crawl stops before the next page"
    );
    assert!(
        h.store.entry(&account, "folder").unwrap().is_some()
            && h.store.entry(&account, "leaf").unwrap().is_some(),
        "a partial crawl must not reconcile the parent and delete unseen rows"
    );
}

#[tokio::test]
async fn reads_of_other_folders_do_not_supersede_a_pending_reconcile() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().extend([
        ListedEntry {
            entry: make_entry("folder", "Folder", EntryKind::Folder, None),
            parent_id: None,
            created_at: None,
            shared: false,
            uploaded: false,
            trashed: false,
        },
        ListedEntry {
            entry: make_entry("leaf", "leaf.txt", EntryKind::File, None),
            parent_id: Some(EntryId("folder".into())),
            created_at: None,
            shared: false,
            uploaded: false,
            trashed: false,
        },
    ]);
    let h = Harness::new(source);
    let sid = h.login("acc-other-read").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let inner = Arc::new(StubDriveRemote::default());
    // The two remote reads are folder B's page 1 and the root reconcile.
    inner.list_pages.lock().unwrap().extend([
        Ok(DrivePage {
            items: vec![make_entry(
                "elsewhere",
                "elsewhere.txt",
                EntryKind::File,
                None,
            )],
            next_cursor: None,
        }),
        Ok(DrivePage {
            items: vec![make_entry("fresh", "fresh.txt", EntryKind::File, None)],
            next_cursor: None,
        }),
    ]);
    let observed = ObservedDriveRemote::new(inner.clone(), h.service.clone());
    let account = "acc-other-read".to_owned();
    let first = observed
        .list_directory(&account, &DriveListQuery::default())
        .await
        .unwrap();
    let cursor = first.next_cursor.expect("reconcile cursor");

    // Read another folder (a folder-picker style navigation) before the
    // reconcile continuation runs; this must not cancel the root reconcile.
    h.store
        .mark_folder_coverage(&account, Some("elsewhere-dir"), false, None)
        .unwrap();
    let other = observed
        .list_directory(
            &account,
            &DriveListQuery {
                parent_id: Some(EntryId("elsewhere-dir".into())),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(other.items[0].id.0, "elsewhere");
    assert_eq!(inner.list_calls.load(Relaxed), 1);

    let second = observed
        .list_directory(
            &account,
            &DriveListQuery {
                cursor: Some(cursor),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(inner.list_calls.load(Relaxed), 2);
    assert_eq!(
        second
            .items
            .iter()
            .map(|entry| entry.id.0.clone())
            .collect::<Vec<_>>(),
        vec!["fresh"],
        "the reconcile completes and writes through normally"
    );
    let rows = h.store.rows.lock().unwrap();
    let ids = rows
        .get(&account)
        .unwrap()
        .iter()
        .map(|row| row.row.entry_id.as_str())
        .collect::<Vec<_>>();
    assert!(
        ids.contains(&"fresh"),
        "the root reconcile reached the index"
    );
}

#[tokio::test]
async fn reopening_the_same_folder_supersedes_with_local_rows_not_an_empty_page() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().extend([
        ListedEntry {
            entry: make_entry("folder", "Folder", EntryKind::Folder, None),
            parent_id: None,
            created_at: None,
            shared: false,
            uploaded: false,
            trashed: false,
        },
        ListedEntry {
            entry: make_entry("leaf", "leaf.txt", EntryKind::File, None),
            parent_id: Some(EntryId("folder".into())),
            created_at: None,
            shared: false,
            uploaded: false,
            trashed: false,
        },
    ]);
    let h = Harness::new(source);
    let sid = h.login("acc-reopen").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let inner = Arc::new(StubDriveRemote::default());
    let observed = ObservedDriveRemote::new(inner.clone(), h.service.clone());
    let account = "acc-reopen".to_owned();
    let first = observed
        .list_directory(&account, &DriveListQuery::default())
        .await
        .unwrap();
    let stale_cursor = first.next_cursor.expect("reconcile cursor");

    // Re-open/refresh the SAME folder: a newer page-1 read supersedes it.
    let _ = observed
        .list_directory(&account, &DriveListQuery::default())
        .await
        .unwrap();

    let aborted = observed
        .list_directory(
            &account,
            &DriveListQuery {
                cursor: Some(stale_cursor),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    // R59-B-F1: a superseded reconcile re-serves the folder's current local
    // rows; an empty authoritative page would visibly wipe the open folder.
    assert_eq!(
        aborted
            .items
            .iter()
            .map(|entry| entry.id.0.clone())
            .collect::<Vec<_>>(),
        vec!["folder"]
    );
    assert_eq!(aborted.next_cursor, None);
    assert_eq!(
        inner.list_calls.load(Relaxed),
        0,
        "the superseded reconcile never reaches the remote"
    );
    assert!(
        h.store.entry(&account, "folder").unwrap().is_some()
            && h.store.entry(&account, "leaf").unwrap().is_some(),
        "reconcile_folder must not run, so no row is deleted"
    );
}
