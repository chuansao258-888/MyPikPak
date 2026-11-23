mod upload_common;

use std::sync::atomic::Ordering::Relaxed;

use mypikpak_core::transfers::{
    ControlAction,
    ports::{UploadPlan, UploadResult},
};
use mypikpak_domain::transfers::TransferState;
use upload_common::{UploadFixture, id, wait_state};

#[tokio::test]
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
        assert_eq!(fixture.control(&task, ControlAction::Retry).await, 1);
        assert_eq!(
            fixture
                .service
                .reconcile_upload(&fixture.sid, task.clone())
                .await
                .unwrap()
                .1,
            UploadResult::Unknown
        );
        fixture.provider.report_unknown.store(false, Relaxed);
        let (confirmed, result) = fixture
            .service
            .reconcile_upload(&fixture.sid, task.clone())
            .await
            .unwrap();
        assert!(matches!(result, UploadResult::Confirmed(_)));
        assert_eq!(confirmed.operation, operation);
        wait_state(&mut events, &task, TransferState::Completed).await;
        assert_eq!(*fixture.provider.operations.lock().unwrap(), [operation]);
        assert_eq!(fixture.provider.reconciles.load(Relaxed), 2);
        assert_eq!(fixture.provider.submissions.load(Relaxed), 1);
    }
}
