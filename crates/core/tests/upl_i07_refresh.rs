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
use mypikpak_core::search::{DriveChange, ListedEntry, ObservedDriveRemote, SearchIndexStore};
use mypikpak_core::transfers::UploadCompletionObserver;
use mypikpak_domain::drive::{
    DriveEntry, DriveFacet, DriveListQuery, DrivePage, EntryId, EntryKind,
};
use mypikpak_domain::search::SearchIndexPhase;
use search_common::audit_a_remote::Recorded;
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

/// LC-5: the open folder was reconciled a moment ago, so a plain re-read inside
/// the 30 s cooldown answers with the old local row. The pack refresh re-lists
/// it once, and the converted entry (same id, now a `.tar` file) replaces it.
#[tokio::test]
async fn lc5_pack_refresh_replaces_the_row_of_a_folder_inside_the_cooldown() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().extend([
        listed("f1", "F1", EntryKind::Folder, None),
        listed("pack", "Pack", EntryKind::Folder, Some("f1")),
    ]);
    let h = Harness::new(source);
    let account = "lc5-open".to_owned();
    let sid = h.login(&account).await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let inner = Arc::new(StubDriveRemote::default());
    let folder_page = DrivePage {
        items: vec![make_entry("pack", "Pack", EntryKind::Folder, None)],
        next_cursor: None,
    };
    inner.list_pages.lock().unwrap().push_back(Ok(folder_page));
    let observed = ObservedDriveRemote::new(inner.clone(), h.service.clone());
    let query = open_and_reconcile(&observed, &account, "f1", &inner).await;
    assert!(
        h.service
            .reconcile_cooldown_for_test(&account, Some("f1"))
            .is_some()
    );

    inner
        .list_pages
        .lock()
        .unwrap()
        .push_back(Ok(page(&[("pack", "Pack.tar")])));
    let mut changes = h.service.subscribe_drive_changes();
    while changes.try_recv().is_ok() {}
    observed
        .entries_converted(
            &account,
            Some(&EntryId("f1".into())),
            &[EntryId("pack".into())],
        )
        .await;
    wait_parent_change(&mut changes, "f1").await;
    assert_eq!(inner.list_calls.load(Relaxed), 2, "one re-list");

    let shown = observed.list_directory(&account, &query).await.unwrap();
    let rows: Vec<(&str, &str, EntryKind)> = shown
        .items
        .iter()
        .map(|entry| (entry.id.0.as_str(), entry.name.as_str(), entry.kind))
        .collect();
    assert_eq!(rows, [("pack", "Pack.tar", EntryKind::File)]);
}

