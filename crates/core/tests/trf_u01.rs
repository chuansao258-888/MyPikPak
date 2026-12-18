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

use mypikpak_domain::transfers::TransferState;
use trf_common::{Env, Server, plan_parts, wait_state};

/// TRF-U01: the create intent is durable before the write goes out, and the
/// references it returned are persisted right after.
#[tokio::test]
async fn trf_u01_create_intent_persisted_before_probe() {
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    let remote = trf_common::RecoveryRemote::new(
        server.clone(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    let service = env.attach(remote.clone());
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let (entered, release) = remote.gate_part();
    let task = env.admit(&service, "req-u01").await;
    entered.await.unwrap();

    // The create write saw a durable intent and no reference yet.
    assert!(remote.intent_at_probe.load(Relaxed));
    assert!(!remote.refs_at_probe.load(Relaxed));
    assert_eq!(server.creates(), 1);

    let record = env.wait_refs(&task).await;
    assert!(record.create_issued);
    assert_eq!(
        record.remote_file_id.as_deref(),
        Some(record.operation.0.as_str())
    );
    assert_eq!(
        record.remote_task_id.as_deref(),
        Some(format!("task-{}", record.operation.0).as_str())
    );
    assert!(record.receipt.is_none());

    drop(release);
    wait_state(&mut stream, &task, TransferState::Completed).await;
    assert_eq!(server.creates(), 1);
    let done = env.row(&task);
    // TRF-U01 storage rule: a settled task no longer carries an intent.
    assert!(!done.create_issued);
    assert!(done.remote_file_id.is_none());
    assert!(done.remote_task_id.is_none());
}
