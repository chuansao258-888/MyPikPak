mod playback_common;

use mypikpak_core::playback::FILM_PAGE_CAP;
use mypikpak_domain::playback::{EntryId, MediaCategory, MediaEntryRef};
use playback_common::*;

#[tokio::test]
async fn film_queue_contains_only_same_category_siblings_in_order() {
    let harness = Harness::new().await;
    let _opened = harness.open("viewer-a", "v1").await.expect("open");
    harness.service.wait_for_siblings("viewer-a").await;
    let opened = harness
        .service
        .bootstrap("viewer-a")
        .expect("bootstrap")
        .opened;
    let ids: Vec<String> = opened
        .film
        .items
        .iter()
        .map(|item| item.entry_id.0.clone())
        .collect();
    assert_eq!(
        ids,
        ["v1", "v2", "v3"],
        "videos of the same parent, source order"
    );
    assert!(
        opened
            .film
            .items
            .iter()
            .all(|item| item.category == MediaCategory::Video)
    );
    // An entry in another directory lists only its own parent's siblings (M8-R18).
    let _deep = harness.open("viewer-b", "deep").await.expect("open deep");
    harness.service.wait_for_siblings("viewer-b").await;
    let deep = harness
        .service
        .bootstrap("viewer-b")
        .expect("bootstrap deep")
        .opened;
    assert_eq!(deep.film.items.len(), 1);
    assert_eq!(deep.film.items[0].entry_id.0, "deep");
    // The parent and category of the opened entry come from one entry read.
    assert_eq!(
        harness
            .ports
            .entry_calls
            .load(std::sync::atomic::Ordering::Relaxed),
        2
    );
}

#[tokio::test]
async fn film_queue_limit_is_centred_on_the_current_item_and_marked_truncated() {
    let harness = Harness::new().await;
    let many: Vec<MediaEntryRef> = (0..6_000u32)
        .map(|i| entry(&format!("v{i:04}"), MediaCategory::Video, Some("root")))
        .collect();
    *harness.ports.entries.lock().unwrap() = many;
    let _opened = harness.open("viewer-a", "v3000").await.expect("open");
    harness.service.wait_for_siblings("viewer-a").await;
    let opened = harness
        .service
        .bootstrap("viewer-a")
        .expect("bootstrap")
        .opened;
    assert!(opened.film.truncated);
    assert_eq!(opened.film.items.len(), FILM_QUEUE_LIMIT_LOCAL);
    assert_eq!(opened.film.total, 6_000);
    // M8-R12: 5000-wide window centred on index 3000 starts at 500.
    assert_eq!(opened.film.index, 2_500);
    assert_eq!(opened.film.items[0].entry_id.0, "v0500");
    assert_eq!(opened.film.items[2_500].entry_id.0, "v3000");
}

#[tokio::test]
async fn film_listing_failure_yields_the_single_current_item() {
    let harness = Harness::new().await;
    harness.with_film(FilmMode::Fail);
    let opened = harness
        .open("viewer-a", "v1")
        .await
        .expect("listing failure must not block open");
    harness.service.wait_for_siblings("viewer-a").await;
    assert_eq!(opened.film.items.len(), 1);
    assert_eq!(opened.film.items[0].entry_id, EntryId("v1".into()));
    assert_eq!(opened.film.total, 1);
    assert!(!opened.film.truncated);
}

#[tokio::test]
async fn film_duplicate_cursor_stops_with_single_item_fallback() {
    let harness = Harness::new().await;
    harness.with_film(FilmMode::DuplicateCursor);
    let _opened = harness.open("viewer-a", "v1").await.expect("open");
    harness.service.wait_for_siblings("viewer-a").await;
    let opened = harness
        .service
        .bootstrap("viewer-a")
        .expect("bootstrap")
        .opened;
    assert_eq!(
        opened.film.items.len(),
        1,
        "a broken cursor chain stops and falls back to the single current item"
    );
    assert_eq!(opened.film.items[0].entry_id, EntryId("v1".into()));
    // The loop terminated: bounded by the seen-cursor set, not unbounded paging.
    assert_eq!(
        harness
            .ports
            .sibling_calls
            .load(std::sync::atomic::Ordering::Relaxed),
        2
    );
}

