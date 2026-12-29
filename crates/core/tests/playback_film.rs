#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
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

#[tokio::test]
async fn film_sorts_out_of_order_pages_by_folder_saved_sort_and_tracks_current_index() {
    use mypikpak_core::drive::{FolderDisplayStore, InMemoryFolderDisplayStore};
    use mypikpak_domain::drive::{FolderDisplayModeUpdate, SortDirection, SortField};
    use std::sync::Arc;

    struct PagedSiblings {
        pages: Vec<Vec<MediaEntryRef>>,
    }
    impl mypikpak_core::playback::SiblingSource for PagedSiblings {
        fn siblings_page<'a>(
            &'a self,
            _account: &'a str,
            _parent: Option<&'a EntryId>,
            _category: MediaCategory,
            cursor: Option<&'a str>,
        ) -> mypikpak_core::playback::ports::PinFuture<
            'a,
            Result<
                mypikpak_core::playback::ports::SiblingsPage,
                mypikpak_domain::error::DomainError,
            >,
        > {
            let idx = cursor.and_then(|c| c.parse::<usize>().ok()).unwrap_or(0);
            let items = self.pages.get(idx).cloned().unwrap_or_default();
            let next_cursor = (idx + 1 < self.pages.len()).then(|| (idx + 1).to_string());
            Box::pin(async move {
                Ok(mypikpak_core::playback::ports::SiblingsPage { items, next_cursor })
            })
        }
    }

    fn img(id: &str, name: &str, modified_at: &str) -> MediaEntryRef {
        MediaEntryRef {
            width: None,
            height: None,
            entry_id: EntryId(id.into()),
            entry_name: name.into(),
            category: MediaCategory::Image,
            parent_id: Some(EntryId("folder-a".into())),
            size_bytes: Some(100),
            modified_at: Some(modified_at.into()),
        }
    }

    let items_all = vec![
        img("i-10", "img10.jpg", "2026-01-01T00:00:00Z"),
        img("i-2", "img2.jpg", "2026-01-03T00:00:00Z"),
        img("i-1", "img1.jpg", "2026-01-02T00:00:00Z"),
    ];

    // Case 1: Name Asc (natural sort: img1, img2, img10); opened item is img2 -> index 1.
    {
        let mut harness = Harness::new().await;
        *harness.ports.entries.lock().unwrap() = items_all.clone();
        let display_store = Arc::new(InMemoryFolderDisplayStore::default());
        display_store
            .set(
                &harness.identity.account.lock().unwrap(),
                &FolderDisplayModeUpdate {
                    folder_key: "folder:folder-a".into(),
                    sort_field: Some(SortField::Name),
                    sort_direction: Some(SortDirection::Asc),
                    pin_folders_top: Some(true),
                    ..Default::default()
                },
            )
            .unwrap();
        let siblings = Arc::new(PagedSiblings {
            pages: vec![
                vec![items_all[0].clone()],
                vec![items_all[1].clone(), items_all[2].clone()],
            ],
        });
        harness.service = Arc::new(
            Arc::try_unwrap(harness.service)
                .unwrap_or_else(|_| panic!("unique service"))
                .with_sibling_source(siblings)
                .with_display_store(display_store),
        );
        let _ = harness.open("viewer-a", "i-2").await.unwrap();
        harness.service.wait_for_siblings("viewer-a").await;
        let film = harness.service.bootstrap("viewer-a").unwrap().opened.film;
        let names: Vec<_> = film.items.iter().map(|i| i.entry_name.as_str()).collect();
        assert_eq!(names, vec!["img1.jpg", "img2.jpg", "img10.jpg"]);
        assert_eq!(film.index, 1);
        assert_eq!(film.items[film.index as usize].entry_id.0, "i-2");
    }

    // Case 2: ModifiedAt Desc (default): img2 (Jan 3), img1 (Jan 2), img10 (Jan 1); opened item img1 -> index 1.
    {
        let mut harness = Harness::new().await;
        *harness.ports.entries.lock().unwrap() = items_all.clone();
        let siblings = Arc::new(PagedSiblings {
            pages: vec![
                vec![items_all[0].clone(), items_all[2].clone()],
                vec![items_all[1].clone()],
            ],
        });
        harness.service = Arc::new(
            Arc::try_unwrap(harness.service)
                .unwrap_or_else(|_| panic!("unique service"))
                .with_sibling_source(siblings),
        );
        let _ = harness.open("viewer-a", "i-1").await.unwrap();
        harness.service.wait_for_siblings("viewer-a").await;
        let film = harness.service.bootstrap("viewer-a").unwrap().opened.film;
        let names: Vec<_> = film.items.iter().map(|i| i.entry_name.as_str()).collect();
        assert_eq!(names, vec!["img2.jpg", "img1.jpg", "img10.jpg"]);
        assert_eq!(film.index, 1);
        assert_eq!(film.items[film.index as usize].entry_id.0, "i-1");
    }
}

