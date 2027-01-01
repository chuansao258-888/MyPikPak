#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod search_common;

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    drive::{
        DriveService, GET_OPERATION, LIST_OPERATION,
        resolve::{PathResolver, ResolveError, ResolvedPath},
    },
    search::{IndexedEntry, SearchIndexStore},
};
use mypikpak_domain::drive::{DrivePage, EntryCategory, EntryKind};
use search_common::incremental::{Harness, ProgrammableSource, StubDriveRemote, make_entry};
use std::sync::{Arc, atomic::Ordering::Relaxed};

const CATALOG: &str = include_str!("../../../specs/providers/pikpak/catalog.json");

async fn setup() -> (Harness, String, Arc<StubDriveRemote>, DriveService) {
    let h = Harness::new(Arc::new(ProgrammableSource::default()));
    let sid = h.login("resolve-account").await;
    let capability = Arc::new(
        CapabilityService::new(
            CATALOG,
            &[
                (GET_OPERATION, AdapterKind::Fake),
                (LIST_OPERATION, AdapterKind::Fake),
            ],
        )
        .unwrap(),
    );
    let remote = Arc::new(StubDriveRemote::default());
    let drive = DriveService::new(capability, h.session.clone(), Some(remote.clone()));
    (h, sid, remote, drive)
}

fn index(h: &Harness, id: &str, name: &str) -> i64 {
    let generation = h.store.begin_generation("resolve-account", 1).unwrap();
    h.store
        .insert_batch(
            "resolve-account",
            generation,
            &[IndexedEntry {
                width: None,
                height: None,
                entry_id: id.into(),
                parent_id: None,
                display_name: name.into(),
                folded_name: name.to_lowercase(),
                entry_kind: EntryKind::File,
                category: EntryCategory::Doc,
                size_bytes: None,
                content_hash: None,
                modified_at_ms: None,
                created_at_ms: None,
                starred: false,
                shared: None,
                uploaded: None,
            }],
        )
        .unwrap();
    generation
}

#[tokio::test]
async fn indexed_read_rejects_a_renamed_ancestor() {
    let (h, sid, remote, drive) = setup().await;
    let generation = index(&h, "folder", "old-name");
    h.store
        .insert_batch(
            "resolve-account",
            generation,
            &[IndexedEntry {
                entry_id: "child".into(),
                parent_id: Some("folder".into()),
                display_name: "target".into(),
                folded_name: "target".into(),
                entry_kind: EntryKind::File,
                category: EntryCategory::Doc,
                width: None,
                height: None,
                size_bytes: None,
                content_hash: None,
                modified_at_ms: None,
                created_at_ms: None,
                starred: false,
                shared: None,
                uploaded: None,
            }],
        )
        .unwrap();
    *remote.get_result.lock().unwrap() = Some(Ok(mypikpak_domain::drive::DriveEntryDetail {
        entry: make_entry("child", "target", EntryKind::File, None),
        location_path: vec![mypikpak_domain::drive::DriveAncestor {
            id: Some(mypikpak_domain::drive::EntryId("folder".into())),
            name: "new-name".into(),
        }],
        created_at: None,
        folder_stats: None,
        add_source: None,
        source_link: None,
    }));
    let result = PathResolver {
        drive: &drive,
        search: &h.service,
    }
    .for_read(&sid, "/old-name/target")
    .await;
    assert!(matches!(result, Err(ResolveError::NotFound { segment }) if segment == "old-name"));
    assert_eq!(remote.get_calls.load(Relaxed), 1);
    assert_eq!(remote.list_calls.load(Relaxed), 1);
}

fn page(remote: &StubDriveRemote, ids: &[&str], name: &str) {
    remote.list_pages.lock().unwrap().push_back(Ok(DrivePage {
        items: ids
            .iter()
            .map(|id| make_entry(id, name, EntryKind::File, None))
            .collect(),
        next_cursor: None,
    }));
}

#[tokio::test]
async fn cli_r9_a_stale_index_is_not_believed() {
    let (h, sid, remote, drive) = setup().await;
    index(&h, "old", "target");
    page(&remote, &["new"], "target");
    let result = PathResolver {
        drive: &drive,
        search: &h.service,
    }
    .for_read(&sid, "/target")
    .await
    .unwrap();
    assert!(matches!(result, ResolvedPath::Entry(entry) if entry.id.0 == "new"));
    assert_eq!(remote.get_calls.load(Relaxed), 1);
    assert_eq!(remote.list_calls.load(Relaxed), 1);
}

#[tokio::test]
async fn cli_r9_two_of_the_same_name_are_ambiguous_with_their_ids() {
    let (h, sid, remote, drive) = setup().await;
    page(&remote, &["one", "two"], "target");
    let result = PathResolver {
        drive: &drive,
        search: &h.service,
    }
    .for_read(&sid, "/target")
    .await;
    assert!(
        matches!(result, Err(ResolveError::Ambiguous { segment, ids }) if segment == "target" && ids.iter().map(|id| id.0.as_str()).collect::<Vec<_>>() == ["one", "two"])
    );
}

