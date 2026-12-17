#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! TRF-U06 / UPL-PR-5 (UPL-FIX I-07): the upload-completion observer on
//! `ObservedDriveRemote` coalesces per (account, parent), clears the reconcile
//! cooldown, runs one folder crawl at the current scope epoch, and publishes
//! the DriveChange through the existing commit path.

mod search_common;

use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use mypikpak_core::drive::DriveRemote;
use mypikpak_core::search::{DriveChange, ListedEntry, ObservedDriveRemote};
use mypikpak_core::transfers::UploadCompletionObserver;
use mypikpak_domain::drive::{DriveEntry, DriveListQuery, DrivePage, EntryId, EntryKind};
use mypikpak_domain::search::SearchIndexPhase;
use search_common::incremental::{Harness, ProgrammableSource, StubDriveRemote, make_entry};
use tokio::sync::oneshot;

fn listed(id: &str, name: &str, kind: EntryKind, parent: Option<&str>) -> ListedEntry {
    ListedEntry {
        entry: make_entry(id, name, kind, None),
        parent_id: parent.map(|p| EntryId(p.to_owned())),
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    }
}

fn page(items: &[(&str, &str)]) -> DrivePage {
    DrivePage {
        items: items
            .iter()
            .map(|(id, name)| make_entry(id, name, EntryKind::File, None))
            .collect(),
        next_cursor: None,
    }
}

async fn wait_list_calls(remote: &StubDriveRemote, want: usize) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while remote.list_calls.load(Relaxed) < want {
        assert!(
            tokio::time::Instant::now() < deadline,
            "list calls never reached {want}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

async fn wait_parent_change(changes: &mut tokio::sync::mpsc::Receiver<DriveChange>, parent: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        match changes.try_recv() {
            Ok(change) => {
                if change
                    .parents
                    .iter()
                    .any(|p| p.as_ref().is_some_and(|id| id.0 == parent))
                {
                    return;
                }
            }
            Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => {
                panic!("drive-change channel closed");
            }
            Err(_) => {}
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "no DriveChange published for parent {parent}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Opens `parent`, runs the first `lr1:` reconcile and returns the reconcile
/// cursor's folder query, leaving the scope armed and the cooldown set.
async fn open_and_reconcile(
    observed: &ObservedDriveRemote,
    account: &str,
    parent: &str,
    inner: &StubDriveRemote,
) -> DriveListQuery {
    let query = DriveListQuery {
        parent_id: Some(EntryId(parent.to_owned())),
        ..Default::default()
    };
    let first = observed
        .list_directory(&account.to_owned(), &query)
        .await
        .unwrap();
    let cursor = first.next_cursor.expect("lr1 reconcile cursor");
    observed
        .list_directory(
            &account.to_owned(),
            &DriveListQuery {
                cursor: Some(cursor),
                ..query.clone()
            },
        )
        .await
        .unwrap();
    assert_eq!(inner.list_calls.load(Relaxed), 1);
    query
}

#[tokio::test]
async fn upl_i07_upload_refresh_clears_cooldown_and_reconciles_once() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().extend([
        listed("f1", "F1", EntryKind::Folder, None),
        listed("leaf1", "leaf1.txt", EntryKind::File, Some("f1")),
    ]);
    let h = Harness::new(source);
    let sid = h.login("upl-i07-once").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let account = "upl-i07-once".to_owned();
    let inner = Arc::new(StubDriveRemote::default());
    inner
        .list_pages
        .lock()
        .unwrap()
        .push_back(Ok(page(&[("old", "old.txt")])));
    let observed = ObservedDriveRemote::new(inner.clone(), h.service.clone());
    open_and_reconcile(&observed, &account, "f1", &inner).await;
    assert!(
        h.service
            .reconcile_cooldown_for_test(&account, Some("f1"))
            .is_some(),
        "the folder was reconciled < 30 s ago"
    );

    let mut changes = h.service.subscribe_drive_changes();
    while changes.try_recv().is_ok() {}
    // Park the refresh's remote page so the cooldown is observable mid-run.
    let (release, parked) = oneshot::channel();
    inner.list_gates.lock().unwrap().push_back(parked);
    inner
        .list_pages
        .lock()
        .unwrap()
        .push_back(Ok(page(&[("new", "new.txt")])));

    for _ in 0..5 {
        observed.upload_completed(&account, Some(&EntryId("f1".into())));
    }
    wait_list_calls(&inner, 2).await;
    assert_eq!(
        inner.list_calls.load(Relaxed),
        2,
        "five completions coalesce into exactly one crawl"
    );
    assert!(
        h.service
            .reconcile_cooldown_for_test(&account, Some("f1"))
            .is_none(),
        "TRF-U06: the cooldown is cleared before the crawl"
    );
    drop(release);
    wait_parent_change(&mut changes, "f1").await;
    assert_eq!(
        inner.list_calls.load(Relaxed),
        2,
        "one crawl per coalescing window"
    );
    let rows = h.store.rows.lock().unwrap();
    let ids: Vec<&str> = rows
        .get(&account)
        .unwrap()
        .iter()
        .map(|row| row.row.entry_id.as_str())
        .collect();
    assert!(ids.contains(&"new"), "the uploaded row entered the index");
    assert!(!ids.contains(&"leaf1"), "the parent was reconciled");
}

#[tokio::test]
async fn upl_i07_upload_refresh_runs_again_when_dirty_during_run() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().extend([
        listed("f1", "F1", EntryKind::Folder, None),
        listed("leaf1", "leaf1.txt", EntryKind::File, Some("f1")),
    ]);
    let h = Harness::new(source);
    let sid = h.login("upl-i07-dirty").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let account = "upl-i07-dirty".to_owned();
    let inner = Arc::new(StubDriveRemote::default());
    let observed = ObservedDriveRemote::new(inner.clone(), h.service.clone());
    let query = DriveListQuery {
        parent_id: Some(EntryId("f1".into())),
        ..Default::default()
    };
    let _ = observed.list_directory(&account, &query).await.unwrap();

    // Run 1 parks mid-crawl; run 2 (the dirty rerun) answers immediately.
    let (release, parked) = oneshot::channel();
    inner.list_gates.lock().unwrap().push_back(parked);
    inner
        .list_pages
        .lock()
        .unwrap()
        .extend([Ok(page(&[("a", "a.txt")])), Ok(page(&[("b", "b.txt")]))]);

    observed.upload_completed(&account, Some(&EntryId("f1".into())));
    wait_list_calls(&inner, 1).await;
    // A second completion DURING the run marks it dirty.
    observed.upload_completed(&account, Some(&EntryId("f1".into())));
    drop(release);
    wait_list_calls(&inner, 2).await;
    // Exactly one more run — then the key is idle again.
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        inner.list_calls.load(Relaxed),
        2,
        "a dirty flag causes exactly one additional run"
    );
}

#[tokio::test]
async fn upl_i07_upload_refresh_skips_dead_session() {
    let source = Arc::new(ProgrammableSource::default());
    let h = Harness::new(source);
    // No login: the session behind the completion is not live.
    let account = "upl-i07-dead".to_owned();
    let inner = Arc::new(StubDriveRemote::default());
    inner
        .list_pages
        .lock()
        .unwrap()
        .push_back(Ok(page(&[("root-page", "root.txt")])));
    let observed = ObservedDriveRemote::new(inner.clone(), h.service.clone());
    let query = DriveListQuery {
        parent_id: Some(EntryId("f1".into())),
        ..Default::default()
    };
    // Page 1 arms the scope epoch (one plain remote read).
    let _ = observed.list_directory(&account, &query).await.unwrap();
    assert_eq!(inner.list_calls.load(Relaxed), 1);

    let mut changes = h.service.subscribe_drive_changes();
    observed.upload_completed(&account, Some(&EntryId("f1".into())));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        inner.list_calls.load(Relaxed),
        1,
        "a dead session never runs the refresh crawl"
    );
    assert!(
        changes.try_recv().is_err(),
        "nothing is published for a dead session"
    );
}

