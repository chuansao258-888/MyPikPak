#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod search_common;

#[path = "support/budget.rs"]
mod budget_support;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use budget_support::budget;
use mypikpak_core::drive::DriveRemote;
use mypikpak_core::search::{AllPage, ListedEntry, ObservedDriveRemote};
use mypikpak_domain::drive::{DriveListQuery, EntryId, EntryKind};
use mypikpak_domain::search::SearchIndexPhase;
use search_common::incremental::{Harness, ProgrammableSource, StubDriveRemote, make_entry};

fn listed(id: &str, name: &str, kind: EntryKind, parent: Option<&str>) -> ListedEntry {
    ListedEntry {
        entry: make_entry(id, name, kind, None),
        parent_id: parent.map(|parent| EntryId(parent.to_owned())),
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    }
}

async fn wait_for_sync_time(h: &Harness, account: &str, expected: &str) {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if h.store
                .active(account)
                .and_then(|active| active.sync_time)
                .as_deref()
                == Some(expected)
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("l3 apply completed");
}

/// SC-A3: with an L3 apply blocked on the write gate, listing a folder that
/// has local rows still answers within the 300 ms first-rows budget.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sc_a3_folder_listing_answers_while_writer_is_held() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().extend([
        listed("dir", "Dir", EntryKind::Folder, None),
        listed("leaf", "leaf.txt", EntryKind::File, Some("dir")),
    ]);
    let h = Harness::new(source.clone());
    let sid = h.login("acc-a3-listing").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let account = "acc-a3-listing".to_owned();
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }

    let (entered_rx, release_tx) = h.store.arm_apply_gate();
    source.changes_queue.lock().unwrap().push_back(Ok(AllPage {
        items: vec![listed("changed", "changed.txt", EntryKind::File, None)],
        next_token: None,
        sync_time: Some("2026-12-22T00:00:00Z".into()),
        skipped_entries: 0,
    }));
    h.clock.advance(2_000);
    h.service.trigger_l3_for_account(&account);
    tokio::time::timeout(
        Duration::from_secs(5),
        tokio::task::spawn_blocking(move || entered_rx.recv_timeout(Duration::from_secs(5))),
    )
    .await
    .expect("entered wait bounded")
    .expect("entered task")
    .expect("l3 apply entered the writer gate");

    let observed =
        ObservedDriveRemote::new(Arc::new(StubDriveRemote::default()), h.service.clone());
    let started = Instant::now();
    let page = observed
        .list_directory(
            &account,
            &DriveListQuery {
                parent_id: Some(EntryId("dir".into())),
                ..Default::default()
            },
        )
        .await
        .expect("listing answers locally");
    let elapsed = started.elapsed();
    eprintln!(
        "sc_a3_folder_listing_answers_while_writer_is_held elapsed={elapsed:?} budget={:?}",
        budget(Duration::from_millis(300))
    );
    assert!(
        elapsed <= budget(Duration::from_millis(300)),
        "folder listing took {elapsed:?} while the writer was held"
    );
    assert!(
        page.items.iter().any(|entry| entry.id.0 == "leaf"),
        "folder listing must return its local rows"
    );

    release_tx.send(()).unwrap();
    wait_for_sync_time(&h, &account, "2026-12-22T00:00:00Z").await;
}

/// SC-A3: on a current_thread runtime an L3 chunk apply waiting on the writer
/// gate must not block the runtime worker from making progress on another task.
#[tokio::test]
async fn sc_a3_l3_apply_does_not_block_a_worker() {
    let source = Arc::new(ProgrammableSource::default());
    source
        .entries
        .lock()
        .unwrap()
        .push(listed("base", "base.txt", EntryKind::File, None));
    let h = Harness::new(source.clone());
    let sid = h.login("acc-a3-worker").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let account = "acc-a3-worker".to_owned();
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }

    let (entered_rx, release_tx) = h.store.arm_apply_gate();
    let (go_tx, go_rx) = tokio::sync::oneshot::channel::<()>();
    let (progress_tx, progress_rx) = std::sync::mpsc::channel::<()>();
    tokio::spawn(async move {
        if go_rx.await.is_ok() {
            let _ = progress_tx.send(());
        }
    });
    let helper = std::thread::spawn(move || -> bool {
        if entered_rx.recv_timeout(Duration::from_secs(5)).is_err() {
            let _ = release_tx.send(());
            return false;
        }
        let _ = go_tx.send(());
        let progressed = progress_rx.recv_timeout(Duration::from_secs(1)).is_ok();
        let _ = release_tx.send(());
        progressed
    });

    source.changes_queue.lock().unwrap().push_back(Ok(AllPage {
        items: vec![listed("changed", "changed.txt", EntryKind::File, None)],
        next_token: None,
        sync_time: Some("2026-12-22T01:00:00Z".into()),
        skipped_entries: 0,
    }));
    h.clock.advance(2_000);
    h.service.trigger_l3_for_account(&account);

    let progressed = tokio::task::spawn_blocking(move || helper.join().expect("helper thread"))
        .await
        .expect("join helper");
    wait_for_sync_time(&h, &account, "2026-12-22T01:00:00Z").await;
    assert!(
        progressed,
        "another tokio task must make progress while the L3 apply waits on the write gate"
    );
}
