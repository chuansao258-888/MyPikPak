#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! TRF-U05 (f): engine-level automatic re-queue (5/15/45 s, max 3, UPL-PR-4)
//! and the single automatic reconcile of an ambiguous run.

#[path = "trf_common/mod.rs"]
mod trf_common;

use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use mypikpak_core::transfers::ControlAction;
use mypikpak_domain::{
    error::DomainError,
    transfers::{TransferId, TransferState, UploadTaskRecord},
};
use trf_common::{Env, RecoveryRemote, Server, plan_parts, plan_whole, wait_state_long};

async fn wait_row(env: &Env, task: &TransferId, state: TransferState) -> UploadTaskRecord {
    for _ in 0..4_000 {
        let row = env.row(task);
        if row.state == state {
            return row;
        }
        trf_common::tick(50).await;
    }
    panic!("row never reached {state:?}");
}

async fn settle_clock(seconds: u64) {
    for _ in 0..(seconds / 30).max(1) {
        trf_common::tick(30_000).await;
    }
}

#[tokio::test(start_paused = true)]
async fn trf_u05_auto_retry_max_three_then_stays_failed() {
    // Parts 1/3/4 land, part 2 keeps failing: 5/15/45 s re-queues only, then
    // the row stays `Failed(network_failed)` with the breakpoint intact.
    let env = Env::new(trf_common::SIZE).await;
    env.store.delay_saves(Duration::from_millis(10));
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
    let task = env.admit(&service, "req-u05-max").await;

    let failed = wait_state_long(&mut stream, &task, TransferState::Failed).await;
    assert_eq!(failed.error_code.as_deref(), Some("network_failed"));
    assert_eq!(env.done_parts(&task).len(), 3, "breakpoint after run 1");
    assert_eq!(remote.resumed(), 0);

    // The chain: three timed re-queues, each resuming only part 2. Wait on
    // each rerun's Failed event (emitted after its durable Failed write) so the
    // paused clock advances only while the engine is idle, instead of jumping
    // a fixed virtual horizon ahead of real blocking store writes.
    for _ in 0..3 {
        wait_state_long(&mut stream, &task, TransferState::Failed).await;
    }
    assert_eq!(remote.resumed(), 3, "5/15/45 s only — three automatic runs");
    assert_eq!(
        env.row(&task).error.as_deref(),
        Some("network_failed"),
        "the fourth failure stays Failed"
    );
    assert_eq!(
        env.row(&task).bytes,
        3 * trf_common::PART_BYTES as u64,
        "confirmed bytes survive the chain"
    );
    // Nothing arms after the budget.
    settle_clock(3_600).await;
    assert_eq!(remote.resumed(), 3);
    assert_eq!(env.row(&task).state, TransferState::Failed);
}

#[tokio::test(start_paused = true)]
async fn trf_u05_auto_retry_dropped_after_remove() {
    // Remove inside the armed window: the delayed command finds no row and
    // dies without a panic; no hidden re-run happens.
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
    let task = env.admit(&service, "req-u05-remove").await;
    wait_state_long(&mut stream, &task, TransferState::Failed).await;

    service
        .remove(&env.sid, vec![task.clone()], false)
        .await
        .unwrap();
    settle_clock(3_600).await;
    assert_eq!(remote.resumed(), 0, "the armed retry was dropped");
    assert!(
        service
            .snapshot(&env.sid)
            .await
            .unwrap()
            .tasks
            .iter()
            .all(|view| view.transfer_id != task),
        "the removed row never came back"
    );
}

#[tokio::test(start_paused = true)]
async fn trf_u05_auto_retry_dropped_after_logout() {
    // Logout changes the session epoch: the armed retry is dropped even while
    // the persisted row stays Failed.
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
    let task = env.admit(&service, "req-u05-logout").await;
    wait_state_long(&mut stream, &task, TransferState::Failed).await;

    env.logout().await;
    settle_clock(3_600).await;
    assert_eq!(remote.resumed(), 0, "the stale-epoch retry was dropped");
    assert_eq!(env.row(&task).state, TransferState::Failed);
    assert_eq!(env.row(&task).error.as_deref(), Some("network_failed"));
}

#[tokio::test(start_paused = true)]
async fn upl_i03_auto_retry_cancelled_by_pause_or_remove() {
    // Pause first: the automatic re-queue that fires while the row is Paused
    // is dropped (only Failed rows re-queue).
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
    let task = env.admit(&service, "req-u05-pause").await;
    wait_state_long(&mut stream, &task, TransferState::Failed).await;
    // Stop the retry chain before its timer: retry manually once (the row
    // leaves Failed), park run 2's part, pause it, and the older armed
    // command (attempt A1) must not resurrect the row (TRF-U05 f drop rules).
    remote.hold_parts(&[2]);
    assert_eq!(env.control(&service, ControlAction::Retry, &task).await, 0);
    for _ in 0..2_000 {
        if env.row(&task).state == TransferState::Running {
            break;
        }
        trf_common::tick(10).await;
    }
    assert_eq!(env.control(&service, ControlAction::Pause, &task).await, 0);
    wait_row(&env, &task, TransferState::Paused).await;
    let attempts = remote.part_attempts.lock().unwrap().len();
    settle_clock(3_600).await;
    assert_eq!(
        remote.part_attempts.lock().unwrap().len(),
        attempts,
        "no automatic run started while the row was paused"
    );
    assert_eq!(env.row(&task).state, TransferState::Paused);
}

#[tokio::test(start_paused = true)]
async fn trf_u05_auto_reconcile_once_for_outcome_unknown() {
    // One ambiguous run gets exactly one automatic reconcile after 10 s; the
    // confirmable answer settles the row to Completed without a re-PUT.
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
    let task = env.admit(&service, "req-u05-reconcile").await;
    let failed = wait_state_long(&mut stream, &task, TransferState::Failed).await;
    assert_eq!(failed.error_code.as_deref(), Some("outcome_unknown"));
    assert_eq!(remote.result_reads.load(Relaxed), 0);

    let done = wait_row(&env, &task, TransferState::Completed).await;
    assert_eq!(done.error, None);
    assert!(done.receipt.is_some(), "reconcile confirms, never re-runs");
    assert_eq!(remote.result_reads.load(Relaxed), 1);
    assert_eq!(remote.whole_puts.load(Relaxed), 1);
    // And it is only ever once: more virtual time arms nothing new.
    settle_clock(3_600).await;
    assert_eq!(remote.result_reads.load(Relaxed), 1);
}

#[tokio::test(start_paused = true)]
async fn upl_i04_outcome_unknown_auto_reconciles_once() {
    // An unconfirmable automatic reconcile runs once and leaves the row on
    // `outcome_unknown`; the write is never replayed behind the row's back.
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    server.accepted.store(false, Relaxed);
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
    let task = env.admit(&service, "req-i04-once").await;
    wait_state_long(&mut stream, &task, TransferState::Failed).await;

    // Wait for the automatic reconcile to have run.
    for _ in 0..4_000 {
        if remote.result_reads.load(Relaxed) >= 1 {
            break;
        }
        trf_common::tick(50).await;
    }
    assert_eq!(remote.result_reads.load(Relaxed), 1);
    settle_clock(3_600).await;
    assert_eq!(
        remote.result_reads.load(Relaxed),
        1,
        "exactly one automatic reconcile per run"
    );
    assert_eq!(remote.whole_puts.load(Relaxed), 1);
    assert_eq!(env.row(&task).state, TransferState::Failed);
    assert_eq!(env.row(&task).error.as_deref(), Some("outcome_unknown"));
}
