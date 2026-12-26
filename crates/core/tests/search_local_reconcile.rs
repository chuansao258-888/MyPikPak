#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod search_common;

use mypikpak_core::drive::DriveRemote;
use mypikpak_core::search::{
    AllPage, IndexPatch, IndexedEntry, ListedEntry, ObservedDriveRemote, ObservedTrashRemote,
    SearchIndexStore,
};
use mypikpak_core::transfers::{UploadCompletionObserver, ports::UploadTargetListing};
use mypikpak_core::trash::TrashRemote;
use mypikpak_domain::drive::{
    DriveListQuery, DrivePage, EntryCategory, EntryId, EntryKind, FilterCategory,
};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::search::SearchIndexPhase;
use mypikpak_domain::session::AccountScope;
use search_common::audit_a_remote::{
    Recorded, doc, drive_query, folder, listed, remote, sorted_ids,
};
use search_common::incremental::{
    Harness, ProgrammableSource, StubDriveRemote, StubTrashRemote, make_entry,
};
use std::collections::VecDeque;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, atomic::Ordering::Relaxed};
use std::time::Duration;
use tokio::sync::oneshot;

async fn wait_for(mut condition: impl FnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if condition() {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "bounded condition wait timed out"
        );
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

#[tokio::test]
async fn covered_folder_paints_local_then_reconciles_and_deletes_unseen_subtree() {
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
    let sid = h.login("acc-local-first").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let inner = Arc::new(StubDriveRemote::default());
    inner.list_pages.lock().unwrap().push_back(Ok(DrivePage {
        items: vec![make_entry("fresh", "fresh.txt", EntryKind::File, None)],
        next_cursor: None,
    }));
    let observed = ObservedDriveRemote::new(inner.clone(), h.service.clone());
    let account = "acc-local-first".to_owned();
    let first = observed
        .list_directory(&account, &DriveListQuery::default())
        .await
        .unwrap();
    assert_eq!(
        inner.list_calls.load(Relaxed),
        0,
        "paint must perform zero network calls"
    );
    assert!(first.items.iter().any(|entry| entry.id.0 == "folder"));
    let cursor = first.next_cursor.expect("reconcile cursor");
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
    assert_eq!(inner.list_calls.load(Relaxed), 1);
    assert_eq!(second.items[0].id.0, "fresh");
    let rows = h.store.rows.lock().unwrap();
    let ids = rows
        .get(&account)
        .unwrap()
        .iter()
        .map(|row| row.row.entry_id.as_str())
        .collect::<Vec<_>>();
    assert!(!ids.contains(&"folder") && !ids.contains(&"leaf"));
    assert!(h.clock.sleeps.lock().unwrap().contains(&250));
}

#[tokio::test]
async fn library_raw_listing_bypasses_a_covered_folder() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().push(ListedEntry {
        entry: make_entry("work", "Work", EntryKind::Folder, None),
        parent_id: None,
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    });
    let h = Harness::new(source);
    let sid = h.login("raw-list-test").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let inner = Arc::new(StubDriveRemote::default());
    inner.list_pages.lock().unwrap().push_back(Ok(DrivePage {
        items: vec![make_entry(
            "stage",
            ".movie.nfo.mpk-0123456789ab.tmp",
            EntryKind::File,
            None,
        )],
        next_cursor: None,
    }));
    let observed = Arc::new(ObservedDriveRemote::new(inner.clone(), h.service.clone()));
    let drive = mypikpak_core::drive::DriveService::new(
        h.capability.clone(),
        h.session.clone(),
        Some(observed),
    );
    let query = DriveListQuery {
        parent_id: Some(EntryId("work".into())),
        ..Default::default()
    };
    assert!(
        drive
            .list_directory(&sid, query.clone())
            .await
            .unwrap()
            .items
            .is_empty()
    );
    assert_eq!(inner.list_calls.load(Relaxed), 0);
    let raw = drive.list_directory_raw(&sid, query).await.unwrap();
    assert_eq!(raw.items.len(), 1);
    assert_eq!(raw.items[0].id.0, "stage");
    assert_eq!(inner.list_calls.load(Relaxed), 1);
}

#[tokio::test]
async fn brw_b03_reconcile_over_two_remote_pages_marks_coverage_complete() {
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
    let sid = h.login("acc-b03-2page").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);

    let inner = Arc::new(StubDriveRemote::default());
    inner.list_pages.lock().unwrap().extend([
        Ok(DrivePage {
            items: vec![make_entry("p1-item", "p1.txt", EntryKind::File, None)],
            next_cursor: Some("remote-p2".into()),
        }),
        Ok(DrivePage {
            items: vec![make_entry("p2-item", "p2.txt", EntryKind::File, None)],
            next_cursor: None,
        }),
    ]);
    let observed = ObservedDriveRemote::new(inner.clone(), h.service.clone());
    let account = "acc-b03-2page".to_owned();

    let first = observed
        .list_directory(&account, &DriveListQuery::default())
        .await
        .unwrap();
    assert_eq!(inner.list_calls.load(Relaxed), 0);
    let cursor = first.next_cursor.expect("lr1 reconcile cursor");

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
    assert!(second.next_cursor.is_none());
    let mut returned_ids: Vec<_> = second.items.iter().map(|e| e.id.0.as_str()).collect();
    returned_ids.sort();
    assert_eq!(returned_ids, vec!["p1-item", "p2-item"]);

    let rows = h.store.rows.lock().unwrap();
    let ids: Vec<_> = rows
        .get(&account)
        .unwrap()
        .iter()
        .map(|row| row.row.entry_id.as_str())
        .collect();
    assert!(ids.contains(&"p1-item") && ids.contains(&"p2-item"));
    assert!(!ids.contains(&"folder") && !ids.contains(&"leaf"));
    drop(rows);

    let cov = h.store.folder_coverage(&account, None).unwrap();
    assert!(cov.complete, "reconcile must mark folder coverage complete");
}

#[tokio::test]
async fn starred_page_one_is_local_and_the_remote_reconcile_runs_after_it() {
    use mypikpak_domain::drive::{DriveFacet, DriveFacetQuery, SortDirection, SortField};

    let source = Arc::new(ProgrammableSource::default());
    let mut starred_entry = make_entry("star-1", "Starred.txt", EntryKind::File, None);
    starred_entry.starred = true;
    source.entries.lock().unwrap().extend([
        ListedEntry {
            entry: starred_entry,
            parent_id: None,
            created_at: None,
            shared: false,
            uploaded: false,
            trashed: false,
        },
        ListedEntry {
            entry: make_entry("plain-1", "Plain.txt", EntryKind::File, None),
            parent_id: None,
            created_at: None,
            shared: false,
            uploaded: false,
            trashed: false,
        },
    ]);
    let h = Harness::new(source);
    let sid = h.login("acc-starred").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let inner = Arc::new(StubDriveRemote::default());
    let mut new_star = make_entry("plain-1", "Plain.txt", EntryKind::File, None);
    new_star.starred = true;
    // Every crawl sees the same remote state, so a repeat run is a no-op.
    for _ in 0..2 {
        inner.facet_pages.lock().unwrap().push_back(Ok(DrivePage {
            items: vec![new_star.clone()],
            next_cursor: None,
        }));
    }
    let observed = ObservedDriveRemote::new(inner.clone(), h.service.clone());
    let account = "acc-starred".to_owned();
    let query = DriveFacetQuery {
        facet: DriveFacet::Starred,
        filter_category: FilterCategory::All,
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        cursor: None,
    };

    // R59-B-F1: the Starred page is the complete local list; no remote call and
    // no continuation cursor are spent on the paint.
    let first = observed.list_facet(&account, &query).await.unwrap();
    assert_eq!(inner.facet_calls.load(Relaxed), 0);
    assert!(first.next_cursor.is_none(), "the local list is complete");
    assert_eq!(
        first
            .items
            .iter()
            .map(|entry| entry.id.0.as_str())
            .collect::<Vec<_>>(),
        vec!["star-1"]
    );

    // The reconcile runs afterwards and repairs the index without a second read.
    wait_for(|| {
        h.store
            .entry(&account, "plain-1")
            .is_ok_and(|row| row.is_some_and(|row| row.starred))
            && h.store
                .entry(&account, "star-1")
                .is_ok_and(|row| row.is_some_and(|row| !row.starred))
    })
    .await;
    assert_eq!(inner.facet_calls.load(Relaxed), 1);
    assert!(h.clock.sleeps.lock().unwrap().contains(&1_000));
    assert!(h.store.entry(&account, "plain-1").unwrap().unwrap().starred);
    assert!(!h.store.entry(&account, "star-1").unwrap().unwrap().starred);
    let second = observed.list_facet(&account, &query).await.unwrap();
    assert_eq!(second.items[0].id.0, "plain-1");
}

