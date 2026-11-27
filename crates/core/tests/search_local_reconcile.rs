mod search_common;

use mypikpak_core::drive::DriveRemote;
use mypikpak_core::search::{
    ListedEntry, ObservedDriveRemote, ObservedTrashRemote, SearchIndexStore,
};
use mypikpak_core::trash::TrashRemote;
use mypikpak_domain::drive::{
    DriveEntryDetail, DriveFacet, DriveFacetQuery, DriveListQuery, DrivePage, EntryCategory,
    EntryId, EntryKind, FilterCategory, FolderStats, SortDirection, SortField,
};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::search::SearchIndexPhase;
use search_common::incremental::{
    Harness, ProgrammableSource, StubDriveRemote, StubTrashRemote, make_entry,
};
use std::{
    sync::{Arc, atomic::Ordering::Relaxed},
    time::Duration,
};

fn recent_query() -> DriveFacetQuery {
    DriveFacetQuery {
        facet: DriveFacet::Recent,
        filter_category: FilterCategory::All,
        sort_field: SortField::ModifiedAt,
        sort_direction: SortDirection::Desc,
        cursor: None,
    }
}

#[tokio::test]
async fn recent_uses_remote_until_complete_generation_has_created_at_for_every_row() {
    let incomplete_source = Arc::new(ProgrammableSource::default());
    incomplete_source.entries.lock().unwrap().push(ListedEntry {
        entry: make_entry("missing-created", "old.txt", EntryKind::File, None),
        parent_id: None,
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    });
    let incomplete = Harness::new(incomplete_source);
    let sid = incomplete.login("acc-recent-incomplete").await;
    assert_eq!(
        incomplete.wait_until_settled(&sid).await,
        SearchIndexPhase::Active
    );
    let remote = Arc::new(StubDriveRemote::default());
    remote.facet_pages.lock().unwrap().push_back(Ok(DrivePage {
        items: vec![make_entry(
            "remote-recent",
            "remote.txt",
            EntryKind::File,
            Some("2026-11-28T00:00:00Z"),
        )],
        next_cursor: None,
    }));
    let observed = ObservedDriveRemote::new(remote.clone(), incomplete.service.clone());
    let page = observed
        .list_facet(&"acc-recent-incomplete".into(), &recent_query())
        .await
        .unwrap();
    assert_eq!(remote.facet_calls.load(Relaxed), 1);
    assert_eq!(page.items[0].id.0, "remote-recent");

    let complete_source = Arc::new(ProgrammableSource::default());
    complete_source.entries.lock().unwrap().push(ListedEntry {
        entry: make_entry(
            "local-recent",
            "local.txt",
            EntryKind::File,
            Some("2026-11-28T00:00:00Z"),
        ),
        parent_id: None,
        created_at: Some("2026-11-28T00:00:00Z".into()),
        shared: false,
        uploaded: false,
        trashed: false,
    });
    let complete = Harness::new(complete_source);
    let sid = complete.login("acc-recent-complete").await;
    assert_eq!(
        complete.wait_until_settled(&sid).await,
        SearchIndexPhase::Active
    );
    let remote = Arc::new(StubDriveRemote::default());
    let observed = ObservedDriveRemote::new(remote.clone(), complete.service.clone());
    let page = observed
        .list_facet(&"acc-recent-complete".into(), &recent_query())
        .await
        .unwrap();
    assert_eq!(remote.facet_calls.load(Relaxed), 0);
    assert_eq!(page.items[0].id.0, "local-recent");
    assert!(
        complete
            .store
            .entry("acc-recent-complete", "local-recent")
            .unwrap()
            .unwrap()
            .created_at_ms
            .is_some()
    );
}

#[tokio::test]
async fn incomplete_local_detail_fetches_exactly_one_remote_detail_and_backfills_created_at() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().push(ListedEntry {
        entry: make_entry("folder", "Folder", EntryKind::Folder, None),
        parent_id: None,
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    });
    let h = Harness::new(source);
    let sid = h.login("acc-detail").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let inner = Arc::new(StubDriveRemote::default());
    let mut remote_entry = make_entry(
        "folder",
        "Folder",
        EntryKind::Folder,
        Some("2026-11-28T01:02:03Z"),
    );
    remote_entry.size_bytes = Some(1234);
    *inner.get_result.lock().unwrap() = Some(Ok(DriveEntryDetail {
        entry: remote_entry,
        location_path: Vec::new(),
        created_at: Some("2026-11-28T01:02:03Z".into()),
        folder_stats: Some(FolderStats {
            folder_count: 2,
            file_count: 7,
        }),
    }));
    let observed = ObservedDriveRemote::new(inner.clone(), h.service.clone());
    let detail = observed
        .get_entry(&"acc-detail".into(), &EntryId("folder".into()))
        .await
        .unwrap();
    assert_eq!(inner.get_calls.load(Relaxed), 1);
    assert_eq!(detail.created_at.as_deref(), Some("2026-11-28T01:02:03Z"));
    assert_eq!(detail.entry.size_bytes, Some(1234));
    assert_eq!(detail.folder_stats.unwrap().file_count, 7);
    assert!(
        h.store
            .entry("acc-detail", "folder")
            .unwrap()
            .unwrap()
            .created_at_ms
            .is_some()
    );
}

