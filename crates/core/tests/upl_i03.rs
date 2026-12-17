#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! TRF-U05 (b)/(f): upload parts back off 1/2/4/8/16 s (5 retries, the
//! download ceiling untouched, UPL-PR-3) and a network-failed run re-queues
//! automatically while keeping the persisted breakpoint (TRF-U04).

#[path = "trf_common/mod.rs"]
mod trf_common;

use mypikpak_domain::transfers::TransferState;
use trf_common::{Env, RecoveryRemote, Server, plan_parts, wait_state_long};

#[tokio::test(start_paused = true)]
async fn upl_i03_part_retries_with_long_backoff() {
    // Part 2 fails four times (backoff 1/2/4/8 s) and the fifth attempt
    // lands: the whole file completes without an engine re-queue.
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    let remote = RecoveryRemote::new(
        server.clone(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        true,
    );
    remote.fail_part_times.lock().unwrap().insert(2, 4);
    let service = env.attach(remote.clone());
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let task = env.admit(&service, "req-i03-a").await;
    let done = wait_state_long(&mut stream, &task, TransferState::Completed).await;
    assert_eq!(done.transferred_bytes, trf_common::SIZE);
    let attempts = remote
        .part_attempts
        .lock()
        .unwrap()
        .iter()
        .filter(|number| **number == 2)
        .count();
    assert_eq!(attempts, 5, "1 initial + 4 retried attempts");
    assert_eq!(
        remote.resumed(),
        0,
        "the in-worker backoff never restarts the run"
    );
    assert_eq!(server.creates(), 1);
}

#[tokio::test(start_paused = true)]
async fn upl_i03_engine_auto_requeues_network_failed_keeping_parts() {
    // Run 1 exhausts the in-worker part retries -> Failed(network_failed).
    // The engine re-queues once on its own timer; the resumed run uses the
    // persisted breakpoint and schedules only the missing part.
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    let remote = RecoveryRemote::new(
        server.clone(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        true,
    );
    // Part 2 fails exactly the whole in-worker budget: 1 + 5 attempts.
    remote.fail_part_times.lock().unwrap().insert(2, 6);
    let service = env.attach(remote.clone());
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let task = env.admit(&service, "req-i03-b").await;

    let failed = wait_state_long(&mut stream, &task, TransferState::Failed).await;
    assert_eq!(failed.error_code.as_deref(), Some("network_failed"));
    let done = env.done_parts(&task);
    assert_eq!(done.len(), 3, "parts 1, 3 and 4 stay on disk");
    let confirmed = 3 * trf_common::PART_BYTES as u64;
    assert_eq!(env.row(&task).bytes, confirmed);
    remote.uploaded.lock().unwrap().clear();

    // The automatic re-queue (5 s): the run resumes from the breakpoint.
    let done_view = wait_state_long(&mut stream, &task, TransferState::Completed).await;
    assert_eq!(done_view.transferred_bytes, trf_common::SIZE);
    assert_eq!(
        remote.resumed(),
        1,
        "one automatic re-queue resumed the parts"
    );
    assert_eq!(
        *remote.uploaded.lock().unwrap(),
        vec![2],
        "only the missing part is scheduled"
    );
    assert_eq!(server.creates(), 1, "the re-queue never re-creates");
    assert_eq!(env.row(&task).bytes, trf_common::SIZE);
}

#[tokio::test(start_paused = true)]
async fn retry_policy_upload_part() {
    // Part retry parity: 5 retries (6 attempts) with the legacy 1/2/4/8/16 s
    // sequence, then the run fails with the transient code and no re-queue
    // inside the worker (the engine arms its own timer separately).
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    let remote = RecoveryRemote::new(
        server.clone(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        true,
    );
    remote.fail_part_times.lock().unwrap().insert(2, 6);
    let service = env.attach(remote.clone());
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let task = env.admit(&service, "req-policy-part").await;
    let failed = wait_state_long(&mut stream, &task, TransferState::Failed).await;
    assert_eq!(failed.error_code.as_deref(), Some("network_failed"));
    let times: Vec<tokio::time::Instant> = remote
        .part_attempt_at
        .lock()
        .unwrap()
        .iter()
        .filter(|(part, _)| *part == 2)
        .map(|(_, at)| *at)
        .collect();
    assert_eq!(times.len(), 6, "one initial attempt plus five retries");
    let gaps: Vec<u64> = times
        .windows(2)
        .map(|pair| pair[1].saturating_duration_since(pair[0]).as_secs())
        .collect();
    assert_eq!(gaps, vec![1, 2, 4, 8, 16]);
    assert_eq!(remote.resumed(), 0, "no engine re-queue inside the worker");
}
