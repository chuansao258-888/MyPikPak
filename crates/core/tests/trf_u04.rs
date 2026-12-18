#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "trf_common/mod.rs"]
mod trf_common;

use std::sync::atomic::Ordering::Relaxed;

use mypikpak_core::transfers::ControlAction;
use mypikpak_domain::transfers::TransferState;
use trf_common::{Env, RecoveryRemote, Server, plan_parts, wait_state, wait_state_long};

/// TRF-U04: a retryable part failure keeps the persisted multipart breakpoint,
/// so the resumed run schedules only the parts that are missing. TRF-U05 (b)
/// moved part backoff to 1/2/4/8/16 s, so the run drives a paused clock.
#[tokio::test(start_paused = true)]
async fn trf_u04_retry_after_network_failure_keeps_multipart_parts() {
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    let remote = RecoveryRemote::new(
        server.clone(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        true,
    );
    remote.drop_part_numbers.lock().unwrap().insert(2);
    let service = env.attach(remote.clone());
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let task = env.admit(&service, "req-u04-a").await;

    let failed = wait_state_long(&mut stream, &task, TransferState::Failed).await;
    assert_eq!(failed.error_code.as_deref(), Some("network_failed"));
    let done = remote.uploaded.lock().unwrap().clone();
    assert_eq!(done.len(), 3, "parts 1, 3 and 4 landed: {done:?}");
    let before = env.row(&task);
    let confirmed = 3 * trf_common::PART_BYTES as u64;
    assert_eq!(before.bytes, confirmed);
    assert_eq!(env.done_parts(&task).len(), 3);

    remote.drop_part_numbers.lock().unwrap().clear();
    remote.uploaded.lock().unwrap().clear();
    // The one missing part parks, so the retry decision is observable.
    remote.hold_parts(&[2]);
    assert_eq!(env.control(&service, ControlAction::Retry, &task).await, 0);
    // The breakpoint survived the retry decision.
    assert_eq!(env.row(&task).bytes, confirmed);
    remote.release_parts();
    wait_state_long(&mut stream, &task, TransferState::Completed).await;

    assert_eq!(remote.resumed(), 1, "the stored breakpoint is resumed");
    assert_eq!(
        *remote.uploaded.lock().unwrap(),
        vec![2],
        "only the missing part is scheduled"
    );
    assert_eq!(server.creates(), 1);
    assert_eq!(env.row(&task).bytes, trf_common::SIZE);
}

/// TRF-U04: only a rejected checkpoint throws the breakpoints away.
#[tokio::test]
async fn trf_u04_retry_after_checkpoint_rejected_resets() {
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    let remote = RecoveryRemote::new(
        server.clone(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    let service = env.attach(remote.clone());
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let (entered, release) = remote.gate_part();
    let task = env.admit(&service, "req-u04-b").await;
    entered.await.unwrap();
    // Part 2 parks, so the rejection lands at a known breakpoint.
    remote.hold_parts(&[2]);
    drop(release);
    let record = env.wait_bytes(&task, trf_common::PART_BYTES as u64).await;
    assert_eq!(record.bytes, trf_common::PART_BYTES as u64);
    remote.reject_parts.store(true, Relaxed);
    remote.release_parts();
    let failed = wait_state(&mut stream, &task, TransferState::Failed).await;
    assert_eq!(failed.error_code.as_deref(), Some("checkpoint_rejected"));

    remote.reject_parts.store(false, Relaxed);
    remote.offsets.lock().unwrap().clear();
    remote.hold_parts(&[1]);
    assert_eq!(env.control(&service, ControlAction::Retry, &task).await, 0);
    assert_eq!(env.row(&task).bytes, 0, "the rejected breakpoint is reset");
    remote.release_parts();
    wait_state(&mut stream, &task, TransferState::Completed).await;
    assert_eq!(
        *remote.offsets.lock().unwrap(),
        [0, 65536, 131072, 196608],
        "the upload restarts from the beginning"
    );
}
