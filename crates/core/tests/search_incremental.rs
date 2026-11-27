mod search_common;

use mypikpak_core::drive::DriveRemote;
use mypikpak_core::search::{
    AllPage, FULL_REBUILD_AFTER_MS, L3_MAX_RETRIES, ListedEntry, ObservedDriveRemote,
    ObservedTrashRemote, SearchIndexStore,
};
use mypikpak_core::session::LogoutInput;
use mypikpak_core::trash::TrashRemote;
use mypikpak_domain::drive::{
    DriveListQuery, DrivePage, EntryCategory, EntryId, EntryKind, FilterCategory,
};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::search::SearchIndexPhase;
use mypikpak_domain::time::format_rfc3339_utc_ms;
use search_common::incremental::{
    Harness, ProgrammableSource, StubDriveRemote, StubTrashRemote, make_entry,
};
use std::sync::{Arc, atomic::Ordering::Relaxed};
use std::time::Duration;

#[tokio::test]
async fn forced_incremental_sync_looks_back_ten_minutes_without_advancing_watermark() {
    let source = Arc::new(ProgrammableSource::default());
    let h = Harness::new(source.clone());
    let account = "acc-force-lookback".to_owned();
    let sid = h.login(&account).await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    source.changes_sync_times.lock().unwrap().clear();
    let watermark = h.store.status(&account).unwrap().active.unwrap().sync_time;
    let expected = format_rfc3339_utc_ms(h.clock.now_ms.load(Relaxed) - 10 * 60 * 1_000);

    h.service.force_l3_for_account(&account);
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }

    assert_eq!(
        source.changes_sync_times.lock().unwrap().last(),
        Some(&expected)
    );
    assert_eq!(
        h.store.status(&account).unwrap().active.unwrap().sync_time,
        watermark
    );
}

