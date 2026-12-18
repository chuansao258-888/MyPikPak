#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! TRF-U06 (I-06): `drive_timeout` is a first-class transient upload code and
//! `outcome_unknown` becomes retryable — a Retry reconciles first and only an
//! unconfirmed row re-runs.

#[path = "trf_common/mod.rs"]
mod trf_common;

use std::sync::atomic::Ordering::Relaxed;

use mypikpak_core::transfers::ControlAction;
use mypikpak_domain::{error::DomainError, transfers::TransferState};
use trf_common::{Env, RecoveryRemote, Server, plan_whole, wait_state_long};

#[tokio::test(start_paused = true)]
async fn upl_i06_retry_accepts_outcome_unknown_and_drive_timeout() {
    // Half 1 — outcome_unknown: the ambiguous row is retryable and the first
    // thing it does is reconcile; a confirmable answer completes without a
    // second PUT.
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
        .push_back(DomainError::OutcomeUnknown);
    let service = env.attach(remote.clone());
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let task = env.admit(&service, "req-i06-a").await;
    let failed = wait_state_long(&mut stream, &task, TransferState::Failed).await;
    assert_eq!(failed.error_code.as_deref(), Some("outcome_unknown"));
    assert_eq!(env.control(&service, ControlAction::Retry, &task).await, 0);
    let done = wait_state_long(&mut stream, &task, TransferState::Completed).await;
    assert_eq!(done.transferred_bytes, trf_common::SIZE);
    assert_eq!(
        remote.whole_puts.load(Relaxed),
        1,
        "the Retry completed by reconcile, not by re-uploading"
    );
    assert_eq!(remote.result_reads.load(Relaxed), 1);

    // Half 2 — drive_timeout: a create that times out against the drive
    // settles as `drive_timeout` (never a terminal code) and Retry accepts it.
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
        .probe_errors
        .lock()
        .unwrap()
        .push_back(DomainError::DriveTimeout);
    let service = env.attach(remote.clone());
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let task = env.admit(&service, "req-i06-b").await;
    for _ in 0..4_000 {
        if env.row(&task).state == TransferState::Failed {
            break;
        }
        trf_common::tick(50).await;
    }
    let row = env.row(&task);
    assert_eq!(
        row.error.as_deref(),
        Some("drive_timeout"),
        "the row shows the drive timeout code"
    );
    // Retry accepts it (skipped == 0) and the row re-runs and lands.
    assert_eq!(env.control(&service, ControlAction::Retry, &task).await, 0);
    let done = wait_state_long(&mut stream, &task, TransferState::Completed).await;
    assert_eq!(done.transferred_bytes, trf_common::SIZE);
    assert_eq!(done.error_code, None);
    assert_eq!(
        remote.probe_writes.load(Relaxed),
        2,
        "one fresh create after the timeout"
    );
    assert_eq!(remote.whole_puts.load(Relaxed), 1);
}
