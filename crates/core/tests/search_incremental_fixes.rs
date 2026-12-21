#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod search_common;

use std::sync::{Arc, atomic::Ordering::Relaxed};
use std::time::Duration;

async fn wait_l3_idle(h: &Harness, account: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if !h.service.l3_busy_for_test(account) {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "bounded L3 idle wait timed out"
        );
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

use mypikpak_core::{
    drive::DriveRemote,
    search::{
        AllPage, IndexPatch, IndexedEntry, ListedEntry, ObservedDriveRemote, SearchIndexStore,
    },
};
use mypikpak_domain::{
    drive::{DriveListQuery, DrivePage, EntryCategory, EntryId, EntryKind},
    search::SearchIndexPhase,
};
use search_common::incremental::{Harness, ProgrammableSource, StubDriveRemote, make_entry};

fn indexed_doc(id: &str, name: &str) -> IndexedEntry {
    IndexedEntry {
        width: None,
        height: None,
        entry_id: id.into(),
        parent_id: None,
        display_name: name.into(),
        folded_name: name.to_lowercase(),
        entry_kind: EntryKind::File,
        category: EntryCategory::Doc,
        size_bytes: Some(10),
        content_hash: None,
        modified_at_ms: Some(1_000),
        created_at_ms: Some(900),
        starred: false,
        shared: None,
        uploaded: None,
    }
}

#[tokio::test]
async fn m7a_ir_13_throttled_and_in_flight_writes_schedule_exactly_one_trailing_run() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().push(ListedEntry {
        entry: make_entry("e1", "alpha.txt", EntryKind::File, None),
        parent_id: None,
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    });
    let h = Harness::new(source.clone());
    let sid = h.login("acc-ir13").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }

    // Start one immediate L3 run at t=12_000.
    h.clock.advance(2_000);
    let baseline = source.changes_calls.load(Relaxed);
    let account = "acc-ir13".to_owned();
    h.service.trigger_l3_for_account(&account);
    wait_l3_idle(&h, &account).await;
    assert_eq!(source.changes_calls.load(Relaxed), baseline + 1);

    // Two writes within the 1s throttle window must schedule ONLY ONE trailing run.
    h.clock.advance(200);
    h.service.mark_dirty_and_trigger_l3(&account);
    h.service.mark_dirty_and_trigger_l3(&account);
    wait_l3_idle(&h, &account).await;
    assert_eq!(
        source.changes_calls.load(Relaxed),
        baseline + 2,
        "multiple throttled writes must coalesce into exactly one trailing run"
    );

    // Idle after trailing run: zero extra requests.
    wait_l3_idle(&h, &account).await;
    assert_eq!(source.changes_calls.load(Relaxed), baseline + 2);
}

/// AMENDED from `m7a_ir_14_l3_uses_first_page_sync_time_not_last_page`.
/// S9 / PR-2 (D9c) supersedes the M7A-IR-14 first-page rule: the L3 watermark is
/// the MAX page sync_time by parsed instant, keeping the original string of the
/// maximum, and a page without a parseable sync_time never lowers or clears it.
#[tokio::test]
async fn l3_watermark_is_max_page_sync_time() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().push(ListedEntry {
        entry: make_entry("e1", "base.txt", EntryKind::File, None),
        parent_id: None,
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    });
    *source.sync_time.lock().unwrap() = "sync-0".into();

    let h = Harness::new(source.clone());
    let sid = h.login("acc-ir14").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);

    // 4 pages, out-of-order, mixed offsets. Page 2 has the greatest instant
    // (2026-01-10T04:00Z) even though its string sorts before page 1's, proving
    // the instant (not the string) decides. Page 3 has no sync_time and page 4
    // an unparseable one — neither may clear or lower the tracked max.
    let page = |id: &str, next: Option<&str>, sync: Option<&str>| {
        Ok(AllPage {
            items: vec![ListedEntry {
                entry: make_entry(id, format!("{id}.txt").as_str(), EntryKind::File, None),
                parent_id: None,
                created_at: None,
                shared: false,
                uploaded: false,
                trashed: false,
            }],
            next_token: next.map(str::to_owned),
            sync_time: sync.map(str::to_owned),
            skipped_entries: 0,
        })
    };
    {
        let mut q = source.changes_queue.lock().unwrap();
        q.push_back(page("p1", Some("tok-2"), Some("2026-01-10T00:00:00Z")));
        q.push_back(page("p2", Some("tok-3"), Some("2026-01-09T20:00:00-08:00")));
        q.push_back(page("p3", Some("tok-4"), None));
        q.push_back(page("p4", None, Some("not-a-time")));
    }

    h.clock.advance(2_000);
    h.service.trigger_l3_for_account(&"acc-ir14".to_owned());
    wait_l3_idle(&h, "acc-ir14").await;

    assert_eq!(
        h.store.active("acc-ir14").unwrap().sync_time.as_deref(),
        Some("2026-01-09T20:00:00-08:00"),
        "L3 must persist the MAX-instant page sync_time, original string kept"
    );
}

