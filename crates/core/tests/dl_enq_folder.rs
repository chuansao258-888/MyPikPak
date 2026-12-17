#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! DL-ENQ / TRF-D05: a folder enqueue lists its children; it never resolves
//! them one by one. The identity and size of a task come from the listing row,
//! and only a row without an identity falls back to a resolve.
//!
//! DLE-PR-6: every counting assertion here runs with the scheduler's only slot
//! held by a parked download, so no worker of the enqueued folder can reach the
//! remote before the assertions do.

#[path = "transfer_common.rs"]
mod common;

use std::sync::atomic::Ordering::Relaxed;

use common::{Fixture, file_item, file_item_without_identity, folder_item};
use mypikpak_domain::{
    drive::EntryCategory,
    error::DomainError,
    transfers::{FolderItem, TransferState},
};
use tokio::sync::oneshot;

/// Holds the only scheduler slot with a download parked inside its first chunk
/// read, so no task of the folder under test can start. The returned sender must
/// stay alive: dropping it would release the worker instead of parking it.
async fn park_the_only_slot(f: &Fixture, sid: &str) -> oneshot::Sender<()> {
    f.service.set_max_concurrent(1).await.unwrap();
    // The adapter under test lists 500 rows per page (DL-ENQ).
    f.remote.folder_page_width.store(FOLDER_PAGE_WIDTH, Relaxed);
    f.remote
        .add_file("park", "park.bin", EntryCategory::Other, 64 * 1024);
    let (entered, release) = f.remote.gate_first_chunk();
    f.enqueue(sid, "req-park", &["park"]).await.unwrap();
    entered
        .await
        .expect("the parked worker reached its first chunk read");
    release
}

const FOLDER_PAGE_WIDTH: usize = 500;
const FILE_COUNT: usize = 5_000;

/// `count` listed file rows under `folder_id`, each also resolvable on its own
/// so a per-file resolve would succeed and only the request count shows it.
fn listed_files(f: &Fixture, count: usize, offset: usize) -> Vec<FolderItem> {
    (0..count)
        .map(|index| {
            let id = format!("f-{}-{}", offset, index);
            f.remote
                .add_file(&id, &format!("{id}.bin"), EntryCategory::Other, 16);
            file_item(&id, &format!("{id}.bin"), EntryCategory::Other, 16)
        })
        .collect()
}

#[tokio::test]
async fn dl_enq_folder_expansion_makes_no_per_file_resolve() {
    let f = Fixture::new();
    let sid = f.login("synthetic-a").await;
    let _park = park_the_only_slot(&f, &sid).await;

    // The reported case: 1 344 files in the clicked folder, plus a child
    // folder of 200 files.
    let mut rows = listed_files(&f, 1_344, 0);
    rows.push(folder_item("sub", "海岸与灯塔"));
    f.remote.add_folder("fold", "旅行照片", rows);
    f.remote
        .add_folder("sub", "海岸与灯塔", listed_files(&f, 200, 1_344));

    // The parked download resolved twice: its own enqueue and its start.
    let resolves = f.remote.resolve_count();
    let lists = f.remote.folder_count();
    let outcome = f.enqueue(&sid, "req-1", &["fold"]).await.unwrap();
    assert!(outcome.partial_failures.is_empty());
    assert_eq!(outcome.accepted_transfer_ids.len(), 1_544);
    // One resolve decides file-or-folder for the clicked entry; the children
    // never reach PV-19.
    assert_eq!(
        f.remote.resolve_count(),
        resolves + 1,
        "no per-file resolve during expansion"
    );
    // One listing per folder: ⌈1345/500⌉ + ⌈200/500⌉ pages.
    assert_eq!(f.remote.folder_count(), lists + 4);
    for id in &outcome.accepted_transfer_ids {
        assert_eq!(f.store.task(id).unwrap().state, TransferState::Queued);
    }

    // The request count follows the folder count, not the file count: 2 700
    // files in one folder cost six pages and no extra resolve.
    let before = (f.remote.resolve_count(), f.remote.folder_count());
    f.remote
        .add_folder("flat", "flat", listed_files(&f, 2_700, 2_000));
    let outcome = f.enqueue(&sid, "req-2", &["flat"]).await.unwrap();
    assert_eq!(outcome.accepted_transfer_ids.len(), 2_700);
    assert_eq!(f.remote.resolve_count(), before.0 + 1);
    assert_eq!(f.remote.folder_count(), before.1 + 6);
}

