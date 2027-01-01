#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! BRW-B03a / BRW-B09a: the folder and starred reconciles must crawl the whole
//! scope, then shape only the returned page by the caller's category filter.

mod search_common;

use mypikpak_core::drive::DriveRemote;
use mypikpak_core::search::{ObservedDriveRemote, SearchIndexStore};
use mypikpak_domain::drive::{
    DriveFacet, DriveFacetQuery, DrivePage, FilterCategory, SortDirection, SortField,
};
use mypikpak_domain::search::SearchIndexPhase;
use mypikpak_domain::session::AccountScope;
use search_common::audit_a_remote::{
    Recorded, doc, drive_query, folder, listed, remote, sorted_ids, video,
};
use search_common::incremental::{Harness, ProgrammableSource};
use std::sync::Arc;

/// Index layout: `dir` owns `doc-1`, `sub` (owning `deep-1`) and, when `ghost`
/// is set, `ghost` — a row absent from every remote listing.
async fn indexed_folder(account: &str, ghost: bool) -> Harness {
    let source = Arc::new(ProgrammableSource::default());
    {
        let mut entries = source.entries.lock().unwrap();
        entries.push(listed(folder("dir", "Videos"), None));
        entries.push(listed(doc("doc-1", "notes.txt"), Some("dir")));
        entries.push(listed(folder("sub", "Nested"), Some("dir")));
        entries.push(listed(doc("deep-1", "deep.txt"), Some("sub")));
        entries.push(listed(doc("plain-1", "plain.txt"), None));
        if ghost {
            entries.push(listed(doc("ghost", "ghost.txt"), Some("dir")));
        }
    }
    let h = Harness::new(source);
    let sid = h.login(account).await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    h
}

fn row_present(h: &Harness, account: &str, id: &str) -> bool {
    h.store.entry(account, id).unwrap().is_some()
}

#[tokio::test]
async fn cli_r9_a_live_listing_holds_no_row_of_the_index() {
    let account = "acc-cli-live";
    let h = indexed_folder(account, true).await;
    let inner = Arc::new(Recorded::default());
    inner.queue_reconcile(DrivePage {
        items: vec![doc("doc-1", "notes.txt"), folder("sub", "Nested")],
        next_cursor: None,
    });
    let page = remote(&inner, &h.service)
        .list_directory_reconcile(
            &account.to_owned(),
            &drive_query("dir", FilterCategory::All, None),
        )
        .await
        .unwrap();
    assert_eq!(
        sorted_ids(&page.items),
        ["doc-1", "sub"],
        "each once, no ghost"
    );
    assert!(page.next_cursor.is_none());
}

#[tokio::test]
async fn brw_b03a_filtered_reconcile_zero_matches_preserves_folder_and_descendants() {
    let account = "acc-b03a-zero";
    let h = indexed_folder(account, false).await;
    let inner = Arc::new(Recorded::default());
    // The remote folder holds only non-video children: a provider-side filter
    // empties the response, which must never read as "everything deleted".
    inner.queue_reconcile(DrivePage {
        items: vec![doc("doc-1", "notes.txt"), folder("sub", "Nested")],
        next_cursor: None,
    });
    let observed = remote(&inner, &h.service);
    let scope: AccountScope = account.to_owned();

    let first = observed
        .list_directory(&scope, &drive_query("dir", FilterCategory::Video, None))
        .await
        .unwrap();
    let cursor = first.next_cursor.expect("lr1 reconcile cursor");
    let second = observed
        .list_directory(
            &scope,
            &drive_query("dir", FilterCategory::Video, Some(cursor)),
        )
        .await
        .unwrap();

    assert_eq!(
        inner.reconcile_queries.lock().unwrap()[0].filter_category,
        FilterCategory::All,
        "BRW-B03a: the reconcile request must ask for the whole folder"
    );
    assert!(
        second.items.is_empty(),
        "the caller's filter still shapes the returned page"
    );
    for id in ["dir", "doc-1", "sub", "deep-1", "plain-1"] {
        assert!(
            row_present(&h, account, id),
            "BRW-B03a: {id} must survive a filtered reconcile"
        );
    }
}

