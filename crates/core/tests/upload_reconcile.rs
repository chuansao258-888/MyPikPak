#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod upload_common;

use std::{
    sync::atomic::Ordering::Relaxed,
    time::{Duration, Instant},
};

use mypikpak_core::transfers::{
    ControlAction,
    ports::{TransferStore, UploadPlan, UploadResult},
};
use mypikpak_domain::transfers::TransferState;
use upload_common::{UploadFixture, id, wait_state};

/// TRF-U05 (f) / TRF-U06: an ambiguous finalization settles
/// `outcome_unknown`, gets exactly ONE automatic reconcile, never re-sends
/// bytes, and a later confirmation — through the automatic path's row or a
/// user Retry's reconcile-first — completes the ORIGINAL operation.
#[tokio::test(start_paused = true)]
async fn lost_final_and_instant_receipts_only_use_the_original_operation() {
    for plan in [UploadPlan::InstantHit, UploadPlan::Parts { part_bytes: 2 }] {
        let fixture = UploadFixture::new(plan).await;
        fixture.provider.lost.store(true, Relaxed);
        fixture.provider.report_unknown.store(true, Relaxed);
        let mut events = fixture.subscribe().await;
        let task = id(&fixture.admit("lost", &["one"]).await.unwrap());
        let failed = wait_state(&mut events, &task, TransferState::Failed).await;
        assert_eq!(failed.error_code.as_deref(), Some("outcome_unknown"));
        let operation = failed.upload.unwrap().operation_id;

        // The automatic reconcile arrives after 10 s of virtual time; the
        // unknown answer keeps the row on `outcome_unknown`.
        let deadline = Instant::now() + Duration::from_secs(2);
        while fixture.provider.reconciles.load(Relaxed) < 1 && Instant::now() < deadline {
            tokio::time::advance(Duration::from_millis(100)).await;
            tokio::task::yield_now().await;
        }
        assert_eq!(fixture.provider.reconciles.load(Relaxed), 1);
        let row = fixture
            .store
            .load_uploads("synthetic-a")
            .unwrap()
            .into_iter()
            .find(|record| record.transfer_id == task)
            .expect("row");
        assert_eq!(row.error.as_deref(), Some("outcome_unknown"));
        // One budget per run: idling longer arms nothing more and the bytes
        // are never re-sent while the row waits.
        tokio::time::advance(Duration::from_secs(120)).await;
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
        assert_eq!(
            fixture.provider.reconciles.load(Relaxed),
            1,
            "exactly one automatic reconcile per run"
        );
        assert_eq!(
            fixture.provider.submissions.load(Relaxed),
            1,
            "the ambiguous write is never replayed behind the row's back"
        );

        // A user Retry reconciles first; the confirmation completes without
        // any second write (TRF-U06).
        fixture.provider.report_unknown.store(false, Relaxed);
        fixture.provider.lost.store(false, Relaxed);
        assert_eq!(fixture.control(&task, ControlAction::Retry).await, 0);
        let done = wait_state(&mut events, &task, TransferState::Completed).await;
        assert_eq!(done.transferred_bytes, 6);
        assert_eq!(fixture.provider.reconciles.load(Relaxed), 2);
        assert_eq!(fixture.provider.submissions.load(Relaxed), 1);
        assert_eq!(
            fixture.provider.operations.lock().unwrap().as_slice(),
            std::slice::from_ref(&operation)
        );

        // The completed row reconciles from its cached receipt.
        let (confirmed, result) = fixture
            .service
            .reconcile_upload(&fixture.sid, task.clone())
            .await
            .unwrap();
        assert!(matches!(result, UploadResult::Confirmed(_)));
        assert_eq!(confirmed.operation, operation);
        assert_eq!(fixture.provider.reconciles.load(Relaxed), 2);
    }
}