#[tokio::test]
async fn covered_folder_paints_local_then_reconciles_and_deletes_unseen_subtree() {
    use mypikpak_core::{drive::DriveRemote, search::ObservedDriveRemote};
    use mypikpak_domain::drive::{DriveListQuery, DrivePage};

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
    use mypikpak_core::{drive::DriveRemote, search::ObservedDriveRemote};
    use mypikpak_domain::drive::DriveListQuery;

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
    use mypikpak_core::{drive::DriveRemote, search::ObservedDriveRemote};
    use mypikpak_domain::drive::{
        DriveFacet, DriveFacetQuery, DrivePage, FilterCategory, SortDirection, SortField,
    };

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
async fn list_all_vs_crawl_request_counts_and_duplicate_token() {
    let source = Arc::new(ProgrammableSource::default());
    {
        let mut entries = source.entries.lock().unwrap();
        for f in 0..10 {
            entries.push(ListedEntry {
                entry: make_entry(
                    &format!("dir-{f}"),
                    &format!("Dir {f}"),
                    EntryKind::Folder,
                    None,
                ),
                parent_id: None,
                created_at: None,
                shared: false,
                uploaded: false,
                trashed: false,
            });
        }
        for i in 0..1_190 {
            let parent = EntryId(format!("dir-{}", i % 10));
            entries.push(ListedEntry {
                entry: make_entry(
                    &format!("f-{i}"),
                    &format!("file-{i}.txt"),
                    EntryKind::File,
                    None,
                ),
                parent_id: Some(parent),
                created_at: None,
                shared: false,
                uploaded: false,
                trashed: false,
            });
        }
    }
    *source.sync_time.lock().unwrap() = "sync-initial-42".into();

    let h = Harness::new(source.clone());
    let sid = h.login("acc-list-all").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    // 1200 items / 500 per page = 3 requests; 0 crawl calls.
    assert_eq!(source.list_all_calls.load(Relaxed), 3);
    assert_eq!(source.crawl_calls.load(Relaxed), 0);
    assert_eq!(
        h.store.active("acc-list-all").unwrap().sync_time.as_deref(),
        Some("sync-initial-42")
    );

    // Fallback to crawl when list_all is unsupported.
    let crawl_source = Arc::new(ProgrammableSource {
        list_all_enabled: false,
        ..Default::default()
    });
    crawl_source.entries.lock().unwrap().push(ListedEntry {
        entry: make_entry("d1", "Folder1", EntryKind::Folder, None),
        parent_id: None,
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    });
    let h2 = Harness::new(crawl_source.clone());
    let sid2 = h2.login("acc-crawl").await;
    assert_eq!(h2.wait_until_settled(&sid2).await, SearchIndexPhase::Active);
    assert_eq!(crawl_source.list_all_calls.load(Relaxed), 0);
    assert_eq!(crawl_source.crawl_calls.load(Relaxed), 2);

    // Duplicate page token in list_all fails the build.
    let dup_source = Arc::new(ProgrammableSource {
        duplicate_list_all_token: true,
        ..Default::default()
    });
    {
        let mut entries = dup_source.entries.lock().unwrap();
        for i in 0..600 {
            entries.push(ListedEntry {
                entry: make_entry(
                    &format!("d-{i}"),
                    &format!("item-{i}"),
                    EntryKind::File,
                    None,
                ),
                parent_id: None,
                created_at: None,
                shared: false,
                uploaded: false,
                trashed: false,
            });
        }
    }
    let h3 = Harness::new(dup_source);
    let sid3 = h3.login("acc-dup").await;
    assert_eq!(h3.wait_until_settled(&sid3).await, SearchIndexPhase::Failed);
}

#[tokio::test]
async fn l3_throttle_retry_budget_and_stop_on_unauthenticated() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().push(ListedEntry {
        entry: make_entry("e1", "alpha.txt", EntryKind::File, None),
        parent_id: None,
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    });
    let h = Harness::new(source.clone());
    let sid = h.login("acc-l3").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    let baseline = source.changes_calls.load(Relaxed);

    // Trigger multiple times within 1s -> 1 immediate + at most 1 coalesced trailing call.
    h.clock.advance(2_000);
    h.service.trigger_l3_for_account(&"acc-l3".to_owned());
    h.service.trigger_l3_for_account(&"acc-l3".to_owned());
    h.service.trigger_l3_for_account(&"acc-l3".to_owned());
    for _ in 0..30 {
        tokio::task::yield_now().await;
    }
    assert_eq!(source.changes_calls.load(Relaxed), baseline + 2);

    // Retry budget: 11 consecutive errors => 1 initial + 10 retries = 11 calls, then stops.
    h.clock.advance(2_000);
    {
        let mut q = source.changes_queue.lock().unwrap();
        for _ in 0..=L3_MAX_RETRIES + 2 {
            q.push_back(Err(DomainError::NetworkFailed));
        }
    }
    let before_retry = source.changes_calls.load(Relaxed);
    h.service.trigger_l3_for_account(&"acc-l3".to_owned());
    for _ in 0..100 {
        tokio::task::yield_now().await;
    }
    assert_eq!(
        source.changes_calls.load(Relaxed) - before_retry,
        usize::from(L3_MAX_RETRIES) + 1
    );

    // Stop on unauthenticated (AuthExpired): stops after 1 call, no retries.
    source.changes_queue.lock().unwrap().clear();
    source
        .changes_queue
        .lock()
        .unwrap()
        .push_back(Err(DomainError::AuthExpired));
    h.clock.advance(2_000);
    let before_unauth = source.changes_calls.load(Relaxed);
    h.service.trigger_l3_for_account(&"acc-l3".to_owned());
    for _ in 0..30 {
        tokio::task::yield_now().await;
    }
    assert_eq!(source.changes_calls.load(Relaxed) - before_unauth, 1);

    // Also stops on logout (session becomes unauthenticated).
    h.session
        .logout(LogoutInput {
            expected_session_id: Some(sid),
            ..Default::default()
        })
        .await
        .unwrap();
    h.clock.advance(2_000);
    let before_logout = source.changes_calls.load(Relaxed);
    h.service.trigger_l3_for_account(&"acc-l3".to_owned());
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert_eq!(source.changes_calls.load(Relaxed), before_logout);
}

