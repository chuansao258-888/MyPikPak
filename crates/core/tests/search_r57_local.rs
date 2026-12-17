#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod search_common;

use mypikpak_core::drive::DriveRemote;
use mypikpak_core::search::{ListedEntry, ObservedDriveRemote, SearchIndexStore};
use mypikpak_domain::drive::{
    DriveEntryDetail, DriveFacet, DriveFacetQuery, DriveListQuery, DrivePage, EntryId, EntryKind,
    FilterCategory, FolderStats, SortDirection, SortField,
};
use mypikpak_domain::search::SearchIndexPhase;
use search_common::incremental::{Harness, ProgrammableSource, StubDriveRemote, make_entry};
use std::{
    sync::{Arc, atomic::Ordering::Relaxed},
    time::Duration,
};

// R57: Recent created_at gate, details remote fill, local-first indexed folders.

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
            total_size_bytes: 1234,
            partial: false,
        }),
        add_source: None,
        source_link: None,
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
async fn complete_local_folder_detail_computes_stats_without_remote_and_file_fetches_source() {
    let source = Arc::new(ProgrammableSource::default());
    let mut f1 = make_entry("f1", "a.bin", EntryKind::File, Some("2026-11-28T00:00:00Z"));
    f1.size_bytes = Some(300);
    let mut f2 = make_entry("f2", "b.bin", EntryKind::File, Some("2026-11-28T00:00:00Z"));
    f2.size_bytes = Some(700);
    source.entries.lock().unwrap().extend([
        ListedEntry {
            entry: make_entry(
                "dir-a",
                "DirA",
                EntryKind::Folder,
                Some("2026-11-28T00:00:00Z"),
            ),
            parent_id: None,
            created_at: Some("2026-11-28T00:00:00Z".into()),
            shared: false,
            uploaded: false,
            trashed: false,
        },
        ListedEntry {
            entry: make_entry(
                "dir-b",
                "DirB",
                EntryKind::Folder,
                Some("2026-11-28T00:00:00Z"),
            ),
            parent_id: Some(EntryId("dir-a".into())),
            created_at: Some("2026-11-28T00:00:00Z".into()),
            shared: false,
            uploaded: false,
            trashed: false,
        },
        ListedEntry {
            entry: f1,
            parent_id: Some(EntryId("dir-a".into())),
            created_at: Some("2026-11-28T00:00:00Z".into()),
            shared: false,
            uploaded: false,
            trashed: false,
        },
        ListedEntry {
            entry: f2,
            parent_id: Some(EntryId("dir-b".into())),
            created_at: Some("2026-11-28T00:00:00Z".into()),
            shared: false,
            uploaded: false,
            trashed: false,
        },
    ]);
    let h = Harness::new(source);
    let sid = h.login("acc-stats").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);

    let inner = Arc::new(StubDriveRemote::default());
    let observed = ObservedDriveRemote::new(inner.clone(), h.service.clone());
    let folder_detail = observed
        .get_entry(&"acc-stats".into(), &EntryId("dir-a".into()))
        .await
        .unwrap();
    assert_eq!(inner.get_calls.load(Relaxed), 0);
    assert_eq!(
        folder_detail.folder_stats,
        Some(FolderStats {
            folder_count: 1,
            file_count: 2,
            total_size_bytes: 1_000,
            partial: false,
        })
    );

    *inner.get_result.lock().unwrap() = Some(Ok(DriveEntryDetail {
        entry: make_entry("f1", "a.bin", EntryKind::File, Some("2026-11-28T00:00:00Z")),
        location_path: Vec::new(),
        created_at: Some("2026-11-28T00:00:00Z".into()),
        folder_stats: None,
        add_source: Some("Share".into()),
        source_link: Some("https://mypikpak.com/s/test".into()),
    }));
    let file_detail = observed
        .get_entry(&"acc-stats".into(), &EntryId("f1".into()))
        .await
        .unwrap();
    assert_eq!(inner.get_calls.load(Relaxed), 1);
    assert_eq!(file_detail.add_source.as_deref(), Some("Share"));
    assert_eq!(
        file_detail.source_link.as_deref(),
        Some("https://mypikpak.com/s/test")
    );
}

#[tokio::test]
async fn recent_local_cutoff_uses_epoch_now_minus_30_days() {
    const EPOCH_NOW_MS: i64 = 1_795_800_000_000;
    const DAY_MS: i64 = 86_400 * 1_000;
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().extend([
        ListedEntry {
            entry: make_entry(
                "recent-in",
                "inside.txt",
                EntryKind::File,
                Some(&mypikpak_domain::time::format_rfc3339_utc_ms(
                    EPOCH_NOW_MS - 29 * DAY_MS,
                )),
            ),
            parent_id: None,
            created_at: Some(mypikpak_domain::time::format_rfc3339_utc_ms(
                EPOCH_NOW_MS - 29 * DAY_MS,
            )),
            shared: false,
            uploaded: false,
            trashed: false,
        },
        ListedEntry {
            entry: make_entry(
                "recent-out",
                "outside.txt",
                EntryKind::File,
                Some(&mypikpak_domain::time::format_rfc3339_utc_ms(
                    EPOCH_NOW_MS - 31 * DAY_MS,
                )),
            ),
            parent_id: None,
            created_at: Some(mypikpak_domain::time::format_rfc3339_utc_ms(
                EPOCH_NOW_MS - 31 * DAY_MS,
            )),
            shared: false,
            uploaded: false,
            trashed: false,
        },
    ]);
    let h = Harness::new(source);
    h.clock.advance(EPOCH_NOW_MS - h.clock.now_ms.load(Relaxed));
    let sid = h.login("acc-recent-epoch").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);

    let remote = Arc::new(StubDriveRemote::default());
    let observed = ObservedDriveRemote::new(remote.clone(), h.service.clone());
    let page = observed
        .list_facet(&"acc-recent-epoch".into(), &recent_query())
        .await
        .unwrap();
    assert_eq!(remote.facet_calls.load(Relaxed), 0);
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].id.0, "recent-in");
}