#[tokio::test]
async fn film_two_pages_are_combined_in_order() {
    let harness = Harness::new().await;
    harness.with_film(FilmMode::Paged);
    let _opened = harness.open("viewer-a", "v1").await.expect("open");
    harness.service.wait_for_siblings("viewer-a").await;
    let opened = harness
        .service
        .bootstrap("viewer-a")
        .expect("bootstrap")
        .opened;
    let ids: Vec<String> = opened
        .film
        .items
        .iter()
        .map(|item| item.entry_id.0.clone())
        .collect();
    assert_eq!(ids, ["v1", "v2", "v3"]);
    assert_eq!(
        harness
            .ports
            .sibling_calls
            .load(std::sync::atomic::Ordering::Relaxed),
        2
    );
}

#[tokio::test]
async fn open_does_not_await_blocked_siblings() {
    use mypikpak_core::playback::{PinFuture, SiblingSource, SiblingsPage};
    use std::sync::Arc;
    use tokio::sync::watch;

    struct GatedSiblings {
        release: watch::Receiver<bool>,
        items: Vec<MediaEntryRef>,
    }
    impl SiblingSource for GatedSiblings {
        fn siblings_page<'a>(
            &'a self,
            _account: &'a str,
            _parent: Option<&'a EntryId>,
            _category: MediaCategory,
            _cursor: Option<&'a str>,
        ) -> PinFuture<'a, Result<SiblingsPage, mypikpak_domain::error::DomainError>> {
            let mut rx = self.release.clone();
            let items = self.items.clone();
            Box::pin(async move {
                let _ = rx.wait_for(|ready| *ready).await;
                Ok(SiblingsPage {
                    items,
                    next_cursor: None,
                })
            })
        }
    }

    let mut harness = Harness::new().await;
    let (tx, rx) = watch::channel(false);
    let siblings = Arc::new(GatedSiblings {
        release: rx,
        items: vec![
            entry("v1", MediaCategory::Video, Some("root")),
            entry("v2", MediaCategory::Video, Some("root")),
        ],
    });
    harness.service = Arc::new(
        Arc::try_unwrap(harness.service)
            .unwrap_or_else(|_| panic!("unique service"))
            .with_sibling_source(siblings),
    );

    // Open must resolve immediately even while siblings_page is blocked.
    let opened = with_timeout(
        "open with blocked siblings",
        harness
            .service
            .open(&harness.session_id, "viewer-a", EntryId("v1".into())),
    )
    .await
    .expect("open resolves without waiting for siblings");
    assert_eq!(opened.film.items.len(), 1);
    assert_eq!(opened.film.items[0].entry_id, EntryId("v1".into()));

    // Unblock siblings and verify background update arrives.
    let _ = tx.send(true);
    with_timeout(
        "siblings finish",
        harness.service.wait_for_siblings("viewer-a"),
    )
    .await;
    let updated = harness
        .service
        .bootstrap("viewer-a")
        .expect("bootstrap")
        .opened;
    assert_eq!(updated.film.items.len(), 2);
}

const FILM_QUEUE_LIMIT_LOCAL: usize = mypikpak_core::playback::FILM_QUEUE_LIMIT;

#[tokio::test]
async fn film_page_cap_is_bounded() {
    let harness = Harness::new().await;
    harness.with_film(FilmMode::Endless);
    let _opened = harness
        .service
        .open(&harness.session_id, "viewer-a", EntryId("v1".into()))
        .await
        .expect("open");
    harness.service.wait_for_siblings("viewer-a").await;
    let opened = harness
        .service
        .bootstrap("viewer-a")
        .expect("bootstrap")
        .opened;
    assert_eq!(
        harness
            .ports
            .sibling_calls
            .load(std::sync::atomic::Ordering::Relaxed),
        FILM_PAGE_CAP,
        "collection stops at the named page cap"
    );
    assert!(
        opened.film.truncated,
        "capped collection is marked truncated"
    );
    assert_eq!(opened.film.index, 0);
    assert_eq!(opened.film.items[0].entry_id, EntryId("v1".into()));
    assert_eq!(opened.film.total, (FILM_PAGE_CAP * 3) as u32);
}