#[tokio::test]
async fn film_local_index_is_sorted_and_instant_then_reconciled() {
    use mypikpak_core::{
        drive::{FolderDisplayStore, InMemoryFolderDisplayStore},
        playback::{
            PinFuture, SiblingSource, SiblingsPage,
            ports::{LocalFilmSource, LocalFolderFilm},
        },
    };
    use mypikpak_domain::{
        drive::{FolderDisplayModeUpdate, SortDirection, SortField},
        error::DomainError,
    };
    use std::sync::Arc;
    use tokio::sync::watch;

    struct TestLocalFilmSource(Vec<MediaEntryRef>);
    impl LocalFilmSource for TestLocalFilmSource {
        fn folder_film(
            &self,
            _account: &str,
            _parent_id: Option<&EntryId>,
            _category: MediaCategory,
        ) -> Option<LocalFolderFilm> {
            Some(LocalFolderFilm {
                complete: true,
                items: self.0.clone(),
            })
        }
    }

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
        ) -> PinFuture<'a, Result<SiblingsPage, DomainError>> {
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
    let local_a = MediaEntryRef {
        width: None,
        height: None,
        entry_id: EntryId("i-a".into()),
        entry_name: "a.jpg".into(),
        category: MediaCategory::Image,
        parent_id: Some(EntryId("folder-a".into())),
        size_bytes: Some(10),
        modified_at: Some("1970-01-01T00:00:02Z".into()),
    };
    let local_b = MediaEntryRef {
        width: None,
        height: None,
        entry_id: EntryId("i-b".into()),
        entry_name: "b.jpg".into(),
        category: MediaCategory::Image,
        parent_id: Some(EntryId("folder-a".into())),
        size_bytes: Some(10),
        modified_at: Some("1970-01-01T00:00:01Z".into()),
    };
    let store = Arc::new(TestLocalFilmSource(vec![local_b.clone(), local_a.clone()]));

    let display_store = Arc::new(InMemoryFolderDisplayStore::default());
    display_store
        .set(
            &harness.identity.account.lock().unwrap(),
            &FolderDisplayModeUpdate {
                folder_key: "folder:folder-a".into(),
                sort_field: Some(SortField::Name),
                sort_direction: Some(SortDirection::Asc),
                pin_folders_top: Some(true),
                ..Default::default()
            },
        )
        .unwrap();

    let (tx, rx) = watch::channel(false);
    let remote_c = MediaEntryRef {
        width: None,
        height: None,
        entry_id: EntryId("i-c".into()),
        entry_name: "c.jpg".into(),
        category: MediaCategory::Image,
        parent_id: Some(EntryId("folder-a".into())),
        size_bytes: Some(10),
        modified_at: Some("1970-01-01T00:00:03Z".into()),
    };
    let mut remote_b = local_b.clone();
    remote_b.width = Some(1920);
    remote_b.height = Some(1080);
    *harness.ports.entries.lock().unwrap() =
        vec![remote_c.clone(), remote_b.clone(), local_a.clone()];
    let siblings = Arc::new(GatedSiblings {
        release: rx,
        items: vec![remote_c, remote_b, local_a],
    });
    harness.service = Arc::new(
        Arc::try_unwrap(harness.service)
            .unwrap_or_else(|_| panic!("unique service"))
            .with_sibling_source(siblings)
            .with_display_store(display_store)
            .with_local_film_source(store),
    );

    // Even while remote siblings_page is blocked, open returns sorted local film immediately.
    let opened = with_timeout(
        "open with local index",
        harness
            .service
            .open(&harness.session_id, "viewer-a", EntryId("i-b".into())),
    )
    .await
    .unwrap();
    let local_names: Vec<_> = opened
        .film
        .items
        .iter()
        .map(|i| i.entry_name.as_str())
        .collect();
    assert_eq!(local_names, vec!["a.jpg", "b.jpg"]);
    assert_eq!(opened.film.index, 1);
    assert_eq!(
        (opened.film.items[1].width, opened.film.items[1].height),
        (Some(1920), Some(1080))
    );

    let _ = tx.send(true);
    with_timeout(
        "siblings finish",
        harness.service.wait_for_siblings("viewer-a"),
    )
    .await;
    let reconciled = harness.service.bootstrap("viewer-a").unwrap().opened.film;
    let remote_names: Vec<_> = reconciled
        .items
        .iter()
        .map(|i| i.entry_name.as_str())
        .collect();
    assert_eq!(remote_names, vec!["a.jpg", "b.jpg", "c.jpg"]);
    assert_eq!(reconciled.index, 1);
}

