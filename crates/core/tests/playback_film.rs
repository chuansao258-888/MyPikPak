mod playback_common;

use mypikpak_core::playback::FILM_PAGE_CAP;
use mypikpak_domain::playback::{EntryId, MediaCategory, MediaEntryRef};
use playback_common::*;

#[tokio::test]
async fn film_queue_contains_only_same_category_siblings_in_order() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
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
    let deep = harness.open("viewer-b", "deep").await.expect("open deep");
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
    let opened = harness.open("viewer-a", "v3000").await.expect("open");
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
    assert_eq!(opened.film.items.len(), 1);
    assert_eq!(opened.film.items[0].entry_id, EntryId("v1".into()));
    assert_eq!(opened.film.total, 1);
    assert!(!opened.film.truncated);
}

#[tokio::test]
async fn film_duplicate_cursor_stops_with_single_item_fallback() {
    let harness = Harness::new().await;
    harness.with_film(FilmMode::DuplicateCursor);
    let opened = harness.open("viewer-a", "v1").await.expect("open");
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
    let opened = harness.open("viewer-a", "v1").await.expect("open");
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

const FILM_QUEUE_LIMIT_LOCAL: usize = mypikpak_core::playback::FILM_QUEUE_LIMIT;

#[tokio::test]
async fn film_page_cap_is_bounded() {
    let harness = Harness::new().await;
    harness.with_film(FilmMode::Endless);
    let opened = harness.open("viewer-a", "v1").await.expect("open");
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