#[tokio::test]
async fn dl_enq_folder_identity_comes_from_listing() {
    let f = Fixture::new();
    let sid = f.login("synthetic-a").await;
    let _park = park_the_only_slot(&f, &sid).await;

    let mut rows = Vec::new();
    for (id, size) in [("c1", 4_096u64), ("c2", 8_192)] {
        f.remote
            .add_file(id, &format!("{id}.bin"), EntryCategory::Doc, size);
        let row = file_item(id, &format!("{id}.bin"), EntryCategory::Doc, size);
        // Distinct from what PV-19 would answer, so the stored value can only
        // have come from the listing row.
        let row = FolderItem {
            identity: Some(format!("listed:{id}:{}", size * 2)),
            ..row
        };
        rows.push(row);
    }
    f.remote.add_folder("fold", "旅行照片", rows);

    let resolves = f.remote.resolve_count();
    let outcome = f.enqueue(&sid, "req-1", &["fold"]).await.unwrap();
    // The clicked folder is the only resolve: the rows answer for themselves.
    assert_eq!(f.remote.resolve_count(), resolves + 1);
    let mut identities = Vec::new();
    for id in &outcome.accepted_transfer_ids {
        let task = f.store.task(id).unwrap();
        identities.push((task.source_entry_id.0.clone(), task.source_identity.clone()));
        assert_eq!(task.relative_dir, "旅行照片");
    }
    identities.sort();
    assert_eq!(
        identities,
        vec![
            ("c1".to_owned(), "listed:c1:8192".to_owned()),
            ("c2".to_owned(), "listed:c2:16384".to_owned()),
        ]
    );
}

#[tokio::test]
async fn dl_enq_missing_listing_identity_falls_back_to_resolve() {
    let f = Fixture::new();
    let sid = f.login("synthetic-a").await;
    let _park = park_the_only_slot(&f, &sid).await;

    let rows = vec![
        file_item("c1", "a.bin", EntryCategory::Doc, 4_096),
        file_item_without_identity("c2", "b.bin", EntryCategory::Doc, 5_120),
        file_item("c3", "c.bin", EntryCategory::Doc, 6_144),
    ];
    for row in &rows {
        let entry = &row.entry;
        f.remote
            .add_file(&entry.id.0, &entry.name, entry.category, 4_096);
    }
    f.remote.add_folder("fold", "旅行照片", rows);

    let resolves = f.remote.resolve_count();
    let outcome = f.enqueue(&sid, "req-1", &["fold"]).await.unwrap();
    assert_eq!(outcome.accepted_transfer_ids.len(), 3);
    // Only the row without an identity is resolved, once.
    let resolved = f.remote.resolve_log.lock().unwrap().clone();
    let children: Vec<&str> = resolved
        .iter()
        .filter(|id| id.starts_with('c'))
        .map(String::as_str)
        .collect();
    assert_eq!(
        children,
        vec!["c2"],
        "exactly the identity-less row is resolved"
    );
    assert_eq!(
        f.remote.resolve_count(),
        resolves + 2,
        "the rows that carry an identity never reach PV-19"
    );
    let by_entry: Vec<_> = outcome
        .accepted_transfer_ids
        .iter()
        .map(|id| f.store.task(id).unwrap())
        .collect();
    let c2 = by_entry
        .iter()
        .find(|task| task.source_entry_id.0 == "c2")
        .expect("the identity-less child is enqueued");
    assert_eq!(c2.source_identity, "identity:c2");
    assert_eq!(
        c2.total_bytes,
        Some(4_096),
        "the fallback task keeps the resolved size"
    );
    for id in &["c1", "c3"] {
        let task = by_entry
            .iter()
            .find(|task| task.source_entry_id.0 == *id)
            .expect("listed child is enqueued");
        assert_eq!(task.source_identity, format!("identity:{id}"));
        assert_eq!(
            task.total_bytes,
            Some(if *id == "c1" { 4_096 } else { 6_144 }),
            "the listing size is used without a resolve"
        );
    }
}

