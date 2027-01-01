#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod search_common;

use mypikpak_domain::{
    drive::EntryKind,
    error::DomainError::{InvalidInput, NetworkFailed, SearchCursorExpired},
    search::{SearchFilter, SearchIndexPhase, TextRange},
};

use search_common::{Fixture, entry};

#[tokio::test]
async fn literal_metacharacters_case_folding_and_cursor_fencing() {
    let fixture = Fixture::new();
    let session = fixture.login("synthetic-a").await;
    fixture.source.add(
        "synthetic-a",
        "__root__",
        entry(
            "p",
            "100%完成",
            EntryKind::File,
            Some("2026-11-22T00:00:00Z"),
        ),
        false,
        false,
    );
    fixture.source.add(
        "synthetic-a",
        "__root__",
        entry(
            "u",
            "a_b测试",
            EntryKind::File,
            Some("2026-11-21T00:00:00Z"),
        ),
        false,
        false,
    );
    fixture.source.add(
        "synthetic-a",
        "__root__",
        entry(
            "d",
            "c\\d归档",
            EntryKind::File,
            Some("2026-11-20T00:00:00Z"),
        ),
        false,
        false,
    );
    fixture.source.add(
        "synthetic-a",
        "__root__",
        entry(
            "x",
            "100x照片",
            EntryKind::File,
            Some("2026-11-19T00:00:00Z"),
        ),
        false,
        false,
    );
    fixture.source.add(
        "synthetic-a",
        "__root__",
        entry(
            "l",
            "COASTAL-routes",
            EntryKind::File,
            Some("2026-11-18T00:00:00Z"),
        ),
        false,
        false,
    );
    assert_eq!(
        fixture.settled_build(&session).await,
        SearchIndexPhase::Active
    );

    let percent = fixture
        .service
        .query(&session, "100%", None, None)
        .await
        .unwrap();
    assert_eq!(
        percent
            .hits
            .iter()
            .map(|hit| hit.entry.id.as_str())
            .collect::<Vec<_>>(),
        ["p"]
    );
    let underscore = fixture
        .service
        .query(&session, "a_b", None, None)
        .await
        .unwrap();
    assert_eq!(underscore.hits.len(), 1);
    let backslash = fixture
        .service
        .query(&session, "c\\d", None, None)
        .await
        .unwrap();
    assert_eq!(backslash.hits.len(), 1);
    let folded = fixture
        .service
        .query(&session, "coastal", None, None)
        .await
        .unwrap();
    assert_eq!(folded.hits[0].entry.name, "COASTAL-routes");
    assert_eq!(
        folded.hits[0].matched_ranges,
        vec![TextRange { start: 0, end: 7 }]
    );
    assert_eq!(
        fixture.service.query(&session, "   ", None, None).await,
        Err(InvalidInput)
    );

    let status = fixture.service.clone().status(&session).unwrap();
    let generation = status.generation.unwrap();
    let stale_generation = format!("sc1:{}:{}:0:p", generation + 5, "deadbeefdeadbeef");
    assert_eq!(
        fixture
            .service
            .query(&session, "100", None, Some(&stale_generation))
            .await,
        Err(SearchCursorExpired)
    );
    let stale_digest = format!("sc1:{}:{}:0:p", generation, "deadbeefdeadbeef");
    assert_eq!(
        fixture
            .service
            .query(&session, "100", None, Some(&stale_digest))
            .await,
        Err(SearchCursorExpired)
    );
    assert_eq!(
        fixture
            .service
            .query(&session, "100", None, Some("junk"))
            .await,
        Err(InvalidInput)
    );
}

#[tokio::test]
async fn pages_walk_keyset_cursors_and_new_generations_expire_old_pages() {
    let fixture = Fixture::new();
    let session = fixture.login("synthetic-a").await;
    for index in 0..120u32 {
        fixture.source.add(
            "synthetic-a",
            "__root__",
            entry(
                &format!("bulk-{index:03}"),
                &format!("批量{index:03}"),
                EntryKind::File,
                Some(&format!("2026-06-{:02}T00:00:00Z", index % 28 + 1)),
            ),
            false,
            false,
        );
    }
    assert_eq!(
        fixture.settled_build(&session).await,
        SearchIndexPhase::Active
    );
    let page_one = fixture
        .service
        .query(&session, "批量", None, None)
        .await
        .unwrap();
    assert_eq!(
        page_one.hits.len(),
        mypikpak_core::search::SEARCH_PAGE_SIZE as usize
    );
    let cursor = page_one.next_cursor.clone().expect("more pages remain");
    let page_two = fixture
        .service
        .query(&session, "批量", None, Some(&cursor))
        .await
        .unwrap();
    assert_eq!(
        page_two.hits.len(),
        mypikpak_core::search::SEARCH_PAGE_SIZE as usize
    );
    assert_ne!(page_two.hits[0].entry.id, page_one.hits[0].entry.id);
    let ids: std::collections::HashSet<_> = page_one
        .hits
        .iter()
        .map(|hit| hit.entry.id.clone())
        .collect();
    assert!(
        page_two.hits.iter().all(|hit| !ids.contains(&hit.entry.id)),
        "pages never overlap"
    );
    let tail_cursor = page_two.next_cursor.clone().unwrap();
    let page_three = fixture
        .service
        .query(&session, "批量", None, Some(&tail_cursor))
        .await
        .unwrap();
    assert_eq!(page_three.hits.len(), 20);
    assert!(page_three.next_cursor.is_none());
    // Same text but a different query digest (filter change) invalidates the cursor.
    assert_eq!(
        fixture
            .service
            .query(&session, "批量", Some(SearchFilter::Starred), Some(&cursor))
            .await,
        Err(SearchCursorExpired)
    );
}

