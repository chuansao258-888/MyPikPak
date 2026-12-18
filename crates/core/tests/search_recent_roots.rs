#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! BRW-B20: Recent lists what was added, not its contents.
//!
//! BRW-B20a (roots-only SQL) is covered in `crates/storage-sqlite`; this file
//! covers BRW-B20b: on the server fallback (index `created_at` incomplete,
//! BRW-B08) rows whose parent is already listed are dropped, and the persisted
//! first-page snapshot stores the filtered list.

mod search_common;

use mypikpak_core::drive::DriveRemote;
use mypikpak_core::search::{ObservedDriveRemote, SearchIndexStore};
use mypikpak_domain::drive::{
    DriveFacet, DriveFacetQuery, DrivePage, EntryKind, FilterCategory, SortDirection, SortField,
};
use mypikpak_domain::search::SearchIndexPhase;
use mypikpak_domain::session::AccountScope;
use search_common::audit_a_remote::listed;
use search_common::incremental::{Harness, ProgrammableSource, StubDriveRemote, make_entry};
use std::sync::{Arc, atomic::Ordering::Relaxed};
use std::time::Duration;

fn server_page(ids: &[(&str, &str, EntryKind)], next: Option<&str>) -> DrivePage {
    DrivePage {
        items: ids
            .iter()
            .map(|(id, name, kind)| make_entry(id, name, *kind, None))
            .collect(),
        next_cursor: next.map(str::to_owned),
    }
}

#[tokio::test]
async fn brw_b20b_server_recent_drops_rows_whose_parent_is_listed() {
    let account: AccountScope = "acc-b20b".to_owned();
    // None of the rows carry `created_at`, so the local Recent read cannot
    // answer (BRW-B08) and every Recent page takes the server fallback.
    let source = Arc::new(ProgrammableSource::default());
    {
        let mut entries = source.entries.lock().unwrap();
        entries.extend([
            listed(
                make_entry("root-new", "Added", EntryKind::Folder, None),
                None,
            ),
            listed(
                make_entry("child-1", "a.jpg", EntryKind::File, None),
                Some("root-new"),
            ),
            listed(
                make_entry("child-2", "b.jpg", EntryKind::File, None),
                Some("root-new"),
            ),
            listed(
                make_entry("standalone", "x.txt", EntryKind::File, None),
                None,
            ),
        ]);
    }
    let h = Harness::new(source);
    let sid = h.login(&account).await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    assert!(
        !h.store.recent_created_at_complete(&account).unwrap(),
        "fixture must force the server fallback"
    );

    let inner = Arc::new(StubDriveRemote::default());
    // Page 1 lists the added folder, one of its children and an unrelated row;
    // page 2 lists a deeper child of the same folder and an orphan whose parent
    // is not listed at all.
    inner.facet_pages.lock().unwrap().extend([
        Ok(server_page(
            &[
                ("root-new", "Added", EntryKind::Folder),
                ("child-1", "a.jpg", EntryKind::File),
                ("standalone", "x.txt", EntryKind::File),
            ],
            Some("100"),
        )),
        Ok(server_page(
            &[
                ("child-2", "b.jpg", EntryKind::File),
                ("orphan", "z.txt", EntryKind::File),
            ],
            None,
        )),
    ]);
    let observed = ObservedDriveRemote::new(inner.clone(), h.service.clone());
    let query = DriveFacetQuery {
        facet: DriveFacet::Recent,
        filter_category: FilterCategory::All,
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        cursor: None,
    };

    let first = observed.list_facet(&account, &query).await.unwrap();
    let ids: Vec<String> = first.items.iter().map(|e| e.id.0.clone()).collect();
    assert_eq!(
        ids,
        vec!["root-new".to_owned(), "standalone".to_owned()],
        "BRW-B20b: a row whose parent is listed in Recent is dropped"
    );
    assert_eq!(first.next_cursor.as_deref(), Some("100"));

    let second = observed
        .list_facet(
            &account,
            &DriveFacetQuery {
                cursor: first.next_cursor.clone(),
                ..query.clone()
            },
        )
        .await
        .unwrap();
    let ids: Vec<String> = second.items.iter().map(|e| e.id.0.clone()).collect();
    assert_eq!(
        ids,
        vec!["orphan".to_owned()],
        "BRW-B20b: the continuation drops descendants of roots listed on page 1"
    );

    // The persisted snapshot stores the filtered list, never the raw server page.
    let snapshot = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(entries) = h.store.load_facet_page_snapshot(&account, &query).unwrap() {
                return entries;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the page-1 snapshot is persisted");
    assert_eq!(
        snapshot.iter().map(|e| e.id.0.clone()).collect::<Vec<_>>(),
        vec!["root-new".to_owned(), "standalone".to_owned()],
        "BRW-B20b: the Recent snapshot stores the filtered list"
    );
    assert!(inner.facet_calls.load(Relaxed) >= 1);
}
