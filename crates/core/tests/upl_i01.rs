#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! TRF-U05 (a): the whole-file PUT retries transient failures in the worker
//! (1/2/4/8 s), observes stop during the backoff, and maps an exhausted
//! drive timeout to the retryable network code (I-06).

#[path = "trf_common/mod.rs"]
mod trf_common;

use std::sync::atomic::Ordering::Relaxed;

use mypikpak_core::transfers::ControlAction;
use mypikpak_domain::{error::DomainError, transfers::TransferState};
use trf_common::{Env, RecoveryRemote, Server, plan_whole, wait_state_long};

#[tokio::test(start_paused = true)]
async fn upl_i01_whole_put_retries_transient_then_succeeds() {
    // First PUT fails `NetworkFailed`, the retried PUT lands: Completed with
    // exactly two PUTs and one create.
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    let remote = RecoveryRemote::new(
        server.clone(),
        env.store.clone(),
        env.clock.clone(),
        plan_whole(),
        false,
    );
    remote
        .whole_errors
        .lock()
        .unwrap()
        .push_back(DomainError::NetworkFailed);
    let service = env.attach(remote.clone());
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let task = env.admit(&service, "req-i01-a").await;
    let done = wait_state_long(&mut stream, &task, TransferState::Completed).await;
    assert_eq!(done.transferred_bytes, trf_common::SIZE);
    assert_eq!(remote.whole_puts.load(Relaxed), 2, "exactly two PUTs");
    assert_eq!(server.creates(), 1, "the retry never re-creates");
    assert_eq!(env.row(&task).error, None);
}

#[tokio::test(start_paused = true)]
async fn upl_i01_whole_put_retry_stops_on_pause() {
    // The backoff sleep is raced against stop: a Pause during the sleep stops
    // the worker before any re-PUT, and the row parks.
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    let remote = RecoveryRemote::new(
        server.clone(),
        env.store.clone(),
        env.clock.clone(),
        plan_whole(),
        false,
    );
    remote
        .whole_errors
        .lock()
        .unwrap()
        .push_back(DomainError::NetworkFailed);
    let service = env.attach(remote.clone());
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let task = env.admit(&service, "req-i01-b").await;
    // Wait until the first PUT has gone out and failed (backoff running).
    for _ in 0..500 {
        if remote.whole_puts.load(Relaxed) >= 1 {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(remote.whole_puts.load(Relaxed), 1);
    assert_eq!(env.control(&service, ControlAction::Pause, &task).await, 0);
    wait_state_long(&mut stream, &task, TransferState::Paused).await;
    tokio::time::advance(std::time::Duration::from_secs(60)).await;
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    assert_eq!(
        remote.whole_puts.load(Relaxed),
        1,
        "the pause cancelled the retry"
    );
    assert_eq!(env.row(&task).state, TransferState::Paused);
    // The paused row resumes and completes.
    assert_eq!(env.control(&service, ControlAction::Resume, &task).await, 0);
    wait_state_long(&mut stream, &task, TransferState::Completed).await;
}

#[tokio::test(start_paused = true)]
async fn upl_pr11_whole_put_400_is_file_failed_not_retried() {
    // UPL-PR-11: a definite rejection (provider-mapped FileFailed) is never
    // retried in the worker and never re-queued automatically.
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    let remote = RecoveryRemote::new(
        server.clone(),
        env.store.clone(),
        env.clock.clone(),
        plan_whole(),
        false,
    );
    remote
        .whole_errors
        .lock()
        .unwrap()
        .push_back(DomainError::FileFailed);
    let service = env.attach(remote.clone());
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let task = env.admit(&service, "req-i01-c").await;
    let failed = wait_state_long(&mut stream, &task, TransferState::Failed).await;
    assert_eq!(failed.error_code.as_deref(), Some("file_failed"));
    assert_eq!(remote.whole_puts.load(Relaxed), 1, "no worker retry");
    // No automatic chain for a definite failure.
    tokio::time::advance(std::time::Duration::from_secs(120)).await;
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    assert_eq!(remote.whole_puts.load(Relaxed), 1);
    assert_eq!(env.row(&task).state, TransferState::Failed);
    // And a manual Retry is refused for file_failed.
    assert_eq!(env.control(&service, ControlAction::Retry, &task).await, 1);
}

fn attempt_gaps_secs(times: &[tokio::time::Instant]) -> Vec<u64> {
    times
        .windows(2)
        .map(|pair| pair[1].saturating_duration_since(pair[0]).as_secs())
        .collect()
}

#[tokio::test(start_paused = true)]
async fn retry_policy_upload_whole() {
    // Transient-only classification with the legacy 1/2/4/8 s sequence, 5
    // attempts total; RateLimited follows the same backoff (no Retry-After).
    let env = Env::new(trf_common::SIZE).await;
    let remote = RecoveryRemote::new(
        Server::new(),
        env.store.clone(),
        env.clock.clone(),
        plan_whole(),
        false,
    );
    {
        let mut errors = remote.whole_errors.lock().unwrap();
        for error in [
            DomainError::NetworkFailed,
            DomainError::RateLimited,
            DomainError::DriveTimeout,
            DomainError::RateLimited,
        ] {
            errors.push_back(error);
        }
    }
    let service = env.attach(remote.clone());
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let task = env.admit(&service, "req-policy-whole").await;
    let done = wait_state_long(&mut stream, &task, TransferState::Completed).await;
    assert_eq!(done.transferred_bytes, trf_common::SIZE);
    assert_eq!(remote.whole_puts.load(Relaxed), 5);
    let times = remote.whole_attempt_at.lock().unwrap().clone();
    assert_eq!(attempt_gaps_secs(&times), vec![1, 2, 4, 8]);
    assert_eq!(
        times
            .last()
            .unwrap()
            .saturating_duration_since(times[0])
            .as_secs(),
        15,
        "the backoff is the legacy sequence with no added delay"
    );

    // A definite rejection is not retried (single attempt, no backoff).
    let env = Env::new(trf_common::SIZE).await;
    let remote = RecoveryRemote::new(
        Server::new(),
        env.store.clone(),
        env.clock.clone(),
        plan_whole(),
        false,
    );
    remote
        .whole_errors
        .lock()
        .unwrap()
        .push_back(DomainError::FileFailed);
    let service = env.attach(remote.clone());
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let task = env.admit(&service, "req-policy-whole-final").await;
    let failed = wait_state_long(&mut stream, &task, TransferState::Failed).await;
    assert_eq!(failed.error_code.as_deref(), Some("file_failed"));
    assert_eq!(remote.whole_puts.load(Relaxed), 1);
    assert_eq!(remote.whole_attempt_at.lock().unwrap().len(), 1);
}
