#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! FB-20 / GATE-C1: scrape staging files (`.*.mpk-*.tmp`) never surface in
//! drive listings, facets, search, or folder downloads; the raw listing used
//! by CloudWritePort recovery still sees them.

#[path = "transfer_common.rs"]
mod common;
mod drive_common;
mod search_common;

use std::sync::Arc;

use common::{Fixture as TransferFixture, file_item};
use drive_common::{DrivePage, Fixture as DriveFixture};
use mypikpak_core::search::ListedEntry;
use mypikpak_domain::{
    drive::{
        DriveFacet, DriveFacetQuery, DriveListQuery, EntryCategory, EntryKind, FilterCategory,
        SortDirection, SortField,
    },
    search::SearchIndexPhase,
};
use search_common::incremental::{Harness, ProgrammableSource, make_entry};

const STAGING: &str = ".movie.nfo.mpk-0123456789ab.tmp";
const STAGING_2: &str = ".fanart.jpg.mpk-0123456789ab.tmp";

fn listed(entry: mypikpak_domain::drive::DriveEntry) -> ListedEntry {
    ListedEntry {
        entry,
        parent_id: None,
        created_at: Some("2026-12-19T00:00:00Z".into()),
        shared: false,
        uploaded: false,
        trashed: false,
    }
}

#[tokio::test]
async fn scrape_temp_excluded_from_index_and_download() {
    // --- listing, facet, search ---
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().extend([
        listed(make_entry(
            "stage",
            STAGING,
            EntryKind::File,
            Some("2026-12-19T00:00:00Z"),
        )),
        listed(make_entry(
            "real",
            "movie.mp4",
            EntryKind::File,
            Some("2026-12-19T00:00:00Z"),
        )),
    ]);
    let h = Harness::new(source);
    let sid = h.login("fb20-account").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let account: String = "fb20-account".into();
    let page = h
        .service
        .local_folder_page_for_session(
            &sid,
            &DriveListQuery {
                sort_field: SortField::Name,
                sort_direction: SortDirection::Asc,
                folders_first: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        page.items
            .iter()
            .map(|e| e.name.as_str())
            .collect::<Vec<_>>(),
        vec!["movie.mp4"]
    );
    let facet = h
        .service
        .local_facet_page_for_session(
            &sid,
            &DriveFacetQuery {
                facet: DriveFacet::Recent,
                filter_category: FilterCategory::All,
                sort_field: SortField::ModifiedAt,
                sort_direction: SortDirection::Desc,
                cursor: None,
            },
        )
        .unwrap();
    assert_eq!(
        facet
            .items
            .iter()
            .map(|e| e.name.as_str())
            .collect::<Vec<_>>(),
        vec!["movie.mp4"]
    );
    let hits = h.service.query(&sid, "movie", None, None).await.unwrap();
    assert_eq!(hits.hits.len(), 1);
    assert!(!hits.hits[0].entry.name.contains(".mpk-"));
    let staging_hits = h.service.query(&sid, "mpk", None, None).await.unwrap();
    assert!(staging_hits.hits.is_empty());
    let _ = account;

    // --- enqueue: direct entry and folder walk ---
    let f = TransferFixture::new();
    f.remote
        .add_file("stage-direct", STAGING, EntryCategory::Other, 10);
    let fsid = f.login("synthetic-a").await;
    let direct = f
        .enqueue(&fsid, "req-direct", &["stage-direct"])
        .await
        .unwrap();
    assert!(direct.accepted_transfer_ids.is_empty());
    assert_eq!(f.store.task_count(), 0);

    f.remote
        .add_file("real-child", "movie.mp4", EntryCategory::Video, 10);
    f.remote.add_folder(
        "fold",
        "Movies",
        vec![
            file_item("stage-child", STAGING_2, EntryCategory::Image, 10),
            file_item("real-child", "movie.mp4", EntryCategory::Video, 10),
        ],
    );
    let folder = f.enqueue(&fsid, "req-folder", &["fold"]).await.unwrap();
    assert_eq!(folder.accepted_transfer_ids.len(), 1);
    assert_eq!(
        f.store
            .task(&folder.accepted_transfer_ids[0])
            .unwrap()
            .display_name,
        "movie.mp4"
    );

    // --- DriveService user listing vs raw internal listing ---
    let d = DriveFixture::new();
    let dsid = d.login("synthetic-a").await;
    let staging = drive_common::entry(STAGING, EntryKind::File);
    let real = drive_common::entry("movie.mp4", EntryKind::File);
    d.spy.queue_page(Ok(DrivePage {
        items: vec![staging.clone(), real.clone()],
        next_cursor: None,
    }));
    let listed = d
        .drive
        .list_directory(&dsid, DriveListQuery::default())
        .await
        .unwrap();
    assert_eq!(
        listed
            .items
            .iter()
            .map(|e| e.name.as_str())
            .collect::<Vec<_>>(),
        vec!["movie.mp4"]
    );
    d.spy.queue_page(Ok(DrivePage {
        items: vec![staging, real],
        next_cursor: None,
    }));
    let raw = d
        .drive
        .list_directory_raw(&dsid, DriveListQuery::default())
        .await
        .unwrap();
    assert_eq!(
        raw.items.len(),
        2,
        "CloudWritePort raw listing keeps staging entries"
    );
}

#[tokio::test]
async fn staging_purge_retries_after_transient_failure() {
    use std::sync::atomic::Ordering::SeqCst;
    use std::time::Duration;

    let source = Arc::new(ProgrammableSource::default());
    let h = Harness::new(source);
    h.store.fail_purge_until.store(usize::MAX, SeqCst);
    let sid = h.login("purge-retry-account").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while h.store.purge_calls.load(SeqCst) == 0 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "staging purge was never attempted"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(
        h.store.purge_successes.load(SeqCst),
        0,
        "failing purge must not mark the account done"
    );
    h.store.fail_purge_until.store(0, SeqCst);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let _ = h.service.status(&sid).unwrap();
        if h.store.purge_successes.load(SeqCst) > 0 {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "staging purge was not retried after a transient failure"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let calls_after_success = h.store.purge_calls.load(SeqCst);
    let _ = h.service.status(&sid).unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        h.store.purge_calls.load(SeqCst),
        calls_after_success,
        "a successful purge marks the account done"
    );
}
