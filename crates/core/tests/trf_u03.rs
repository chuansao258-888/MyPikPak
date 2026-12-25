#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "trf_common/mod.rs"]
mod trf_common;

use mypikpak_core::transfers::TransferEvent;
use mypikpak_domain::transfers::TransferState;
use trf_common::{Env, RecoveryRemote, Server, plan_parts, wait_state};

/// TRF-U03: hashing bytes are a view projection only. One released part
/// persists exactly that part's size, and the row after hashing is not the
/// file size.
#[tokio::test]
async fn trf_u03_hash_progress_not_persisted_as_upload_bytes() {
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    let remote = RecoveryRemote::new(
        server.clone(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        true,
    );
    // Parts 2..4 park, so the state after exactly one ack is observable.
    remote.hold_parts(&[2, 3, 4]);
    let service = env.attach(remote.clone());
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let task = env.admit(&service, "req-u03").await;

    // Exactly one part is acknowledged and recorded; the rest stay parked.
    assert_eq!(env.wait_done_parts(&task, 1).await.len(), 1);

    // The hashing phase is over: the row shows confirmed bytes only.
    let view = env
        .wait_view(&service, &task, trf_common::PART_BYTES as u64)
        .await;
    assert_eq!(view.transferred_bytes, trf_common::PART_BYTES as u64);
    assert_ne!(view.transferred_bytes, trf_common::SIZE);
    assert_eq!(view.total_bytes, Some(trf_common::SIZE));

    remote.release_parts();
    wait_state(&mut stream, &task, TransferState::Completed).await;
    assert_eq!(env.row(&task).bytes, trf_common::SIZE);
}

#[tokio::test]
async fn lc31_upload_view_distinguishes_hashing_from_uploading() {
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    let remote = RecoveryRemote::new(
        server,
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        true,
    );
    remote.hold_parts(&[1, 2, 3, 4]);
    let service = env.attach(remote.clone());
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let (entered, release) = env.source.park();
    let task = env.admit(&service, "req-lc31").await;
    entered.await.unwrap();

    // While parked at the start of hashing, the view exposes `hashing == true`
    // with no speed.
    let mut hashing_view = None;
    for _ in 0..100 {
        let view = env.snapshot(&service, &task).await.unwrap();
        if view.upload.as_ref().is_some_and(|u| u.hashing) {
            hashing_view = Some(view);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    let hashing_view = hashing_view.expect("expected hashing view while source parked");
    assert_eq!(hashing_view.state, TransferState::Running);
    assert!(hashing_view.speed_bytes_per_sec.is_none());

    // Resuming hashing emits progress with `hashing == true` and no speed, then
    // once hashing finishes `hashing` flips to `false` immediately with
    // confirmed upload bytes (0 before part 1 finishes).
    drop(release);
    let mut saw_hashed_bytes = false;
    let mut uploading_view = None;
    for _ in 0..100 {
        if let Ok(Some(TransferEvent::Delta {
            update: mypikpak_core::transfers::TransferUpdate::Task(view),
            ..
        })) = tokio::time::timeout(std::time::Duration::from_millis(50), stream.recv()).await
            && view.transfer_id == task
            && let Some(upload) = view.upload.as_ref()
        {
            if upload.hashing && view.transferred_bytes > 0 {
                assert!(view.speed_bytes_per_sec.is_none());
                saw_hashed_bytes = true;
            } else if !upload.hashing && saw_hashed_bytes && view.transferred_bytes == 0 {
                uploading_view = Some(view);
                break;
            }
        }
    }
    assert!(saw_hashed_bytes, "expected hashing progress delta");
    let uploading_view = uploading_view.expect("expected delta clearing hashing before part 1");
    assert_eq!(uploading_view.state, TransferState::Running);
    assert_eq!(uploading_view.transferred_bytes, 0);

    remote.release_parts();
    wait_state(&mut stream, &task, TransferState::Completed).await;
    let done = env.snapshot(&service, &task).await.unwrap();
    assert!(!done.upload.unwrap().hashing);
}
