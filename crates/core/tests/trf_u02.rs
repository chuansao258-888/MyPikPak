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
use mypikpak_domain::transfers::{TransferId, TransferState};
use trf_common::{Env, RecoveryRemote, Server, plan_parts, wait_state};

/// TRF-U02 steps 3-4: a create the server accepted before the restart is
/// settled by its own reference; the write is never replayed.
#[tokio::test]
async fn trf_u02_restart_after_accepted_create_does_not_create_again() {
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    let first = RecoveryRemote::new(
        server.clone(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    let service = env.attach(first.clone());
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let (entered, release) = first.gate_part();
    let task = env.admit(&service, "req-u02-a").await;
    entered.await.unwrap();
    assert_eq!(env.control(&service, ControlAction::Pause, &task).await, 0);
    drop(release);
    wait_state(&mut stream, &task, TransferState::Paused).await;
    let paused = env.row(&task);
    assert!(paused.create_issued);
    assert!(paused.remote_file_id.is_some());
    assert!(paused.receipt.is_none());
    assert_eq!(server.creates(), 1);

    // The process exits: a fresh service with a fresh remote, no live session.
    let second = RecoveryRemote::new(
        server.clone(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    let resumed = env.attach(second.clone());
    let mut reopened = resumed.subscribe(&env.sid).await.unwrap();
    let recovered = wait_state(&mut reopened, &task, TransferState::Paused).await;
    assert!(recovered.upload.unwrap().source_reverify_required);
    assert_eq!(env.control(&resumed, ControlAction::Resume, &task).await, 0);
    let done = wait_state(&mut reopened, &task, TransferState::Completed).await;
    assert_eq!(server.creates(), 1, "the accepted create is never replayed");
    assert!(
        second.uploaded.lock().unwrap().is_empty(),
        "no part is uploaded after the reconcile"
    );
    assert_eq!(done.transferred_bytes, trf_common::SIZE);
    let record = env.row(&task);
    assert_eq!(
        record.receipt.expect("confirmed receipt").final_name,
        "remote.bin"
    );
    assert!(!record.create_issued);
}

/// TRF-U02 step 4: the persisted id is what confirms the upload.
#[tokio::test]
async fn trf_u02_restart_with_remote_ref_confirms_by_id() {
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    let first = RecoveryRemote::new(
        server.clone(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    let service = env.attach(first.clone());
    let (entered, release) = first.gate_part();
    let task = env.admit(&service, "req-u02-b").await;
    entered.await.unwrap();
    env.control(&service, ControlAction::Pause, &task).await;
    drop(release);
    wait_for(&env, &task, TransferState::Paused).await;
    let named = env.row(&task).remote_file_id.expect("saved reference");
    assert!(server.entries.lock().unwrap().contains(&named));

    let second = RecoveryRemote::new(
        server.clone(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    let resumed = env.attach(second.clone());
    env.control(&resumed, ControlAction::Resume, &task).await;
    wait_for(&env, &task, TransferState::Completed).await;

    assert_eq!(server.by_ref_reads(), 1, "one read settles by the saved id");
    assert_eq!(server.creates(), 1);
    let record = env.row(&task);
    assert_eq!(record.receipt.expect("receipt").remote_entry_id.0, named);
    assert_eq!(record.bytes, trf_common::SIZE);
    assert!(!record.create_issued);
    assert!(!second.intent_at_probe.load(Relaxed));
}

/// TRF-U02 step 2: without a recorded intent nothing was created, so the
/// restart probes like any fresh run.
#[tokio::test]
async fn trf_u02_restart_without_intent_probes_normally() {
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    let first = RecoveryRemote::new(
        server.clone(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    let service = env.attach(first.clone());
    let (entered, release) = env.source.park();
    let task = env.admit(&service, "req-u02-c").await;
    entered.await.unwrap();
    assert_eq!(env.control(&service, ControlAction::Pause, &task).await, 0);
    // The parked hashing loop observes the stop as soon as it is released.
    drop(release);
    wait_for(&env, &task, TransferState::Paused).await;
    let paused = env.row(&task);
    assert!(!paused.create_issued, "no intent without a create write");
    assert!(paused.remote_file_id.is_none());
    assert_eq!(server.creates(), 0);

    let second = RecoveryRemote::new(
        server.clone(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    let resumed = env.attach(second.clone());
    assert_eq!(env.control(&resumed, ControlAction::Resume, &task).await, 0);
    wait_for(&env, &task, TransferState::Completed).await;
    assert_eq!(server.creates(), 1, "the probe runs as on a fresh attempt");
    assert_eq!(server.by_ref_reads(), 0, "no reconcile without an intent");
    assert!(second.intent_at_probe.load(Relaxed));
}

/// TRF-U02 step 5 (TRF-U05 (c) revision, UPL-PR-1): an issued create with no
/// nameable reference no longer poisons the task. The fresh probe settles by
/// the provider's by-name confirmation when the entry exists (covered in
/// `upl_i02_fresh_probe_confirms_existing_complete_child_by_name`), and here
/// creates exactly one new entry and completes.
#[tokio::test]
async fn trf_u02_restart_with_intent_but_no_reference_reprobes_after_lookup() {
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    let first = RecoveryRemote::new(
        server.clone(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    // The create landed but named nothing the store could keep.
    first.report_ref.store(false, Relaxed);
    let service = env.attach(first.clone());
    let (entered, release) = first.gate_part();
    let task = env.admit(&service, "req-u02-d").await;
    entered.await.unwrap();
    env.control(&service, ControlAction::Pause, &task).await;
    drop(release);
    wait_for(&env, &task, TransferState::Paused).await;
    let paused = env.row(&task);
    assert!(paused.create_issued);
    assert!(paused.remote_file_id.is_none() && paused.remote_task_id.is_none());
    assert_eq!(server.creates(), 1);

    let second = RecoveryRemote::new(
        server.clone(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    second.report_ref.store(false, Relaxed);
    let resumed = env.attach(second.clone());
    assert_eq!(env.control(&resumed, ControlAction::Resume, &task).await, 0);
    wait_for(&env, &task, TransferState::Completed).await;
    assert_eq!(
        server.creates(),
        2,
        "the unresolved attempt allows exactly one fresh create"
    );
    assert_eq!(server.by_ref_reads(), 0, "nothing to settle by id");
    let done = env.row(&task);
    assert_eq!(done.error, None);
    assert!(done.receipt.is_some());
    assert!(!done.create_issued);
}

async fn wait_for(env: &Env, task: &TransferId, state: TransferState) {
    for _ in 0..1_000 {
        if env.row(task).state == state {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    panic!("task never reached {state:?}");
}