#[tokio::test]
async fn indexed_uncovered_folder_returns_local_page_before_slow_remote_reconcile() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().extend([
        ListedEntry {
            entry: make_entry("folder", "Folder", EntryKind::Folder, None),
            parent_id: None,
            created_at: Some("2026-11-28T00:00:00Z".into()),
            shared: false,
            uploaded: false,
            trashed: false,
        },
        ListedEntry {
            entry: make_entry("child", "child.txt", EntryKind::File, None),
            parent_id: Some(EntryId("folder".into())),
            created_at: Some("2026-11-28T00:00:00Z".into()),
            shared: false,
            uploaded: false,
            trashed: false,
        },
    ]);
    let h = Harness::new(source);
    let sid = h.login("acc-uncovered").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    h.store
        .mark_folder_coverage("acc-uncovered", Some("folder"), false, None)
        .unwrap();
    let inner = Arc::new(StubDriveRemote::default());
    let (release, wait) = tokio::sync::oneshot::channel();
    *inner.list_gate.lock().unwrap() = Some(wait);
    let observed = Arc::new(ObservedDriveRemote::new(inner.clone(), h.service.clone()));
    let query = DriveListQuery {
        parent_id: Some(EntryId("folder".into())),
        ..Default::default()
    };
    let first = tokio::time::timeout(
        Duration::from_millis(300),
        observed.list_directory(&"acc-uncovered".into(), &query),
    )
    .await
    .expect("local page exceeded 300 ms")
    .unwrap();
    assert_eq!(first.items[0].id.0, "child");
    assert_eq!(inner.list_calls.load(Relaxed), 0);

    let reconcile_query = DriveListQuery {
        cursor: first.next_cursor,
        ..query
    };
    let observed_for_reconcile = observed.clone();
    let reconcile = tokio::spawn(async move {
        observed_for_reconcile
            .list_directory(&"acc-uncovered".into(), &reconcile_query)
            .await
    });
    tokio::time::timeout(Duration::from_millis(300), async {
        while inner.list_calls.load(Relaxed) == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("reconcile did not reach the slow remote");
    assert_eq!(inner.list_calls.load(Relaxed), 1);
    assert!(
        !reconcile.is_finished(),
        "slow remote unexpectedly completed"
    );
    let _ = release.send(());
    reconcile.await.unwrap().unwrap();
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
    assert!(h.clock.sleeps.lock().unwrap().contains(&1_000));
}

#[tokio::test]
async fn aborting_navigation_cancels_reconcile() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().push(ListedEntry {
        entry: make_entry("folder", "Folder", EntryKind::Folder, None),
        parent_id: None,
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    });
    let h = Harness::new(source);
    let sid = h.login("acc-abort").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let inner = Arc::new(StubDriveRemote::default());
    let observed = ObservedDriveRemote::new(inner.clone(), h.service.clone());
    let account = "acc-abort".to_owned();
    let first = observed
        .list_directory(&account, &DriveListQuery::default())
        .await
        .unwrap();
    let stale_cursor = first.next_cursor.expect("reconcile cursor");

    // Navigate to another folder before the reconcile runs.
    let _ = observed
        .list_directory(
            &account,
            &DriveListQuery {
                parent_id: Some(EntryId("folder".into())),
                ..Default::default()
            },
        )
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
        .await;
    assert_eq!(aborted, Err(DomainError::SessionChanged));
    assert_eq!(inner.list_calls.load(Relaxed), 0);
}

#[tokio::test]
async fn starred_facet_served_locally_then_reconciles() {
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
    inner.facet_pages.lock().unwrap().push_back(Ok(DrivePage {
        items: vec![new_star],
        next_cursor: None,
    }));
    let observed = ObservedDriveRemote::new(inner.clone(), h.service.clone());
    let account = "acc-starred".to_owned();
    let query = DriveFacetQuery {
        facet: DriveFacet::Starred,
        filter_category: FilterCategory::All,
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        cursor: None,
    };
    let first = observed.list_facet(&account, &query).await.unwrap();
    assert_eq!(inner.facet_calls.load(Relaxed), 0);
    assert_eq!(first.items.len(), 1);
    assert_eq!(first.items[0].id.0, "star-1");
    let second = observed
        .list_facet(
            &account,
            &DriveFacetQuery {
                cursor: first.next_cursor,
                ..query
            },
        )
        .await
        .unwrap();
    assert_eq!(inner.facet_calls.load(Relaxed), 1);
    assert_eq!(second.items[0].id.0, "plain-1");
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
                    entry_id: "stale-child".into(),
                    parent_id: Some("dir-l2".into()),
                    display_name: "stale-child.txt".into(),
                    folded_name: "stale-child.txt".into(),
                    entry_kind: EntryKind::File,
                    category: EntryCategory::Doc,
                    size_bytes: None,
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