fn lc100_entry(id: &str, name: &str, category: MediaCategory) -> MediaEntryRef {
    MediaEntryRef {
        width: None,
        height: None,
        entry_id: EntryId(id.into()),
        entry_name: name.into(),
        category,
        parent_id: Some(EntryId("work".into())),
        size_bytes: Some(100),
        modified_at: Some("2026-01-01T00:00:00Z".into()),
    }
}

#[tokio::test]
async fn lc100_player_follows_the_parts_of_a_work() {
    use mypikpak_core::playback::{PinFuture, SiblingSource, SiblingsPage};
    use mypikpak_domain::{error::DomainError, playback::PlaybackAction};
    use std::sync::{Arc, Mutex};
    use tokio::sync::oneshot;

    struct GatedPages {
        pages: Vec<Vec<MediaEntryRef>>,
        release_second: Mutex<Option<oneshot::Receiver<()>>>,
    }

    impl SiblingSource for GatedPages {
        fn siblings_page<'a>(
            &'a self,
            _account: &'a str,
            _parent: Option<&'a EntryId>,
            _category: MediaCategory,
            cursor: Option<&'a str>,
        ) -> PinFuture<'a, Result<SiblingsPage, DomainError>> {
            let index = cursor
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(0);
            let items = self.pages[index].clone();
            let next_cursor = (index + 1 < self.pages.len()).then(|| (index + 1).to_string());
            let release = (index == 1)
                .then(|| self.release_second.lock().unwrap().take())
                .flatten();
            Box::pin(async move {
                if let Some(release) = release {
                    let _ = release.await;
                }
                Ok(SiblingsPage { items, next_cursor })
            })
        }
    }

    let part1 = lc100_entry("v1", "[x]abc-476.mp4", MediaCategory::Video);
    let part2 = lc100_entry("v2", "[x]abc-476-2.mp4", MediaCategory::Video);
    let part3 = lc100_entry("v3", "[x]abc-476-3.mp4", MediaCategory::Video);
    let part4 = lc100_entry("v4", "[x]abc-476-4.mp4", MediaCategory::Video);
    let mut harness = Harness::new().await;
    *harness.ports.entries.lock().unwrap() =
        vec![part1.clone(), part2.clone(), part3.clone(), part4.clone()];
    let (release_tx, release_rx) = oneshot::channel();
    let pages = Arc::new(GatedPages {
        pages: vec![vec![part2, part1.clone()], vec![part4, part3]],
        release_second: Mutex::new(Some(release_rx)),
    });
    harness.service = Arc::new(
        Arc::try_unwrap(harness.service)
            .unwrap_or_else(|_| panic!("unique service"))
            .with_sibling_source(pages),
    );

    let opened = with_timeout(
        "open with parts order",
        harness.service.open_for_kind_with_order(
            &harness.session_id,
            EntryId("v1".into()),
            true,
            |_| "viewer-a".into(),
        ),
    )
    .await
    .expect("open");
    assert_eq!(
        opened
            .film
            .items
            .iter()
            .map(|item| item.entry_id.0.as_str())
            .collect::<Vec<_>>(),
        ["v1"]
    );

    let first_page = with_timeout("first streamed page", async {
        loop {
            let film = harness
                .service
                .bootstrap("viewer-a")
                .expect("bootstrap")
                .opened
                .film;
            if film.items.len() == 2 {
                break film;
            }
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
    })
    .await;
    assert_eq!(
        first_page
            .items
            .iter()
            .map(|item| item.entry_id.0.as_str())
            .collect::<Vec<_>>(),
        ["v1", "v2"]
    );

    let switched = harness
        .control(&opened.key, PlaybackAction::StepNext)
        .await
        .expect("switch to the next part");
    assert_eq!(
        switched.film.items[switched.film.index as usize].entry_id.0,
        "v2"
    );

    let _ = release_tx.send(());
    with_timeout(
        "siblings finish",
        harness.service.wait_for_siblings("viewer-a"),
    )
    .await;
    let settled = harness
        .service
        .bootstrap("viewer-a")
        .expect("bootstrap")
        .opened;
    assert_eq!(
        settled
            .film
            .items
            .iter()
            .map(|item| item.entry_id.0.as_str())
            .collect::<Vec<_>>(),
        ["v1", "v2", "v3", "v4"]
    );
    assert_eq!(
        settled.film.items[settled.film.index as usize].entry_id.0,
        "v2"
    );

    let next = harness
        .control(&switched.key, PlaybackAction::StepNext)
        .await
        .expect("switch again");
    assert_eq!(next.film.items[next.film.index as usize].entry_id.0, "v3");
}