#[tokio::test]
async fn cross_account_isolation_and_server_routing_without_silent_fallback() {
    let fixture = Fixture::new();
    let session_a = fixture.login("synthetic-a").await;
    fixture.source.add(
        "synthetic-a",
        "__root__",
        entry(
            "a",
            "账号A专属",
            EntryKind::File,
            Some("2026-11-22T00:00:00Z"),
        ),
        false,
        false,
    );
    fixture.settled_build(&session_a).await;
    fixture
        .service
        .query(&session_a, "账号A", None, None)
        .await
        .unwrap();
    // The history is written on another thread: wait for it, at most 5 s.
    for _ in 0..1000 {
        if !fixture.service.history_list(&session_a).unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert!(!fixture.service.history_list(&session_a).unwrap().is_empty());

    fixture.logout(&session_a).await;
    let session_b = fixture.login("synthetic-b").await;
    // B has no generations yet: the first status auto-builds B's own (empty)
    // index; A's rows and history never surface under B (M7-AC-01).
    let phase = fixture.settled_build(&session_b).await;
    assert_eq!(phase, SearchIndexPhase::Active);
    let page = fixture
        .service
        .query(&session_b, "账号A", None, None)
        .await
        .unwrap();
    assert!(page.hits.is_empty());
    assert!(fixture.service.history_list(&session_b).unwrap().is_empty());
    assert_eq!(fixture.store.rows.lock().unwrap()["synthetic-a"].len(), 1);

    // Server routing: enabled search.query sends the request out and reports
    // the failure explicitly (no silent fallback to the local index).
    let routed = Fixture::wired(true);
    let session = routed.login("synthetic-a").await;
    routed.source.add(
        "synthetic-a",
        "__root__",
        entry("a2", "账号A", EntryKind::File, Some("2026-11-22T00:00:00Z")),
        false,
        false,
    );
    routed.settled_build(&session).await;
    let failure = routed.service.query(&session, "账号A", None, None).await;
    assert_eq!(failure, Err(NetworkFailed));
}

#[tokio::test]
async fn gap_src_1_spec_resolution_folder_rows_unchanged_and_stale_cursor() {
    use mypikpak_core::drive::{FolderDisplayStore, InMemoryFolderDisplayStore};
    use mypikpak_domain::drive::{FolderDisplayModeUpdate, SortDirection, SortField};
    use std::sync::Arc;

    let display_store = Arc::new(InMemoryFolderDisplayStore::default());
    let fixture = Fixture::with_display_store(display_store.clone());

    let session = fixture.login("synthetic-a").await;
    for i in 0..55 {
        fixture.source.add(
            "synthetic-a",
            "__root__",
            entry(
                &format!("id-{i:02}"),
                &format!("排序项_{i:02}"),
                EntryKind::File,
                Some(&format!("2026-11-{:02}T00:00:00Z", (i % 28) + 1)),
            ),
            false,
            false,
        );
    }
    fixture.settled_build(&session).await;

    // Seed a folder row that must remain untouched by searches.
    display_store
        .set(
            "synthetic-a",
            &FolderDisplayModeUpdate {
                folder_key: "folder:f1".into(),
                sort_field: Some(SortField::SizeBytes),
                sort_direction: Some(SortDirection::Asc),
                pin_folders_top: Some(false),
                view_type: None,
                order_setting_global: None,
                view_setting_global: None,
                updated_at_ms: 1,
            },
        )
        .unwrap();

    // Set `search` row to Name Asc.
    display_store
        .set(
            "synthetic-a",
            &FolderDisplayModeUpdate {
                folder_key: "search".into(),
                sort_field: Some(SortField::Name),
                sort_direction: Some(SortDirection::Asc),
                pin_folders_top: Some(true),
                view_type: None,
                order_setting_global: None,
                view_setting_global: None,
                updated_at_ms: 2,
            },
        )
        .unwrap();

    let page1 = fixture
        .service
        .query(&session, "排序项", None, None)
        .await
        .unwrap();
    assert!(page1.sort_applied);
    let cursor = page1.next_cursor.expect("cursor");

    // Flip `global` order_setting_global = true with Name Desc: cursor must be rejected as stale.
    display_store
        .set(
            "synthetic-a",
            &FolderDisplayModeUpdate {
                folder_key: "global".into(),
                sort_field: Some(SortField::Name),
                sort_direction: Some(SortDirection::Desc),
                pin_folders_top: Some(true),
                view_type: None,
                order_setting_global: Some(true),
                view_setting_global: None,
                updated_at_ms: 3,
            },
        )
        .unwrap();

    let err = fixture
        .service
        .query(&session, "排序项", None, Some(&cursor))
        .await
        .unwrap_err();
    assert_eq!(err, SearchCursorExpired);

    // Folder row is completely unchanged after searches.
    let folder_row = display_store
        .get("synthetic-a", "folder:f1")
        .unwrap()
        .unwrap();
    assert_eq!(folder_row.sort_field, Some(SortField::SizeBytes));
    assert_eq!(folder_row.sort_direction, Some(SortDirection::Asc));
    assert_eq!(folder_row.pin_folders_top, Some(false));
}