#[tokio::test]
async fn starred_reconcile_is_single_flight_and_never_breaks_navigation() {
    use mypikpak_domain::drive::{DriveFacet, DriveFacetQuery, SortDirection, SortField};
    use tokio::sync::oneshot;

    let source = Arc::new(ProgrammableSource::default());
    let mut starred_entry = make_entry("star-1", "Starred.txt", EntryKind::File, None);
    starred_entry.starred = true;
    source.entries.lock().unwrap().extend([
        ListedEntry {
            entry: starred_entry,
            parent_id: None,
            created_at: None,
            shared: false,
            uploaded: false,
            trashed: false,
        },
        ListedEntry {
            entry: make_entry("plain-1", "Plain.txt", EntryKind::File, None),
            parent_id: None,
            created_at: None,
            shared: false,
            uploaded: false,
            trashed: false,
        },
    ]);
    let h = Harness::new(source);
    let sid = h.login("acc-starred-bg").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let inner = Arc::new(StubDriveRemote::default());
    let mut new_star = make_entry("plain-1", "Plain.txt", EntryKind::File, None);
    new_star.starred = true;
    // Both crawls see the same remote state so the second (post-refresh) run is a no-op.
    for _ in 0..2 {
        inner.facet_pages.lock().unwrap().push_back(Ok(DrivePage {
            items: vec![new_star.clone()],
            next_cursor: None,
        }));
    }
    let (release_tx, release_rx) = oneshot::channel();
    *inner.facet_gate.lock().unwrap() = Some(release_rx);
    let observed = ObservedDriveRemote::new(inner.clone(), h.service.clone());
    let account = "acc-starred-bg".to_owned();
    let query = DriveFacetQuery {
        facet: DriveFacet::Starred,
        filter_category: FilterCategory::All,
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        cursor: None,
    };
    let first = observed.list_facet(&account, &query).await.unwrap();
    assert!(first.next_cursor.is_none());

    // Run the background crawl up to its gated remote page, then keep browsing.
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    assert_eq!(inner.facet_calls.load(Relaxed), 1);
    let again = observed.list_facet(&account, &query).await.unwrap();
    assert_eq!(again.items.len(), 1, "the running crawl is not duplicated");
    let _ = observed
        .list_directory(
            &account,
            &DriveListQuery {
                parent_id: Some(EntryId("plain-1".into())),
                ..Default::default()
            },
        )
        .await
        .expect("navigation while the background reconcile runs must not error");
    let _ = release_tx.send(());
    wait_for(|| {
        h.store
            .entry(&account, "plain-1")
            .is_ok_and(|row| row.is_some_and(|row| row.starred))
            && h.store
                .entry(&account, "star-1")
                .is_ok_and(|row| row.is_some_and(|row| !row.starred))
    })
    .await;
    assert_eq!(
        inner.facet_calls.load(Relaxed),
        1,
        "one reconcile per account"
    );
    assert!(h.store.entry(&account, "plain-1").unwrap().unwrap().starred);
    assert!(!h.store.entry(&account, "star-1").unwrap().unwrap().starred);
}

