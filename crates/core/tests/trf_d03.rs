#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! TRF-D03 (audit #10): restart recovery keeps a Failed download Failed.

#[path = "transfer_common.rs"]
mod common;

use std::sync::Arc;

use common::{Fixture, view_of};
use mypikpak_core::transfers::{TransferService, ports::TransferStore};
use mypikpak_domain::{drive::EntryCategory, error::DomainError, transfers::TransferState};

const ACCOUNT: &str = "synthetic-a";

/// A fresh service over the same durable store: the restart path.
fn restart(f: &Fixture) -> Arc<TransferService> {
    TransferService::new(
        f.capability.clone(),
        f.session.clone(),
        Some(f.remote.clone()),
        Some(f.store.clone() as Arc<dyn TransferStore>),
        Arc::new(f.fs.clone()),
        f.clock.clone(),
        0,
    )
}

#[tokio::test]
async fn trf_d03_failed_download_survives_restart_with_error_code() {
    let f = Fixture::new();
    f.remote
        .add_file("e1", "flaky.bin", EntryCategory::Other, 1_024);
    f.remote
        .open_fail_once
        .lock()
        .unwrap()
        .insert("e1".into(), DomainError::NetworkFailed);
    let sid = f.login(ACCOUNT).await;
    let id = f
        .enqueue(&sid, "req-1", &["e1"])
        .await
        .unwrap()
        .accepted_transfer_ids[0]
        .clone();

    let failed = f.wait_state(&sid, &id, TransferState::Failed).await;
    assert_eq!(
        view_of(&failed, &id).error_code.as_deref(),
        Some("network_failed")
    );

    let service = restart(&f);
    let snapshot = service.snapshot(&sid).await.unwrap();
    let view = view_of(&snapshot, &id);
    assert_eq!(
        view.state,
        TransferState::Failed,
        "a failure is not turned into a restart pause"
    );
    assert_eq!(view.error_code.as_deref(), Some("network_failed"));
    assert_ne!(view.error_code.as_deref(), Some("restarted"));

    let row = f.store.task(&id).unwrap();
    assert_eq!(row.state, TransferState::Failed);
    assert_eq!(row.error_code.as_deref(), Some("network_failed"));
}
