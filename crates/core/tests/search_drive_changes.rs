#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! BRW-B12 local-index change notifications.

mod search_common;

use std::sync::Arc;

use mypikpak_core::search::{IndexPatch, IndexedEntry};
use mypikpak_domain::drive::{DriveFacet, EntryCategory, EntryId, EntryKind};
use mypikpak_domain::search::SearchIndexPhase;
use search_common::incremental::{Harness, ProgrammableSource};

fn entry(id: &str, parent: Option<&str>, created_at_ms: i64) -> IndexedEntry {
    IndexedEntry {
        width: None,
        height: None,
        entry_id: id.into(),
        parent_id: parent.map(str::to_owned),
        display_name: id.into(),
        folded_name: id.into(),
        entry_kind: EntryKind::File,
        category: EntryCategory::Doc,
        size_bytes: Some(1),
        content_hash: None,
        modified_at_ms: Some(1),
        created_at_ms: Some(created_at_ms),
        starred: false,
        shared: None,
        uploaded: None,
    }
}

#[tokio::test]
async fn brw_b12_one_event_per_committed_write_with_deduped_parents_and_none_for_noop_reconcile() {
    let h = Harness::new(Arc::new(ProgrammableSource::default()));
    let sid = h.login("acc-drive-events").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let account = "acc-drive-events".to_owned();
    let mut events = h.service.subscribe_drive_changes();

    h.service.apply_changes(
        &account,
        vec![
            IndexPatch::Upsert(entry("one", Some("parent"), 1)),
            IndexPatch::Upsert(entry("two", Some("parent"), 1)),
        ],
    );
    let change = events.try_recv().expect("one committed write emits once");
    assert_eq!(change.parents, vec![Some(EntryId("parent".into()))]);
    assert!(events.try_recv().is_err(), "one transaction is one event");

    h.service.apply_changes(
        &account,
        vec![IndexPatch::ReconcileParent {
            parent_id: Some("parent".into()),
            entries: vec![
                entry("one", Some("parent"), 1),
                entry("two", Some("parent"), 1),
            ],
        }],
    );
    assert!(
        events.try_recv().is_err(),
        "a no-op reconcile emits nothing"
    );
}

#[tokio::test]
async fn brw_b12_starred_and_recent_facets_are_emitted_for_visible_changes() {
    let h = Harness::new(Arc::new(ProgrammableSource::default()));
    let sid = h.login("acc-drive-facets").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let account = "acc-drive-facets".to_owned();
    let mut events = h.service.subscribe_drive_changes();
    let now = h.clock.now_ms.load(std::sync::atomic::Ordering::Relaxed);

    h.service.apply_changes(
        &account,
        vec![IndexPatch::Upsert(entry(
            "item",
            Some("parent"),
            now - 31 * 86_400 * 1_000,
        ))],
    );
    let _ = events.try_recv();
    h.service.apply_changes(
        &account,
        vec![IndexPatch::SetStarred {
            entry_id: "item".into(),
            starred: true,
        }],
    );
    assert!(
        events
            .try_recv()
            .unwrap()
            .facets
            .contains(&DriveFacet::Starred),
        "SetStarred invalidates Starred"
    );
    h.service.apply_changes(
        &account,
        vec![IndexPatch::SetCreatedAt {
            entry_id: "item".into(),
            created_at_ms: now,
        }],
    );
    assert!(
        events
            .try_recv()
            .unwrap()
            .facets
            .contains(&DriveFacet::Recent),
        "created_at within 30 days invalidates Recent"
    );
}