#[tokio::test]
async fn l1_write_through_for_each_write_and_l2_browse_diff() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().push(ListedEntry {
        entry: make_entry("f-1", "original.txt", EntryKind::File, None),
        parent_id: None,
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    });
    let h = Harness::new(source.clone());
    let sid = h.login("acc-l1").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let account = "acc-l1".to_owned();
    let g = h.store.active("acc-l1").unwrap().generation;

    let inner_drive = Arc::new(StubDriveRemote::default());
    let observed_drive = ObservedDriveRemote::new(inner_drive.clone(), h.service.clone());
    let observed_trash = ObservedTrashRemote::new(Arc::new(StubTrashRemote), h.service.clone());

    // create_folder
    observed_drive
        .create_folder(&account, None, "MyNewFolder")
        .await
        .unwrap();
    assert_eq!(
        h.store
            .query_page("acc-l1", g, "mynewfolder", None, None, 10)
            .unwrap()
            .len(),
        1
    );

    // rename_entry
    observed_drive
        .rename_entry(&account, &EntryId("f-1".into()), "renamed-doc.txt")
        .await
        .unwrap();
    assert_eq!(
        h.store
            .query_page("acc-l1", g, "renamed-doc", None, None, 10)
            .unwrap()
            .len(),
        1
    );

    // set_starred
    observed_drive
        .set_starred(&account, &[EntryId("f-1".into())], true)
        .await
        .unwrap();
    assert!(
        h.store
            .query_page(
                "acc-l1",
                g,
                "renamed-doc",
                Some(mypikpak_domain::search::SearchFilter::Starred),
                None,
                10
            )
            .unwrap()
            .len()
            == 1
    );

    // move_entries
    observed_drive
        .move_entries(
            &account,
            &[EntryId("f-1".into())],
            Some(&EntryId("new-folder".into())),
        )
        .await
        .unwrap();
    let moved = h
        .store
        .query_page("acc-l1", g, "moved-name", None, None, 10)
        .unwrap();
    assert_eq!(moved[0].parent_id.as_deref(), Some("new-folder"));

    // copy_entries (marks dirty + triggers L3 without failing)
    h.clock.advance(2_000);
    let before_copy = source.changes_calls.load(Relaxed);
    observed_drive
        .copy_entries(&account, &[EntryId("f-1".into())], None)
        .await
        .unwrap();
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert!(source.changes_calls.load(Relaxed) > before_copy);

    // move_to_trash + delete_permanently
    observed_trash
        .move_to_trash(&account, &[EntryId("f-1".into())])
        .await
        .unwrap();
    assert!(
        h.store
            .query_page("acc-l1", g, "moved-name", None, None, 10)
            .unwrap()
            .is_empty()
    );
    observed_trash
        .delete_permanently(&account, &[EntryId("new-folder".into())])
        .await
        .unwrap();
    assert!(
        h.store
            .query_page("acc-l1", g, "mynewfolder", None, None, 10)
            .unwrap()
            .is_empty()
    );

    // L2: complete unfiltered listing reconciles; filtered and partial do not delete.
    let folder = EntryId("dir-l2".into());
    h.store
        .apply_active_patches(
            "acc-l1",
            &[mypikpak_core::search::IndexPatch::Upsert(
                mypikpak_core::search::IndexedEntry {
                    width: None,
                    height: None,
                    entry_id: "stale-child".into(),
                    parent_id: Some("dir-l2".into()),
                    display_name: "stale-child.txt".into(),
                    folded_name: "stale-child.txt".into(),
                    entry_kind: EntryKind::File,
                    category: EntryCategory::Doc,
                    size_bytes: None,
                    content_hash: None,
                    modified_at_ms: None,
                    created_at_ms: None,
                    starred: false,
                    shared: Some(false),
                    uploaded: Some(false),
                },
            )],
            None,
        )
        .unwrap();

    // Filtered listing must NOT delete stale-child.
    inner_drive
        .list_pages
        .lock()
        .unwrap()
        .push_back(Ok(DrivePage {
            items: Vec::new(),
            next_cursor: None,
        }));
    observed_drive
        .list_directory(
            &account,
            &DriveListQuery {
                parent_id: Some(folder.clone()),
                filter_category: FilterCategory::Video,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        h.store
            .query_page("acc-l1", g, "stale-child", None, None, 10)
            .unwrap()
            .len(),
        1
    );

    // Partial listing (page 2 fails) must NOT delete stale-child.
    inner_drive
        .list_pages
        .lock()
        .unwrap()
        .push_back(Ok(DrivePage {
            items: Vec::new(),
            next_cursor: Some("p2".into()),
        }));
    inner_drive
        .list_pages
        .lock()
        .unwrap()
        .push_back(Err(DomainError::NetworkFailed));
    observed_drive
        .list_directory(
            &account,
            &DriveListQuery {
                parent_id: Some(folder.clone()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let _ = observed_drive
        .list_directory(
            &account,
            &DriveListQuery {
                parent_id: Some(folder.clone()),
                cursor: Some("p2".into()),
                ..Default::default()
            },
        )
        .await;
    assert_eq!(
        h.store
            .query_page("acc-l1", g, "stale-child", None, None, 10)
            .unwrap()
            .len(),
        1
    );

    // Complete unfiltered listing removes stale-child and adds fresh-child.
    inner_drive.list_pages.lock().unwrap().clear();
    inner_drive
        .list_pages
        .lock()
        .unwrap()
        .push_back(Ok(DrivePage {
            items: vec![make_entry(
                "fresh-child",
                "fresh-child.txt",
                EntryKind::File,
                Some("2026-11-28T03:04:05Z"),
            )],
            next_cursor: None,
        }));
    let first = observed_drive
        .list_directory(
            &account,
            &DriveListQuery {
                parent_id: Some(folder.clone()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    observed_drive
        .list_directory(
            &account,
            &DriveListQuery {
                parent_id: Some(folder),
                cursor: first.next_cursor,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(
        h.store
            .query_page("acc-l1", g, "stale-child", None, None, 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        h.store
            .query_page("acc-l1", g, "fresh-child", None, None, 10)
            .unwrap()
            .len(),
        1
    );
    assert!(
        h.store
            .entry("acc-l1", "fresh-child")
            .unwrap()
            .unwrap()
            .created_at_ms
            .is_some(),
        "folder reconcile must persist provider created_time"
    );
}

/// LC-6: the folders above an entry come from the index alone. A missing row
/// anywhere on the way up means "unknown", and the provider is never asked.
#[tokio::test]
async fn local_ancestors_come_from_the_index_without_a_provider_read() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().extend([
        listed(folder("top", "Top"), None),
        listed(folder("mid", "Mid"), Some("top")),
        listed(folder("low", "Low"), Some("mid")),
        listed(folder("stray", "Stray"), Some("not-indexed")),
    ]);
    let h = Harness::new(source);
    let account: AccountScope = "acc-lc6".to_owned();
    let sid = h.login(&account).await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let inner = Arc::new(StubDriveRemote::default());
    let observed = ObservedDriveRemote::new(inner.clone(), h.service.clone());
    for (id, expected) in [
        ("low", Some(vec!["top", "mid"])),
        ("top", Some(vec![])),
        ("stray", None),
        ("not-indexed", None),
    ] {
        let known = observed
            .local_ancestors(&account, &EntryId(id.into()))
            .await
            .unwrap()
            .map(|ids| ids.into_iter().map(|id| id.0).collect::<Vec<_>>());
        let expected =
            expected.map(|ids: Vec<&str>| ids.into_iter().map(str::to_owned).collect::<Vec<_>>());
        assert_eq!(known, expected, "{id}");
    }
    assert_eq!(inner.get_calls.load(Relaxed), 0);
    assert_eq!(inner.list_calls.load(Relaxed), 0);
}

// ---------------------------------------------------------------------------
// BRW-B19a: a commit discarded by an unrelated `mutation_epoch` bump re-crawls
// the folder with a fresh snapshot (up to 2 retries); a scope-epoch supersession
// still returns at once without retrying.
// ---------------------------------------------------------------------------

/// `dir` indexes a child (`ghost`) the remote has already deleted; only a
/// committed reconcile removes it from the index and the returned page.
async fn b19_fixture(account: &str) -> (Harness, Arc<Recorded>) {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().extend([
        listed(folder("dir", "Videos"), None),
        listed(doc("doc-1", "notes.txt"), Some("dir")),
        listed(doc("ghost", "ghost.txt"), Some("dir")),
    ]);
    let h = Harness::new(source);
    let sid = h.login(account).await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    (h, Arc::new(Recorded::default()))
}

fn b19_page(items: &[(&str, &str)]) -> DrivePage {
    DrivePage {
        items: items.iter().map(|(id, name)| doc(id, name)).collect(),
        next_cursor: None,
    }
}

fn b19_upsert(id: &str, parent: &str) -> IndexPatch {
    IndexPatch::Upsert(IndexedEntry {
        width: None,
        height: None,
        entry_id: id.to_owned(),
        parent_id: Some(parent.to_owned()),
        display_name: format!("{id}.txt"),
        folded_name: format!("{id}.txt"),
        entry_kind: EntryKind::File,
        category: EntryCategory::Doc,
        size_bytes: None,
        content_hash: None,
        modified_at_ms: None,
        created_at_ms: None,
        starred: false,
        shared: Some(false),
        uploaded: Some(false),
    })
}

async fn b19_spawn(
    observed: &Arc<ObservedDriveRemote>,
    account: &AccountScope,
) -> (
    tokio::task::JoinHandle<Result<DrivePage, DomainError>>,
    String,
) {
    let first = observed
        .list_directory(account, &drive_query("dir", FilterCategory::All, None))
        .await
        .unwrap();
    let cursor = first.next_cursor.expect("lr1 reconcile cursor");
    let running = {
        let observed = Arc::clone(observed);
        let account = account.clone();
        let cursor2 = cursor.clone();
        tokio::spawn(async move {
            observed
                .list_directory(
                    &account,
                    &drive_query("dir", FilterCategory::All, Some(cursor2)),
                )
                .await
        })
    };
    (running, cursor)
}

/// Waits in real time: store reads run on blocking threads, so a number of
/// yields says nothing about them when the CPU is busy.
async fn b19_wait_calls(calls: &AtomicUsize, expected: usize) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while calls.load(Relaxed) < expected {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("the reconcile never reached remote call #{expected}"));
}

async fn b19_join(running: tokio::task::JoinHandle<Result<DrivePage, DomainError>>) -> DrivePage {
    tokio::time::timeout(Duration::from_secs(5), running)
        .await
        .expect("the reconcile finishes")
        .expect("task")
        .expect("reconcile read")
}

#[tokio::test]
async fn brw_b19a_discarded_by_unrelated_mutation_recrawls_and_commits() {
    let account: AccountScope = "acc-b19a-retry".to_owned();
    let (h, inner) = b19_fixture("acc-b19a-retry").await;
    // Both crawls answer with the remote truth: `ghost` was deleted elsewhere.
    inner.queue_reconcile(b19_page(&[("doc-1", "notes.txt")]));
    inner.queue_reconcile(b19_page(&[("doc-1", "notes.txt")]));
    let (gate_tx, gate_rx) = oneshot::channel();
    *inner.inner.list_gates.lock().unwrap() = VecDeque::from([gate_rx]);
    let observed = remote(&inner, &h.service);
    let (running, _) = b19_spawn(&observed, &account).await;
    b19_wait_calls(&inner.reconcile_calls, 1).await;
    // An unrelated index write lands during crawl 1 (L3, another folder's
    // reconcile commit): crawl 1's commit is discarded, and BRW-B19a retries.
    h.service
        .apply_changes(&account, vec![b19_upsert("elsewhere-1", "other-dir")]);
    let _ = gate_tx.send(());
    let page = b19_join(running).await;

    assert_eq!(sorted_ids(&page.items), vec!["doc-1".to_owned()]);
    assert_eq!(
        inner.reconcile_calls.load(Relaxed),
        2,
        "BRW-B19a: crawl 1 discarded by the mutation, crawl 2 commits"
    );
    assert!(
        h.store.entry(&account, "ghost").unwrap().is_none(),
        "BRW-B19a: the remote delete is visible without a folder reopen"
    );
    assert!(h.store.entry(&account, "doc-1").unwrap().is_some());
    assert!(
        h.store.entry(&account, "elsewhere-1").unwrap().is_some(),
        "the unrelated mutation survives the retry"
    );
}

#[tokio::test]
async fn brw_b19a_scope_supersession_does_not_retry() {
    let account: AccountScope = "acc-b19a-scope".to_owned();
    let (h, inner) = b19_fixture("acc-b19a-scope").await;
    // Committing this page would delete the still-shown ghost row.
    inner.queue_reconcile(b19_page(&[("doc-1", "notes.txt")]));
    let (gate_tx, gate_rx) = oneshot::channel();
    *inner.inner.list_gates.lock().unwrap() = VecDeque::from([gate_rx]);
    let observed = remote(&inner, &h.service);
    let (running, _) = b19_spawn(&observed, &account).await;
    b19_wait_calls(&inner.reconcile_calls, 1).await;
    // Reopen the same folder while the crawl is in flight: the scope epoch
    // bumps, which is a silent cancellation — never a retryable discard.
    let reopen = observed
        .list_directory(&account, &drive_query("dir", FilterCategory::All, None))
        .await
        .unwrap();
    assert!(reopen.next_cursor.is_some());
    let _ = gate_tx.send(());
    let stale = b19_join(running).await;

    assert_eq!(
        sorted_ids(&stale.items),
        vec!["doc-1".to_owned(), "ghost".to_owned()],
        "a superseded crawl re-serves the current local rows"
    );
    assert_eq!(
        inner.reconcile_calls.load(Relaxed),
        1,
        "BRW-B19a: a scope supersession returns at once without retrying"
    );
    assert!(
        h.store.entry(&account, "ghost").unwrap().is_some(),
        "the superseded page was never committed"
    );
}

#[tokio::test]
async fn brw_b19a_gives_up_after_two_retries() {
    let account: AccountScope = "acc-b19a-giveup".to_owned();
    let (h, inner) = b19_fixture("acc-b19a-giveup").await;
    for _ in 0..3 {
        inner.queue_reconcile(b19_page(&[("doc-1", "notes.txt")]));
    }
    let (g1_tx, g1_rx) = oneshot::channel();
    let (g2_tx, g2_rx) = oneshot::channel();
    let (g3_tx, g3_rx) = oneshot::channel();
    *inner.inner.list_gates.lock().unwrap() = VecDeque::from([g1_rx, g2_rx, g3_rx]);
    let observed = remote(&inner, &h.service);
    let (running, _) = b19_spawn(&observed, &account).await;

    for (attempt, tx) in [(1usize, g1_tx), (2, g2_tx), (3, g3_tx)] {
        b19_wait_calls(&inner.reconcile_calls, attempt).await;
        h.service.apply_changes(
            &account,
            vec![b19_upsert(&format!("elsewhere-{attempt}"), "other-dir")],
        );
        let _ = tx.send(());
    }
    let stale = b19_join(running).await;

    assert_eq!(
        inner.reconcile_calls.load(Relaxed),
        3,
        "BRW-B19a: one crawl plus at most two retries"
    );
    assert_eq!(
        sorted_ids(&stale.items),
        vec!["doc-1".to_owned(), "ghost".to_owned()],
        "after the last failed attempt the local rows are returned as today"
    );
    assert!(
        h.store.entry(&account, "ghost").unwrap().is_some(),
        "BRW-B19a: nothing was committed after giving up"
    );
}

#[tokio::test]
async fn brw_b19a_concurrent_local_add_survives() {
    let account: AccountScope = "acc-b19a-add".to_owned();
    let (h, inner) = b19_fixture("acc-b19a-add").await;
    // The provider has not caught up with the just-added child for the first two
    // crawls; the third finally lists it (the write-through add mirrors a remote
    // create that already succeeded).
    inner.queue_reconcile(b19_page(&[("doc-1", "notes.txt")]));
    inner.queue_reconcile(b19_page(&[("doc-1", "notes.txt")]));
    inner.queue_reconcile(b19_page(&[
        ("doc-1", "notes.txt"),
        ("add-local", "Added.txt"),
    ]));
    let (g1_tx, g1_rx) = oneshot::channel();
    let (g2_tx, g2_rx) = oneshot::channel();
    let (g3_tx, g3_rx) = oneshot::channel();
    *inner.inner.list_gates.lock().unwrap() = VecDeque::from([g1_rx, g2_rx, g3_rx]);
    let observed = remote(&inner, &h.service);
    let (running, _) = b19_spawn(&observed, &account).await;

    b19_wait_calls(&inner.reconcile_calls, 1).await;
    h.service
        .apply_changes(&account, vec![b19_upsert("elsewhere-1", "other-dir")]);
    let _ = g1_tx.send(());

    b19_wait_calls(&inner.reconcile_calls, 2).await;
    // The user adds a child locally during the retry's own crawl window: the
    // retry's epoch gate must still discard that commit.
    h.service
        .apply_changes(&account, vec![b19_upsert("add-local", "dir")]);
    let _ = g2_tx.send(());

    b19_wait_calls(&inner.reconcile_calls, 3).await;
    let _ = g3_tx.send(());
    let page = b19_join(running).await;

    assert_eq!(
        sorted_ids(&page.items),
        vec!["add-local".to_owned(), "doc-1".to_owned()],
        "the final crawl lists the added child"
    );
    assert!(
        h.store.entry(&account, "add-local").unwrap().is_some(),
        "BRW-B19a: a child added locally during a crawl is not deleted by the retry"
    );
    assert!(
        h.store.entry(&account, "ghost").unwrap().is_none(),
        "the third attempt's commit landed (ghost removed); the add survived"
    );
    assert_eq!(inner.reconcile_calls.load(Relaxed), 3);
}

// ---------------------------------------------------------------------------
// BRW-B19d (S19): a folder reconcile commit is a parent-less event for the
// other folders' in-flight reconciles and cooldowns only when it is
// structural (an id appeared in or vanished from its children).
// ---------------------------------------------------------------------------

async fn b19d_fixture(account: &str) -> (Harness, Arc<Recorded>, Arc<ProgrammableSource>) {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().extend([
        listed(folder("dir", "Videos"), None),
        listed(doc("doc-1", "notes.txt"), Some("dir")),
        listed(doc("ghost", "ghost.txt"), Some("dir")),
        listed(folder("ydir", "Y"), None),
        listed(doc("y-1", "y1.txt"), Some("ydir")),
    ]);
    let h = Harness::new(source.clone());
    let sid = h.login(account).await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    (h, Arc::new(Recorded::default()), source)
}

fn b19d_calls(recorded: &Recorded, parent: &str) -> usize {
    recorded
        .reconcile_queries
        .lock()
        .unwrap()
        .iter()
        .filter(|query| query.parent_id.as_ref().is_some_and(|id| id.0 == parent))
        .count()
}

/// Opens `parent`: the page paints locally and hands back the `lr1:` cursor
/// (no remote call).
async fn b19d_open(
    observed: &Arc<ObservedDriveRemote>,
    account: &AccountScope,
    parent: &str,
) -> String {
    let first = observed
        .list_directory(account, &drive_query(parent, FilterCategory::All, None))
        .await
        .unwrap();
    first.next_cursor.expect("lr1 reconcile cursor")
}

async fn b19d_reconcile(
    observed: &Arc<ObservedDriveRemote>,
    account: &AccountScope,
    parent: &str,
) -> DrivePage {
    let cursor = b19d_open(observed, account, parent).await;
    observed
        .list_directory(
            account,
            &drive_query(parent, FilterCategory::All, Some(cursor)),
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn s19_nonstructural_commit_does_not_stale_other_reconcile() {
    let account: AccountScope = "acc-s19-nstale".to_owned();
    let (h, inner, _source) = b19d_fixture("acc-s19-nstale").await;
    // X (dir) crawls while Y (ydir) commits the stored ids and fields
    // unchanged: a non-structural commit must not stale X.
    inner.queue_reconcile(b19_page(&[("doc-1", "notes.txt")]));
    inner.queue_reconcile(b19_page(&[("y-1", "y1.txt")]));
    let (gate_tx, gate_rx) = oneshot::channel();
    *inner.inner.list_gates.lock().unwrap() = VecDeque::from([gate_rx]);
    let observed = remote(&inner, &h.service);
    let (running, _) = b19_spawn(&observed, &account).await;
    b19_wait_calls(&inner.reconcile_calls, 1).await;
    let ypage = b19d_reconcile(&observed, &account, "ydir").await;
    assert_eq!(sorted_ids(&ypage.items), vec!["y-1".to_owned()]);
    let _ = gate_tx.send(());
    let page = b19_join(running).await;

    assert_eq!(
        b19d_calls(&inner, "dir"),
        1,
        "BRW-B19d: the non-structural commit did not stale the other crawl"
    );
    assert_eq!(sorted_ids(&page.items), vec!["doc-1".to_owned()]);
    assert!(
        h.store.entry(&account, "ghost").unwrap().is_none(),
        "X committed in one crawl"
    );
}

#[tokio::test]
async fn s19_structural_commit_stales_other_reconcile() {
    let account: AccountScope = "acc-s19-stale".to_owned();
    let (h, inner, _source) = b19d_fixture("acc-s19-stale").await;
    // Y adds y-2 to ydir: a structural commit, which must still supersede
    // the in-flight X crawl.
    inner.queue_reconcile(b19_page(&[("doc-1", "notes.txt")]));
    inner.queue_reconcile(b19_page(&[("y-1", "y1.txt"), ("y-2", "y2.txt")]));
    inner.queue_reconcile(b19_page(&[("doc-1", "notes.txt")]));
    let (gate_tx, gate_rx) = oneshot::channel();
    *inner.inner.list_gates.lock().unwrap() = VecDeque::from([gate_rx]);
    let observed = remote(&inner, &h.service);
    let (running, _) = b19_spawn(&observed, &account).await;
    b19_wait_calls(&inner.reconcile_calls, 1).await;
    let ypage = b19d_reconcile(&observed, &account, "ydir").await;
    assert_eq!(
        sorted_ids(&ypage.items),
        vec!["y-1".to_owned(), "y-2".to_owned()]
    );
    let _ = gate_tx.send(());
    let page = b19_join(running).await;

    assert_eq!(
        b19d_calls(&inner, "dir"),
        2,
        "BRW-B19d: a structural commit elsewhere still discards the crawl, which retries"
    );
    assert_eq!(sorted_ids(&page.items), vec!["doc-1".to_owned()]);
    assert!(h.store.entry(&account, "y-2").unwrap().is_some());
    assert!(h.store.entry(&account, "ghost").unwrap().is_none());
}

#[tokio::test]
async fn s19_nonstructural_commit_keeps_other_cooldowns() {
    let account: AccountScope = "acc-s19-cool".to_owned();
    let (h, inner, _source) = b19d_fixture("acc-s19-cool").await;
    let observed = remote(&inner, &h.service);
    // The first dir reconcile matches the stored rows: non-structural, it
    // records the dir cooldown.
    inner.queue_reconcile(b19_page(&[("doc-1", "notes.txt"), ("ghost", "ghost.txt")]));
    let xpage = b19d_reconcile(&observed, &account, "dir").await;
    assert_eq!(
        sorted_ids(&xpage.items),
        vec!["doc-1".to_owned(), "ghost".to_owned()]
    );
    assert_eq!(b19d_calls(&inner, "dir"), 1);
    // A non-structural ydir commit lands afterwards.
    inner.queue_reconcile(b19_page(&[("y-1", "y1.txt")]));
    b19d_reconcile(&observed, &account, "ydir").await;
    // Re-browsing dir inside the 30 s window stays local (zero remote
    // calls); the old global cooldown wipe would have re-listed it here.
    let xpage = b19d_reconcile(&observed, &account, "dir").await;

    assert_eq!(
        b19d_calls(&inner, "dir"),
        1,
        "BRW-B19d: the non-structural commit kept the other folder cooldown"
    );
    assert_eq!(
        sorted_ids(&xpage.items),
        vec!["doc-1".to_owned(), "ghost".to_owned()]
    );
}

#[tokio::test]
async fn s19_nonstructural_other_commit_still_inserts_own_cooldown() {
    let account: AccountScope = "acc-s19-owncd".to_owned();
    let (h, inner, _source) = b19d_fixture("acc-s19-owncd").await;
    // X is mid-crawl; its page renames doc-1 in place (same ids, so the X
    // commit itself is non-structural too).
    inner.queue_reconcile(b19_page(&[
        ("doc-1", "renamed notes.txt"),
        ("ghost", "ghost.txt"),
    ]));
    inner.queue_reconcile(b19_page(&[("y-1", "y1.txt")]));
    let (gate_tx, gate_rx) = oneshot::channel();
    *inner.inner.list_gates.lock().unwrap() = VecDeque::from([gate_rx]);
    let observed = remote(&inner, &h.service);
    let (running, _) = b19_spawn(&observed, &account).await;
    b19_wait_calls(&inner.reconcile_calls, 1).await;
    // The ydir non-structural commit lands during the X crawl: it bumps
    // `mutation_epoch` (caches/stats) but must not block the dir cooldown.
    b19d_reconcile(&observed, &account, "ydir").await;
    let _ = gate_tx.send(());
    b19_join(running).await;
    assert_eq!(
        h.store
            .entry(&account, "doc-1")
            .unwrap()
            .unwrap()
            .display_name,
        "renamed notes.txt"
    );

    b19d_reconcile(&observed, &account, "dir").await;
    assert_eq!(
        b19d_calls(&inner, "dir"),
        1,
        "BRW-B19d (PR-1): X recorded its own cooldown despite the mid-crawl non-structural commit"
    );
}

#[tokio::test]
async fn s19_children_read_failure_is_structural() {
    let account: AccountScope = "acc-s19-readfail".to_owned();
    let (h, inner, _source) = b19d_fixture("acc-s19-readfail").await;
    // The ydir ids match the stored rows, but the stored-children read
    // fails: the commit is conservatively structural and must stale X.
    inner.queue_reconcile(b19_page(&[("doc-1", "notes.txt")]));
    inner.queue_reconcile(b19_page(&[("y-1", "y1.txt")]));
    inner.queue_reconcile(b19_page(&[("doc-1", "notes.txt")]));
    let (gate_tx, gate_rx) = oneshot::channel();
    *inner.inner.list_gates.lock().unwrap() = VecDeque::from([gate_rx]);
    let observed = remote(&inner, &h.service);
    let (running, _) = b19_spawn(&observed, &account).await;
    b19_wait_calls(&inner.reconcile_calls, 1).await;
    let y_cursor = b19d_open(&observed, &account, "ydir").await;
    h.store
        .fail_children
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let yresult = observed
        .list_directory(
            &account,
            &drive_query("ydir", FilterCategory::All, Some(y_cursor)),
        )
        .await;
    h.store
        .fail_children
        .store(false, std::sync::atomic::Ordering::Relaxed);
    yresult.expect("a failed stored read does not fail the commit");
    let _ = gate_tx.send(());
    let page = b19_join(running).await;

    assert_eq!(
        b19d_calls(&inner, "dir"),
        2,
        "BRW-B19d (PR-3): a failed stored read counts as structural and stales the other crawl"
    );
    assert_eq!(sorted_ids(&page.items), vec!["doc-1".to_owned()]);
    assert!(h.store.entry(&account, "ghost").unwrap().is_none());
}

#[tokio::test]
async fn s19_write_through_still_stales_reconcile() {
    let account: AccountScope = "acc-s19-wt".to_owned();
    let (h, inner, _source) = b19d_fixture("acc-s19-wt").await;
    inner.queue_reconcile(b19_page(&[("doc-1", "notes.txt")]));
    inner.queue_reconcile(b19_page(&[("doc-1", "notes.txt")]));
    let (gate_tx, gate_rx) = oneshot::channel();
    *inner.inner.list_gates.lock().unwrap() = VecDeque::from([gate_rx]);
    let observed = remote(&inner, &h.service);
    let (running, _) = b19_spawn(&observed, &account).await;
    b19_wait_calls(&inner.reconcile_calls, 1).await;
    // A user write (write-through) lands mid-crawl: a parent-less mutation.
    observed
        .create_folder(&account, Some(&EntryId("ydir".into())), "Sub")
        .await
        .unwrap();
    let _ = gate_tx.send(());
    let page = b19_join(running).await;

    assert_eq!(
        b19d_calls(&inner, "dir"),
        2,
        "BRW-B19d: a write-through still supersedes the in-flight crawl"
    );
    assert_eq!(sorted_ids(&page.items), vec!["doc-1".to_owned()]);
    assert!(h.store.entry(&account, "ghost").unwrap().is_none());
    assert!(h.store.entry(&account, "new-folder").unwrap().is_some());
}

#[tokio::test]
async fn s19_l3_apply_still_stales_reconcile() {
    let account: AccountScope = "acc-s19-l3".to_owned();
    let (h, inner, source) = b19d_fixture("acc-s19-l3").await;
    inner.queue_reconcile(b19_page(&[("doc-1", "notes.txt")]));
    inner.queue_reconcile(b19_page(&[("doc-1", "notes.txt")]));
    let (gate_tx, gate_rx) = oneshot::channel();
    *inner.inner.list_gates.lock().unwrap() = VecDeque::from([gate_rx]);
    let observed = remote(&inner, &h.service);
    let (running, _) = b19_spawn(&observed, &account).await;
    b19_wait_calls(&inner.reconcile_calls, 1).await;
    // An L3 run applies a changed page mid-crawl.
    source.changes_queue.lock().unwrap().push_back(Ok(AllPage {
        items: vec![listed(doc("l3-1", "L3.txt"), Some("ydir"))],
        next_token: None,
        sync_time: Some("2026-12-11T00:00:00Z".into()),
        skipped_entries: 0,
    }));
    h.service.force_l3_for_account(&account);
    tokio::time::timeout(Duration::from_secs(5), async {
        while h.store.entry(&account, "l3-1").unwrap().is_none() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the L3 change applies");
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    let _ = gate_tx.send(());
    let page = b19_join(running).await;

    assert_eq!(
        b19d_calls(&inner, "dir"),
        2,
        "BRW-B19d: an applying L3 run still supersedes the in-flight crawl"
    );
    assert_eq!(sorted_ids(&page.items), vec!["doc-1".to_owned()]);
    assert!(h.store.entry(&account, "ghost").unwrap().is_none());
    assert!(h.store.entry(&account, "l3-1").unwrap().is_some());
}

#[tokio::test]
async fn retry_policy_reconcile() {
    // Discarded commits get at most two retries (3 attempts) with zero delay.
    let account: AccountScope = "acc-reconcile-policy".to_owned();
    let (h, inner) = b19_fixture("acc-reconcile-policy").await;
    let observed = remote(&inner, &h.service);
    // First page paints local rows and kicks off the background L3 trigger;
    // let that finish (its trailing run sleeps on the same clock) before
    // measuring the reconcile retry sleeps.
    let first = observed
        .list_directory(&account, &drive_query("dir", FilterCategory::All, None))
        .await
        .unwrap();
    let cursor = first.next_cursor.expect("lr1 reconcile cursor");
    wait_for(|| !h.service.l3_busy_for_test(&account)).await;
    h.clock.sleeps.lock().unwrap().clear();
    for _ in 0..3 {
        inner.queue_reconcile(b19_page(&[("doc-1", "notes.txt")]));
    }
    let (g1_tx, g1_rx) = oneshot::channel();
    let (g2_tx, g2_rx) = oneshot::channel();
    let (g3_tx, g3_rx) = oneshot::channel();
    *inner.inner.list_gates.lock().unwrap() = VecDeque::from([g1_rx, g2_rx, g3_rx]);
    let running = {
        let observed = Arc::clone(&observed);
        let account = account.clone();
        tokio::spawn(async move {
            observed
                .list_directory(
                    &account,
                    &drive_query("dir", FilterCategory::All, Some(cursor)),
                )
                .await
        })
    };
    for (attempt, tx) in [(1usize, g1_tx), (2, g2_tx), (3, g3_tx)] {
        b19_wait_calls(&inner.reconcile_calls, attempt).await;
        h.service.apply_changes(
            &account,
            vec![b19_upsert(&format!("elsewhere-{attempt}"), "other-dir")],
        );
        let _ = tx.send(());
    }
    let stale = b19_join(running).await;
    assert_eq!(
        inner.reconcile_calls.load(Relaxed),
        3,
        "one initial crawl plus two retries"
    );
    assert_eq!(
        sorted_ids(&stale.items),
        vec!["doc-1".to_owned(), "ghost".to_owned()]
    );
    assert_eq!(
        *h.clock.sleeps.lock().unwrap(),
        vec![250],
        "retry delay is zero; only the observed pre-crawl settle sleep runs"
    );

    // A fatal remote error is returned after one attempt without retry.
    let account: AccountScope = "acc-reconcile-fatal".to_owned();
    let (h, inner) = b19_fixture("acc-reconcile-fatal").await;
    inner
        .inner
        .list_pages
        .lock()
        .unwrap()
        .push_back(Err(DomainError::NetworkFailed));
    let observed = remote(&inner, &h.service);
    let first = observed
        .list_directory(&account, &drive_query("dir", FilterCategory::All, None))
        .await
        .unwrap();
    let cursor = first.next_cursor.expect("lr1 reconcile cursor");
    let err = observed
        .list_directory(
            &account,
            &drive_query("dir", FilterCategory::All, Some(cursor)),
        )
        .await;
    assert_eq!(err.err(), Some(DomainError::NetworkFailed));
    assert_eq!(
        inner.reconcile_calls.load(Relaxed),
        1,
        "fatal errors are not retried"
    );
}

// ---------------------------------------------------------------------------
// LIB-B68: the end check of a folder job gives its complete lists to the index.
// ---------------------------------------------------------------------------

fn b68_listing(folder: &str, items: &[(&str, &str)]) -> UploadTargetListing {
    UploadTargetListing {
        folder: Some(EntryId(folder.to_owned())),
        entries: b19_page(items).items,
    }
}

async fn b68_hand_over(
    observed: &Arc<ObservedDriveRemote>,
    account: &AccountScope,
    listing: &UploadTargetListing,
) {
    let stamp = observed.listing_started(account).expect("stamp");
    observed.folder_listed(account, listing, stamp).await;
}

#[tokio::test]
async fn lib_b68_a_handed_over_list_writes_rows_and_coverage_without_a_request() {
    let account: AccountScope = "acc-b68-write".to_owned();
    let (h, inner, _source) = b19d_fixture("acc-b68-write").await;
    let observed = remote(&inner, &h.service);
    let mut top = b68_listing("job", &[("job-1", "a.txt")]);
    top.entries.push(folder("job-sub", "Sub"));
    b68_hand_over(&observed, &account, &top).await;
    b68_hand_over(
        &observed,
        &account,
        &b68_listing("job-sub", &[("sub-1", "b.txt")]),
    )
    .await;

    for (id, parent) in [("job-1", "job"), ("job-sub", "job"), ("sub-1", "job-sub")] {
        let row = h.store.entry(&account, id).unwrap().expect(id);
        assert_eq!(row.parent_id.as_deref(), Some(parent));
    }
    for parent in ["job", "job-sub"] {
        let coverage = h.store.folder_coverage(&account, Some(parent)).unwrap();
        assert!(coverage.complete && coverage.last_reconciled_at_ms.is_some());
    }
    assert_eq!(inner.reconcile_calls.load(Relaxed), 0);
}

#[tokio::test]
async fn lib_b68_the_open_crawl_of_another_folder_survives_the_lists_of_a_job() {
    let account: AccountScope = "acc-b68-open".to_owned();
    let (h, inner, _source) = b19d_fixture("acc-b68-open").await;
    inner.queue_reconcile(b19_page(&[("doc-1", "notes.txt")]));
    let (gate_tx, gate_rx) = oneshot::channel();
    *inner.inner.list_gates.lock().unwrap() = VecDeque::from([gate_rx]);
    let observed = remote(&inner, &h.service);
    let (running, _) = b19_spawn(&observed, &account).await;
    b19_wait_calls(&inner.reconcile_calls, 1).await;
    // More folders than the registry of open scopes holds.
    for index in 0..300 {
        let file = format!("new-{index}");
        b68_hand_over(
            &observed,
            &account,
            &b68_listing(&format!("set-{index}"), &[(file.as_str(), "a.txt")]),
        )
        .await;
    }
    let _ = gate_tx.send(());
    let page = b19_join(running).await;

    assert_eq!(b19d_calls(&inner, "dir"), 1, "the page is not listed again");
    assert_eq!(sorted_ids(&page.items), vec!["doc-1".to_owned()]);
    assert!(h.store.entry(&account, "ghost").unwrap().is_none());
    assert!(h.store.entry(&account, "new-299").unwrap().is_some());
}

/// A row that another folder holds has moved: the other crawls read again (BRW-B19d).
#[tokio::test]
async fn lib_b68_a_list_with_a_moved_row_still_stales_the_other_crawl() {
    let account: AccountScope = "acc-b68-moved".to_owned();
    let (h, inner, _source) = b19d_fixture("acc-b68-moved").await;
    inner.queue_reconcile(b19_page(&[("doc-1", "notes.txt"), ("ghost", "ghost.txt")]));
    inner.queue_reconcile(b19_page(&[("doc-1", "notes.txt")]));
    let (gate_tx, gate_rx) = oneshot::channel();
    *inner.inner.list_gates.lock().unwrap() = VecDeque::from([gate_rx]);
    let observed = remote(&inner, &h.service);
    let (running, _) = b19_spawn(&observed, &account).await;
    b19_wait_calls(&inner.reconcile_calls, 1).await;
    b68_hand_over(
        &observed,
        &account,
        &b68_listing("job", &[("ghost", "ghost.txt")]),
    )
    .await;
    let _ = gate_tx.send(());
    b19_join(running).await;

    assert_eq!(b19d_calls(&inner, "dir"), 2);
    let row = h.store.entry(&account, "ghost").unwrap().expect("ghost");
    assert_eq!(row.parent_id.as_deref(), Some("job"));
}

#[tokio::test]
async fn lib_b68_a_list_that_comes_too_late_reads_its_folder_once() {
    let account: AccountScope = "acc-b68-late".to_owned();
    let (h, inner, _source) = b19d_fixture("acc-b68-late").await;
    inner.queue_reconcile(b19_page(&[("job-2", "b.txt")]));
    let observed = remote(&inner, &h.service);
    let stamp = observed.listing_started(&account).expect("stamp");
    h.service
        .apply_changes(&account, vec![b19_upsert("other", "ydir")]);
    let late = b68_listing("job", &[("job-1", "a.txt")]);
    observed.folder_listed(&account, &late, stamp).await;

    wait_for(|| h.store.entry(&account, "job-2").unwrap().is_some()).await;
    assert!(h.store.entry(&account, "job-1").unwrap().is_none());
    assert_eq!(b19d_calls(&inner, "job"), 1);

    // A page opened the folder after the list began: its own list is newer.
    let stamp = observed.listing_started(&account).expect("stamp");
    b19d_open(&observed, &account, "ydir").await;
    let late = b68_listing("ydir", &[("old", "old.txt")]);
    observed.folder_listed(&account, &late, stamp).await;
    assert!(h.store.entry(&account, "old").unwrap().is_none());
}

#[tokio::test]
async fn lib_b68_the_end_of_a_job_lists_a_target_that_no_page_opened() {
    let account: AccountScope = "acc-b68-target".to_owned();
    let (h, inner, _source) = b19d_fixture("acc-b68-target").await;
    let mut page = b19_page(&[("y-1", "y1.txt")]);
    page.items.push(folder("job", "Job"));
    inner.queue_reconcile(page);
    let observed = remote(&inner, &h.service);
    let target = EntryId("ydir".into());
    observed.upload_job_ended(&account, Some(&target));
    wait_for(|| h.store.entry(&account, "job").unwrap().is_some()).await;
    assert_eq!(b19d_calls(&inner, "ydir"), 1);
}

/// The end of a job leaves no mark of an open page on its target.
#[tokio::test]
async fn lib_b68_single_uploads_list_no_target_that_only_a_job_opened() {
    let account: AccountScope = "acc-b68-mark".to_owned();
    let (h, inner, _source) = b19d_fixture("acc-b68-mark").await;
    inner.queue_reconcile(b19_page(&[("y-1", "y1.txt"), ("y-2", "y2.txt")]));
    inner.queue_reconcile(b19_page(&[("y-1", "y1.txt"), ("y-3", "y3.txt")]));
    let observed = remote(&inner, &h.service);
    let target = EntryId("ydir".into());
    observed.upload_job_ended(&account, Some(&target));
    wait_for(|| h.store.entry(&account, "y-2").unwrap().is_some()).await;
    for _ in 0..10 {
        observed.upload_completed(&account, Some(&target));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(b19d_calls(&inner, "ydir"), 1);

    observed.upload_job_ended(&account, Some(&target));
    wait_for(|| h.store.entry(&account, "y-3").unwrap().is_some()).await;
    assert_eq!(b19d_calls(&inner, "ydir"), 2);

    // A page opens the folder: from here on a single upload lists it again.
    b19d_open(&observed, &account, "ydir").await;
    observed.upload_completed(&account, Some(&target));
    wait_for(|| b19d_calls(&inner, "ydir") == 3).await;
}

/// The page has the folder open, so a row that a background list adds makes the
/// older crawl of the page read again (BRW-B19d).
#[tokio::test]
async fn lib_b68_an_older_crawl_of_the_open_folder_keeps_a_row_that_a_list_added() {
    let account: AccountScope = "acc-b68-same".to_owned();
    let (h, inner, _source) = b19d_fixture("acc-b68-same").await;
    let before = [("doc-1", "notes.txt"), ("ghost", "ghost.txt")];
    let mut after = b19_page(&before);
    after.items.push(folder("job", "Job"));
    inner.queue_reconcile(b19_page(&before));
    inner.queue_reconcile(after.clone());
    let (gate_tx, gate_rx) = oneshot::channel();
    *inner.inner.list_gates.lock().unwrap() = VecDeque::from([gate_rx]);
    let observed = remote(&inner, &h.service);
    let (running, _) = b19_spawn(&observed, &account).await;
    b19_wait_calls(&inner.reconcile_calls, 1).await;
    let listing = UploadTargetListing {
        folder: Some(EntryId("dir".into())),
        entries: after.items,
    };
    b68_hand_over(&observed, &account, &listing).await;
    assert!(h.store.entry(&account, "job").unwrap().is_some());
    let _ = gate_tx.send(());
    let page = b19_join(running).await;

    assert_eq!(b19d_calls(&inner, "dir"), 2, "the crawl reads again");
    assert!(h.store.entry(&account, "job").unwrap().is_some());
    assert!(sorted_ids(&page.items).contains(&"job".to_owned()));
}

#[tokio::test]
async fn lib_b68_a_read_that_wrote_nothing_is_an_error() {
    let account: AccountScope = "acc-b68-unread".to_owned();
    let (h, inner, _source) = b19d_fixture("acc-b68-unread").await;
    let view = h.session.restore_or_get_session().await.unwrap();
    let sid = view.session.unwrap().session_id;
    let observed = remote(&inner, &h.service);
    let read = |id: &'static str| {
        let observed = Arc::clone(&observed);
        let sid = sid.clone();
        tokio::spawn(async move { observed.read_folder(&sid, &EntryId(id.into())).await })
    };
    let mut releases = Vec::new();
    for _ in 0..4 {
        let (release, gate) = oneshot::channel();
        inner.inner.list_gates.lock().unwrap().push_back(gate);
        releases.push(release);
    }
    let mut releases = releases.into_iter();

    // Every attempt meets a change of another folder.
    let discarded = read("box");
    for attempt in 1..=3 {
        b19_wait_calls(&inner.reconcile_calls, attempt).await;
        h.service.apply_changes(
            &account,
            vec![b19_upsert(&format!("elsewhere-{attempt}"), "other-dir")],
        );
        let _ = releases.next().unwrap().send(());
    }
    assert_eq!(discarded.await.unwrap(), Err(DomainError::RequestConflict));

    // A page opens the folder while it is read.
    let superseded = read("ydir");
    b19_wait_calls(&inner.reconcile_calls, 4).await;
    b19d_open(&observed, &account, "ydir").await;
    let _ = releases.next().unwrap().send(());
    assert_eq!(superseded.await.unwrap(), Err(DomainError::RequestConflict));

    assert_eq!(inner.reconcile_calls.load(Relaxed), 4);
    // The store of this test calls a folder complete while the index is; a
    // commit would have left its time.
    let coverage = h.store.folder_coverage(&account, Some("box")).unwrap();
    assert_eq!(coverage.last_reconciled_at_ms, None);
}

/// The first commit of a folder must not make the reads beside it start again.
#[tokio::test]
async fn lib_b68_folders_read_side_by_side_need_one_list_each() {
    let account: AccountScope = "acc-b68-read".to_owned();
    let (h, inner, _source) = b19d_fixture("acc-b68-read").await;
    let view = h.session.restore_or_get_session().await.unwrap();
    let sid = view.session.unwrap().session_id;
    let mut releases = Vec::new();
    for id in ["r-0", "r-1", "r-2"] {
        inner.queue_reconcile(b19_page(&[(id, "a.txt")]));
        let (release, gate) = oneshot::channel();
        inner.inner.list_gates.lock().unwrap().push_back(gate);
        releases.push(release);
    }
    let observed = remote(&inner, &h.service);
    let folders = ["box-0", "box-1", "box-2"];
    let reads = folders.map(|folder| {
        let observed = Arc::clone(&observed);
        let sid = sid.clone();
        tokio::spawn(async move { observed.read_folder(&sid, &EntryId(folder.into())).await })
    });
    b19_wait_calls(&inner.reconcile_calls, 3).await;
    for release in releases {
        let _ = release.send(());
    }
    for read in reads {
        assert_eq!(read.await.unwrap(), Ok(()));
    }
    assert_eq!(inner.reconcile_calls.load(Relaxed), 3);
    for folder in folders {
        let coverage = h.store.folder_coverage(&account, Some(folder)).unwrap();
        assert!(coverage.complete, "{folder}");
    }

    let folder = EntryId("box-0".into());
    assert_eq!(
        observed.read_folder("signed-out", &folder).await,
        Err(DomainError::SessionChanged)
    );
    assert_eq!(inner.reconcile_calls.load(Relaxed), 3);
}
