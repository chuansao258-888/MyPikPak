#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "trf_common/mod.rs"]
mod trf_common;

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