#[tokio::test]
async fn dl_enq_child_failing_at_start_fails_only_its_task() {
    let f = Fixture::new();
    let sid = f.login("synthetic-a").await;
    // TRF-D05: an unusable child is listed like every other row; it fails in
    // its own task when the worker resolves it, and the folder still enqueues.
    let rows = vec![
        file_item("c1", "a.bin", EntryCategory::Doc, 4_096),
        file_item("c2", "b.bin", EntryCategory::Doc, 4_096),
        file_item("c3", "c.bin", EntryCategory::Doc, 4_096),
    ];
    for row in &rows {
        let entry = &row.entry;
        f.remote
            .add_file(&entry.id.0, &entry.name, entry.category, 4_096);
    }
    f.remote.add_folder("fold", "旅行照片", rows);
    f.remote
        .resolve_fail_once
        .lock()
        .unwrap()
        .insert("c2".into(), DomainError::NetworkFailed);

    let outcome = f.enqueue(&sid, "req-1", &["fold"]).await.unwrap();
    assert_eq!(outcome.accepted_transfer_ids.len(), 3);
    assert!(
        outcome.partial_failures.is_empty(),
        "one bad child never rejects the folder"
    );
    let tasks: Vec<_> = outcome
        .accepted_transfer_ids
        .iter()
        .map(|id| {
            (
                id.clone(),
                f.store.task(id).unwrap().source_entry_id.0.clone(),
            )
        })
        .collect();
    let failing = tasks
        .iter()
        .find(|(_, entry)| entry == "c2")
        .expect("the failing child is a task of its own")
        .0
        .clone();
    for (id, _) in tasks.iter().filter(|(_, entry)| *entry != "c2") {
        f.wait_state(&sid, id, TransferState::Completed).await;
    }
    f.wait_state(&sid, &failing, TransferState::Failed).await;
    let task = f.store.task(&failing).unwrap();
    assert_eq!(task.error_code.as_deref(), Some("network_failed"));
    // A failed task is removable (TRF-D04 keeps the record path unchanged).
    let removed = f
        .service
        .remove(&sid, vec![failing.clone()], false)
        .await
        .unwrap();
    assert!(
        removed
            .snapshot
            .tasks
            .iter()
            .all(|task| task.transfer_id != failing),
        "a task that failed at start is removable"
    );
    assert_eq!(
        f.store.task(&failing).unwrap().state,
        TransferState::Removed,
        "the row leaves the list as its removal tombstone"
    );
}

#[tokio::test]
async fn dl_enq_5000_files_bounded_requests() {
    let f = Fixture::new();
    let sid = f.login("synthetic-a").await;
    let _park = park_the_only_slot(&f, &sid).await;

    f.remote
        .add_folder("bulk", "bulk", listed_files(&f, 5_000, 0));
    let (resolves, lists) = (f.remote.resolve_count(), f.remote.folder_count());
    let outcome = f.enqueue(&sid, "req-1", &["bulk"]).await.unwrap();
    assert_eq!(outcome.accepted_transfer_ids.len(), 5_000);
    // DLE-PR-5: requests = 1 resolve + ceil(5000/500) pages, no per-file request.
    assert_eq!(f.remote.resolve_count(), resolves + 1);
    assert_eq!(
        f.remote.folder_count(),
        lists + FILE_COUNT.div_ceil(FOLDER_PAGE_WIDTH)
    );
}
