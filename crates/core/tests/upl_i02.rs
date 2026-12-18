#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! TRF-U02 step 5 revision (UPL-PR-1): a create that was issued but named
//! nothing recoverable allows a fresh probe after the restart instead of
//! poisoning the task with `OutcomeUnknown`.

#[path = "trf_common/mod.rs"]
mod trf_common;

use std::sync::atomic::Ordering::Relaxed;

use mypikpak_core::transfers::ControlAction;
use mypikpak_domain::transfers::TransferState;
use trf_common::{Env, RecoveryRemote, Server, plan_parts, plan_whole};

async fn wait_row(env: &Env, task: &mypikpak_domain::transfers::TransferId, state: TransferState) {
    for _ in 0..4_000 {
        if env.row(task).state == state {
            return;
        }
        trf_common::tick(50).await;
    }
    panic!("row never reached {state:?}");
}

#[tokio::test(start_paused = true)]
async fn upl_i02_create_issued_without_refs_allows_fresh_probe() {
    // Run 1: the create was durably issued but the session reported no
    // reference; the run is paused. Run 2 (fresh service): recovery must run
    // the probes again and complete, creating exactly one fresh entry.
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    let first = RecoveryRemote::new(
        server.clone(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    first.report_ref.store(false, Relaxed);
    let service = env.attach(first.clone());
    let (entered, release) = first.gate_part();
    let task = env.admit(&service, "req-i02-a").await;
    entered.await.unwrap();
    assert_eq!(env.control(&service, ControlAction::Pause, &task).await, 0);
    drop(release);
    wait_row(&env, &task, TransferState::Paused).await;
    let paused = env.row(&task);
    assert!(paused.create_issued);
    assert!(paused.remote_file_id.is_none() && paused.remote_task_id.is_none());
    assert_eq!(server.creates(), 1);

    // Restart: no live session, so the by-name probe path is what protects
    // the folder from duplicates (provider-side, upl_i02_fresh_probe_*).
    let second = RecoveryRemote::new(
        server.clone(),
        env.store.clone(),
        env.clock.clone(),
        plan_whole(),
        false,
    );
    let resumed = env.attach(second.clone());
    assert_eq!(env.control(&resumed, ControlAction::Resume, &task).await, 0);
    wait_row(&env, &task, TransferState::Completed).await;
    let done = env.row(&task);
    assert_eq!(server.creates(), 2, "the fresh probe re-creates once");
    assert_eq!(second.whole_puts.load(Relaxed), 1);
    assert_eq!(done.error, None);
    assert!(done.receipt.is_some());
    assert!(!done.create_issued);
}