#[tokio::test]
async fn l3_watermark_advance_trashed_deletion_and_non_advance_on_failure() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().push(ListedEntry {
        entry: make_entry("keep-1", "keep-file.txt", EntryKind::File, None),
        parent_id: None,
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    });
    source.entries.lock().unwrap().push(ListedEntry {
        entry: make_entry("del-1", "trash-me.txt", EntryKind::File, None),
        parent_id: None,
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    });
    *source.sync_time.lock().unwrap() = "sync-1".into();

    let h = Harness::new(source.clone());
    let sid = h.login("acc-wm").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);

    // Queue a change batch: del-1 is trashed, add-1 is added, sync_time -> sync-2.
    source.changes_queue.lock().unwrap().push_back(Ok(AllPage {
        items: vec![
            ListedEntry {
                entry: make_entry("del-1", "trash-me.txt", EntryKind::File, None),
                parent_id: None,
                created_at: None,
                shared: false,
                uploaded: false,
                trashed: true,
            },
            ListedEntry {
                entry: make_entry("add-1", "fresh-added.txt", EntryKind::File, None),
                parent_id: None,
                created_at: None,
                shared: false,
                uploaded: false,
                trashed: false,
            },
        ],
        next_token: None,
        sync_time: Some("sync-2".into()),
        skipped_entries: 0,
    }));
    h.clock.advance(2_000);
    h.service.trigger_l3_for_account(&"acc-wm".to_owned());
    for _ in 0..30 {
        tokio::task::yield_now().await;
    }
    assert_eq!(
        h.store.active("acc-wm").unwrap().sync_time.as_deref(),
        Some("sync-2")
    );
    let g = h.store.active("acc-wm").unwrap().generation;
    assert!(
        h.store
            .query_page("acc-wm", g, "trash-me", None, None, 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        h.store
            .query_page("acc-wm", g, "fresh-added", None, None, 10)
            .unwrap()
            .len(),
        1
    );

    // Store failure on patch commit: watermark must NOT advance to sync-3.
    h.store.fail_next_patch.store(true, Relaxed);
    source.changes_queue.lock().unwrap().push_back(Ok(AllPage {
        items: Vec::new(),
        next_token: None,
        sync_time: Some("sync-3".into()),
        skipped_entries: 0,
    }));
    h.clock.advance(2_000);
    h.service.trigger_l3_for_account(&"acc-wm".to_owned());
    for _ in 0..30 {
        tokio::task::yield_now().await;
    }
    assert_eq!(
        h.store.active("acc-wm").unwrap().sync_time.as_deref(),
        Some("sync-2")
    );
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
                None,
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
}

#[tokio::test]
async fn double_write_during_build_and_l4_repair_and_3day_rebuild() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().extend([
        ListedEntry {
            entry: make_entry("base-1", "base-item.txt", EntryKind::File, None),
            parent_id: None,
            created_at: None,
            shared: false,
            uploaded: false,
            trashed: false,
        },
        ListedEntry {
            entry: make_entry("orphan-1", "orphan-item.txt", EntryKind::File, None),
            parent_id: Some(EntryId("missing-parent".into())),
            created_at: None,
            shared: false,
            uploaded: false,
            trashed: false,
        },
    ]);
    let (entered, release) = source.arm_gate();
    let h = Harness::new(source.clone());
    let sid = h.login("acc-dw").await;
    let account = "acc-dw".to_owned();

    let _ = h.service.status(&sid).unwrap();
    tokio::time::timeout(Duration::from_secs(2), entered)
        .await
        .unwrap()
        .unwrap();

    // Write-through while build is paused.
    let inner_drive = Arc::new(StubDriveRemote::default());
    let observed_drive = ObservedDriveRemote::new(inner_drive.clone(), h.service.clone());
    observed_drive
        .create_folder(&account, None, "DuringBuildFolder")
        .await
        .unwrap();

    let _ = release.send(());
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let g = h.store.active("acc-dw").unwrap().generation;
    assert_eq!(
        h.store
            .query_page("acc-dw", g, "duringbuildfolder", None, None, 10)
            .unwrap()
            .len(),
        1
    );

    // F15: known local ancestor chain resolves detail locally; missing ancestor
    // falls back to network, and L4 removes DriveNotFound hits from active gen.
    assert!(
        observed_drive
            .get_entry(&account, &EntryId("base-1".into()))
            .await
            .is_ok()
    );
    *inner_drive.get_result.lock().unwrap() = Some(Err(DomainError::DriveNotFound));
    assert_eq!(
        observed_drive
            .get_entry(&account, &EntryId("orphan-1".into()))
            .await,
        Err(DomainError::DriveNotFound)
    );
    assert!(
        h.store
            .query_page("acc-dw", g, "orphan-item", None, None, 10)
            .unwrap()
            .is_empty()
    );

    // L4: advancing clock > 3 days triggers background rebuild on status().
    h.clock.advance(FULL_REBUILD_AFTER_MS + 1);
    let _ = h.service.status(&sid).unwrap();
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    assert!(h.store.active("acc-dw").unwrap().generation > g);
}