#[tokio::test]
async fn cli_r9_writing_judges_names_on_the_live_list() {
    let (h, sid, remote, drive) = setup().await;
    index(&h, "one", "target");
    page(&remote, &["one", "two"], "target");
    let result = PathResolver {
        drive: &drive,
        search: &h.service,
    }
    .for_write(&sid, "/target")
    .await;
    assert!(matches!(result, Err(ResolveError::Ambiguous { ids, .. }) if ids.len() == 2));
    assert_eq!(remote.get_calls.load(Relaxed), 0);
}

#[tokio::test]
async fn cli_r9_an_id_is_taken_as_it_is() {
    let (h, sid, remote, drive) = setup().await;
    let result = PathResolver {
        drive: &drive,
        search: &h.service,
    }
    .for_write(&sid, "id:a/b")
    .await
    .unwrap();
    assert!(matches!(result, ResolvedPath::Entry(entry) if entry.id.0 == "a/b"));
    assert_eq!(remote.list_calls.load(Relaxed), 0);
}

#[tokio::test]
async fn cli_r9_relative_and_empty_segments_are_refused() {
    let (h, sid, _remote, drive) = setup().await;
    let resolver = PathResolver {
        drive: &drive,
        search: &h.service,
    };
    for address in [
        "", "relative", "a/b", "//a", "/a/", "/a//b", "/./b", "/a/../b", "id:", "/a\nb",
    ] {
        assert!(
            matches!(
                resolver.for_read(&sid, address).await,
                Err(ResolveError::InvalidAddress)
            ),
            "{address:?}"
        );
    }
    assert!(matches!(
        resolver.for_read(&sid, "/").await,
        Ok(ResolvedPath::Root)
    ));
}

#[tokio::test]
async fn indexed_read_accepts_a_matching_live_entry() {
    let (h, sid, remote, drive) = setup().await;
    index(&h, "one", "target");
    *remote.get_result.lock().unwrap() = Some(Ok(mypikpak_domain::drive::DriveEntryDetail {
        entry: make_entry("one", "target", EntryKind::File, None),
        location_path: Vec::new(),
        created_at: None,
        folder_stats: None,
        add_source: None,
        source_link: None,
    }));
    let result = PathResolver {
        drive: &drive,
        search: &h.service,
    }
    .for_read(&sid, "/target")
    .await
    .unwrap();
    assert!(matches!(result, ResolvedPath::Entry(entry) if entry.id.0 == "one"));
    assert_eq!(remote.get_calls.load(Relaxed), 1);
    assert_eq!(remote.list_calls.load(Relaxed), 0);
}

#[tokio::test]
async fn live_resolution_checks_every_page() {
    let (h, sid, remote, drive) = setup().await;
    remote.list_pages.lock().unwrap().push_back(Ok(DrivePage {
        items: vec![make_entry("one", "target", EntryKind::File, None)],
        next_cursor: Some("next".into()),
    }));
    page(&remote, &["two"], "target");
    let result = PathResolver {
        drive: &drive,
        search: &h.service,
    }
    .for_write(&sid, "/target")
    .await;
    assert!(matches!(result, Err(ResolveError::Ambiguous { ids, .. }) if ids.len() == 2));
    assert_eq!(remote.list_calls.load(Relaxed), 2);
}

#[tokio::test]
async fn cli_r9_a_removed_item_is_not_found_by_reading() {
    let (h, sid, remote, drive) = setup().await;
    // Index still has an item that has been removed on the live remote.
    index(&h, "gone", "removed.mkv");
    remote.list_pages.lock().unwrap().push_back(Ok(DrivePage {
        items: Vec::new(),
        next_cursor: None,
    }));
    let result = PathResolver {
        drive: &drive,
        search: &h.service,
    }
    .for_read(&sid, "/removed.mkv")
    .await;
    assert!(matches!(result, Err(ResolveError::NotFound { segment }) if segment == "removed.mkv"));
    assert_eq!(remote.list_calls.load(Relaxed), 1);
}

#[tokio::test]
async fn cli_r9_an_index_error_falls_back_to_the_live_list() {
    let (h, sid, remote, drive) = setup().await;
    h.store.fail_children.store(true, Relaxed);
    page(&remote, &["live-id"], "target");
    let result = PathResolver {
        drive: &drive,
        search: &h.service,
    }
    .for_read(&sid, "/target")
    .await
    .unwrap();
    assert!(matches!(result, ResolvedPath::Entry(entry) if entry.id.0 == "live-id"));
    assert_eq!(remote.get_calls.load(Relaxed), 0);
    assert_eq!(remote.list_calls.load(Relaxed), 1);
}

#[test]
fn resolve_error_debug_hides_names() {
    let not_found = ResolveError::NotFound {
        segment: "secret-folder".into(),
    };
    let ambiguous = ResolveError::Ambiguous {
        segment: "secret-file".into(),
        ids: vec![mypikpak_domain::drive::EntryId("id-1".into())],
    };
    assert!(!format!("{not_found:?}").contains("secret-folder"));
    let amb_debug = format!("{ambiguous:?}");
    assert!(!amb_debug.contains("secret-file"));
    assert!(amb_debug.contains("id-1"));
}
