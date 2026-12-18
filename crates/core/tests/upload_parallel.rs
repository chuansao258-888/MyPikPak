#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "upload_parallel_support/mod.rs"]
mod support;
#[path = "upload_common/mod.rs"]
mod upload_common;

use std::{
    sync::{Arc, atomic::Ordering::SeqCst},
    time::Duration,
};

use mypikpak_core::transfers::{
    ControlAction, UploadInput,
    ports::{TransferStore, UploadRemote},
    state::{MAX_GLOBAL_UPLOAD_CONNECTIONS, MAX_GLOBAL_UPLOAD_IN_FLIGHT_BYTES},
};
use mypikpak_domain::transfers::{SourceGrantId, TransferState};
use support::{CheckpointMemStore, ParallelFakeRemote, make_service};
use tokio::sync::{Notify, mpsc};
use upload_common::{id as upload_id, wait_state};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn accepts_part_bytes_above_8_mib_regression() {
    let part_bytes = 12 * 1024 * 1024;
    let remote = Arc::new(ParallelFakeRemote::new(part_bytes));
    let store = Arc::new(CheckpointMemStore::default());
    let (_fx, sid, service) = make_service(store, remote.clone(), 24 * 1024 * 1024).await;
    let mut events = service.subscribe(&sid).await.unwrap();
    let adm = service
        .enqueue_upload(
            &sid,
            UploadInput {
                request_id: "req-1".into(),
                grants: vec![SourceGrantId("g1".into())],
                target: None,
            },
        )
        .await
        .unwrap();
    let tid = upload_id(&adm);
    let view = wait_state(&mut events, &tid, TransferState::Completed).await;
    assert_eq!(view.state, TransferState::Completed);
    let mut uploaded = remote.uploaded_parts.lock().unwrap().clone();
    uploaded.sort_unstable();
    assert_eq!(uploaded, vec![1, 2]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn global_semaphore_and_byte_budget_respected() {
    // 3 concurrent files * 3 parts * 20 MiB = 180 MiB potential, but global budget is 96 MiB
    // so at most 4 parts (80 MiB) can be in flight at once, and connections <= 8.
    let part_bytes = 20 * 1024 * 1024;
    let remote = Arc::new(ParallelFakeRemote::new(part_bytes));
    let store = Arc::new(CheckpointMemStore::default());
    let (_fx, sid, service) = make_service(store, remote.clone(), 60 * 1024 * 1024).await;
    let mut ids = Vec::new();
    for i in 0..3 {
        let adm = service
            .enqueue_upload(
                &sid,
                UploadInput {
                    request_id: format!("req-{i}"),
                    grants: vec![SourceGrantId(format!("g-{i}"))],
                    target: None,
                },
            )
            .await
            .unwrap();
        ids.push(upload_id(&adm));
    }
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let snap = service.snapshot(&sid).await.unwrap();
            if ids.iter().all(|tid| {
                snap.tasks
                    .iter()
                    .any(|t| &t.transfer_id == tid && t.state == TransferState::Completed)
            }) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("all 3 uploads must complete");
    assert!(remote.max_in_flight.load(SeqCst) <= MAX_GLOBAL_UPLOAD_CONNECTIONS);
    assert!(remote.max_in_flight_bytes.load(SeqCst) <= MAX_GLOBAL_UPLOAD_IN_FLIGHT_BYTES);
    assert!(remote.max_in_flight_bytes.load(SeqCst) > 20 * 1024 * 1024);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn failed_part_retries_without_restarting_file_and_invalid_part_order_restarts_session() {
    let part_bytes = 1024 * 1024;
    let remote = Arc::new(ParallelFakeRemote::new(part_bytes));
    remote.fail_part_two_remaining.store(2, SeqCst);
    let store = Arc::new(CheckpointMemStore::default());
    let (_fx, sid, service) = make_service(store, remote.clone(), 3 * 1024 * 1024).await;
    let mut events = service.subscribe(&sid).await.unwrap();
    let adm = service
        .enqueue_upload(
            &sid,
            UploadInput {
                request_id: "req-retry".into(),
                grants: vec![SourceGrantId("g-retry".into())],
                target: None,
            },
        )
        .await
        .unwrap();
    let tid = upload_id(&adm);
    wait_state(&mut events, &tid, TransferState::Completed).await;
    assert_eq!(
        remote.init_calls.load(SeqCst),
        1,
        "failed part must retry without restarting the file"
    );

    let remote2 = Arc::new(ParallelFakeRemote::new(part_bytes));
    remote2.reject_first_complete.store(true, SeqCst);
    let store2 = Arc::new(CheckpointMemStore::default());
    let (_fx2, sid2, service2) = make_service(store2, remote2.clone(), 2 * 1024 * 1024).await;
    let mut events2 = service2.subscribe(&sid2).await.unwrap();
    let adm2 = service2
        .enqueue_upload(
            &sid2,
            UploadInput {
                request_id: "req-restart".into(),
                grants: vec![SourceGrantId("g-restart".into())],
                target: None,
            },
        )
        .await
        .unwrap();
    let tid2 = upload_id(&adm2);
    wait_state(&mut events2, &tid2, TransferState::Completed).await;
    assert_eq!(remote2.abort_calls.load(SeqCst), 1);
    assert_eq!(remote2.init_calls.load(SeqCst), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn persistent_checkpoint_resumes_only_missing_parts_and_cancellation_stops_in_flight() {
    let store = Arc::new(CheckpointMemStore::default());
    let (tx, mut rx) = mpsc::unbounded_channel();
    let notify = Arc::new(Notify::new());
    let mut remote = ParallelFakeRemote::new(1024 * 1024);
    remote.hold_parts = Some((tx, Arc::clone(&notify)));
    let remote = Arc::new(remote);

    let (_fx, sid, service) = make_service(
        Arc::clone(&store) as Arc<dyn TransferStore>,
        Arc::clone(&remote) as Arc<dyn UploadRemote>,
        4 * 1024 * 1024,
    )
    .await;
    let adm = service
        .enqueue_upload(
            &sid,
            UploadInput {
                request_id: "req-cancel".into(),
                grants: vec![SourceGrantId("g-cancel".into())],
                target: None,
            },
        )
        .await
        .unwrap();
    let tid = upload_id(&adm);

    // Wait for a part to enter put_multipart_part, then cancel to stop in-flight parts.
    let _ = rx.recv().await.unwrap();
    service
        .control(&sid, ControlAction::Cancel, vec![tid.clone()])
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let snap = service.snapshot(&sid).await.unwrap();
            if snap.tasks.iter().all(|t| t.transfer_id != tid) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("cancelled upload must be removed promptly");

    // Simulated restart: store has a paused upload with parts 1 & 3 persisted.
    let store2 = Arc::new(CheckpointMemStore::default());
    let remote2 = Arc::new(ParallelFakeRemote::new(1024 * 1024));
    let (_fx2, sid2, service2) = make_service(
        Arc::clone(&store2) as Arc<dyn TransferStore>,
        Arc::clone(&remote2) as Arc<dyn UploadRemote>,
        4 * 1024 * 1024,
    )
    .await;
    let mut events2 = service2.subscribe(&sid2).await.unwrap();
    let adm2 = service2
        .enqueue_upload(
            &sid2,
            UploadInput {
                request_id: "req-resume".into(),
                grants: vec![SourceGrantId("g-resume".into())],
                target: None,
            },
        )
        .await
        .unwrap();
    let tid2 = upload_id(&adm2);
    service2
        .control(&sid2, ControlAction::Pause, vec![tid2.clone()])
        .await
        .unwrap();
    wait_state(&mut events2, &tid2, TransferState::Paused).await;
    store2
        .save_upload_multipart_session(&tid2, "uid-prev", "rf-prev", 1024 * 1024)
        .unwrap();
    store2
        .record_upload_multipart_part(&tid2, 1, "\"e1\"", 1024 * 1024)
        .unwrap();
    store2
        .record_upload_multipart_part(&tid2, 3, "\"e3\"", 2 * 1024 * 1024)
        .unwrap();
    drop(service2);

    let remote3 = Arc::new(ParallelFakeRemote::new(1024 * 1024));
    let (_fx3, sid3, service3) = make_service(
        Arc::clone(&store2) as Arc<dyn TransferStore>,
        Arc::clone(&remote3) as Arc<dyn UploadRemote>,
        4 * 1024 * 1024,
    )
    .await;
    let mut events3 = service3.subscribe(&sid3).await.unwrap();
    service3
        .control(&sid3, ControlAction::Resume, vec![tid2.clone()])
        .await
        .unwrap();
    wait_state(&mut events3, &tid2, TransferState::Completed).await;
    assert_eq!(remote3.resumed_calls.load(SeqCst), 1);
    let mut uploaded = remote3.uploaded_parts.lock().unwrap().clone();
    uploaded.sort_unstable();
    assert_eq!(uploaded, vec![2, 4], "only missing parts must be uploaded");
    assert!(
        store2
            .load_upload_multipart_checkpoint(&tid2)
            .unwrap()
            .is_none(),
        "checkpoint must be cleared on completion"
    );
}