#[tokio::test]
async fn m7a_ir_18_patches_between_take_and_activate_and_right_after_activate_are_preserved() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().push(ListedEntry {
        entry: make_entry("base-1", "base.txt", EntryKind::File, None),
        parent_id: None,
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    });
    let h = Harness::new(source.clone());
    let sid = h.login("acc-ir18").await;
    let account = "acc-ir18".to_owned();

    // Inject one patch between the take and activation, and one right after activation
    // (while `state.building` is still held until late replay completes).
    let service_between = h.service.clone();
    let acc_between = account.clone();
    *h.store.between_take_and_activate.lock().unwrap() = Some(Box::new(move || {
        service_between.apply_changes(
            &acc_between,
            vec![IndexPatch::Upsert(indexed_doc(
                "between-1",
                "between_patch.txt",
            ))],
        );
    }));

    let service_after = h.service.clone();
    let acc_after = account.clone();
    *h.store.after_activate.lock().unwrap() = Some(Box::new(move || {
        service_after.apply_changes(
            &acc_after,
            vec![IndexPatch::Upsert(indexed_doc(
                "after-1",
                "after_patch.txt",
            ))],
        );
    }));

    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    let g = h.store.active(&account).unwrap().generation;

    assert_eq!(
        h.store
            .query_page(&account, g, "between_patch", None, None, 10)
            .unwrap()
            .len(),
        1,
        "patch injected between take and activation must be replayed"
    );
    assert_eq!(
        h.store
            .query_page(&account, g, "after_patch", None, None, 10)
            .unwrap()
            .len(),
        1,
        "patch injected right after activation must be preserved"
    );

    // Failed rebuild: patches applied during the failed build stay in the active
    // generation and the failed build's log is discarded.
    source.changes_queue.lock().unwrap().clear();
    let (entered, release) = source.arm_gate();
    // Trigger a rebuild, inject a patch while paused, then cancel and release.
    let _ = h.service.rebuild(&sid).unwrap();
    let _ = entered.await;
    h.service.apply_changes(
        &account,
        vec![IndexPatch::Upsert(indexed_doc(
            "during-cancel",
            "kept_on_cancel.txt",
        ))],
    );
    let _ = h.service.cancel_rebuild(&sid).unwrap();
    let _ = release.send(());
    for _ in 0..30 {
        tokio::task::yield_now().await;
    }
    assert_eq!(
        h.store
            .query_page(&account, g, "kept_on_cancel", None, None, 10)
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn m7a_ir_19_l2_moved_vs_trashed_folder_and_unchanged_rebrowse() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().extend([
        ListedEntry {
            entry: make_entry("dir-a", "DirA", EntryKind::Folder, None),
            parent_id: None,
            created_at: None,
            shared: false,
            uploaded: false,
            trashed: false,
        },
        ListedEntry {
            entry: make_entry("dir-b", "DirB", EntryKind::Folder, None),
            parent_id: None,
            created_at: None,
            shared: false,
            uploaded: false,
            trashed: false,
        },
        ListedEntry {
            entry: make_entry("moved-dir", "MovedDir", EntryKind::Folder, None),
            parent_id: Some(EntryId("dir-a".into())),
            created_at: None,
            shared: false,
            uploaded: false,
            trashed: false,
        },
        ListedEntry {
            entry: make_entry("moved-leaf", "moved_leaf.txt", EntryKind::File, None),
            parent_id: Some(EntryId("moved-dir".into())),
            created_at: None,
            shared: false,
            uploaded: false,
            trashed: false,
        },
        ListedEntry {
            entry: make_entry("trashed-dir", "TrashedDir", EntryKind::Folder, None),
            parent_id: Some(EntryId("dir-b".into())),
            created_at: None,
            shared: false,
            uploaded: false,
            trashed: false,
        },
        ListedEntry {
            entry: make_entry("trashed-leaf", "trashed_leaf.txt", EntryKind::File, None),
            parent_id: Some(EntryId("trashed-dir".into())),
            created_at: None,
            shared: false,
            uploaded: false,
            trashed: false,
        },
    ]);

    let h = Harness::new(source.clone());
    let sid = h.login("acc-ir19").await;
    let account = "acc-ir19".to_owned();
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    let g = h.store.active(&account).unwrap().generation;

    let inner_drive = Arc::new(StubDriveRemote::default());
    let observed = ObservedDriveRemote::new(inner_drive.clone(), h.service.clone());

    // 1. DRV-R2: opening a covered folder serves local rows immediately and
    //    triggers L3; unchanged reconcile keeps moved-dir and moved-leaf.
    h.clock.advance(2_000);
    let before_unchanged = source.changes_calls.load(Relaxed);
    inner_drive
        .list_pages
        .lock()
        .unwrap()
        .push_back(Ok(DrivePage {
            items: vec![make_entry("moved-dir", "MovedDir", EntryKind::Folder, None)],
            next_cursor: None,
        }));
    let first = observed
        .list_directory(
            &account,
            &DriveListQuery {
                parent_id: Some(EntryId("dir-a".into())),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    observed
        .list_directory(
            &account,
            &DriveListQuery {
                parent_id: Some(EntryId("dir-a".into())),
                cursor: first.next_cursor,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert_eq!(source.changes_calls.load(Relaxed), before_unchanged + 1);

    // 2. PERF-F01: unseen folder on reconcile deletes moved-dir and its subtree
    //    (moved-leaf), and L3 is triggered once. Advance past PERF-R8's 30 s
    //    reconcile cooldown so the second browse reconciles remotely.
    h.clock.advance(31_000);
    let before_moved = source.changes_calls.load(Relaxed);
    inner_drive
        .list_pages
        .lock()
        .unwrap()
        .push_back(Ok(DrivePage {
            items: Vec::new(),
            next_cursor: None,
        }));
    let first = observed
        .list_directory(
            &account,
            &DriveListQuery {
                parent_id: Some(EntryId("dir-a".into())),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    observed
        .list_directory(
            &account,
            &DriveListQuery {
                parent_id: Some(EntryId("dir-a".into())),
                cursor: first.next_cursor,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert_eq!(source.changes_calls.load(Relaxed), before_moved + 1);
    assert!(
        h.store
            .query_page(&account, g, "moved_leaf", None, None, 10)
            .unwrap()
            .is_empty()
    );

    // 3. Folder trashed remotely: reconcile removes trashed-dir and its subtree,
    //    and L3 delivers trashed-dir with trashed=true idempotently.
    h.clock.advance(2_000);
    source.changes_queue.lock().unwrap().push_back(Ok(AllPage {
        items: vec![ListedEntry {
            entry: make_entry("trashed-dir", "TrashedDir", EntryKind::Folder, None),
            parent_id: Some(EntryId("dir-b".into())),
            created_at: None,
            shared: false,
            uploaded: false,
            trashed: true,
        }],
        next_token: None,
        sync_time: Some("sync-after-trash".into()),
        skipped_entries: 0,
    }));
    inner_drive
        .list_pages
        .lock()
        .unwrap()
        .push_back(Ok(DrivePage {
            items: Vec::new(),
            next_cursor: None,
        }));
    let first = observed
        .list_directory(
            &account,
            &DriveListQuery {
                parent_id: Some(EntryId("dir-b".into())),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    observed
        .list_directory(
            &account,
            &DriveListQuery {
                parent_id: Some(EntryId("dir-b".into())),
                cursor: first.next_cursor,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    for _ in 0..30 {
        tokio::task::yield_now().await;
    }
    assert!(
        h.store
            .query_page(&account, g, "trashed_leaf", None, None, 10)
            .unwrap()
            .is_empty(),
        "L3 trashed folder must remove descendants even when L2 already deleted root row"
    );
}