#[tokio::test]
async fn lc100_player_follows_the_folder_without_the_wish() {
    let videos = vec![
        lc100_entry("v1", "[x]abc-476.mp4", MediaCategory::Video),
        lc100_entry("v2", "[x]abc-476-2.mp4", MediaCategory::Video),
        lc100_entry("v3", "[x]abc-476-3.mp4", MediaCategory::Video),
        lc100_entry("v4", "[x]abc-476-4.mp4", MediaCategory::Video),
    ];
    let harness = Harness::new().await;
    *harness.ports.entries.lock().unwrap() = videos;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    assert_eq!(
        opened
            .film
            .items
            .iter()
            .map(|item| item.entry_id.0.as_str())
            .collect::<Vec<_>>(),
        ["v2", "v3", "v4", "v1"]
    );

    let images = vec![
        lc100_entry("i1", "[x]abc-476.jpg", MediaCategory::Image),
        lc100_entry("i2", "[x]abc-476-2.jpg", MediaCategory::Image),
    ];
    let harness = Harness::new().await;
    *harness.ports.entries.lock().unwrap() = images;
    harness
        .service
        .open_for_kind_with_order(&harness.session_id, EntryId("i1".into()), true, |_| {
            "viewer-img".into()
        })
        .await
        .expect("open image");
    harness.service.wait_for_siblings("viewer-img").await;
    let opened = harness
        .service
        .bootstrap("viewer-img")
        .expect("bootstrap")
        .opened;
    assert_eq!(
        opened
            .film
            .items
            .iter()
            .map(|item| item.entry_id.0.as_str())
            .collect::<Vec<_>>(),
        ["i2", "i1"]
    );
}
