#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! TRF-D06: a transfer worker that dies abnormally never leaves an active task.
//!
//! The real case was three downloads stuck in 「正在暂停」 after a panic inside the
//! content stream (`content_http.rs`): the worker task vanished without a report,
//! so pause, cancel and remove all waited on it forever. Both worker kinds now run
//! under a supervisor that sends the worker's own failure report on a panic.

mod upload_common;

use std::sync::atomic::Ordering::Relaxed;

use mypikpak_core::transfers::{ControlAction, TransferEvent, TransferUpdate, ports::UploadPlan};
use mypikpak_domain::{drive::EntryCategory, transfers::TransferState};
use upload_common::{Fixture, UploadFixture, id, wait_state};

#[tokio::test]
async fn trf_worker_panic_marks_task_failed() {
    // Panic inside a provider read: the task fails, the slot is released and the
    // row stays removable.
    let f = Fixture::new();
    let sid = f.login("synthetic-a").await;
    f.remote
        .add_file("boom", "boom.bin", EntryCategory::Other, 128 * 1024);
    f.remote.panic_chunks_at.store(0, Relaxed);
    let outcome = f.enqueue(&sid, "req-1", &["boom"]).await.unwrap();
    let task_id = outcome.accepted_transfer_ids[0].clone();
    f.wait_state(&sid, &task_id, TransferState::Failed).await;
    let task = f.store.task(&task_id).unwrap();
    assert_eq!(task.state, TransferState::Failed);
    assert_eq!(
        task.error_code.as_deref(),
        Some("network_failed"),
        "the panic surfaces as the existing retryable failure"
    );
    assert_eq!(
        f.service.queue_counts().1,
        0,
        "the scheduler slot comes back"
    );
    let removed = f
        .service
        .remove(&sid, vec![task_id.clone()], false)
        .await
        .unwrap();
    assert!(
        removed
            .snapshot
            .tasks
            .iter()
            .all(|task| task.transfer_id != task_id),
        "a task the worker died on is removable"
    );

    // Panic on the pause path: the row is Pausing when the worker dies, and it
    // must not stay there.
    let f2 = Fixture::new();
    let sid2 = f2.login("synthetic-a").await;
    f2.remote
        .add_file("park", "park.bin", EntryCategory::Other, 128 * 1024);
    let (entered, _release) = f2.remote.gate_first_chunk();
    let parked = f2.enqueue(&sid2, "req-1", &["park"]).await.unwrap();
    let id2 = parked.accepted_transfer_ids[0].clone();
    entered
        .await
        .expect("the worker is parked inside its chunk read");
    let mut events = f2.service.subscribe(&sid2).await.unwrap();
    f2.fs.panic_next("writer_sync_data");
    assert_eq!(
        f2.control(&sid2, ControlAction::Pause, std::slice::from_ref(&id2))
            .await
            .unwrap()
            .skipped_count,
        0,
        "the parked worker is the running task the pause is for"
    );
    // The worker dies on the way out of Running. The row was Pausing when it
    // died and must be moved out of it, never left waiting for a report.
    let settled = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        let mut pausing = false;
        'settled: loop {
            let Some(event) = events.recv().await else {
                panic!("the projection closed before the task settled");
            };
            let states: Vec<TransferState> = match event {
                TransferEvent::Snapshot(snapshot) => snapshot
                    .tasks
                    .iter()
                    .filter(|task| task.transfer_id == id2)
                    .map(|task| task.state)
                    .collect(),
                TransferEvent::Delta {
                    update: TransferUpdate::Task(task),
                    ..
                } if task.transfer_id == id2 => vec![task.state],
                _ => Vec::new(),
            };
            for state in states {
                pausing |= state == TransferState::Pausing;
                if matches!(state, TransferState::Failed | TransferState::Paused) {
                    break 'settled (pausing, state);
                }
            }
        }
    })
    .await
    .expect("the pausing task reaches a settled state");
    assert!(settled.0, "the row was Pausing when the worker died");
    assert_eq!(settled.1, TransferState::Failed);
    assert_eq!(f2.store.task(&id2).unwrap().state, TransferState::Failed);
    assert_eq!(f2.service.queue_counts().1, 0);
}

#[tokio::test]
async fn trf_upload_worker_panic_marks_task_failed() {
    let fixture = UploadFixture::new(UploadPlan::Whole).await;
    let mut stream = fixture.subscribe().await;
    fixture.provider.panic_whole.store(true, Relaxed);
    let task = id(&fixture.admit("write", &["one"]).await.unwrap());
    let failed = wait_state(&mut stream, &task, TransferState::Failed).await;
    assert_eq!(
        failed.error_code.as_deref(),
        Some("network_failed"),
        "the panic settles the row through the upload worker's own failure report"
    );
    // The slot is free: the next upload runs to completion without a restart.
    fixture.provider.panic_whole.store(false, Relaxed);
    let second = id(&fixture.admit("write-2", &["two"]).await.unwrap());
    wait_state(&mut stream, &second, TransferState::Completed).await;
}