/// LC-5: without an origin (drive root, Starred, Recent) the parents come from
/// the index. Each is re-listed once, also when no page ever opened it, and the
/// change names the facet the entry is shown in. The root is no default.
#[tokio::test]
async fn lc5_pack_refresh_without_an_origin_uses_the_indexed_parents_once_each() {
    let starred = |id: &str, name: &str, parent: Option<&str>| {
        let mut item = listed(id, name, EntryKind::Folder, parent);
        item.entry.starred = true;
        item
    };
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().extend([
        listed("deep", "Deep", EntryKind::Folder, None),
        starred("a", "A", Some("deep")),
        starred("b", "B", Some("deep")),
        starred("top", "Top", None),
    ]);
    let h = Harness::new(source);
    let account = "lc5-facet".to_owned();
    let sid = h.login(&account).await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let inner = Arc::new(Recorded::default());
    let observed = ObservedDriveRemote::new(inner.clone(), h.service.clone());
    let listed_parents = || -> Vec<Option<String>> {
        let mut parents: Vec<_> = inner
            .reconcile_queries
            .lock()
            .unwrap()
            .iter()
            .map(|query| query.parent_id.as_ref().map(|id| id.0.clone()))
            .collect();
        parents.sort();
        parents
    };
    let wait_parents = |count: usize| {
        let inner = inner.clone();
        async move {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
            while inner.reconcile_calls.load(Relaxed) < count {
                assert!(
                    tokio::time::Instant::now() < deadline,
                    "the parents were never re-listed"
                );
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            // Room for a wrong extra call to show up.
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    };

    let mut converted = page(&[("a", "A.tar"), ("b", "B.tar")]);
    for entry in &mut converted.items {
        entry.starred = true;
    }
    let mut root = page(&[("top", "Top.tar")]);
    root.items[0].starred = true;
    root.items
        .push(make_entry("deep", "Deep", EntryKind::Folder, None));
    inner
        .reconcile_folders
        .lock()
        .unwrap()
        .extend([(Some("deep".to_owned()), converted), (None, root)]);
    let mut changes = h.service.subscribe_drive_changes();
    while changes.try_recv().is_ok() {}
    observed
        .entries_converted(&account, None, &[EntryId("a".into()), EntryId("b".into())])
        .await;
    wait_parents(1).await;
    assert_eq!(listed_parents(), [Some("deep".to_owned())]);
    let change = changes.try_recv().expect("a drive change is published");
    assert_eq!(change.parents, [Some(EntryId("deep".into()))]);
    assert_eq!(change.facets, [DriveFacet::Starred]);
    let row = h.store.entry(&account, "a").unwrap().unwrap();
    assert_eq!(
        (row.display_name.as_str(), row.entry_kind),
        ("A.tar", EntryKind::File)
    );

    // Entries of the root and of a folder: both parents, once each.
    observed
        .entries_converted(
            &account,
            None,
            &[EntryId("top".into()), EntryId("a".into())],
        )
        .await;
    wait_parents(3).await;
    assert_eq!(
        listed_parents(),
        [None, Some("deep".to_owned()), Some("deep".to_owned())]
    );
    let row = h.store.entry(&account, "top").unwrap().unwrap();
    assert_eq!(
        (row.display_name.as_str(), row.entry_kind),
        ("Top.tar", EntryKind::File)
    );
}

/// LC-5: an entry the index does not know has no known parent. Nothing is
/// re-listed on a guess; the incremental sync brings the entry.
#[tokio::test]
async fn lc5_pack_refresh_of_an_unindexed_entry_asks_the_incremental_sync() {
    let source = Arc::new(ProgrammableSource::default());
    source
        .entries
        .lock()
        .unwrap()
        .push(listed("f1", "F1", EntryKind::Folder, None));
    let h = Harness::new(source.clone());
    let account = "lc5-unknown".to_owned();
    let sid = h.login(&account).await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    // The status reads above start a sync of their own: let it finish, and let
    // the throttle window pass, so the only later run is the one asked for here.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while h.service.l3_busy_for_test(&account) {
        assert!(tokio::time::Instant::now() < deadline, "L3 never settled");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    h.clock.advance(5_000);
    let inner = Arc::new(StubDriveRemote::default());
    let observed = ObservedDriveRemote::new(inner.clone(), h.service.clone());
    let before = source.changes_calls.load(Relaxed);
    observed
        .entries_converted(&account, None, &[EntryId("elsewhere".into())])
        .await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while source.changes_calls.load(Relaxed) == before {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the incremental sync never ran"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(inner.list_calls.load(Relaxed), 0);
}

/// F06 / LC-5: an observer refreshing a previously unopened parent must use an
/// atomic `current_or_initialize` under the per-scope gate so a concurrent first
/// folder open is never superseded even if the observer started before it.
#[tokio::test]
async fn f06_observer_does_not_supersede_concurrent_first_folder_open() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().extend([
        listed("f1", "F1", EntryKind::Folder, None),
        listed("leaf1", "leaf1.txt", EntryKind::File, Some("f1")),
    ]);
    let h = Harness::new(source);
    let account = "f06-first-open".to_owned();
    let sid = h.login(&account).await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);

    let inner = Arc::new(StubDriveRemote::default());
    // 1st call: observer's refresh crawl fails; 2nd call: user's lr1 reconcile succeeds.
    inner.list_pages.lock().unwrap().extend([
        Err(mypikpak_domain::error::DomainError::NetworkFailed),
        Ok(page(&[("user-fresh", "user-fresh.txt")])),
    ]);
    let observed = Arc::new(ObservedDriveRemote::new(inner.clone(), h.service.clone()));

    // Hold the per-scope gate while `f1` is still unopened (epoch == 0).
    let hold = observed.acquire_scope_for_test(&account, Some("f1")).await;
    let user = {
        let observed = Arc::clone(&observed);
        let account = account.clone();
        tokio::spawn(async move {
            observed
                .list_directory(
                    &account,
                    &DriveListQuery {
                        parent_id: Some(EntryId("f1".into())),
                        ..Default::default()
                    },
                )
                .await
                .unwrap()
        })
    };
    // Let the user's page-1 open park on the gate ahead of the observer.
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }

    // Observer reads current() == None while `hold` is still held, then queues behind user.
    observed
        .entries_converted(&account, None, &[EntryId("leaf1".into())])
        .await;
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
    drop(hold);

    let first = tokio::time::timeout(Duration::from_secs(5), user)
        .await
        .expect("user open hung")
        .expect("user task");
    let cursor = first.next_cursor.expect("lr1 reconcile cursor");
    wait_list_calls(&inner, 1).await;

    let reconciled = observed
        .list_directory(
            &account,
            &DriveListQuery {
                parent_id: Some(EntryId("f1".into())),
                cursor: Some(cursor),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        inner.list_calls.load(Relaxed),
        2,
        "observer must not supersede the user's first folder open"
    );
    assert!(
        reconciled
            .items
            .iter()
            .any(|entry| entry.id.0 == "user-fresh"),
        "user reconcile must replace stale local rows"
    );
}

/// F07 / LC-5: converting entries from more than `UPLOAD_REFRESH_KEYS_MAX` (256)
/// distinct parents in one batch triggers incremental sync instead of silently
/// evicting earlier armed parent refreshes.
#[tokio::test]
async fn f07_over_256_parents_in_one_conversion_triggers_incremental_sync() {
    let source = Arc::new(ProgrammableSource::default());
    let mut entry_ids = Vec::new();
    {
        let mut entries = source.entries.lock().unwrap();
        for i in 0..260usize {
            let parent = format!("p{i:03}");
            let child = format!("c{i:03}");
            entries.push(listed(&parent, &parent, EntryKind::Folder, None));
            entries.push(listed(&child, &child, EntryKind::Folder, Some(&parent)));
            entry_ids.push(EntryId(child));
        }
    }
    let h = Harness::new(source.clone());
    let account = "f07-260-parents".to_owned();
    let sid = h.login(&account).await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while h.service.l3_busy_for_test(&account) {
        assert!(tokio::time::Instant::now() < deadline, "L3 never settled");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    h.clock.advance(5_000);

    let inner = Arc::new(StubDriveRemote::default());
    let observed = ObservedDriveRemote::new(inner.clone(), h.service.clone());
    let before = source.changes_calls.load(Relaxed);

    observed.entries_converted(&account, None, &entry_ids).await;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while source.changes_calls.load(Relaxed) == before {
        assert!(
            tokio::time::Instant::now() < deadline,
            "incremental sync was not triggered for >256 parents"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// F07 / LC-5: when an armed refresh in the bounded registry would be evicted
/// by a later refresh before its coalescing window fires, incremental sync is
/// triggered instead of silently dropping the evicted refresh.
#[tokio::test]
async fn f07_armed_refresh_eviction_triggers_incremental_sync() {
    let source = Arc::new(ProgrammableSource::default());
    source
        .entries
        .lock()
        .unwrap()
        .push(listed("f000", "F000", EntryKind::Folder, None));
    let h = Harness::new(source.clone());
    let account = "f07-evict".to_owned();
    let sid = h.login(&account).await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while h.service.l3_busy_for_test(&account) {
        assert!(tokio::time::Instant::now() < deadline, "L3 never settled");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    h.clock.advance(5_000);

    let inner = Arc::new(StubDriveRemote::default());
    let observed = ObservedDriveRemote::new(inner, h.service.clone());
    let before = source.changes_calls.load(Relaxed);

    for i in 0..=256 {
        observed.upload_completed(&account, Some(&EntryId(format!("f{i:03}"))));
    }

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while source.changes_calls.load(Relaxed) == before {
        assert!(
            tokio::time::Instant::now() < deadline,
            "incremental sync was not triggered on armed refresh eviction"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}