#[tokio::test]
async fn upl_pr5_observer_does_not_supersede_user_reconcile() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().extend([
        listed("f1", "F1", EntryKind::Folder, None),
        listed("leaf1", "leaf1.txt", EntryKind::File, Some("f1")),
    ]);
    let h = Harness::new(source);
    let sid = h.login("upl-pr5").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let account = "upl-pr5".to_owned();
    let inner = Arc::new(StubDriveRemote::default());
    let observed = Arc::new(ObservedDriveRemote::new(inner.clone(), h.service.clone()));
    let query = DriveListQuery {
        parent_id: Some(EntryId("f1".into())),
        ..Default::default()
    };
    let first = observed.list_directory(&account, &query).await.unwrap();
    let cursor = first.next_cursor.expect("lr1 reconcile cursor");

    // The user's reconcile starts and parks mid-crawl (call 1). The observer
    // then runs (call 2) and commits. The user retries (call 3) and MUST still
    // commit its own crawl (UPL-PR-5: the observer never bumps the epoch).
    let (release, parked) = oneshot::channel();
    inner.list_gates.lock().unwrap().push_back(parked);
    inner.list_pages.lock().unwrap().extend([
        Ok(page(&[
            ("user-a", "user-a.txt"),
            ("user-only", "user-only.txt"),
        ])),
        Ok(page(&[("obs", "obs.txt")])),
        Ok(page(&[
            ("user-a", "user-a.txt"),
            ("user-only", "user-only.txt"),
        ])),
    ]);
    let user = {
        let observed = Arc::clone(&observed);
        let account = account.clone();
        tokio::spawn(async move {
            observed
                .list_directory(
                    &account,
                    &DriveListQuery {
                        parent_id: Some(EntryId("f1".into())),
                        cursor: Some(cursor),
                        ..Default::default()
                    },
                )
                .await
                .unwrap()
        })
    };
    wait_list_calls(&inner, 1).await;

    let mut changes = h.service.subscribe_drive_changes();
    observed.upload_completed(&account, Some(&EntryId("f1".into())));
    wait_list_calls(&inner, 2).await;
    wait_parent_change(&mut changes, "f1").await;

    drop(release);
    let user_page = tokio::time::timeout(Duration::from_secs(5), user)
        .await
        .expect("the user's reconcile hung")
        .expect("user task");
    assert!(
        user_page
            .items
            .iter()
            .any(|entry: &DriveEntry| entry.id.0 == "user-only"),
        "the user's reconcile kept its remote crawl (not superseded to local rows)"
    );
    assert_eq!(inner.list_calls.load(Relaxed), 3);
    let rows = h.store.rows.lock().unwrap();
    let ids: Vec<&str> = rows
        .get(&account)
        .unwrap()
        .iter()
        .map(|row| row.row.entry_id.as_str())
        .collect();
    assert!(
        ids.contains(&"user-only") && !ids.contains(&"obs"),
        "the user's reconcile wins over the observer's"
    );
}