#[tokio::test]
async fn brw_b03a_filtered_reconcile_partial_matches_preserves_non_matching_and_returns_filtered_page()
 {
    let account = "acc-b03a-partial";
    let h = indexed_folder(account, true).await;
    let inner = Arc::new(Recorded::default());
    inner.queue_reconcile(DrivePage {
        items: vec![
            doc("doc-1", "notes.txt"),
            folder("sub", "Nested"),
            video("fresh-video", "clip.mp4"),
        ],
        next_cursor: None,
    });
    let observed = remote(&inner, &h.service);
    let scope: AccountScope = account.to_owned();

    let first = observed
        .list_directory(&scope, &drive_query("dir", FilterCategory::Video, None))
        .await
        .unwrap();
    let second = observed
        .list_directory(
            &scope,
            &drive_query(
                "dir",
                FilterCategory::Video,
                Some(first.next_cursor.expect("lr1 cursor")),
            ),
        )
        .await
        .unwrap();

    assert_eq!(
        inner.reconcile_queries.lock().unwrap()[0].filter_category,
        FilterCategory::All
    );
    for id in ["dir", "doc-1", "sub", "deep-1", "fresh-video", "plain-1"] {
        assert!(
            row_present(&h, account, id),
            "BRW-B03a: {id} must survive a filtered reconcile"
        );
    }
    assert!(
        !row_present(&h, account, "ghost"),
        "a child missing from the complete listing is still removed"
    );
    assert_eq!(
        sorted_ids(&second.items),
        vec!["fresh-video".to_owned()],
        "BRW-B03a: the returned page is filtered after the reconcile"
    );
}

#[tokio::test]
async fn brw_b09a_filtered_starred_crawl_preserves_other_category_stars() {
    let account: AccountScope = "acc-b09a".to_owned();
    let source = Arc::new(ProgrammableSource::default());
    let mut star_video = video("star-video", "clip.mp4");
    star_video.starred = true;
    let mut star_doc = doc("star-doc", "notes.txt");
    star_doc.starred = true;
    source.entries.lock().unwrap().extend([
        listed(star_video.clone(), None),
        listed(star_doc.clone(), None),
        listed(doc("plain", "plain.txt"), None),
    ]);
    let h = Harness::new(source);
    let sid = h.login(&account).await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);

    let inner = Arc::new(Recorded::default());
    // A filtered request would answer with only the video star, and
    // `reconcile_starred` then clears every star the crawl never saw.
    inner.queue_facet(DrivePage {
        items: vec![star_video, star_doc],
        next_cursor: None,
    });
    let observed = ObservedDriveRemote::new(inner.clone(), h.service.clone());
    let query = DriveFacetQuery {
        facet: DriveFacet::Starred,
        filter_category: FilterCategory::Video,
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        cursor: None,
    };

    let page = observed.list_facet(&account, &query).await.unwrap();
    assert_eq!(
        sorted_ids(&page.items),
        vec!["star-video".to_owned()],
        "the foreground page still shows only the requested category"
    );

    for _ in 0..40 {
        tokio::task::yield_now().await;
    }
    assert_eq!(
        inner.facet_queries.lock().unwrap()[0].filter_category,
        FilterCategory::All,
        "BRW-B09a: the starred crawl asks for every star"
    );
    assert!(
        h.store
            .entry(&account, "star-doc")
            .unwrap()
            .is_some_and(|row| row.starred),
        "BRW-B09a: another category's star survives the filtered crawl"
    );
    assert!(
        h.store
            .entry(&account, "star-video")
            .unwrap()
            .is_some_and(|row| row.starred)
    );
}

#[tokio::test]
async fn reconcile_starred_batches_entry_lookups() {
    let account: AccountScope = "acc-ba14-starred-batch".to_owned();
    let h = Harness::new(Arc::new(ProgrammableSource::default()));
    let sid = h.login(&account).await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);

    let inner = Arc::new(Recorded::default());
    inner.queue_facet(DrivePage {
        items: vec![
            video("batch-1", "one.mp4"),
            video("batch-2", "two.mp4"),
            video("batch-3", "three.mp4"),
        ],
        next_cursor: None,
    });
    let observed = ObservedDriveRemote::new(inner.clone(), h.service.clone());
    let query = DriveFacetQuery {
        facet: DriveFacet::Starred,
        filter_category: FilterCategory::All,
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        cursor: None,
    };

    let batch_calls_before = h
        .store
        .entries_by_ids_calls
        .load(std::sync::atomic::Ordering::Relaxed);

    observed.list_facet(&account, &query).await.unwrap();
    // The reconcile runs on its own thread; on a busy computer it starts late.
    for _ in 0..400 {
        if h.store
            .entries_by_ids_calls
            .load(std::sync::atomic::Ordering::Relaxed)
            > batch_calls_before
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }

    assert_eq!(
        h.store
            .entries_by_ids_calls
            .load(std::sync::atomic::Ordering::Relaxed)
            - batch_calls_before,
        1,
        "BA-14/BA-09: the starred reconcile must read its rows in one batch"
    );
    assert_eq!(
        h.store.entries_by_ids_batch_sizes.lock().unwrap().last(),
        Some(&3),
        "the single batch carries every crawled star"
    );
}
